// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! renderer — wgpu render layer: upload `msh::Mesh` to the GPU, shade it with
//! a single directional light + ambient, render offscreen, read back RGBA and
//! save PNG. Designed for headless CI (Vulkan backend; lavapipe works).
//!
//! Transparency policy (issue #7): opaque items draw first in the caller's
//! order on the depth-writing pipeline; all `DrawItem::transparent` items
//! then draw through the single alpha-blend pipeline variant, which depth-
//! TESTS but never depth-WRITES (`make_core`), back-to-front by view-space
//! depth with a stable sort (caller order on ties) in [`Renderer::encode_items`]
//! — the same assembly serves the on-screen and offscreen paths.

#![forbid(unsafe_code)]

pub mod addon_meshes;
pub mod animation;
pub mod bodies;
pub mod camera;
pub mod dll_classes;
pub mod dockdebug;
pub mod emitters;
pub mod host_meshes;
pub mod procedural;
pub mod rings;
pub mod scenario;
pub mod scenery;
pub mod sky;
pub mod surface;
pub mod texture;

pub use bodies::{
    apply_view, closeup_view, disc_mesh, focus_ok, overview_view, uv_sphere, RenderView,
    SolarSystemScene, AU, BODY_TEXTURES,
};
pub use rings::{ring_mesh, ring_texture, RING_TEX_WIDTH, SATURN_RING_MAX_R, SATURN_RING_MIN_R};
pub use scenario::{
    class_tint, earth_view, is_landed, landed_attitude, locator_scale, mesh_radius, scenario_items,
    scenario_items_live, vessel_attitude, vessel_ecliptic_pos, ClassAssets, EngineSpec,
    VesselModels, VesselPart, FALLBACK_RADIUS_M, LOCATOR_SCALE_CAP,
};
pub use scenery::{
    ksc_scenery, load_scenery_cfg, merge_scenery, merged_scenery, parse_scenery_cfg,
    scenery_cfg_roots, scenery_items, PlacedScenery, SceneryEntry, SceneryModels, SceneryPart,
    KSC_MANIFEST, LC39A_ANCHOR,
};
pub use texture::{load_rgba, night_sidecar_name, GpuTexture, RgbaImage, TextureSet};

/// Load/scan-time user warnings collected alongside every `eprintln!` (the
/// Windows GUI build has no console — the app drains these into its
/// Diagnostics log/file via [`take_warnings`]). Std-only by design.
static WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// eprintln + record for [`take_warnings`] (scan/load sites only — per-
/// frame sites must not push, or the ring would refill every frame).
pub(crate) fn warn(msg: String) {
    eprintln!("{msg}");
    if let Ok(mut v) = WARNINGS.lock() {
        if v.len() < 256 {
            v.push(msg);
        }
    }
}

/// Drain the collected warnings (app calls after a scan/scenario load).
pub fn take_warnings() -> Vec<String> {
    WARNINGS
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}

use camera::{perspective, Mat4};
use obcore::{Mat3, Vec3};
use std::fmt;

const SHADER: &str = include_str!("shader.wgsl");

/// Flat albedo every mesh is shaded with (no texture sampling yet).
pub const MESH_COLOR: [f32; 4] = [0.80, 0.80, 0.82, 1.0];
/// Direction toward the light (unit vector, precomputed normalize of (-0.35, 0.40, 0.85)).
pub const LIGHT_DIR: [f32; 3] = [-0.34912827, 0.39900373, 0.84788294];
pub const AMBIENT: [f32; 3] = [0.15, 0.15, 0.17];

const FOV_Y: f32 = 45.0_f32.to_radians();
const NEAR: f32 = 0.05;
const FAR: f32 = 5000.0;
const DEFAULT_EYE_Z: f64 = 2.2;
const COPY_ALIGN: usize = 256; // wgpu::COPY_BYTES_PER_ROW_ALIGNMENT

/// `MeshUniform` in shader.wgsl: model(64) + color(16) + light_dir(16) + lit(16).
const MESH_UNIFORM_BYTES: u64 = 112;

/// F2 audit counters (AUDIT_RENDERER_FIX.md): GPU objects ever created for
/// mesh-group uniforms. Before the ring these grew by ~2 per group per frame.
static MESH_UNIFORM_BUFFERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static MESH_BIND_GROUPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Lifetime totals of mesh-uniform GPU object creations:
/// `(uniform ring buffers, mesh bind groups)`. A steady frame should add 0/0.
pub fn mesh_uniform_creations() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (
        MESH_UNIFORM_BUFFERS.load(Relaxed),
        MESH_BIND_GROUPS.load(Relaxed),
    )
}

/// F2: one persistent per-renderer uniform ring buffer + a bind-group cache
/// keyed by `(day texture id, night texture id)`, replacing the per-group
/// `create_buffer` + `create_bind_group` pair of the old encode path. Groups
/// share one bind group per texture pair via dynamic offsets (slot-aligned).
pub(crate) struct MeshRing {
    buffer: wgpu::Buffer,
    slot_bytes: u64,
    slots: u32,
    next: u32,
    binds: std::collections::HashMap<(u64, u64), wgpu::BindGroup>,
}

impl MeshRing {
    fn new(device: &wgpu::Device, slots: u32) -> MeshRing {
        let align = device.limits().min_uniform_buffer_offset_alignment.max(16) as u64;
        let slot_bytes = MESH_UNIFORM_BYTES.next_multiple_of(align);
        MESH_UNIFORM_BUFFERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh-uniform-ring"),
            size: slot_bytes * slots as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        MeshRing {
            buffer,
            slot_bytes,
            slots,
            next: 0,
            binds: std::collections::HashMap::new(),
        }
    }
    /// Next slot byte offset for this frame; grows the ring (doubling) when
    /// full — the cached bind groups bind the OLD buffer, so they are dropped.
    fn next_slot(&mut self, device: &wgpu::Device) -> u64 {
        if self.next >= self.slots {
            *self = MeshRing::new(device, self.slots * 2);
        }
        let off = self.next as u64 * self.slot_bytes;
        self.next += 1;
        off
    }
}

#[derive(Debug)]
pub enum RendererError {
    NoAdapter(String),
    Device(String),
    Readback(String),
    Io(std::io::Error),
    Image(String),
    /// T20: windowed/surface path (surface creation/config/acquire failure).
    Surface(String),
}

impl fmt::Display for RendererError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RendererError::NoAdapter(m) => write!(f, "no compatible GPU adapter: {m}"),
            RendererError::Device(m) => write!(f, "device request failed: {m}"),
            RendererError::Readback(m) => write!(f, "readback failed: {m}"),
            RendererError::Io(e) => write!(f, "io error: {e}"),
            RendererError::Image(m) => write!(f, "image decode failed: {m}"),
            RendererError::Surface(m) => write!(f, "surface error: {m}"),
        }
    }
}

impl std::error::Error for RendererError {}

impl From<std::io::Error> for RendererError {
    fn from(e: std::io::Error) -> Self {
        RendererError::Io(e)
    }
}

/// Per-mesh transform: uniform scale, model rotation (obcore Mat3) and translation.
#[derive(Clone, Copy, Debug)]
pub struct ModelTransform {
    pub rotation: Mat3,
    pub translation: Vec3,
    /// Uniform scale factor (T13: body radius in scene units). Normals are
    /// re-normalized in the vertex shader, so uniform scale is exact.
    pub scale: f64,
}

impl ModelTransform {
    pub const IDENTITY: ModelTransform = ModelTransform {
        rotation: Mat3::IDENTITY,
        translation: Vec3::ZERO,
        scale: 1.0,
    };

    pub fn new(rotation: Mat3, translation: Vec3) -> Self {
        ModelTransform {
            rotation,
            translation,
            scale: 1.0,
        }
    }

    /// [`new`](Self::new) with a uniform scale (unit meshes -> world-size bodies).
    pub fn scaled(rotation: Mat3, translation: Vec3, scale: f64) -> Self {
        ModelTransform {
            rotation,
            translation,
            scale,
        }
    }
}

impl Default for ModelTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// One textured scene item for [`Renderer::render_items`].
pub struct DrawItem<'a> {
    pub mesh: &'a GpuMesh,
    pub transform: ModelTransform,
    /// Material albedo, multiplied with the sampled texture rgb (task T8).
    pub albedo: [f32; 4],
    /// Textures resolved for this mesh; `None` = default white everywhere.
    pub textures: Option<&'a TextureSet>,
    /// Per-mesh light direction (unit, toward the light). Only used when
    /// `light_override` is set; otherwise the frame-wide [`LIGHT_DIR`].
    pub light_dir: [f32; 3],
    /// true = lambert-shade this item; false = emissive (texture rgb as-is).
    pub lit: bool,
    /// true = use [`Self::light_dir`] instead of the frame light (T13 sun).
    pub light_override: bool,
    /// T24: true = alpha-blended item. Transparent items are drawn AFTER all
    /// opaque ones (which keep the caller's exact order/pipeline, so every
    /// pre-T24 frame is byte-identical), sorted back-to-front by view-space
    /// depth of `transform.translation`, with the blend pipeline variant
    /// (src-alpha / one-minus-src-alpha, depth-test on, depth-write off).
    pub transparent: bool,
    /// true = BACKGROUND item (starfield dome): drawn with `dome_pipeline`
    /// (no depth test, no depth write) so it can never occlude scene
    /// bodies whose depth lands beyond its 0.8*far shell (zoom-dependent
    /// planet disappearance). Callers must still push it first.
    pub dome: bool,
}

/// Vertex layout shared with `shader.wgsl`: pos f32x3, norm f32x3, uv f32x2.
const VERTEX_STRIDE: u64 = 8 * 4;

fn push_vertex(out: &mut Vec<u8>, pos: Vec3, norm: Vec3, uv: (f32, f32)) {
    for v in [
        pos.x as f32,
        pos.y as f32,
        pos.z as f32,
        norm.x as f32,
        norm.y as f32,
        norm.z as f32,
        uv.0,
        uv.1,
    ] {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

/// A mesh uploaded to the GPU: one merged vertex buffer + one merged index
/// buffer (groups without indices get auto-generated sequential ones).
pub struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    vertex_count: u32,
    index_count: u32,
    /// `(index_start, index_count)` per source `Mesh::groups` entry, so each
    /// group can be drawn with its own texture.
    group_ranges: Vec<(u32, u32)>,
}

impl GpuMesh {
    pub fn vertex_count(&self) -> u32 {
        self.vertex_count
    }
    pub fn index_count(&self) -> u32 {
        self.index_count
    }
}

/// Offscreen renderer: fixed color (RGBA8) + depth target, one lit-shading
/// pipeline. The camera looks down -Z at the origin; see [`Renderer::set_camera`].
/// The same type also serves the T20 windowed path: [`Renderer::with_surface`]
/// (module [`surface`]) attaches a swapchain and reuses every pipeline/upload
/// method byte-for-byte; `headless()` never touches that state.
pub struct Renderer {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) adapter_name: String,
    pub(crate) pipeline: wgpu::RenderPipeline,
    pub(crate) mesh_bgl: wgpu::BindGroupLayout,
    pub(crate) sampler: wgpu::Sampler,
    pub(crate) default_texture: GpuTexture,
    /// T49: 1x1 black bound at binding 3 whenever a group has no night
    /// sidecar (wgpu has no null bindings); band=0 makes it never visible.
    pub(crate) night_fallback: GpuTexture,
    pub(crate) frame_buffer: wgpu::Buffer,
    pub(crate) frame_bind_group: wgpu::BindGroup,
    pub(crate) color_texture: wgpu::Texture,
    pub(crate) color_view: wgpu::TextureView,
    pub(crate) depth_view: wgpu::TextureView,
    pub(crate) eye: Vec3,
    pub(crate) target: Vec3,
    pub(crate) up: Vec3,
    pub(crate) near: f32,
    pub(crate) far: f32,
    pub(crate) fov_y: f32,
    /// T20 (additive): `Some` only for [`Renderer::with_surface`].
    pub(crate) surface: Option<surface::SurfaceState>,
    /// T22 (additive): scene pipeline for the Rgba8Unorm offscreen capture
    /// target; `Some` only when the primary pipeline targets a different
    /// (swapchain) format, i.e. surface renderers.
    pub(crate) offscreen_pipeline: Option<wgpu::RenderPipeline>,
    /// T24 (additive): same shader/layouts as `pipeline`, alpha blending on,
    /// depth-write off — the variant `encode_items` switches to for the
    /// transparent block after all opaque draws.
    pub(crate) transparent_pipeline: wgpu::RenderPipeline,
    /// T24: `transparent_pipeline` for the Rgba8Unorm offscreen target
    /// (T22 pattern); `Some` only for surface renderers.
    pub(crate) transparent_offscreen_pipeline: Option<wgpu::RenderPipeline>,
    /// Background (starfield dome) pipeline: no depth test, no depth write.
    pub(crate) dome_pipeline: wgpu::RenderPipeline,
    pub(crate) dome_offscreen_pipeline: Option<wgpu::RenderPipeline>,
    /// F2: per-frame mesh-uniform ring + bind-group cache (lazy, first draw).
    pub(crate) mesh_ring: std::cell::RefCell<Option<MeshRing>>,
    /// F1: persistent sky-dome texture (created once, rewritten per key change).
    pub(crate) sky_gpu: std::cell::RefCell<Option<sky::SkyGpu>>,
}

impl Renderer {
    /// Headless renderer on the OS-native backend: Vulkan on linux (software
    /// lavapipe works wherever a Vulkan ICD is installed), D3D12 on windows,
    /// Metal on macOS. No surface is created.
    /// `Err(NoAdapter)` — not a panic — when no driver exists, so callers
    /// (and tests) can skip gracefully on CI legs without a GPU/driver.
    pub fn headless(width: u32, height: u32) -> Result<Renderer, RendererError> {
        Self::headless_with(width, height, native_backends())
    }

    fn headless_with(
        width: u32,
        height: u32,
        backends: wgpu::Backends,
    ) -> Result<Renderer, RendererError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .map_err(|e| RendererError::NoAdapter(e.to_string()))?;
        let info = adapter.get_info();
        let adapter_name = format!("{} [{:?}]", info.name, info.backend);
        let (device, queue) = request_device(&adapter)?;
        let core = make_core(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
        let color_texture = make_texture(
            &device,
            "color",
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
        );
        let depth_texture = make_texture(
            &device,
            "depth",
            width,
            height,
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

        Ok(Renderer {
            device,
            queue,
            width,
            height,
            adapter_name,
            pipeline: core.pipeline,
            offscreen_pipeline: core.offscreen_pipeline,
            transparent_pipeline: core.transparent_pipeline,
            transparent_offscreen_pipeline: core.transparent_offscreen_pipeline,
            dome_pipeline: core.dome_pipeline,
            dome_offscreen_pipeline: core.dome_offscreen_pipeline,
            mesh_bgl: core.mesh_bgl,
            sampler: core.sampler,
            default_texture: core.default_texture,
            night_fallback: core.night_fallback,
            frame_buffer: core.frame_buffer,
            frame_bind_group: core.frame_bind_group,
            color_texture,
            color_view,
            depth_view,
            eye: Vec3::new(0.0, 0.0, DEFAULT_EYE_Z),
            target: Vec3::ZERO,
            up: Vec3::Y,
            near: NEAR,
            far: FAR,
            fov_y: FOV_Y,
            surface: None,
            mesh_ring: std::cell::RefCell::new(None),
            sky_gpu: std::cell::RefCell::new(None),
        })
    }
    /// Name/backend of the adapter actually chosen (report from tests).
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Vertex count of an uploaded mesh (debug/telemetry; 0 = empty mesh).
    pub fn mesh_vertex_count(mesh: &GpuMesh) -> u32 {
        mesh.vertex_count
    }

    /// Current camera state (debug tooling; see `set_camera_full`).
    pub fn view_eye(&self) -> Vec3 {
        self.eye
    }
    /// Current camera state (debug tooling; see `set_camera_full`).
    pub fn view_target(&self) -> Vec3 {
        self.target
    }
    /// Current camera state (debug tooling; see `set_camera_full`).
    pub fn view_up(&self) -> Vec3 {
        self.up
    }
    /// Current camera state (debug tooling; see `set_camera_full`).
    pub fn view_near(&self) -> f32 {
        self.near
    }
    /// Current camera state (debug tooling; see `set_camera_full`).
    pub fn view_far(&self) -> f32 {
        self.far
    }
    /// Current camera state (debug tooling; see `set_camera_full`).
    pub fn view_fov(&self) -> f32 {
        self.fov_y
    }

    /// Move the camera; it always looks at the origin with up = +Y.
    pub fn set_camera(&mut self, eye: Vec3) {
        self.eye = eye;
    }

    /// Full camera frustum (T13): eye/target/up, near/far planes and the
    /// vertical FOV, for scenes spanning astronomical distances (metre-scale
    /// near..far ratios and a 3 AU top-down frame need explicit control).
    /// Default stays origin-look-at +Y, 0.05..5000, 45°.
    #[allow(clippy::too_many_arguments)]
    pub fn set_camera_full(
        &mut self,
        eye: Vec3,
        target: Vec3,
        up: Vec3,
        near: f32,
        far: f32,
        fov_y: f32,
    ) {
        self.eye = eye;
        self.target = target;
        self.up = up;
        self.near = near;
        self.far = far;
        self.fov_y = fov_y;
    }

    /// Offscreen target size (width, height) in pixels.
    pub fn extent(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Upload an `msh::Mesh`: all groups merged into one vertex buffer; groups
    /// without indices get sequential ones. Returns the GPU-side mesh.
    pub fn upload_mesh(&self, mesh: &msh::Mesh) -> GpuMesh {
        let mut verts = Vec::new();
        let mut idx: Vec<u32> = Vec::new();
        let mut group_ranges = Vec::with_capacity(mesh.groups.len());
        let mut base = 0u32;
        for g in &mesh.groups {
            let start = idx.len() as u32;
            for v in &g.vertices {
                push_vertex(&mut verts, v.pos, v.norm, v.uv);
            }
            let n = g.vertices.len() as u32;
            if g.indices.is_empty() {
                idx.extend((0..n).map(|i| base + i));
            } else {
                idx.extend(g.indices.iter().flat_map(|t| t.map(|i| base + i as u32)));
            }
            group_ranges.push((start, idx.len() as u32 - start));
            base += n;
        }

        let vertex_buffer = self.make_buffer("vertices", &verts, wgpu::BufferUsages::VERTEX);
        let idx_bytes: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
        let index_buffer = self.make_buffer(
            "indices",
            &idx_bytes,
            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        );
        GpuMesh {
            vertex_buffer,
            index_buffer,
            vertex_count: (verts.len() as u64 / VERTEX_STRIDE) as u32,
            index_count: idx.len() as u32,
            group_ranges,
        }
    }

    /// Render the items offscreen and return RGBA8 pixels (row-major, top-left
    /// origin) of size `width * height * 4`. Flat albedo, default white texture.
    pub fn render_scene(
        &mut self,
        items: &[(&GpuMesh, ModelTransform)],
        clear_color: [f32; 4],
    ) -> Vec<u8> {
        let textured: Vec<DrawItem> = items
            .iter()
            .map(|(mesh, transform)| DrawItem {
                mesh,
                transform: *transform,
                albedo: MESH_COLOR,
                textures: None,
                light_dir: LIGHT_DIR,
                lit: true,
                light_override: false,
                transparent: false,
                dome: false,
            })
            .collect();
        self.render_items(&textured, clear_color)
    }

    /// Textured render pass: each draw carries the model uniform plus the
    /// group's albedo texture and the shared sampler (1x1 white when the
    /// group has no texture). One draw call per mesh group.
    pub fn render_items(&mut self, items: &[DrawItem], clear_color: [f32; 4]) -> Vec<u8> {
        self.write_frame_uniform();

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("scene"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear_color[0] as f64,
                            g: clear_color[1] as f64,
                            b: clear_color[2] as f64,
                            a: clear_color[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            // The offscreen target is Rgba8Unorm on every renderer; on a
            // surface renderer `pipeline` targets the swapchain format, so
            // offscreen draws use the dedicated pipeline (same shader).
            let opaque = self.offscreen_pipeline.as_ref().unwrap_or(&self.pipeline);
            let blend = self
                .transparent_offscreen_pipeline
                .as_ref()
                .unwrap_or(&self.transparent_pipeline);
            let dome = self
                .dome_offscreen_pipeline
                .as_ref()
                .unwrap_or(&self.dome_pipeline);
            self.encode_items(&mut pass, items, opaque, blend, dome);
        }

        let bpr = ((self.width as usize * 4) + COPY_ALIGN - 1) / COPY_ALIGN * COPY_ALIGN;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("staging"),
            size: (bpr * self.height as usize) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr as u32),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(std::iter::once(encoder.finish()));

        let padded = self.read_back(&staging).expect("GPU readback");
        let stride = self.width as usize * 4;
        let mut out = vec![0u8; stride * self.height as usize];
        for y in 0..self.height as usize {
            out[y * stride..(y + 1) * stride].copy_from_slice(&padded[y * bpr..y * bpr + stride]);
        }
        out
    }

    /// Write the frame uniform (view+proj+light+ambient) from the current
    /// camera state. Shared by the offscreen and the swapchain passes.
    ///
    /// Issue #27: the frame `view` slot carries IDENTITY — the real view
    /// transform is composed with each item's model in f64 inside
    /// [`Renderer::encode_item`] and cast to f32 once, because an absolute
    /// f32 view matrix (|eye*scale| up to ~1.6e9 render units, ulp ~1e2)
    /// quantised away close-range geometry. The frame light direction rides
    /// the same view rotation as the folded normals (dot products are
    /// rotation-invariant, so shading is unchanged modulo f32 rounding).
    pub(crate) fn write_frame_uniform(&mut self) {
        if std::env::var("ORBITER_DEBUG_ITEMS").is_ok() {
            eprintln!(
                "[frame] eye={:?} target={:?} up={:?} near={} far={} fov={} {}x{} adapter={}",
                self.eye,
                self.target,
                self.up,
                self.near,
                self.far,
                self.fov_y,
                self.width,
                self.height,
                &self.adapter_name
            );
        }
        let (rot, _t) = camera::look_at(self.eye, self.target, self.up);
        let proj = perspective(
            self.fov_y,
            self.width as f32 / self.height as f32,
            self.near,
            self.far,
        );
        let mut u = Vec::with_capacity(40);
        Mat4::IDENTITY.write_cols(&mut u);
        proj.write_cols(&mut u);
        let l = rot
            * Vec3::new(
                f64::from(LIGHT_DIR[0]),
                f64::from(LIGHT_DIR[1]),
                f64::from(LIGHT_DIR[2]),
            );
        u.extend_from_slice(&[l.x as f32, l.y as f32, l.z as f32, 0.0]);
        u.extend_from_slice(&[AMBIENT[0], AMBIENT[1], AMBIENT[2], 1.0]);
        let frame_bytes: Vec<u8> = u.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.queue.write_buffer(&self.frame_buffer, 0, &frame_bytes);
    }

    /// All draw commands of a scene pass. Opaque items first, in the
    /// caller's exact order with the caller-set pipeline (byte-identical to
    /// pre-T24); then, iff any `transparent` item exists, the pass switches
    /// to the alpha-blend `blend_pipeline` and draws those back-to-front by
    /// view-space depth. Command stream is identical for the offscreen and
    /// the swapchain target.
    pub(crate) fn encode_items(
        &self,
        pass: &mut wgpu::RenderPass,
        items: &[DrawItem],
        opaque_pipeline: &wgpu::RenderPipeline,
        blend_pipeline: &wgpu::RenderPipeline,
        dome_pipeline: &wgpu::RenderPipeline,
    ) {
        // F2: ring slots are a per-encode-pass arena (offsets restart at 0).
        if let Some(ring) = self.mesh_ring.borrow_mut().as_mut() {
            ring.next = 0;
        }
        pass.set_bind_group(0, &self.frame_bind_group, &[]);
        // Issue #27: one f64 view basis per frame, folded into every item's
        // model matrix (see `encode_item`) so no absolute render coordinate
        // ever lands in an f32 matrix on its own.
        let (view_rot, view_t) = camera::look_at(self.eye, self.target, self.up);
        // The dome is always items[0] (caller order), so the pipeline
        // switch is a single transition in practice.
        let mut cur_bg: Option<&wgpu::RenderPipeline> = None;
        for item in items {
            if !item.transparent {
                let bg = if item.dome {
                    dome_pipeline
                } else {
                    opaque_pipeline
                };
                if cur_bg != Some(bg) {
                    pass.set_pipeline(bg);
                    cur_bg = Some(bg);
                }
                self.encode_item(pass, item, view_rot, view_t);
            }
        }
        let mut tr: Vec<&DrawItem> = items.iter().filter(|i| i.transparent).collect();
        if tr.is_empty() {
            return;
        }
        // Back-to-front by view depth (-z_view) of the item origin. Stable
        // sort keeps caller order for equal depths -> deterministic frame.
        // Depth uses the translation only: correct for well-separated shells
        // (rings/clouds on different bodies); upgrade to per-primitive sorted
        // transparency when overlapping transparent meshes ship. Issue #27:
        // the depth key composes in f64 — the old f32 view rows quantised at
        // ulp ~1e2 render units for absolute translations ~1e9.
        let depth = |it: &DrawItem| -(view_rot * it.transform.translation + view_t).z;
        tr.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
        pass.set_pipeline(blend_pipeline);
        for item in tr {
            self.encode_item(pass, item, view_rot, view_t);
        }
    }

    /// One draw item at the currently set pipeline: model uniform + one bind
    /// group and indexed draw per mesh group (T13 body moved verbatim).
    ///
    /// Issue #27: the uniform's `model` slot carries `view * model` composed
    /// in f64 with a SINGLE f32 cast of the final matrix — the huge absolute
    /// translation (pos*scale) and the view translation (-rot*eye, same
    /// magnitude) cancel in f64 (ulp ~2.4e-7 render units at 1.6e9), so the
    /// cast lands on O(1) entries. The frame view slot is identity, hence
    /// `world_norm` arrives in view space and `mesh.light_dir` is rotated by
    /// the same view rotation (dot(n, l) is rotation-invariant).
    fn encode_item(
        &self,
        pass: &mut wgpu::RenderPass,
        item: &DrawItem,
        view_rot: Mat3,
        view_t: Vec3,
    ) {
        let mesh = item.mesh;
        if mesh.vertex_count == 0 {
            return;
        }
        let mut m = Vec::with_capacity(28);
        let s = item.transform.scale;
        // view * model in f64: (Rv*Rm*s, Rv*t_m + t_v). `Mat3 * f64` scales
        // the basis columns — the same uniform scale the old f32 path applied
        // post-cast, now before it.
        let model = Mat4::from_rot_trans(
            view_rot * item.transform.rotation * s,
            view_rot * item.transform.translation + view_t,
        );
        // ORBITER_DEBUG_DRAW=1: close-range meshes (a per-metre render scale
        // — vessel hulls in chase views) dump the exact f32 matrix the GPU
        // receives, per group-draw. Planet/sky scales are orders of magnitude
        // larger, so the gate picks hulls only. Debug infrastructure.
        if item.transform.scale < 0.05 && std::env::var("ORBITER_DEBUG_DRAW").is_ok() {
            let t = model.r;
            eprintln!(
                "[gpu] model t=({:.4},{:.4},{:.4}) rownorm=({:.4},{:.4},{:.4}) albedo={:?} groups={:?} lit={} lo={} vcount={}",
                t[0][3],
                t[1][3],
                t[2][3],
                (t[0][0] * t[0][0] + t[0][1] * t[0][1] + t[0][2] * t[0][2]).sqrt(),
                (t[1][0] * t[1][0] + t[1][1] * t[1][1] + t[1][2] * t[1][2]).sqrt(),
                (t[2][0] * t[2][0] + t[2][1] * t[2][1] + t[2][2] * t[2][2]).sqrt(),
                item.albedo,
                mesh.group_ranges,
                item.lit,
                item.light_override,
                mesh.vertex_count
            );
        }
        model.write_cols(&mut m);
        m.extend_from_slice(&item.albedo);
        let ld = if item.light_override {
            let l = view_rot
                * Vec3::new(
                    f64::from(item.light_dir[0]),
                    f64::from(item.light_dir[1]),
                    f64::from(item.light_dir[2]),
                );
            [l.x as f32, l.y as f32, l.z as f32, 1.0]
        } else {
            [0.0; 4]
        };
        m.extend_from_slice(&ld);
        pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
        pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        for (gi, &(start, len)) in mesh.group_ranges.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let tex = match item.textures {
                Some(ts) => match ts.group_texture.get(gi).copied().flatten() {
                    Some(i) => &ts.textures[i],
                    None => &self.default_texture,
                },
                None => &self.default_texture,
            };
            // T49: night sidecar when the group has one; otherwise the 1x1
            // black fallback AND lit.y = 0 (band pinned to 0 in the shader).
            let night_i = item
                .textures
                .and_then(|ts| ts.group_night.get(gi).copied().flatten());
            let night_tex = match (item.textures, night_i) {
                (Some(ts), Some(i)) => &ts.textures[i],
                _ => &self.night_fallback,
            };
            // Uniform per group: the night flag must match the texture bound
            // for THIS group (model/albedo/light prefix is group-invariant).
            let mut mu = m.clone();
            // x = lit flag; y = T49 night-map bound flag (see shader.wgsl band).
            mu.extend_from_slice(&[
                item.lit as u8 as f32,
                night_i.is_some() as u8 as f32,
                0.0,
                0.0,
            ]);
            let bytes: Vec<u8> = mu.iter().flat_map(|v| v.to_le_bytes()).collect();
            // F2: one persistent ring uniform buffer + bind groups cached per
            // (day, night) texture pair, consumed with dynamic offsets — the
            // old path created a buffer + bind group per group per frame.
            let (buffer, off, bind) = self.group_uniform(&bytes, tex, night_tex);
            self.queue.write_buffer(&buffer, off, &bytes);
            pass.set_bind_group(1, &bind, &[off as wgpu::DynamicOffset]);
            pass.draw_indexed(start..start + len, 0, 0..1);
        }
    }

    /// Allocate the next ring slot for one group uniform and return the
    /// (buffer, byte offset, bind group) triple. The bind group binds slot 0
    /// of the ring only; the dynamic offset picks this group's slot, so one
    /// bind group serves every group that shares a texture pair, forever
    /// (keyed by `GpuTexture` id: a re-upload gets a fresh id, never a stale
    /// bind group).
    fn group_uniform(
        &self,
        bytes: &[u8],
        tex: &GpuTexture,
        night: &GpuTexture,
    ) -> (wgpu::Buffer, u64, wgpu::BindGroup) {
        debug_assert_eq!(bytes.len() as u64, MESH_UNIFORM_BYTES);
        let key = (tex.id, night.id);
        let (buffer, off, slot_bytes, cached) = {
            let mut slot = self.mesh_ring.borrow_mut();
            let ring = slot.get_or_insert_with(|| MeshRing::new(&self.device, 64));
            let off = ring.next_slot(&self.device);
            (
                ring.buffer.clone(),
                off,
                ring.slot_bytes,
                ring.binds.get(&key).cloned(),
            )
        };
        if let Some(bind) = cached {
            return (buffer, off, bind);
        }
        MESH_BIND_GROUPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mesh"),
            layout: &self.mesh_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(
                        buffer
                            .slice(0..slot_bytes)
                            .try_into()
                            .expect("sized ring slice"),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&night.view),
                },
            ],
        });
        self.mesh_ring
            .borrow_mut()
            .as_mut()
            .expect("ring live")
            .binds
            .insert(key, bind.clone());
        (buffer, off, bind)
    }

    fn read_back(&self, staging: &wgpu::Buffer) -> Result<Vec<u8>, RendererError> {
        use std::sync::mpsc::TryRecvError;
        let (tx, rx) = std::sync::mpsc::channel();
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
        for _ in 0..1000 {
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            match rx.try_recv() {
                Ok(Ok(())) => break,
                Ok(Err(e)) => return Err(RendererError::Readback(e.to_string())),
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => {
                    return Err(RendererError::Readback("map callback lost".into()))
                }
            }
        }
        let mapped = staging
            .slice(..)
            .get_mapped_range()
            .map_err(|e| RendererError::Readback(e.to_string()))?;
        let out = mapped.to_vec();
        drop(mapped);
        staging.unmap();
        Ok(out)
    }

    fn make_buffer(&self, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: data.len().max(4) as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buf, 0, data);
        buf
    }
}

/// Adapter -> device/queue request shared by the headless and surface paths
/// (moved verbatim; the empty-features rationale travels with it).
pub(crate) fn request_device(
    adapter: &wgpu::Adapter,
) -> Result<(wgpu::Device, wgpu::Queue), RendererError> {
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("orbiter-renderer"),
        // NOT adapter.features(): lavapipe/MoltenVK advertise experimental
        // ray-tracing / cooperative-matrix features that device::request
        // then rejects unless experimental is enabled (CI 2026-12-10).
        // This renderer only samples textures: empty is complete.
        required_features: wgpu::Features::empty(),
        required_limits: adapter.limits(),
        ..Default::default()
    }))
    .map_err(|e| RendererError::Device(e.to_string()))?;
    Ok((device, queue))
}

/// GPU objects every `Renderer` needs (headless or surface), built once per
/// device. `color_format` selects the single fragment target format, so the
/// surface path builds an otherwise-identical pipeline for the swapchain
/// format; the headless format stays `Rgba8Unorm` and its pixels are unchanged.
pub(crate) struct Core {
    pub(crate) pipeline: wgpu::RenderPipeline,
    /// T22: second pipeline (Rgba8Unorm) only when `pipeline` targets a
    /// different swapchain format; see [`Renderer::offscreen_pipeline`].
    pub(crate) offscreen_pipeline: Option<wgpu::RenderPipeline>,
    /// T24: alpha-blend variants (see [`Renderer::transparent_pipeline`]).
    pub(crate) transparent_pipeline: wgpu::RenderPipeline,
    pub(crate) transparent_offscreen_pipeline: Option<wgpu::RenderPipeline>,
    /// Background (starfield dome) pipeline: no depth test, no depth write.
    pub(crate) dome_pipeline: wgpu::RenderPipeline,
    pub(crate) dome_offscreen_pipeline: Option<wgpu::RenderPipeline>,
    pub(crate) mesh_bgl: wgpu::BindGroupLayout,
    pub(crate) sampler: wgpu::Sampler,
    pub(crate) default_texture: GpuTexture,
    /// T49: 1x1 black night fallback (see [`Renderer::night_fallback`]).
    pub(crate) night_fallback: GpuTexture,
    pub(crate) frame_buffer: wgpu::Buffer,
    pub(crate) frame_bind_group: wgpu::BindGroup,
}

pub(crate) fn make_core(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    color_format: wgpu::TextureFormat,
) -> Core {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("orbiter-lit"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });

    let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("frame"),
        entries: &[uniform_entry(wgpu::ShaderStages::VERTEX_FRAGMENT)],
    });
    let mesh_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mesh"),
        entries: &[
            // F2: dynamic-offset uniform (per-group slot in the ring buffer).
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            // T49: optional night map (1x1 black fallback when absent).
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("albedo"),
        // Repeat on u: uv_sphere runs u 0.5..1.5 across longitude (standard
        // equirect u = 0 at lon −180), so the eastern hemisphere samples
        // u > 1 and must wrap, not clamp. v stays 0..1 (ClampToEdge fine).
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        // Mip-trilinear: textures carry a full CPU mip chain (AUDIT_MIPLOD §1);
        // on 1-level textures (1x1 fallbacks) LOD clamps to 0, pixels unchanged.
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("orbiter"),
        bind_group_layouts: &[Some(&frame_bgl), Some(&mesh_bgl)],
        immediate_size: 0,
    });

    // One descriptor, all pipeline variants (T22/T24): surface renderers need
    // a second pipeline matching the Rgba8Unorm offscreen capture target, and
    // every renderer needs an alpha-blend variant for the transparent block
    // (same shader, vertex layout and bind group layouts; only the fragment
    // blend state and depth-write differ).
    let build_pipeline = |fmt: wgpu::TextureFormat,
                          blend: Option<wgpu::BlendState>,
                          depth_write: bool,
                          depth_test: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbiter"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: VERTEX_STRIDE,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 12,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 24,
                            shader_location: 2,
                        },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None, // msh winding is not guaranteed
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(if depth_test {
                    wgpu::CompareFunction::Less
                } else {
                    // Background layer (starfield dome): always passes,
                    // never occludes and is never occluded — see
                    // `dome_pipeline`.
                    wgpu::CompareFunction::Always
                }),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: fmt,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let pipeline = build_pipeline(color_format, None, true, true);
    // T24: alpha blending (src-alpha, one-minus-src-alpha) with depth TEST on
    // (occlusion by opaque geometry stays exact) and depth WRITE off (no
    // hard-occlusion of later transparent draws; order comes from the
    // back-to-front sort in `encode_items`).
    let transparent_pipeline = build_pipeline(
        color_format,
        Some(wgpu::BlendState::ALPHA_BLENDING),
        false,
        true,
    );
    // Starfield dome: a BACKGROUND layer, not scene geometry. As a depth-
    // writing opaque surface at 0.8*far it occluded every body whose view
    // depth landed in (0.8*far, far) — planets vanished/popped mid-zoom.
    // No test + no write, drawn first (caller order), makes it pure sky.
    let dome_pipeline = build_pipeline(color_format, None, false, false);
    let (offscreen_pipeline, transparent_offscreen_pipeline, dome_offscreen_pipeline) =
        if color_format == wgpu::TextureFormat::Rgba8Unorm {
            (None, None, None)
        } else {
            (
                Some(build_pipeline(
                    wgpu::TextureFormat::Rgba8Unorm,
                    None,
                    true,
                    true,
                )),
                Some(build_pipeline(
                    wgpu::TextureFormat::Rgba8Unorm,
                    Some(wgpu::BlendState::ALPHA_BLENDING),
                    false,
                    true,
                )),
                Some(build_pipeline(
                    wgpu::TextureFormat::Rgba8Unorm,
                    None,
                    false,
                    false,
                )),
            )
        };

    let frame_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("frame"),
        size: 160, // view(64) + proj(64) + light_dir(16) + ambient(16)
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("frame"),
        layout: &frame_bgl,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: frame_buffer.as_entire_binding(),
        }],
    });
    let solid = |label: &str, px: [u8; 4]| {
        let tex = make_texture(
            device,
            label,
            1,
            1,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &px,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: None,
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        GpuTexture::new(tex)
    };
    let default_texture = solid("white", [255, 255, 255, 255]);
    // T49: black night fallback — invisible even if a flag mistake let a
    // band through, and bit-neutral with band pinned to 0 by lit.y = 0.
    let night_fallback = solid("night-fallback", [0, 0, 0, 255]);
    // `shader`/`layout` are consumed by `pipeline`; not retained.
    let _ = (&shader, &layout);
    Core {
        pipeline,
        offscreen_pipeline,
        transparent_pipeline,
        transparent_offscreen_pipeline,
        dome_pipeline,
        dome_offscreen_pipeline,
        mesh_bgl,
        sampler,
        default_texture,
        night_fallback,
        frame_buffer,
        frame_bind_group,
    }
}

/// Native backend per OS; linux stays pinned to vulkan so the deterministic
/// lavapipe software path is what CI tests there (shared with the surface path).
pub(crate) fn native_backends() -> wgpu::Backends {
    if cfg!(target_os = "windows") {
        // Vulkan preferred (enumerated first by wgpu), DX12 fallback.
        // Wine's lavapipe path has no usable DX12 -> DX12-only meant
        // 'Parent device is lost' there; real GPUs serve either.
        // WGPU_BACKEND=vulkan|dx12 forces one (escape hatch for bad drivers).
        match std::env::var("WGPU_BACKEND").as_deref() {
            Ok("vulkan") => wgpu::Backends::VULKAN,
            Ok("dx12") => wgpu::Backends::DX12,
            _ => wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        }
    } else if cfg!(target_os = "macos") {
        wgpu::Backends::METAL
    } else {
        wgpu::Backends::VULKAN
    }
}

fn uniform_entry(visible: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: visible,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(crate) fn make_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Write RGBA8 pixels as a PNG file (via the tiny pure-Rust `png` crate).
pub fn save_png(
    path: impl AsRef<std::path::Path>,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), RendererError> {
    let file = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .map_err(|e| RendererError::Io(std::io::Error::other(e)))?
        .write_image_data(rgba)
        .map_err(|e| RendererError::Io(std::io::Error::other(e)))?;
    Ok(())
}

/// Minimal executor for wgpu's native futures (they resolve inline on the
/// Vulkan backend; no external event loop exists headless).
pub(crate) fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake};
    struct Spin;
    impl Wake for Spin {
        fn wake(self: Arc<Self>) {}
    }
    let waker = Arc::new(Spin).into();
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

#[cfg(test)]
mod tests {
    use super::{Renderer, RendererError};

    /// Absent-adapter contract (CI windows/macos legs): `headless` must
    /// surface "no adapter" as `Err(NoAdapter)`, never a panic, so GPU
    /// tests can skip. Backends::NOOP matches no driver on any OS, which
    /// exercises exactly that Err path even where Vulkan IS installed.
    #[test]
    fn headless_absent_adapter_is_err_not_panic() {
        let r = Renderer::headless_with(16, 16, wgpu::Backends::NOOP);
        match r {
            Err(RendererError::NoAdapter(m)) => eprintln!("skipped as expected: {m}"),
            Err(other) => panic!("expected NoAdapter, got {other:?}"),
            Ok(_) => panic!("NOOP backends must not yield an adapter"),
        }
    }
}
