// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Earth atmosphere sky pass: one translucent dome on the EXISTING
//! transparent pipeline carrying a CPU-regenerated equirectangular sky
//! texture — day-blue gradient, twilight warm horizon band toward the sun,
//! sun disc + glow, all keyed to the REAL sun elevation. The starfield dome
//! stays untouched; frames only change where the caller opts in via
//! [`Atmosphere::new`].
//!
//! Design (v0, procedural — no scattering tables, no new uniforms):
//! * One sphere around the camera carrying the sky texture, drawn as a
//!   `transparent` item: after all opaque geometry, depth-tested, never
//!   depth-writing, so bodies/ground/pad occlude it exactly like the
//!   starfield does. Below ~-9 deg sun elevation every texel alpha is
//!   EXACTLY 0 — src*0 + dst*1 blending is bit-exact, so night frames
//!   equal the starfield frame byte-for-byte.
//! * The sun rides INSIDE the sky texture (disc + radial glow at the known
//!   dome-frame position u = 0, elevation = asin(e)). It is deliberately
//!   NOT a separate sprite: transparent items sort by origin depth, so a
//!   near-eye dome blends OVER a distant sprite and repaints it, and a
//!   second dome shell near the starfield radius z-fights it (depth32 ulp
//!   near 1.0 is ~6e-8; the chase camera's far/near ~ 2e5 squeezes 0.79f vs
//!   0.80f to ~1 ulp — measured as jagged black/blue patching).
//! * Dome radius fraction adapts to the frustum: r = clamp(1/(1.25 +
//!   2e-4·far/near), 0.5, 0.79)·far — stays inside the 0.8·far starfield
//!   but backs off exactly as far as depth precision demands; the 0.5·far
//!   floor keeps it behind every supported ground/orbit view's geometry.
//! * Dome frame: +Z = local up (eye - Earth centre), texture u = 0 rotated
//!   to the sun azimuth, v linear in latitude (the uv_sphere row layout is
//!   linear in latitude, v = 0 at the mesh -Z pole). Determinism: inputs
//!   are camera + sun position only (never wall-clock); the texture is
//!   rebuilt only when the quantised sun-elevation sine (1/256 deg) or the
//!   quantised altitude fade (2 %) changes, with per-row/column lookup
//!   tables (no per-pixel trig).
//!
//! shortcut: sky alpha fades out between ~64 and ~320 km altitude (orbit
//! views show stars only, matching the pre-sky orbital look); a real
//! scattering model would replace the CPU texture wholesale.

use crate::bodies::RenderView;
use crate::{DrawItem, GpuMesh, ModelTransform, Renderer, TextureSet};
use obcore::{Mat3, Mjd, Vec3};

/// Dome texture: 1024 columns = 360 deg azimuth, 512 rows = 180 deg
/// latitude (0.35 deg/px: the sun disc lands at ~7 px, the glow at ~28).
const DOME_W: usize = 1024;
const DOME_H: usize = 512;
/// True solar radius is 0.266 deg; drawn larger so it reads as a disc at
/// 1280x720 (hard ~1.2 deg core, quadratic falloff to a 5 deg glow).
const SUN_CORE_DEG: f32 = 1.2;
const SUN_GLOW_DEG: f32 = 5.0;

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Zenith / pale-horizon / twilight-band / sun colours (sRGB-ish, eyeballed).
const ZENITH: [f32; 3] = [0.09, 0.25, 0.60];
const PALE: [f32; 3] = [0.62, 0.76, 0.90];
const HOT: [f32; 3] = [1.00, 0.35, 0.08];

/// Day coverage weight from the sun elevation sine (full blue above ~+7 deg,
/// 0 at/below ~-3 deg).
fn dayw_of(e: f32) -> f32 {
    smoothstep(-0.05, 0.12, e)
}

/// Twilight band weight: rises as the sun nears the horizon (peaks a few
/// degrees below it), dies by ~+11 deg and below ~-9 deg.
fn tw_of(e: f32) -> f32 {
    smoothstep(-0.16, -0.06, e) * (1.0 - smoothstep(0.02, 0.20, e))
}

/// Equirectangular sky texture for sun elevation sine `e`, sun alpha `sa`
/// (gated to 0 just below the horizon) and global alpha scale `af`
/// (altitude fade). v = 0 is the mesh's -Z pole (local nadir), v = 1 the
/// local-up pole, u = 0 the sun azimuth — so latitude = (2v-1)·90 deg and
/// the sun sits at (u = 0, lat = asin e). Sun angular distance per texel
/// comes from a column azimuth-cos table + row elevation table.
fn dome_texture(e: f32, sa: f32, af: f32) -> crate::RgbaImage {
    let dayw = dayw_of(e);
    let tw = tw_of(e);
    let mut ct = Vec::with_capacity(DOME_W); // cos(azimuth from sun) per column
    for x in 0..DOME_W {
        // uv_sphere u now carries a +0.5 equirect offset; negating the cos
        // moves the u = 0 sun feature to column W/2 so it still lands on
        // the sun azimuth after that offset.
        ct.push(-(2.0 * std::f32::consts::PI * ((x as f32 + 0.5) / DOME_W as f32)).cos());
    }
    let es = e.clamp(-1.0, 1.0).asin();
    let (ses, ces) = (es.sin(), es.cos());
    let mut img =
        crate::RgbaImage::from_pixel(DOME_W as u32, DOME_H as u32, image::Rgba([0, 0, 0, 255]));
    for (i, px) in img.pixels_mut().enumerate() {
        let x = i % DOME_W;
        let y = i / DOME_W;
        let v = (y as f32 + 0.5) / DOME_H as f32;
        // uv_sphere v flipped to standard equirect (v = 0 at the +Z pole):
        // row 0 now lands on the dome's local-up pole, so latitude runs
        // +90 -> -90 with v.
        let el = (1.0 - 2.0 * v) * std::f32::consts::FRAC_PI_2;
        let (sel, cel) = (el.sin(), el.cos()); // cel >= 0 over -90..90
        let hzt = 1.0 - smoothstep(0.0, 0.5, sel.abs()); // ~28 deg horizon band
        let sky_col = mix3(ZENITH, PALE, hzt);
        {
            // Warm twilight band toward the sun azimuth (u = 0).
            let ctab = ct[x];
            let saz = (0.5 * (1.0 + ctab)).powi(4);
            let band = (tw * saz * hzt).min(1.0);
            let mut col = mix3(sky_col, HOT, band);
            let mut a = (dayw + band * (1.0 - dayw)).clamp(0.0, 1.0);
            if sa > 0.0 {
                // Angular distance to the sun: cos g = sin el sin es +
                // cos el cos es cos(az); chord = sqrt(2-2cos g) -> g via asin.
                let c = (sel * ses + cel * ces * ct[x]).clamp(-1.0, 1.0);
                let g_deg = (2.0 * (0.5 - 0.5 * c).sqrt()).asin() * (180.0 / std::f32::consts::PI);
                let shape = if g_deg <= SUN_CORE_DEG {
                    1.0
                } else if g_deg >= SUN_GLOW_DEG {
                    0.0
                } else {
                    let t = (g_deg - SUN_CORE_DEG) / (SUN_GLOW_DEG - SUN_CORE_DEG);
                    (1.0 - t) * (1.0 - t)
                };
                if shape > 0.0 {
                    let sun_col = mix3([1.0, 0.45, 0.18], [1.0, 0.98, 0.90], shape);
                    let w = shape * sa;
                    col = mix3(col, sun_col, w);
                    a = a.max(w);
                }
            }
            *px = image::Rgba([
                (col[0] * 255.0) as u8,
                (col[1] * 255.0) as u8,
                (col[2] * 255.0) as u8,
                (a * af * 255.0) as u8,
            ]);
        }
    }
    img
}

/// F1: persistent GPU sky dome, cached on the `Renderer` (dies with the
/// device, so a `GpuTexture` never outlives its device). The 1024x512 texture
/// is CREATED once and rewritten in place (`write_mip_chain`) only when the
/// quantised key changes — steady frames pay zero uploads, fast camera/warp
/// motion pays one write_texture instead of a create + upload per frame.
pub(crate) struct SkyGpu {
    ke: i64,
    ka: i64,
    tex: crate::GpuTexture,
}

/// Audit counters (AUDIT_RENDERER_FIX.md): sky-dome texture creates (before:
/// 1/frame; after: 1/renderer) and in-place re-uploads (only on key change).
static SKY_TEX_CREATES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SKY_TEX_REWRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Lifetime totals `(create_texture calls, in-place mip-chain rewrites)`.
pub fn sky_gpu_creations() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (
        SKY_TEX_CREATES.load(Relaxed),
        SKY_TEX_REWRITES.load(Relaxed),
    )
}

/// Built once per frame by the caller (app draw path); owns the texture the
/// returned [`DrawItem`] borrows. `None` from [`new`](Self::new) = the pass
/// draws nothing for this view (night starfield, high orbit, no sky dome).
pub struct Atmosphere {
    set: TextureSet,
    /// Dome basis: columns x = sun azimuth, y = z x x, z = local up.
    rot: Mat3,
}

impl Atmosphere {
    /// Compute the sky state for `view` (metres, heliocentric ecliptic).
    /// Returns `None` when the pass must not draw: sky dome disabled, no
    /// Earth ephemeris, fully gated night, or above the fade altitude.
    pub fn new(
        renderer: &Renderer,
        eph: &ephem::Ephemeris,
        mjd: &Mjd,
        view: &RenderView,
    ) -> Option<Atmosphere> {
        if !view.sky {
            return None;
        }
        let ep = eph.heliocentric("Earth", mjd)?;
        let r_earth = eph.body("Earth")?.radius;
        let alt_n = ((view.eye - ep).norm() - r_earth) / r_earth;
        // Fade to nothing in orbit (module `shortcut` note): the pad chase
        // camera (alt_n < 1e-3) keeps the full sky, low orbit (ISS ~360 km)
        // is back to the starfield look the orbital captures had before.
        let af = 1.0 - smoothstep(0.01, 0.05, alt_n as f32);
        let up = (view.eye - ep).normalized();
        let sun_dir = (Vec3::ZERO - view.eye).normalized();
        let e = up.dot(sun_dir) as f32;
        let sa = smoothstep(-0.02, 0.03, e);
        if std::env::var("ORBITER_DEBUG_DRAW").is_ok() {
            eprintln!(
                "[sky] alt_n={alt_n:.6} e={e:.4} dayw={:.3} tw={:.3} sun_a={sa:.3} af={af:.3}",
                dayw_of(e),
                tw_of(e)
            );
        }
        // Fully gated: every blend would be alpha 0 -> skip entirely and
        // keep the starfield frame bit-identical.
        if af <= 0.0 || (dayw_of(e) <= 0.0 && tw_of(e) <= 0.0 && sa <= 0.0) {
            return None;
        }
        // Dome basis: +Z = local up, +X = sun azimuth (u = 0 -> sun side).
        let mut x = sun_dir - up * up.dot(sun_dir);
        if x.length_sqr() < 1e-24 {
            let base = if up.x.abs() <= up.y.abs() && up.x.abs() <= up.z.abs() {
                Vec3::X
            } else if up.y.abs() <= up.z.abs() {
                Vec3::Y
            } else {
                Vec3::Z
            };
            x = base - up * up.dot(base);
        }
        let x = x.normalized();
        let y = up.cross(x);
        let rot = Mat3::new([x.x, y.x, up.x], [x.y, y.y, up.y], [x.z, y.z, up.z]);
        // Quantised keys: 1/256 deg steps of the elevation sine keep the
        // twilight crossfade smooth (90+ distinct textures across twilight)
        // while making steady runs reuse one CPU build.
        let ke = (e * 256.0).round() as i64;
        let ka = (af * 50.0).round() as i64;
        // Reuse the persistent dome texture: cache hit = handle clone (no CPU
        // rebuild, no upload); key change = rebuild from the QUANTISED values
        // (same-key frames stay bit-identical, deterministic captures) and
        // rewrite the SAME texture in place.
        let tex = {
            let mut slot = renderer.sky_gpu.borrow_mut();
            match slot.as_mut() {
                Some(s) if s.ke == ke && s.ka == ka => s.tex.clone(),
                Some(s) => {
                    let eq = ke as f32 / 256.0;
                    let img = dome_texture(eq, smoothstep(-0.02, 0.03, eq), ka as f32 / 50.0);
                    crate::texture::write_mip_chain(
                        &renderer.queue,
                        &s.tex.texture,
                        img.as_raw(),
                        DOME_W as u32,
                        DOME_H as u32,
                    );
                    s.ke = ke;
                    s.ka = ka;
                    SKY_TEX_REWRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    s.tex.clone()
                }
                None => {
                    let eq = ke as f32 / 256.0;
                    let img = dome_texture(eq, smoothstep(-0.02, 0.03, eq), ka as f32 / 50.0);
                    SKY_TEX_CREATES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let t = renderer.upload_image(&img);
                    *slot = Some(SkyGpu {
                        ke,
                        ka,
                        tex: t.clone(),
                    });
                    t
                }
            }
        };
        let set = TextureSet {
            textures: vec![tex],
            group_texture: vec![Some(0)],
            group_night: vec![None],
        };
        Some(Atmosphere { set, rot })
    }

    /// The sky dome item (sun included). `transparent`: drawn after all
    /// opaque geometry on the blend pipeline, depth-tested (ground, bodies
    /// and the 0.8·far starfield depth all occlude it), never depth-writing.
    pub fn items<'a>(&'a self, sphere: &'a GpuMesh, view: &RenderView) -> Vec<DrawItem<'a>> {
        // Depth-safety radius fraction, see module docs.
        let fnr = (view.far / view.near).max(1.0) as f64;
        let r = ((1.25 + 2.0e-4 * fnr).recip().clamp(0.5, 0.79)) * view.far as f64;
        vec![DrawItem {
            mesh: sphere,
            transform: ModelTransform::scaled(self.rot, view.eye * view.scale, r),
            albedo: [1.0, 1.0, 1.0, 1.0],
            textures: Some(&self.set),
            light_dir: [0.0; 3],
            lit: false,
            light_override: false,
            transparent: true,
            dome: false,
        }]
    }
}
