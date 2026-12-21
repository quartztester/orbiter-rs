// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T50 (issue #10) limb tessellation regression gate — MEASURE-FIRST verdict.
//!
//! Issue claim: "upstream Earth atmosphere pixelates viewed from afar; limb
//! shell tessellation doesn't scale with distance." Measured 2026-12-11 on
//! NVIDIA GTX 1060 [Vulkan] headless, flat emissive white disc (texture-free
//! geometry probe, linear-interp radial limb scan, 256 rays), 1024 px:
//!
//!   mesh      view                       limb r_px  ptp px  rms px
//!   32x64     3.0 R_e  fov 45 (full)     437.0      2.25    0.55
//!   32x64     25  R_e  fov 45            49.5       2.25    0.56
//!   32x64     0.01 AU telephoto disc    487.0      3.00    0.62
//!   32x64     L1 45 fov                   33.5      2.50    0.59
//!   128x256   same cameras                —         2.25–2.50  0.52–0.60
//!   8x16 ctrl 3.0 R_e  fov 45 (full)     437.0      13.25   3.70
//!
//! The current mesh's radial deviation from the ideal tangent circle equals
//! the 16x-denser 128x256 reference within noise: the ~2.3 px ptp floor is
//! the binary-coverage raster grid (no MSAA in this pipeline, so every limb
//! edge is exact 0/255 pixel coverage — ±1 px of grid, identical for ANY
//! mesh), NOT chord stepping. The 64-lobe DFT amplitude of the slice chords
//! is ≤ 0.13 px everywhere (noise floor ~0.04), and the 8x16 control proves
//! the metric fires on real polygonisation (13.25 px). The cloud shell draws
//! the SAME uploaded sphere mesh as the globe (src/bodies.rs, the EarthClouds
//! item passes `mesh: &self.sphere`), so it inherits this verdict.
//! VERDICT: no measurable facet stair-stepping at any distance -> LOD NOT
//! built (issue #10 cannot-reproduce / already-fine). The residual ±1 px
//! grid jaggy is plain aliasing without MSAA — the "screen-space approach"
//! the issue itself defers; a tessellation LOD cannot fix it (the dense
//! reference shot shows the identical floor). This gate pins the verdict so
//! any future mesh-level regression (coarser default, LOD swap firing at the
//! wrong screen size) fails loudly.
//!
//! Why not the literal "second-difference of radial brightness" gate from
//! the brief: with no AA the brightness step is a single 255->0 jump for a
//! perfect circle too — second-difference measures the edge, not the
//! tessellation. The equivalent geometric tests here: (1) sub-pixel radial
//! residual of the detected limb vs the analytic tangent-circle radius,
//! (2) binary-edge histogram gate (mid-luma pixels in the limb annulus must
//! stay ~0 — mesh dither/gradient artefacts would create them), and (3) a
//! sensitivity control proving (1) fires on a real coarse mesh.
//!
//! Adapter tolerance: thresholds are 1.3-2.4x the measured NVIDIA values;
//! the floor is grid quantisation, not adapter-specific filtering (binary
//! coverage holds on llvmpipe too). Graceful-skip without a GPU adapter,
//! same convention as tests/render.rs.

use obcore::{Mat3, Mjd, Vec3};
use renderer::{
    apply_view, uv_sphere, DrawItem, GpuMesh, ModelTransform, RenderView, Renderer, TextureSet,
};

const EPOCH: &str = "2016-04-14T16:00Z";
const SIZE: u32 = 1024;
/// Earth equatorial radius (m). Same constant the ephemeris registry ships;
/// the limb scan only needs the ideal radius ratio, so the exact value
/// cancels through med/ideal — but keep it honest.
const R_E: f64 = 6_371_000.0;
const AU: f64 = 1.495_978_707e11;

fn lum(px: &[u8]) -> f64 {
    0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64
}

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

struct Limb {
    /// peak-to-peak radial residual of the detected limb about its median.
    ptp: f64,
    rms: f64,
    /// mid-luma (16..239) pixels in the ±2 px limb annulus (binary-edge gate).
    mid: usize,
    annulus: usize,
    med_r: f64,
    ideal_r: f64,
}

/// Render a flat emissive sphere (white 1x1 texture, `lit:false`) full-disc
/// centred, scan 256 rays for the 127-luma crossing with linear interp, and
/// report radial residuals + the limb-annulus luma histogram gate.
#[allow(clippy::too_many_arguments)]
fn disc_limb(
    r: &mut Renderer,
    gpu: &GpuMesh,
    set: &TextureSet,
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    label: &str,
    dist_r: f64,
    fov_deg: f64,
) -> Limb {
    let pos = eph.heliocentric("Earth", mjd).unwrap();
    let sdir = (Vec3::ZERO - pos).normalized();
    // Camera straight anti-sun: full phase, disc centred, no terminator.
    let eye = pos - sdir * (dist_r * R_E);
    let fov = fov_deg.to_radians();
    let f_px = SIZE as f64 * 0.5 / (fov * 0.5).tan();
    // Tangent-ray (true silhouette) radius in px for a sphere at dist_r.
    let ideal_r = (1.0 / dist_r).asin().tan() * f_px;
    let view = RenderView {
        eye,
        target: pos,
        up: Vec3::Z,
        scale: 1.0 / (dist_r * R_E),
        near: 0.02,
        far: 500.0,
        fov_y: fov as f32,
        sky: false,
        min_dot_px: None,
    };
    let items = vec![DrawItem {
        mesh: gpu,
        transform: ModelTransform::scaled(Mat3::IDENTITY, pos * view.scale, R_E * view.scale),
        albedo: [1.0, 1.0, 1.0, 1.0],
        textures: Some(set),
        light_dir: [0.0; 3],
        lit: false, // emissive: texture rgb out — geometry only, no shading
        light_override: false,
        transparent: false,
        dome: false,
    }];
    apply_view(r, &view);
    let rgba = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    let img = image::RgbaImage::from_raw(SIZE, SIZE, rgba).unwrap();
    let (cx, cy) = (f64::from(SIZE) * 0.5, f64::from(SIZE) * 0.5);
    let at = |x: f64, y: f64| -> f64 {
        let (xi, yi) = (x.round() as i64, y.round() as i64);
        if xi < 0 || yi < 0 || xi >= SIZE as i64 || yi >= SIZE as i64 {
            0.0
        } else {
            lum(&img.get_pixel(xi as u32, yi as u32).0)
        }
    };
    // Radial limb scan (sub-pixel linear interp at the 127-luma crossing).
    const NAZ: usize = 256;
    let mut radii: Vec<f64> = Vec::with_capacity(NAZ);
    for i in 0..NAZ {
        let th = std::f64::consts::TAU * i as f64 / NAZ as f64;
        let (dx, dy) = (th.cos(), th.sin());
        let mut prev_r = 0.80 * ideal_r;
        let mut prev_l = at(cx + dx * prev_r, cy + dy * prev_r);
        if prev_l <= 127.0 {
            continue;
        }
        let mut rr = prev_r;
        let mut hit = None;
        while rr < 1.35 * ideal_r {
            rr += 0.25;
            let l = at(cx + dx * rr, cy + dy * rr);
            if l <= 127.0 {
                let t = (prev_l - 127.0) / (prev_l - l).max(1e-9);
                hit = Some(prev_r + t * (rr - prev_r));
                break;
            }
            prev_r = rr;
            prev_l = l;
        }
        if let Some(v) = hit {
            radii.push(v);
        }
    }
    assert!(
        radii.len() >= NAZ * 3 / 4,
        "{label}: only {}/{} clean limb rays — gate geometry broken, not measuring",
        radii.len(),
        NAZ
    );
    let mut sorted = radii.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let med = sorted[sorted.len() / 2];
    let devs: Vec<f64> = radii.iter().map(|x| x - med).collect();
    let mn = devs.iter().cloned().fold(f64::INFINITY, f64::min);
    let mx = devs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let rms = (devs.iter().map(|d| d * d).sum::<f64>() / devs.len() as f64).sqrt();
    // Binary-edge histogram gate over the ±2 px limb annulus.
    let mut mid = 0usize;
    let mut annulus = 0usize;
    let (cxi, cyi) = (SIZE as i64 / 2, SIZE as i64 / 2);
    let span = (ideal_r * 1.35) as i64;
    for yy in (cyi - span).max(0)..=(cyi + span).min(SIZE as i64 - 1) {
        for xx in (cxi - span).max(0)..=(cxi + span).min(SIZE as i64 - 1) {
            let d = (((xx - cxi).pow(2) + (yy - cyi).pow(2)) as f64).sqrt();
            if (d - med).abs() <= 2.0 {
                annulus += 1;
                let l = lum(&img.get_pixel(xx as u32, yy as u32).0);
                if l > 16.0 && l < 239.0 {
                    mid += 1;
                }
            }
        }
    }
    let out = std::env::temp_dir().join(format!("t50_{label}_{:?}.png", std::process::id()));
    let _ = img.save(&out);
    eprintln!(
        "{label}: dist={dist_r:.1}R_e fov={fov_deg} ideal_r_px={ideal_r:.1} med={med:.2} | ptp={:.3} rms={rms:.3} px | mid_luma {mid}/{annulus} | {}",
        mx - mn,
        out.display()
    );
    Limb {
        ptp: mx - mn,
        rms,
        mid,
        annulus,
        med_r: med,
        ideal_r,
    }
}

fn white_set(r: &mut Renderer) -> TextureSet {
    let white = renderer::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
    TextureSet {
        textures: vec![r.upload_image(&white)],
        group_texture: vec![Some(0)],
        group_night: vec![None],
    }
}

/// Gates (measured NVIDIA values in brackets): the shipped 32x64 limb must
/// stay within the raster-grid floor at near AND far full-disc cameras.
#[test]
fn limb_radial_residual_within_grid_floor() {
    let mut r = match headless_or_skip(SIZE, SIZE) {
        Some(r) => r,
        None => return,
    };
    eprintln!("adapter: {}", r.adapter_name());
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd::parse_iso8601(EPOCH).unwrap();
    let set = white_set(&mut r);
    // The scene's shipped body mesh (src/bodies.rs SPHERE_STACKS/SLICES):
    // those consts are not re-exported, pin the same numbers here — a bump
    // upstream would change these shots too, and the gate measures whatever
    // tessellation the numbers describe (the scene draws the same uv_sphere).
    let sphere = r.upload_mesh(&uv_sphere(32, 64));
    // (a) nearest full-disc camera: disc ~874 px wide — worst case for chord
    //     sag (scales with screen radius; farther = strictly smaller).
    //     [measured ptp 2.25 rms 0.55]
    let near = disc_limb(&mut r, &sphere, &set, &eph, &mjd, "near_full", 3.0, 45.0);
    // (b) quarter-disc [ptp 2.25 rms 0.56]
    let qtr = disc_limb(&mut r, &sphere, &set, &eph, &mjd, "qtr_disc", 25.0, 45.0);
    // (c) the issue's repro: Earth FULL DISC from 0.01 AU (L1-ish), telephoto
    //     FOV sized so the true tangent-circle limb fills the frame (≈487 px)
    //     — tessellation error is distance-invariant at fixed screen size.
    //     [ptp 3.00 rms 0.62]
    let dist_l1 = 0.01 * AU / R_E;
    let fov_l1_deg = 2.0 * f64::atan2(f64::from(SIZE) * 0.5, 487.0 * dist_l1).to_degrees();
    let l1 = disc_limb(
        &mut r,
        &sphere,
        &set,
        &eph,
        &mjd,
        "l1_001au_full_disc",
        dist_l1,
        fov_l1_deg,
    );
    for (name, l) in [("near", &near), ("quarter", &qtr), ("l1", &l1)] {
        assert!(
            l.ptp <= 4.0,
            "{name} limb stair-step ptp {:.2} px > 4.0 px grid floor (measured baseline 2.25-3.00; coarse 8x16 control = 13.25)",
            l.ptp
        );
        assert!(
            l.rms <= 1.0,
            "{name} limb radial rms {:.2} px > 1.0 px grid floor (measured 0.55-0.59)",
            l.rms
        );
        // Detected limb sits on the analytic tangent circle within a pixel.
        assert!(
            (l.med_r - l.ideal_r).abs() <= 1.5,
            "{name} limb radius {:.1} vs ideal {:.1} off by > 1.5 px",
            l.med_r,
            l.ideal_r
        );
        // Binary-edge gate: no AA in the pipeline, so a clean silhouette is
        // 0/255 coverage — mid-luma pixels would mean blended/dithered
        // stepping. Tolerance 1% of the annulus for adapter edge cases.
        assert!(
            l.mid * 100 <= l.annulus,
            "{name} limb annulus: {} mid-luma px / {} > 1% (stair gradient?)",
            l.mid,
            l.annulus
        );
    }
}

/// Dead-metric guard: the gate above must FIRE on a genuinely faceted limb.
/// 8x16 sphere at the near camera measures ptp 13.25 px (octagonal to the
/// eye) — if adapters ever rasterise so softly that this drops near the
/// grid floor, the first test proves nothing and this control fails first.
#[test]
fn limb_metric_detects_real_faceting() {
    let mut r = match headless_or_skip(SIZE, SIZE) {
        Some(r) => r,
        None => return,
    };
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd::parse_iso8601(EPOCH).unwrap();
    let set = white_set(&mut r);
    let coarse = r.upload_mesh(&uv_sphere(8, 16));
    let l = disc_limb(&mut r, &coarse, &set, &eph, &mjd, "coarse_ctrl", 3.0, 45.0);
    assert!(
        l.ptp > 6.0,
        "control failed: 8x16 limb ptp only {:.2} px — metric is dead, the \
         regression gate above would not catch real stair-stepping",
        l.ptp
    );
}
