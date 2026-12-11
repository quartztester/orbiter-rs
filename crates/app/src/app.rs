// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! The ONLY winit/wgpu-facing module of the app crate (task rule): winit
//! event loop + window, a surface-capable [`renderer::Renderer`], the
//! scenario -> [`renderer::scenario_items`] render loop, camera input
//! events -> [`renderer::RenderView`], and a minimal egui HUD overlay.
//!
//! egui integration approach (documented decision): `egui-wgpu` 0.38 pins
//! `wgpu` 30 while this workspace is on `wgpu` 31 — two wgpu majors cannot
//! share one device/queue, so instead of a second GPU stack the app keeps
//! `egui` + `egui-winit` (pure CPU tessellation + winit input) and paints
//! the tessellated primitives with the small [`EguiPainter`] below on the
//! renderer's existing device/queue. The painter mirrors egui-wgpu's
//! contract exactly: 20-byte pos/uv/Uint32-color vertices, premultiplied
//! One/OneMinusSrcAlpha blend, gamma framebuffer (non-sRGB swapchain),
//! scissor per primitive. `Primitive::Clear`/`Callback` are skipped (the
//! HUD only emits label/panel meshes).
//!
//! Headless rule: everything that can touch a window lives behind [`run`];
//! the logic it drives is in `camera.rs`/`hud.rs`, fully tested headless.

use crate::camera::{self, CameraTarget, OrbitCamera};
use crate::controls::{self, Attitude, Controls, Event as CEvent, KeyAction};
use crate::hud::{self, Hud};
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// Parsed command line:
/// `orbiter-app [scn] [--vessel NAME] [--width N] [--height N] [--shot OUT.png]
/// [--frames N] [--capture OUT.png] [--save-dir DIR]`.
#[derive(Clone, Debug)]
pub struct Args {
    pub scenario: std::path::PathBuf,
    pub vessel: Option<String>,
    pub width: u32,
    pub height: u32,
    /// T20b: render one headless frame to this PNG and exit (no window).
    pub shot: Option<std::path::PathBuf>,
    /// T22: exit (exit 0) after this many real window frames.
    pub frames: Option<u32>,
    /// T22: on the last frame, read back the surface frame incl. the egui
    /// HUD to this PNG (windowed path only; pairs with `--frames`).
    pub capture: Option<std::path::PathBuf>,
    /// T27: F9 scenario saves land here (default: directory of the loaded
    /// scenario, filename `<stem>_saved_<unixts>.scn`).
    pub save_dir: Option<std::path::PathBuf>,
}

fn repo_fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

impl Default for Args {
    fn default() -> Self {
        Args {
            scenario: repo_fixture("upstream_iss.scn"),
            vessel: None,
            width: 1280,
            height: 720,
            shot: None,
            frames: None,
            capture: None,
            save_dir: None,
        }
    }
}

/// Parse argv (after the program name). `Err(message)` = usage error.
pub fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut i = 0;
    while i < argv.len() {
        let flag = argv[i].as_str();
        let next = |what: &str| -> Result<String, String> {
            argv.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{what} needs a value"))
        };
        match flag {
            "--vessel" => a.vessel = Some(next("--vessel")?),
            "--shot" => a.shot = Some(std::path::PathBuf::from(next("--shot")?)),
            "--capture" => a.capture = Some(std::path::PathBuf::from(next("--capture")?)),
            "--save-dir" => a.save_dir = Some(std::path::PathBuf::from(next("--save-dir")?)),
            "--frames" => {
                a.frames = Some(
                    next("--frames")?
                        .parse()
                        .map_err(|_| "--frames: bad number")?,
                )
            }
            "--width" => {
                a.width = next("--width")?
                    .parse()
                    .map_err(|_| "--width: bad number")?
            }
            "--height" => {
                a.height = next("--height")?
                    .parse()
                    .map_err(|_| "--height: bad number")?
            }
            s if s.starts_with("--") => return Err(format!("unknown option {s:?}")),
            s => {
                a.scenario = std::path::PathBuf::from(s);
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    if a.width == 0 || a.height == 0 {
        return Err("width/height must be > 0".into());
    }
    // --capture alone: capture on the first drawn frame.
    if a.capture.is_some() && a.frames.is_none() {
        a.frames = Some(1);
    }
    Ok(a)
}

fn meshes_dir() -> Vec<std::path::PathBuf> {
    if let Some(r) = std::env::var("ORBITER_REF").ok() {
        return vec![std::path::PathBuf::from(r)];
    }
    vec![repo_fixture("")]
}

fn assets_dir() -> std::path::PathBuf {
    std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
}

/// Map a physical key to a logical action (T20b binding table; `None` =
/// unbound key -> no event -> no effect). Camera actions feed
/// [`crate::camera`], the rest [`crate::controls`].
pub fn key_action(key: &PhysicalKey) -> Option<KeyAction> {
    let PhysicalKey::Code(code) = *key else {
        return None;
    };
    Some(match code {
        // camera: WASD + arrows; wheel zooms (Q is quit, per T20b bindings)
        KeyCode::KeyA | KeyCode::ArrowLeft => KeyAction::YawLeft,
        KeyCode::KeyD | KeyCode::ArrowRight => KeyAction::YawRight,
        KeyCode::KeyW | KeyCode::ArrowUp => KeyAction::PitchUp,
        KeyCode::KeyS | KeyCode::ArrowDown => KeyAction::PitchDown,
        KeyCode::KeyE => KeyAction::ZoomOut,
        // flight
        KeyCode::KeyT => KeyAction::ThrottleUp,
        KeyCode::KeyG => KeyAction::ThrottleDown,
        KeyCode::KeyX => KeyAction::Cutoff,
        KeyCode::KeyP => KeyAction::AttitudePrograde,
        KeyCode::KeyR => KeyAction::AttitudeRetrograde,
        KeyCode::KeyH => KeyAction::AttitudeHold,
        KeyCode::BracketLeft => KeyAction::WarpSlower,
        KeyCode::BracketRight => KeyAction::WarpFaster,
        KeyCode::KeyF => KeyAction::FocusNext,
        // T27: F9 saves the live sim to a .scn (F1..F8/F10.. unbound)
        KeyCode::F9 => KeyAction::Save,
        // quit: q / Escape
        KeyCode::KeyQ => KeyAction::Quit,
        KeyCode::Escape => KeyAction::Quit,
        _ => return None,
    })
}

/// Join sims whose scenario records carry DOCKINFO into rigid pairs (T30).
/// Shared by the windowed init path; kept free-standing so the app's
/// integration tests can prove docking survives into F9 saves (the CLI had
/// this wiring from T30; the app silently lacked it and lost docks on save).
pub fn wire_docks(sims: &mut [(String, physics::VesselSim)], scenario: &scn::Scenario) {
    for pair in physics::bridge::dock_links(scenario) {
        let child = sims.iter().position(|(n, _)| *n == pair.vessel);
        let parent = sims.iter().position(|(n, _)| *n == pair.partner);
        if let (Some(c), Some(p)) = (child, parent) {
            if c == p {
                continue;
            }
            let psim = sims[p].1.clone();
            sims[c]
                .1
                .dock_to(&psim, &pair.partner, &pair.own_port, &pair.partner_port);
        }
    }
}

// ---------------------------------------------------------------------------
// egui paint pass (workspace wgpu 31; see module docs for why hand-rolled)
// ---------------------------------------------------------------------------

const EGUI_SHADER: &str = r#"
struct Locals {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> locals: Locals;

@group(1) @binding(0) var r_tex: texture_2d<f32>;
@group(1) @binding(1) var r_sampler: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>, // premultiplied gamma 0-1
};

@vertex
fn vs_main(
    @location(0) a_pos: vec2<f32>,
    @location(1) a_uv: vec2<f32>,
    @location(2) a_color: u32,
) -> VOut {
    var o: VOut;
    o.uv = a_uv;
    o.color = vec4<f32>(
        f32(a_color & 255u),
        f32((a_color >> 8u) & 255u),
        f32((a_color >> 16u) & 255u),
        f32((a_color >> 24u) & 255u),
    ) / 255.0;
    o.pos = vec4<f32>(
        2.0 * a_pos.x / locals.screen_size.x - 1.0,
        1.0 - 2.0 * a_pos.y / locals.screen_size.y,
        0.0,
        1.0,
    );
    return o;
}

@fragment
fn fs_main(i: VOut) -> @location(0) vec4<f32> {
    return i.color * textureSample(r_tex, r_sampler, i.uv);
}
"#;

struct EguiTexture {
    /// Kept so the atlas texture outlives `bind` (the bind group holds raw
    /// resource references, not wgpu-rs strong handles).
    #[allow(dead_code)]
    texture: wgpu::Texture,
    #[allow(dead_code)]
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
}

/// Paints tessellated egui meshes over the scene (module docs).
struct EguiPainter {
    pipeline: wgpu::RenderPipeline,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: EguiTexture,
    textures: std::collections::HashMap<egui::TextureId, EguiTexture>,
    uniform: wgpu::Buffer,
    uniform_bind: wgpu::BindGroup,
}

const COPY_ALIGN: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

impl EguiPainter {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("egui"),
            source: wgpu::ShaderSource::Wgsl(EGUI_SHADER.into()),
        });
        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui-uniform"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui-texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("egui"),
            bind_group_layouts: &[Some(&uniform_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("egui"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 20, // pos f32x2 + uv f32x2 + color u32
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 16,
                            shader_location: 2,
                        },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None, // egui is winding-inconsistent on purpose
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // egui vertices + atlas are premultiplied alpha.
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("egui"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("egui-uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui-uniform"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let white = Self::upload_rgba(
            device,
            queue,
            &tex_bgl,
            &sampler,
            [1, 1],
            &[255, 255, 255, 255],
        );
        EguiPainter {
            pipeline,
            tex_bgl,
            sampler,
            white,
            textures: Default::default(),
            uniform,
            uniform_bind,
        }
    }

    fn make_bind(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui-tex"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn upload_rgba(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        resolution: [u32; 2],
        rgba: &[u8],
    ) -> EguiTexture {
        let [w, h] = [resolution[0].max(1), resolution[1].max(1)];
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("egui-atlas"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        // write_texture demands COPY_BYTES_PER_ROW_ALIGNMENT-padded rows.
        let bpr = (w * 4).next_multiple_of(COPY_ALIGN) as usize;
        let mut padded = vec![0u8; bpr * h as usize];
        let src_row = (w * 4) as usize;
        for y in 0..h as usize {
            let from = &rgba[y * src_row..(y * src_row + src_row).min(rgba.len())];
            padded[y * bpr..y * bpr + from.len()].copy_from_slice(from);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr as u32),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = Self::make_bind(device, bgl, &view, sampler);
        EguiTexture {
            texture,
            view,
            bind,
        }
    }

    /// Apply egui's texture delta (whole-texture sets only for the HUD: the
    /// font atlas arrives as one full ColorImage on the first frame).
    /// Takes `&mut`: epaint 0.38 asserts on drop if deltas were never
    /// removed from the delta map, so we drain as we apply (egui-wgpu does
    /// the same).
    fn set_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        delta: &mut egui::TexturesDelta,
    ) {
        for (id, deltas) in delta.set.drain() {
            for d in deltas {
                if d.pos.is_some() {
                    continue; // shortcut: HUD never partial-updates; upgrade if it does
                }
                let egui::ImageData::Color(img) = &d.image;
                let [w, h] = img.resolution();
                let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                self.textures.insert(
                    id,
                    Self::upload_rgba(
                        device,
                        queue,
                        &self.tex_bgl,
                        &self.sampler,
                        [w as u32, h as u32],
                        &rgba,
                    ),
                );
            }
        }
        for id in delta.free.drain() {
            self.textures.remove(&id);
        }
    }

    /// Paint the tessellated primitives; returns (draw calls, triangles)
    /// so the T22 capture path can prove HUD presence numerically.
    fn draw(
        &mut self,
        pass: &mut wgpu::RenderPass,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        primitives: &[egui::ClippedPrimitive],
        size_px: [u32; 2],
        pixels_per_point: f32,
    ) -> (usize, usize) {
        let mut stats = (0usize, 0usize);
        if primitives.is_empty() || size_px[0] == 0 || size_px[1] == 0 {
            return stats;
        }
        let u: [f32; 4] = [size_px[0] as f32, size_px[1] as f32, 0.0, 0.0];
        let bytes: Vec<u8> = u.iter().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&self.uniform, 0, &bytes);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bind, &[]);
        for cp in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &cp.primitive else {
                continue; // Clear/Callback: unused by the panel HUD
            };
            if mesh.vertices.is_empty() || mesh.indices.is_empty() {
                continue;
            }
            // Scissor: points -> physical px, clamped to the frame.
            let s = pixels_per_point;
            let x0 = (cp.clip_rect.min.x * s)
                .clamp(0.0, size_px[0] as f32)
                .round() as u32;
            let y0 = (cp.clip_rect.min.y * s)
                .clamp(0.0, size_px[1] as f32)
                .round() as u32;
            let x1 = (cp.clip_rect.max.x * s)
                .clamp(0.0, size_px[0] as f32)
                .round() as u32;
            let y1 = (cp.clip_rect.max.y * s)
                .clamp(0.0, size_px[1] as f32)
                .round() as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            let vbytes: Vec<u8> = mesh
                .vertices
                .iter()
                .flat_map(|v| {
                    [v.pos.x, v.pos.y, v.uv.x, v.uv.y]
                        .into_iter()
                        .flat_map(|f| f.to_le_bytes())
                        .chain(v.color.to_array())
                })
                .collect();
            let ibytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("egui-vertices"),
                size: vbytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&vbuf, 0, &vbytes);
            let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("egui-indices"),
                size: ibytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&ibuf, 0, &ibytes);
            let tex = self.textures.get(&mesh.texture_id).unwrap_or(&self.white);
            pass.set_bind_group(1, &tex.bind, &[]);
            pass.set_vertex_buffer(0, vbuf.slice(..));
            pass.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
            stats.0 += 1;
            stats.1 += mesh.indices.len() / 3;
        }
        stats
    }
}

// ---------------------------------------------------------------------------
// winit application
// ---------------------------------------------------------------------------

struct Scene {
    renderer: renderer::Renderer,
    eph: ephem::Ephemeris,
    mjd: obcore::Mjd,
    scenario: scn::Scenario,
    /// T27: where the scenario came from (save-dir default + file stem).
    scenario_path: std::path::PathBuf,
    scene: renderer::SolarSystemScene,
    models: renderer::VesselModels,
    camera: OrbitCamera,
    hud: Hud,
    controls: Controls,
    /// One bridge-seeded flight sim per simulatable vessel (name -> sim),
    /// stepped each frame at `dt * warp` (T20b HUD telemetry source).
    sims: Vec<(String, physics::VesselSim)>,
    /// Index into `hud.summary.vessels` of the focused vessel.
    focus_idx: Option<usize>,
}

/// Startup camera for `target`: the `render --cam earth` 800 km limb framing
/// when the base body has an ephemeris, else `OrbitCamera` defaults. Shared
/// by the windowed path and [`shot`] so both draw the same opening frame.
fn startup_camera(
    eph: &ephem::Ephemeris,
    mjd: &obcore::Mjd,
    scenario: &scn::Scenario,
    target: &CameraTarget,
) -> OrbitCamera {
    let mut camera = OrbitCamera::new(target.clone());
    if let Some(pos) = camera::resolve_target_pos(eph, mjd, scenario, target) {
        if let Some(ev) = renderer::earth_view(eph, mjd, "Earth", &pos) {
            camera = OrbitCamera::from_view(target.clone(), &ev);
            camera.min_distance = 100.0;
            camera.max_distance = 3.0e11;
        }
    }
    camera
}

/// Startup focus target: `--vessel NAME` overrides the scenario focus,
/// scenario vessels beat plain body names.
fn startup_target(
    scenario: &scn::Scenario,
    summary: &hud::ScenarioSummary,
    vessel: Option<&str>,
) -> CameraTarget {
    let focus = vessel
        .map(str::to_string)
        .or_else(|| summary.focus.clone())
        .unwrap_or_else(|| "Earth".into());
    if scenario.vessels.iter().any(|v| v.name == focus) {
        CameraTarget::Vessel(focus)
    } else {
        CameraTarget::Body(focus)
    }
}

/// Mirror the AGC bridge's throttle model (agc/server.rs `apply`): scale
/// `config.thrust_n` from nominal, open an open-ended burn window when the
/// throttle comes up, close it on cutoff.
fn sync_flight(sim: &mut physics::VesselSim, throttle: f64, nominal_thrust: f64) {
    sim.config.thrust_n = throttle * nominal_thrust;
    if throttle <= 0.0 {
        sim.burn = None;
    } else if sim.burn.is_none() {
        let dir = match sim.attitude {
            Some(physics::AttitudeMode::Retrograde) => physics::BurnDir::Retrograde,
            Some(physics::AttitudeMode::Radial) => physics::BurnDir::Radial,
            _ => physics::BurnDir::Prograde,
        };
        sim.burn = Some((sim.t, f64::INFINITY, dir));
    }
}

/// Unix seconds (std-only timestamp for save filenames; 1970 clock, so
/// always > 0 on any sane post-2001 system).
fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// T27: persist the live sim to `<dir>/<stem>_saved_<unixts>.scn` (dir
/// default: the loaded scenario's directory) via `physics::persist::
/// to_scn_text` — the same writer the CLI `--save-out` uses. Same-second
/// collisions get `_1`, `_2`, … suffixes (`create_new` loop, race-free).
/// The F9 keybinding (`Command::Save`) calls exactly this function.
pub fn save_scenario(
    scenario: &scn::Scenario,
    scenario_path: &std::path::Path,
    sims: &[(String, physics::VesselSim)],
    mjd: obcore::Mjd,
    focus: Option<&str>,
    save_dir: Option<&std::path::Path>,
) -> Result<std::path::PathBuf, String> {
    let dir = match save_dir {
        Some(d) => d.to_path_buf(),
        None => scenario_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from(".")),
    };
    let stem = scenario_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "scenario".into());
    let focus_body = physics::bridge::focus_body(scenario);
    let list: Vec<physics::persist::ScnVessel> = sims
        .iter()
        .map(|(name, sim)| {
            let body = scenario
                .vessels
                .iter()
                .find(|v| v.name == *name)
                .map(|v| physics::bridge::primary_body(v, focus_body.as_deref()))
                .unwrap_or("Sol");
            (name.as_str(), body, sim)
        })
        .collect();
    let text = physics::persist::to_scn_text(&list, mjd, focus);
    let ts = unix_seconds();
    for n in 0u32.. {
        let fname = if n == 0 {
            format!("{stem}_saved_{ts}.scn")
        } else {
            format!("{stem}_saved_{ts}_{n}.scn")
        };
        let path = dir.join(fname);
        // shortcut: probe-and-create loop (collisions are per-second rare);
        // upgrade to O_EXCL temp+rename if saves ever get concurrent.
        if std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .is_ok()
        {
            std::fs::write(&path, text.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok(path);
        }
    }
    unreachable!()
}

/// Windowed app state; `None` until winit's Resumed creates the window.
pub struct App {
    args: Args,
    scene: Option<Scene>,
    window: Option<Arc<Window>>,
    egui_state: Option<egui_winit::State>,
    egui_ctx: egui::Context,
    painter: Option<EguiPainter>,
    /// T22: egui pipeline built for the OFFSCREEN capture format
    /// (Rgba8Unorm), used only to re-paint the HUD into `--capture` PNGs.
    capture_painter: Option<EguiPainter>,
    /// T22: frames drawn / per-frame wall ms (for `--frames`/timing report).
    frame_no: u64,
    frame_ms: Vec<f64>,
    last: Option<Instant>,
    exit: bool,
}

impl App {
    pub fn new(args: Args) -> Self {
        App {
            args,
            scene: None,
            window: None,
            egui_state: None,
            egui_ctx: egui::Context::default(),
            painter: None,
            capture_painter: None,
            frame_no: 0,
            frame_ms: Vec::new(),
            last: None,
            exit: false,
        }
    }

    /// Raw device mouse motion -> camera orbit delta (winit delivers mouse
    /// deltas only as DeviceEvents; CursorMoved has absolute position).
    fn on_device_event(&mut self, event: &winit::event::DeviceEvent) {
        if let winit::event::DeviceEvent::MouseMotion { delta } = event {
            if let Some(scene) = self.scene.as_mut() {
                let ev = CEvent::MouseDelta {
                    dx: delta.0,
                    dy: delta.1,
                };
                let cmd = scene.controls.apply(controls::classify(&ev));
                let dir = self.args.save_dir.clone();
                Self::run_command(scene, cmd, dir.as_deref());
            }
        }
    }

    fn on_window_event(&mut self, event: &WindowEvent) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if let Some(st) = self.egui_state.as_mut() {
            let _ = st.on_window_event(&window, event);
        }
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        let event = match event {
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
                };
                Some(CEvent::Scroll(d))
            }
            WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        physical_key,
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => key_action(physical_key).map(CEvent::Key),
            _ => None,
        };
        if let Some(ev) = event {
            let cmd = scene.controls.apply(controls::classify(&ev));
            let dir = self.args.save_dir.clone();
            Self::run_command(scene, cmd, dir.as_deref());
            if cmd == controls::Command::Quit {
                self.exit = true;
            }
        }
    }

    /// Execute a controls command against the scene (+ quit flag).
    fn run_command(scene: &mut Scene, cmd: controls::Command, save_dir: Option<&std::path::Path>) {
        match cmd {
            controls::Command::Camera(ev) => scene.camera.apply(&ev),
            controls::Command::SetAttitude(m) => {
                let idx = scene.focus_idx.and_then(|i| {
                    scene
                        .hud
                        .summary
                        .vessels
                        .get(i)
                        .and_then(|n| scene.sims.iter().position(|(s, _)| s == n))
                });
                if let Some(i) = idx {
                    scene.sims[i].1.attitude = Some(match m {
                        Attitude::Prograde => physics::AttitudeMode::Prograde,
                        Attitude::Retrograde => physics::AttitudeMode::Retrograde,
                        // H latches the current attitude (agc "hold" rule)
                        Attitude::Hold => physics::AttitudeMode::Hold(scene.sims[i].1.att()),
                    });
                }
            }
            controls::Command::Focus => {
                if let Some(i) = controls::next_focus(
                    &scene.hud.summary.vessels,
                    scene.focus_idx.or(scene
                        .hud
                        .summary
                        .focus
                        .as_ref()
                        .and_then(|f| scene.hud.summary.vessels.iter().position(|v| v == f))),
                ) {
                    scene.focus_idx = Some(i);
                    let name = scene.hud.summary.vessels[i].clone();
                    scene.hud.focused = Some(name.clone());
                    scene.camera.target = CameraTarget::Vessel(name);
                }
            }
            controls::Command::Save => {
                let focus = scene.hud.focused.clone();
                match save_scenario(
                    &scene.scenario,
                    &scene.scenario_path,
                    &scene.sims,
                    scene.mjd,
                    focus.as_deref(),
                    save_dir,
                ) {
                    Ok(p) => println!("saved scenario: {}", p.display()),
                    Err(e) => eprintln!("error: save: {e}"),
                }
            }
            controls::Command::Quit | controls::Command::None => (),
        }
    }

    fn draw_frame(&mut self) {
        let (Some(scene), Some(window)) = (self.scene.as_mut(), self.window.clone()) else {
            return;
        };
        let now = Instant::now();
        let dt = self
            .last
            .map(|t| now.duration_since(t).as_secs_f64())
            .unwrap_or(1.0 / 60.0);
        self.last = Some(now);
        let size = window.inner_size();
        let (w, h) = (size.width, size.height);
        if w == 0 || h == 0 {
            return; // minimised
        }

        // Camera -> this frame's view; one scenario frame from the T16 path.
        scene.camera.update(dt.min(0.25));
        scene.hud.frame(dt);
        // Time-warp: step every vessel sim dt*warp (10 s RK4 substeps) and
        // advance the scene MJD with it — warp moves the whole solar system.
        let dt_sim = dt.min(0.25) * scene.controls.warp;
        let n_sub = (dt_sim / 10.0).ceil().max(1.0) as usize;
        let nominal = physics::VesselConfig::default().thrust_n;
        if let Some(i) = scene.focus_idx.and_then(|i| {
            scene
                .hud
                .summary
                .vessels
                .get(i)
                .and_then(|n| scene.sims.iter().position(|(s, _)| s == n))
        }) {
            sync_flight(&mut scene.sims[i].1, scene.controls.throttle, nominal);
        }
        for (_, sim) in scene.sims.iter_mut() {
            for _ in 0..n_sub {
                sim.step(dt_sim / n_sub as f64);
            }
        }
        scene.mjd = obcore::Mjd(scene.mjd.0 + dt_sim / 86400.0);
        // HUD telemetry from the stepped focus sim (bridge-seeded states).
        scene.hud.warp = scene.controls.warp;
        let focus_name = scene
            .focus_idx
            .and_then(|i| scene.hud.summary.vessels.get(i).cloned())
            .or_else(|| scene.hud.summary.focus.clone());
        scene.hud.focused = focus_name.clone();
        let sim = focus_name
            .as_deref()
            .and_then(|n| scene.sims.iter().find(|(s, _)| s == n))
            .map(|(_, s)| s);
        scene.hud.alt_km = sim.map(|s| (s.state.distance() - s.primary.radius) / 1.0e3);
        scene.hud.speed_km_s = sim.map(|s| s.state.speed() / 1.0e3);
        // T25 orbit readout: mu/radius come off the sim's Primary (the
        // bridge seeded it from the planetary registry — no extra sol()
        // lookup needed). Unbound/radial states keep the last None (line
        // and MFD block just show "-").
        scene.hud.orbit = sim.and_then(|s| {
            physics::orbital::kepler_elements(
                s.state.pos,
                s.state.vel,
                s.primary.mu,
                s.primary.radius,
            )
        });
        let target_pos = camera::resolve_target_pos(
            &scene.eph,
            &scene.mjd,
            &scene.scenario,
            &scene.camera.target,
        )
        .unwrap_or(obcore::Vec3::ZERO);
        let view = scene.camera.render_view(target_pos);
        let height_px = h.max(1);
        let items = renderer::scenario_items(
            &scene.scene,
            &scene.models,
            &scene.eph,
            &scene.mjd,
            &scene.scenario,
            &view,
            height_px,
            Some(30.0),
        );

        let renderer = &mut scene.renderer;
        renderer.resize_surface(w, h);
        // T22 fix: the solar-system items live in scaled space (1/distance);
        // the camera must go through apply_view (same as `shot`/headless),
        // not raw-metre set_camera_full — the latter framed empty space and
        // the window scene rendered black behind the HUD.
        renderer::apply_view(renderer, &view);
        let Some(mut frame) = (match renderer.begin_surface_frame() {
            Ok(f) => f,
            Err(e) => {
                eprintln!("error: {e}");
                self.exit = true;
                return;
            }
        }) else {
            window.request_redraw();
            return;
        };
        renderer.draw_items_on_surface(&mut frame, &items, [0.0, 0.0, 0.0, 1.0]);

        // egui HUD: raw input -> one pass -> tessellate -> overlay pass.
        let mut hud_stats = (0usize, 0usize);
        let mut hud_frame: Option<(Vec<egui::ClippedPrimitive>, f32)> = None;
        if let (Some(egui_state), Some(painter)) = (self.egui_state.as_mut(), self.painter.as_mut())
        {
            let raw = egui_state.take_egui_input(&window);
            let lines = scene.hud.lines();
            let mfd = scene.hud.mfd_lines();
            let mut out = self.egui_ctx.run_ui(raw, |ui| {
                egui::Panel::top("orbiter-hud").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for line in &lines {
                            ui.label(line);
                            ui.separator();
                        }
                    });
                });
                // T25 MFD v0: ~360x200 element block, bottom-left, always
                // on together with the HUD (no flag). Same EguiPainter /
                // capture_with_overlay path, so --capture proves it.
                egui::Area::new(egui::Id::unique("orbiter-mfd"))
                    .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(10.0, -10.0))
                    .default_size([360.0, 200.0])
                    .show(ui, |ui| {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            for line in &mfd {
                                ui.label(line);
                            }
                        });
                    });
            });
            // Font atlas arrives as a delta on the first frame only — both
            // painters must receive every delta. The capture painter copy
            // MUST run BEFORE set_textures: set_textures DRAINS the delta
            // map (epaint 0.38 drop assert), so a post-drain copy loop sees
            // an empty map and the --capture HUD paints white placeholder
            // quads (T25 pixel gate; separate from the default_fonts tofu
            // fix in the workspace Cargo.toml).
            if let Some(cp) = self.capture_painter.as_mut() {
                for (id, deltas) in out.textures_delta.set.iter() {
                    for d in deltas {
                        if d.pos.is_some() {
                            continue;
                        }
                        let egui::ImageData::Color(img) = &d.image;
                        let [w, h] = img.resolution();
                        let rgba: Vec<u8> =
                            img.pixels().iter().flat_map(|c| c.to_array()).collect();
                        cp.textures.insert(
                            *id,
                            EguiPainter::upload_rgba(
                                renderer.device(),
                                renderer.queue(),
                                &cp.tex_bgl,
                                &cp.sampler,
                                [w as u32, h as u32],
                                &rgba,
                            ),
                        );
                    }
                }
            }
            painter.set_textures(renderer.device(), renderer.queue(), &mut out.textures_delta);
            let primitives = self.egui_ctx.tessellate(out.shapes, out.pixels_per_point);
            if let Some(mut pass) = renderer::Renderer::surface_overlay_pass(&mut frame) {
                hud_stats = painter.draw(
                    &mut pass,
                    renderer.device(),
                    renderer.queue(),
                    &primitives,
                    [w, h],
                    out.pixels_per_point,
                );
                drop(pass);
            }
            egui_state.handle_platform_output(&window, out.platform_output);
            hud_frame = Some((primitives, out.pixels_per_point));
        }

        if let Err(e) = renderer.end_surface_frame(frame) {
            eprintln!("error: {e}");
            self.exit = true;
        }

        // T22: count frames + wall ms/frame; on frame N, write the HUD'd
        // capture, report, exit 0 (`--frames`/`--capture`, Xvfb smoke).
        self.frame_ms.push(dt * 1.0e3);
        self.frame_no += 1;
        if self.args.frames.is_some_and(|n| self.frame_no >= n as u64) {
            if let (Some(path), Some(cp)) =
                (self.args.capture.clone(), self.capture_painter.as_mut())
            {
                if let Some((prims, ppd)) = hud_frame.as_ref() {
                    let (cw, ch) = scene.renderer.extent();
                    let px = scene.renderer.capture_with_overlay(
                        &items,
                        [0.0, 0.0, 0.0, 1.0],
                        |pass, d, q| {
                            cp.draw(pass, d, q, prims, [cw, ch], *ppd);
                        },
                    );
                    match renderer::save_png(&path, cw, ch, &px) {
                        Ok(()) => println!(
                            "CAPTURE {} {}x{} (hud: {} draw calls, {} tris)",
                            path.display(),
                            cw,
                            ch,
                            hud_stats.0,
                            hud_stats.1
                        ),
                        Err(e) => eprintln!("error: capture: {e}"),
                    }
                }
            }
            let last = &self.frame_ms[self.frame_ms.len().saturating_sub(30)..];
            let avg = last.iter().sum::<f64>() / last.len().max(1) as f64;
            println!(
                "frames: {} | avg {:.2} ms/frame (last {})",
                self.frame_no,
                avg,
                last.len()
            );
            println!(
                "hud: {} draw calls, {} triangles (frame {})",
                hud_stats.0, hud_stats.1, self.frame_no
            );
            self.exit = true;
        }
        window.request_redraw();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.scene.is_some() {
            return; // repeated Resumed (android) — window already built
        }
        let result: Result<(), Box<dyn std::error::Error>> = (|| {
            let scenario = scn::parse_file(&self.args.scenario)?;
            let eph = ephem::Ephemeris::new();
            // shortcut: scenarios without a Date render at the VSOP epoch,
            // same fallback as the CLI; upgrade when scenario defaults land.
            let mjd = scenario
                .environment
                .date
                .unwrap_or_else(|| obcore::Mjd::new(51545.0));
            let window = Arc::new(
                event_loop.create_window(
                    winit::window::WindowAttributes::default()
                        .with_title("orbiter-rs")
                        .with_inner_size(winit::dpi::PhysicalSize::new(
                            self.args.width,
                            self.args.height,
                        )),
                )?,
            );
            let renderer = renderer::Renderer::with_surface(
                window.clone(),
                self.args.width,
                self.args.height,
            )?;
            let format = renderer.surface_format().ok_or("renderer has no surface")?;
            let scene = renderer::SolarSystemScene::new(
                &renderer,
                &assets_dir().join("textures/planetary"),
            )?;
            let models = renderer::VesselModels::new(&renderer, &meshes_dir(), &scenario.vessels);
            eprintln!(
                "adapter: {} | scenario: {}",
                renderer.adapter_name(),
                self.args.scenario.display()
            );
            let name = self
                .args
                .scenario
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "scenario".into());
            let summary = hud::summarize(&name, &scenario, &eph);
            let target = startup_target(&scenario, &summary, self.args.vessel.as_deref());
            let camera = startup_camera(&eph, &mjd, &scenario, &target);
            let mut hud = Hud::new(summary);
            // Bridge-seed one flight sim per simulatable vessel (T20b HUD).
            let focus_body = physics::bridge::focus_body(&scenario);
            let mut sims: Vec<(String, physics::VesselSim)> =
                physics::bridge::initial_states(&scenario, &eph.system, &mjd)
                    .into_iter()
                    .filter_map(|(vname, st)| {
                        let v = scenario.vessels.iter().find(|x| x.name == vname)?;
                        let base = physics::bridge::primary_body(v, focus_body.as_deref());
                        let body = eph.system.lookup(base)?;
                        let sim = physics::VesselSim::orbital(
                            physics::VesselConfig::default(),
                            physics::Primary::from_body(body),
                            st,
                        );
                        Some((vname, sim))
                    })
                    .collect();
            // T30 wiring for the app path: scenario DOCKINFO joins vessels
            // into a rigid pair (previously only the CLI docked — the app's
            // "docked" pair drifted apart and F9 saves lost the dock).
            wire_docks(&mut sims, &scenario);
            if let CameraTarget::Vessel(n) = &target {
                hud.focused = Some(n.clone());
            }
            let focus_idx = hud
                .focused
                .as_ref()
                .and_then(|f| hud.summary.vessels.iter().position(|v| v == f));
            let egui_state = egui_winit::State::new(
                self.egui_ctx.clone(),
                egui::ViewportId::ROOT,
                &*window,
                Some(window.scale_factor() as f32),
                None,
                None,
            );
            let painter = EguiPainter::new(renderer.device(), renderer.queue(), format);
            // T22: capture re-paints the HUD onto the offscreen target, whose
            // format is Rgba8Unorm (lib.rs `make_texture("color", …)`) — an
            // egui pipeline must match the render target format exactly.
            let capture_painter = self.args.capture.as_ref().map(|_| {
                EguiPainter::new(
                    renderer.device(),
                    renderer.queue(),
                    wgpu::TextureFormat::Rgba8Unorm,
                )
            });

            self.window = Some(window);
            self.egui_state = Some(egui_state);
            self.painter = Some(painter);
            self.capture_painter = capture_painter;
            self.scene = Some(Scene {
                renderer,
                eph,
                mjd,
                scenario_path: self.args.scenario.clone(),
                scenario,
                scene,
                models,
                camera,
                hud,
                controls: Controls::default(),
                sims,
                focus_idx,
            });
            Ok(())
        })();
        if let Err(e) = result {
            eprintln!("error: {e}");
            event_loop.exit();
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        self.on_device_event(&event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.renderer.resize_surface(size.width, size.height);
                }
                self.draw_frame();
            }
            WindowEvent::RedrawRequested => self.draw_frame(),
            _ => self.on_window_event(&event),
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if self.exit {
            _event_loop.exit();
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

/// Start the windowed app. NEVER call from tests; `main` guards this behind
/// the no-display probe so headless machines exit(2) first.
pub fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(args);
    event_loop.run_app(&mut app)?;
    Ok(())
}

/// `--shot OUT.png`: render ONE frame through the same `scenario_items`
/// path `headless()`/`run` use, at `args.width x args.height` (default
/// 1280x720), save the PNG, return. No window, no display — the CI-safe
/// artifact proving the app render path (tests/controls.rs runs the bin).
pub fn shot(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    let out = args
        .shot
        .as_ref()
        .ok_or("shot() requires args.shot to be set")?;
    let scenario = scn::parse_file(&args.scenario)?;
    let eph = ephem::Ephemeris::new();
    // shortcut: same no-Date epoch fallback as resumed()/the CLI.
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let mut renderer = renderer::Renderer::headless(args.width, args.height)?;
    let scene =
        renderer::SolarSystemScene::new(&renderer, &assets_dir().join("textures/planetary"))?;
    let models = renderer::VesselModels::new(&renderer, &meshes_dir(), &scenario.vessels);
    eprintln!(
        "adapter: {} | scenario: {}",
        renderer.adapter_name(),
        args.scenario.display()
    );
    let name = args
        .scenario
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "scenario".into());
    let summary = hud::summarize(&name, &scenario, &eph);
    let target = startup_target(&scenario, &summary, args.vessel.as_deref());
    let camera = startup_camera(&eph, &mjd, &scenario, &target);
    let target_pos =
        camera::resolve_target_pos(&eph, &mjd, &scenario, &target).unwrap_or(obcore::Vec3::ZERO);
    let view = camera.render_view(target_pos);
    let items = renderer::scenario_items(
        &scene,
        &models,
        &eph,
        &mjd,
        &scenario,
        &view,
        args.height,
        Some(30.0),
    );
    renderer::apply_view(&mut renderer, &view);
    let px = renderer.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    renderer::save_png(out, args.width, args.height, &px)?;
    println!(
        "SHOT {} -> {} {}x{}",
        args.scenario.display(),
        out.display(),
        args.width,
        args.height
    );
    Ok(())
}
