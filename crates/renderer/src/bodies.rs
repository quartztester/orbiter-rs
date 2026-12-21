// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T13 solar-system scene: every Sol body as a textured sphere at its real
//! VSOP87 position (metres, J2000 ecliptic), lit by the real Sun.
//!
//! Lighting (uniform layout delta, documented per task brief): the frame
//! uniform is untouched (view+proj+LIGHT_DIR+AMBIENT, 160 B) so every T7/T8
//! pixel test keeps its exact look; the *mesh* uniform grew from 80 B to
//! 112 B, appending `light_dir` (per-body sun direction, enabled when its w
//! flag is 1) and `lit` (0 = emissive: sun disk and sky dome output the
//! texture rgb directly — an explicit flag instead of the shader `max()`
//! trick, which also zeroes ambient on the sky). Per-body light dir is
//! `normalize(sun_pos - body_pos)` computed CPU-side per draw: at real
//! scale, one infinite-direction frame light puts the wrong terminator on
//! every body off the camera axis, so the per-draw override is the design
//! that is correct for both the close-up and the top-down view ("single
//! sun-at-infinite-dir only if bodies are far from the camera together"
//! fails the top-down case, where planets sit at every bearing).
//!
//! Coordinates: all geometry is computed in metres in f64, then uniformly
//! rescaled per view (`scale` ≈ 1/view-distance) into f32-friendly render
//! units — f32 at 1 AU carries ~10 km ulp, enough to jitter a top-down
//! planet dot by pixels. Uniform rescaling preserves all ratios, phases and
//! angles: body positions and radii are REAL scale, never exaggerated
//! (the one exception, the `--all` locator dots, is documented on
//! [`RenderView::min_dot_px`]).
//!
//! Starfield: IN. `stars_milky_way.jpg` on the same canonical UV sphere,
//! centred on the camera at radius 0.8·far (the near plane is always much
//! smaller, so the whole dome is in-frustum), drawn FIRST and unlit. Cheap:
//! one extra draw of the shared mesh. The dome is drawn before any body, so
//! every dome fragment tests against the 1.0 depth clear and passes; it
//! paints colour only, and bodies later pass the same Less test and
//! correctly overwrite stars — no pipeline change needed.
//!
//! Sun in close-ups: at 20 000 km altitude the sun is 1 AU away, beyond any
//! sane far plane, so the hardware far-plane clip removes it for free (the
//! whole sphere sits behind `far`) — no explicit cull code.

use crate::{
    load_rgba, DrawItem, GpuMesh, ModelTransform, Renderer, RendererError, RgbaImage, TextureSet,
};
use obcore::{Mat3, Mjd, Vec3};

/// AU in metres.
pub const AU: f64 = 1.495_978_707e11;

/// LOD used for every body and the sky dome (task: 32x64 is fine).
pub const SPHERE_STACKS: usize = 32;
pub const SPHERE_SLICES: usize = 64;

/// Segment count of the T24 Saturn ring annulus.
pub const RING_SEGMENTS: usize = 128;

/// Canonical latitude/longitude UV sphere (unit radius), promoted from the
/// T8 example/test copies (single source of truth). Rows `i` = latitude
/// bands (pole-to-pole), columns `j` = longitude eastward from +X, matching
/// standard equirectangular map orientation: v = 0 at the north pole (+Z,
/// first texture row), u = 0 at longitude −180 so Greenwich (th = 0) reads
/// u = 0.5. u runs 0.5..1.5 across the columns — the albedo sampler wraps
/// it (AddressMode::Repeat). Poles sit at ±Z.
pub fn uv_sphere(stacks: usize, slices: usize) -> msh::Mesh {
    let mut vertices = Vec::new();
    for i in 0..=stacks {
        let phi = std::f64::consts::PI * (i as f64 / stacks as f64 - 0.5);
        for j in 0..=slices {
            let th = 2.0 * std::f64::consts::PI * j as f64 / slices as f64;
            let (sp, cp) = (phi.sin(), phi.cos());
            let (st, ct) = (th.sin(), th.cos());
            let p = Vec3::new(cp * ct, cp * st, sp);
            vertices.push(msh::Vertex {
                pos: p,
                norm: p,
                uv: (
                    j as f32 / slices as f32 + 0.5,
                    1.0 - i as f32 / stacks as f32,
                ),
            });
        }
    }
    let mut indices = Vec::new();
    let cols = slices + 1;
    for i in 0..stacks {
        for j in 0..slices {
            let a = (i * cols + j) as u16;
            indices.push([a, a + 1, a + cols as u16]);
            indices.push([a + 1, a + cols as u16 + 1, a + cols as u16]);
        }
    }
    msh::Mesh {
        groups: vec![msh::MeshGroup {
            vertices,
            indices,
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// T25: 24-segment unit disc (triangle fan) in the local XY plane, for the
/// billboarded min-dot locators. Positions FLAT — that is the whole point:
/// a camera-facing disc projects to a screen circle at any off-axis angle,
/// killing the fisheye radial stretch a floored *sphere* picks up (measured
/// 27x20 px blob at Neptune, worst w/h ratio 1.35 in the 167° overview).
/// Normals are a hemisphere cap (`nz = sqrt(1 − r²)`, rim normals radial),
/// NOT the flat view forward: with a flat normal the per-body sun dir is
/// nearly perpendicular to the disc in the top-down overview and every dot
/// would drop to ambient-only — the T13/T16 brightness gates (win_max > 15)
/// need the sphere dot's sun-side crescent. Hemisphere normals reproduce
/// the front hemisphere's Lambert shading exactly while positions stay flat.
/// UV is circular 0..1 (disc centre at 0.5, 0.5).
pub fn disc_mesh() -> msh::Mesh {
    const SEGS: usize = 24;
    let mut vertices = vec![msh::Vertex {
        pos: Vec3::ZERO,
        norm: Vec3::Z,
        uv: (0.5, 0.5),
    }];
    for j in 0..=SEGS {
        let th = std::f64::consts::TAU * j as f64 / SEGS as f64;
        let (s, c) = (th.sin(), th.cos());
        vertices.push(msh::Vertex {
            pos: Vec3::new(c, s, 0.0),
            norm: Vec3::new(c, s, 0.0), // hemisphere rim: nz = sqrt(1 - r²) = 0
            uv: (0.5 + 0.5 * c as f32, 0.5 + 0.5 * s as f32),
        });
    }
    let indices: Vec<[u16; 3]> = (0..SEGS as u16).map(|j| [0, j + 1, j + 2]).collect();
    msh::Mesh {
        groups: vec![msh::MeshGroup {
            vertices,
            indices,
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// Right-handed camera-facing basis with body +Z along `fwd` and +Y as close
/// to `up` as possible (disc-billboard rotation; mirrors physics::vessel's
/// look_rot but lives in the renderer — no physics dependency).
fn billboard_rot(fwd: Vec3, up: Vec3) -> Mat3 {
    let z = fwd.normalized();
    let mut x = up.cross(z);
    if x.length_sqr() < 1e-24 {
        // up parallel to fwd: any perpendicular axis works for a disc
        let base = if z.x.abs() <= z.y.abs() && z.x.abs() <= z.z.abs() {
            Vec3::X
        } else if z.y.abs() <= z.z.abs() {
            Vec3::Y
        } else {
            Vec3::Z
        };
        x = base - z * z.dot(base);
    }
    let x = x.normalized();
    let y = z.cross(x);
    Mat3::new([x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z])
}

/// Name -> albedo map under `assets/textures/planetary/` (CC-BY, Solar
/// System Scope — attribution in assets/CREDITS.md, keep it shipped). All 11
/// planetary maps + sun + starfield load via [`load_rgba`] once each, the
/// Moon map with them (T17: the Moon got an ephemeris, so the `Moon` item
/// now draws in [`SolarSystemScene::view_items`] and in the golden tests).
/// T24: `EarthClouds` now draws — see
/// [`SolarSystemScene`] (alpha=luminance baked at load, JPEG ships no alpha).
/// T49 (issue #9): the night map is no longer a standalone row — `Earth`
/// carries BOTH [`Self`] day-only and an `EarthNightBlend` set
/// (earth_nightmap.jpg in `group_night`); the city-lights blend is gated by
/// [`SolarSystemScene::show_night`] (golden scenes set it false, exactly like
/// `show_rings`/`show_clouds`).
pub const BODY_TEXTURES: &[(&str, &str)] = &[
    ("Sun", "sun.jpg"),
    ("Mercury", "mercury.jpg"),
    ("Venus", "venus_surface.jpg"),
    ("Earth", "earth_daymap.jpg"),
    ("EarthClouds", "earth_clouds.jpg"),
    ("Moon", "moon.jpg"),
    ("Mars", "mars.jpg"),
    ("Jupiter", "jupiter.jpg"),
    ("Saturn", "saturn.jpg"),
    ("Uranus", "uranus.jpg"),
    ("Neptune", "neptune.jpg"),
    ("Starfield", "stars_milky_way.jpg"),
];

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// One camera setup for [`SolarSystemScene::render`]. Positions are metres
/// in the J2000 ecliptic frame; `scale` maps metres -> f32 render units.
pub struct RenderView {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// metres -> render units (choose ≈ 1/|eye-target| to keep f32 ulp « sizes).
    pub scale: f64,
    /// near/far planes in RENDER UNITS (already scaled); fov_y in radians.
    pub near: f32,
    pub far: f32,
    pub fov_y: f32,
    /// Draw the `stars_milky_way.jpg` sky dome around the camera.
    pub sky: bool,
    /// Top-down `--all` aid: render each planet at radius
    /// `max(true_radius, dist_to_eye * px * tan(fov_y/2) * 2 / height_px)`
    /// so sub-pixel discs become locatable dots. Positions are NEVER moved —
    /// only disc radii get a pixel floor. None = true radii everywhere.
    /// (A uniform boost factor cannot work: making Mercury 3 px makes Earth
    /// 80 px and the discs overlap; a per-planet angular floor cannot.)
    pub min_dot_px: Option<f64>,
}

/// The solar-system scene: ONE shared 32x64 UV sphere, one upload per map,
/// plus the T24 Saturn ring annulus + procedural ring texture.
pub struct SolarSystemScene {
    sphere: GpuMesh,
    /// T25: camera-facing disc for min-dot locators (see [`disc_mesh`]).
    disc: GpuMesh,
    /// T24: Saturn ring annulus in Saturn-radius units (scaled per draw).
    ring: GpuMesh,
    ring_set: TextureSet,
    sets: Vec<TextureSet>,
    names: Vec<&'static str>,
    /// T24: draw the Saturn ring item (tests toggle it for rings-off frames).
    pub show_rings: bool,
    /// T24: draw the Earth cloud shell item (tests toggle it for clouds-off
    /// frames).
    pub show_clouds: bool,
    /// T49 (issue #9): draw Earth's night side with the city-lights blend
    /// (`EarthNightBlend` set, shader terminator band). Golden scenes toggle
    /// it off like `show_rings`/`show_clouds` to pin pre-T49 bytes.
    pub show_night: bool,
}

/// T24 shortcut: `earth_clouds.jpg` is a JPEG, and JPEG carries no alpha
/// channel — so cloud opacity is baked at load: alpha = pixel luminance,
/// rgb = the same luminance tinted slightly blue (daylight-scattered white).
/// This replaces a scattering/coverage model (upgrade when one ships); the
/// night side stays dark because the shell is Lambert-lit like the globe.
fn bake_cloud_alpha(img: &mut RgbaImage) {
    for px in img.pixels_mut() {
        let l = 0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32;
        px[0] = (l * 0.90).min(255.0) as u8;
        px[1] = (l * 0.97).min(255.0) as u8;
        px[2] = l.min(255.0) as u8;
        px[3] = l.min(255.0) as u8;
    }
}

impl SolarSystemScene {
    /// Load every map in [`BODY_TEXTURES`] once via [`load_rgba`] and upload
    /// it; build the shared sphere mesh. `asset_dir` = assets/textures/planetary.
    pub fn new(renderer: &Renderer, asset_dir: &std::path::Path) -> Result<Self, RendererError> {
        let sphere = renderer.upload_mesh(&uv_sphere(SPHERE_STACKS, SPHERE_SLICES));
        let disc = renderer.upload_mesh(&disc_mesh());
        let mut sets = Vec::with_capacity(BODY_TEXTURES.len());
        let mut names = Vec::with_capacity(BODY_TEXTURES.len());
        for (name, file) in BODY_TEXTURES {
            let mut img: RgbaImage = load_rgba(asset_dir.join(file))?;
            if *name == "EarthClouds" {
                bake_cloud_alpha(&mut img);
            }
            if *name == "Earth" {
                // T49: extra composite set — day map slot 0 + night city
                // lights slot 1 for the SAME uv sphere (group_night drives
                // the shader terminator blend). Day-only set stays pushed
                // below for show_night = false (golden frames).
                let night = load_rgba(asset_dir.join("earth_nightmap.jpg"))?;
                sets.push(TextureSet {
                    textures: vec![renderer.upload_image(&img), renderer.upload_image(&night)],
                    group_texture: vec![Some(0)],
                    group_night: vec![Some(1)],
                });
                names.push("EarthNightBlend");
            }
            sets.push(TextureSet {
                textures: vec![renderer.upload_image(&img)],
                group_texture: vec![Some(0)],
                group_night: vec![None],
            });
            names.push(*name);
        }
        // T24: Saturn ring — flat annulus sized in Saturn radii, procedural
        // radial profile generated in rings.rs (no asset file ships).
        let ring = renderer.upload_mesh(&crate::rings::ring_mesh(
            crate::rings::SATURN_RING_MIN_R,
            crate::rings::SATURN_RING_MAX_R,
            RING_SEGMENTS,
        ));
        let ring_img = crate::rings::ring_texture();
        let ring_set = TextureSet {
            textures: vec![renderer.upload_image(&ring_img)],
            group_texture: vec![Some(0)],
            group_night: vec![None],
        };
        Ok(SolarSystemScene {
            sphere,
            disc,
            ring,
            ring_set,
            sets,
            names,
            show_rings: true,
            show_clouds: true,
            show_night: true,
        })
    }

    fn set(&self, name: &str) -> Option<&TextureSet> {
        self.names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
            .map(|i| &self.sets[i])
    }

    /// Shared unit meshes for companion passes that ride the same device
    /// (e.g. [`crate::sky::Atmosphere`]) without re-uploading them.
    pub fn gpu_sphere(&self) -> &GpuMesh {
        &self.sphere
    }
    /// See [`Self::gpu_sphere`]; the camera-facing locator disc.
    #[allow(dead_code)]
    pub fn gpu_disc(&self) -> &GpuMesh {
        &self.disc
    }

    /// Render `mjd` from `view` and return RGBA pixels (row-major, 4 B/px).
    pub fn render(
        &self,
        renderer: &mut Renderer,
        eph: &ephem::Ephemeris,
        mjd: &Mjd,
        view: &RenderView,
    ) -> Vec<u8> {
        let height = renderer.extent().1;
        let items = self.view_items(eph, mjd, view, height);
        apply_view(renderer, view);
        renderer.render_items(&items, [0.0, 0.0, 0.0, 1.0])
    }

    /// Planets + sun (+ sky dome) as draw items for `view`, without issuing
    /// any draw call — the scenario renderer (T16) appends vessel items and
    /// submits the whole list itself. `height_px` drives the dot-radius floor.
    /// The caller sets the camera via [`apply_view`].
    pub fn view_items<'a>(
        &'a self,
        eph: &ephem::Ephemeris,
        mjd: &Mjd,
        view: &RenderView,
        height_px: u32,
    ) -> Vec<DrawItem<'a>> {
        let s = view.scale;
        let eye = view.eye * s;
        let height = height_px as f64;
        let tan_half = (view.fov_y as f64 * 0.5).tan();
        let mut items: Vec<DrawItem> = Vec::new();

        if view.sky {
            items.push(DrawItem {
                mesh: &self.sphere,
                transform: ModelTransform::scaled(Mat3::IDENTITY, eye, 0.8 * view.far as f64),
                albedo: WHITE,
                textures: self.set("Starfield"),
                light_dir: [0.0; 3],
                lit: false, // emissive: the star texture IS the light
                light_override: false,
                transparent: false,
                dome: true,
            });
        }

        for body in &eph.system.bodies {
            let Some(ts) = self.set(body.name) else {
                continue; // registry body without a shipped map
            };
            let Some(pos) = eph.heliocentric(body.name, mjd) else {
                continue; // registry moon with no shipped series (T17: the
                          // Moon itself resolves via ELP2000-82)
            };
            let is_sun = body.parent.is_none();
            let mut radius = body.radius;
            let true_radius = body.radius; // T24: shells never get the dot floor
            let mut floored = false;
            if let Some(px) = view.min_dot_px {
                // Dot floor for PLANETS only — never the sun: at 3 AU the
                // inner planets sit 20-60 px from the (true-scale, 0.2 px)
                // sun dot, and a sun dot at the floor falls inside their
                // centroid windows and drags the measured direction ~6°.
                if !is_sun {
                    // View-axis DEPTH (not Euclidean distance): the pinhole
                    // divides by z_view, and off-axis planets sit at depth ~
                    // height while Euclidean dist is ~10x that — using dist
                    // inflated the floored dots ~10x (the T16 cigar).
                    // T25: floored planets draw as camera-facing discs
                    // (billboard_rot), which project to a screen CIRCLE at
                    // any off-axis angle — the old floored *sphere* still
                    // read ~5x the px floor with radial (fisheye) stretch,
                    // worst measured w/h 1.35 at Neptune.
                    let fwd = (view.target - view.eye).normalized();
                    let depth = (pos - view.eye).dot(fwd).max(1e-9);
                    let dot = depth * px * tan_half * 2.0 / height;
                    if dot > radius {
                        radius = dot;
                        floored = true;
                    }
                }
            }
            // Spin: obliquity about +X, then prime-meridian phase about the
            // body's own pole (ecliptic-frame approximation: no node angle).
            let rot = eph
                .rotation_angle(body.name, mjd)
                .map(|ang| Mat3::rotation_x(body.obliquity) * Mat3::rotation_z(ang))
                .unwrap_or(Mat3::IDENTITY);
            // REAL sun: per-body light dir, normalize(sun - body) in f64.
            let ldir = (Vec3::ZERO - pos).normalized();
            // T49: Earth draws the day+night composite set when show_night
            // (city lights on the night side, shader terminator band v0).
            let ts = if self.show_night && body.name.eq_ignore_ascii_case("Earth") {
                self.set("EarthNightBlend").unwrap_or(ts)
            } else {
                ts
            };
            // T25: floored locators draw the billboarded disc (normal =
            // view forward via the hemisphere-cap basis); true-size bodies
            // keep the spinning textured sphere. Lighting/emissive flags
            // are unchanged either way.
            let (mesh, draw_rot) = if floored {
                (&self.disc, billboard_rot(view.target - view.eye, view.up))
            } else {
                (&self.sphere, rot)
            };
            items.push(DrawItem {
                mesh,
                transform: ModelTransform::scaled(draw_rot, pos * s, radius * s),
                albedo: WHITE,
                textures: Some(ts),
                light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32],
                lit: !is_sun, // sun disk = emissive
                light_override: !is_sun,
                transparent: false,
                dome: false,
            });
            // T24 Earth cloud shell: sphere at 1.012 x TRUE radius (never
            // the locator dot floor), same spin, alpha from the baked
            // earth_clouds variant, lit by the same real sun dir.
            if self.show_clouds && body.name.eq_ignore_ascii_case("Earth") {
                if let Some(cl) = self.set("EarthClouds") {
                    items.push(DrawItem {
                        mesh: &self.sphere,
                        transform: ModelTransform::scaled(rot, pos * s, true_radius * s * 1.012),
                        albedo: WHITE,
                        textures: Some(cl),
                        light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32],
                        lit: true,
                        light_override: true,
                        transparent: true,
                        dome: false,
                    });
                }
            }
            // T24 Saturn ring: annulus in the body's equator plane (same rot
            // matrix -> obliquity + spin), TRUE radius (see cloud note),
            // unlit — the procedural profile bakes the band luminance
            // (module rings.rs). cull_mode=None makes it double-sided.
            if self.show_rings && body.name.eq_ignore_ascii_case("Saturn") {
                items.push(DrawItem {
                    mesh: &self.ring,
                    transform: ModelTransform::scaled(rot, pos * s, true_radius * s),
                    albedo: WHITE,
                    textures: Some(&self.ring_set),
                    light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32],
                    lit: false,
                    light_override: false,
                    transparent: true,
                    dome: false,
                });
            }
        }
        items
    }
}

/// Point the renderer's camera at `view` (metres -> render units applied).
pub fn apply_view(renderer: &mut Renderer, view: &RenderView) {
    let s = view.scale;
    renderer.set_camera_full(
        view.eye * s,
        view.target * s,
        view.up,
        view.near,
        view.far,
        view.fov_y,
    );
}

/// Close-up camera: `distance_m` from the focus body CENTRE, offset 110°
/// from the sun direction (rotated about the axis perpendicular to the sun
/// direction inside the ecliptic plane), so the phase angle is 110°: the
/// terminator crosses the visible disc near its middle — a deterministic
/// half-lit view, neither full phase nor a thin sliver. (The task brief's
/// 35° gives an illuminated fraction (1+cos 35°)/2 ≈ 0.91, outside the
/// 0.25..0.85 lit-fraction gate; 110° gives ≈ 0.32, mid-range.) Screen up
/// points at the sun, so the lit side is the upper half of the frame.
pub fn closeup_view(eph: &ephem::Ephemeris, mjd: &Mjd, focus: &str, distance_m: f64) -> RenderView {
    let pos = eph.heliocentric(focus, mjd).unwrap_or(Vec3::ZERO);
    let sdir = if pos.norm() > 0.0 {
        (Vec3::ZERO - pos).normalized()
    } else {
        Vec3::X
    };
    // Rotation axis perpendicular to the sun direction (VSOP planets sit
    // in the ecliptic plane, so sdir x Z never degenerates).
    let axis = sdir.cross(Vec3::Z).normalized();
    let d = Mat3::rotation_about_axis(axis, 110f64.to_radians()) * sdir;
    RenderView {
        eye: pos + d * distance_m,
        target: pos,
        up: d.cross(axis),
        scale: 1.0 / distance_m,
        near: 0.02,
        far: 500.0,
        fov_y: 45f64.to_radians() as f32,
        sky: true,
        min_dot_px: None,
    }
}

/// Top-down ecliptic overview (`--all`): camera at +Z `height_m` over the
/// sun, frame x along ecliptic +X, FOV auto-widened so EVERY planet (out to
/// the farthest, ≈30 AU Neptune, from a 3 AU mast ⇒ ≈168°) lands inside a
/// `width x height` frame. Dots get the [`RenderView::min_dot_px`] radius
/// floor; positions stay real. The frame is a locator map, not a photograph:
/// off-axis magnification is extreme by construction (the inner/outer
/// dynamic range is 100x at fixed pixel count) — pixel->direction mapping in
/// tests MUST use the same tan() projection.
pub fn overview_view(
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    height_m: f64,
    width: u32,
    height: u32,
) -> RenderView {
    let eye = Vec3::new(0.0, 0.0, height_m);
    // Fit every planet's projected bearing: ndc = (p_xy/L) / tan_half (x
    // additionally / aspect). Widen tan_half until all fit + 8% margin.
    let aspect = width as f64 / height as f64;
    let mut need = 1e-3f64;
    let mut dist_max = height_m;
    for name in [
        "Mercury", "Venus", "Earth", "Mars", "Jupiter", "Saturn", "Uranus", "Neptune",
    ] {
        if let Some(p) = eph.heliocentric(name, mjd) {
            let depth = height_m - p.z; // along the camera (-z_view) axis
            dist_max = dist_max.max((p - eye).norm());
            need = need
                .max(p.y.abs() / aspect / depth)
                .max(p.x.abs() / depth)
                .max(1e-6);
        }
    }
    let tan_half = need * 1.08;
    let fov_y = (2.0 * tan_half.atan()) as f32;
    let scale = 1000.0 / height_m; // f32-friendly: scene spans ~1000 units
    RenderView {
        eye,
        target: Vec3::ZERO,
        up: Vec3::X,
        scale,
        // The dot floor inflates each planet toward the camera by up to
        // r_floor (measured: outer-planet floored spheres reach depth ~0.5
        // render units while near sat at 0.8 -> front caps clipped = the
        // cigar artifact). near must sit inside every floored sphere.
        near: (0.1 * height_m * scale) as f32,
        far: (1.35 * dist_max * scale) as f32,
        fov_y,
        sky: false, // starfield specks would pollute the centroid windows
        min_dot_px: Some(2.0),
    }
}

/// Names accepted by `render-scene --focus` (bodies with ephemeris + map).
pub fn focus_ok(eph: &ephem::Ephemeris, name: &str) -> bool {
    eph.heliocentric(name, &Mjd(0.0)).is_some() && name != "Sun" && self_set(name)
}

fn self_set(name: &str) -> bool {
    BODY_TEXTURES
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case(name))
}
