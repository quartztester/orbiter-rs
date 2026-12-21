// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T47 / issue #7 — transparency policy golden. The pipeline already
//! implements the policy since T24 (blend variants: `depth_write_enabled:
//! Some(false)` at lib.rs `make_core`; back-to-front stable sort of the
//! transparent block in `encode_items`, shared by the offscreen and the
//! swapchain path). The issue's suggested "DG cockpit glass over interior"
//! golden is NOT constructible honestly: the DG mesh's cockpitglass groups
//! carry a flat tint but are not marked `transparent` (vessel DrawItems are
//! all opaque, scenario.rs), and no interior model exists. This test pins
//! the behaviour that IS real, with synthetic emissive quads + the rings
//! fixture pattern (one headless device, sequential renders, tolerance
//! pixel asserts — no byte goldens, so no adapter pinning needed):
//! (a) translucent in FRONT of an opaque quad composites (src-alpha over);
//!     translucent BEHIND an opaque quad is depth-occluded exactly;
//! (b) opaque-first + sorted-transparent blocks make the render invariant
//!     under caller item order (byte-identical frames);
//! (c) sort direction: caller order [near, far] renders the same composite
//!     as [far, near] — far always blends first;
//! (d) depth-write=false catch: two coplanar 50 %-alpha quads — if the
//!     blend pipeline wrote depth, the second would fail the strict Less
//!     test and never blend; both must composite, and the composite order
//!     is the caller order (stable-sort tie-break by original index);
//! (e) ring-over-planet depth interaction (procedural ring + uv_sphere):
//!     the far ring half projecting inside the planet disc is occluded
//!     byte-exactly by the opaque planet, the near half composites in
//!     front — the exact self/sort artifact class issue #7 describes.

use obcore::Vec3;
use renderer::{DrawItem, ModelTransform, Renderer};

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

/// Debug artifacts: temp_dir + PID only (no /tmp literals, no cross-leg races).
fn artifact(name: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("t47_{}_{name}", std::process::id()));
    eprintln!("artifact: {}", p.display());
    p
}

const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn px(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    img[i..i + 4].try_into().unwrap()
}

fn near_px(a: [u8; 4], want: [u8; 3], tol: i32, ctx: &str) {
    for c in 0..3 {
        let d = (a[c] as i32 - want[c] as i32).abs();
        assert!(
            d <= tol,
            "{ctx}: channel {c} got {a:?}, want {want:?}±{tol}"
        );
    }
}

/// Reference src-alpha-over-dst blend in 8-bit space (ALPHA_BLENDING).
fn over(dst: [u8; 3], src: [f32; 3], a: f32) -> [u8; 3] {
    std::array::from_fn(|i| (src[i] * a * 255.0 + dst[i] as f32 * (1.0 - a)).round() as u8)
}

fn quad_mesh() -> msh::Mesh {
    let v = |x: f64, y: f64| msh::Vertex {
        pos: Vec3::new(x, y, 0.0),
        norm: Vec3::Z,
        uv: (x as f32 + 0.5, y as f32 + 0.5),
    };
    let mut g = msh::MeshGroup::default();
    g.vertices = vec![v(-0.5, -0.5), v(0.5, -0.5), v(0.5, 0.5), v(-0.5, 0.5)];
    g.indices = vec![[0, 1, 2], [0, 2, 3]];
    msh::Mesh {
        groups: vec![g],
        ..Default::default()
    }
}

fn item<'a>(
    mesh: &'a renderer::GpuMesh,
    z: f64,
    albedo: [f32; 4],
    transparent: bool,
) -> DrawItem<'a> {
    DrawItem {
        mesh,
        transform: ModelTransform::scaled(obcore::Mat3::IDENTITY, Vec3::new(0.0, 0.0, z), 1.0),
        albedo,
        textures: None,
        light_dir: [0.0, 0.0, 1.0],
        lit: false, // emissive: fragment = albedo, exact arithmetic
        light_override: false,
        transparent,
        dome: false,
    }
}

const RED: [f32; 4] = [0.8, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 0.8, 0.5];
const GREEN: [f32; 4] = [0.0, 0.8, 0.0, 0.5];
const BLACK8: [u8; 3] = [0, 0, 0];

#[test]
fn translucent_compositing_rules() {
    const W: u32 = 64;
    const H: u32 = 64;
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    eprintln!("adapter: {}", r.adapter_name());
    // Default camera: eye (0,0,2.2) -> origin; quads of size 1 cover the centre.
    let quad = r.upload_mesh(&quad_mesh());
    let samples = [(W / 2, H / 2), (W / 2 - 8, H / 2)];
    let check = |img: &[u8], want: [u8; 3], ctx: &str| {
        for (x, y) in samples {
            near_px(px(img, W, x, y), want, 2, &format!("{ctx} @({x},{y})"));
        }
    };

    // DrawItem is move-only: build per render via closures.
    let opaque = || item(&quad, 0.0, RED, false);
    let front = || item(&quad, 0.5, BLUE, true); // nearer the camera at +Z
    let behind = || item(&quad, -0.5, BLUE, true);

    // (a1) translucent in front of opaque: blue*0.5 over red*0.8.
    let img_front = r.render_items(&[opaque(), front()], CLEAR);
    check(&img_front, over([204, 0, 0], [0.0, 0.0, 0.8], 0.5), "front");

    // (a2) translucent behind opaque: depth test occludes it exactly.
    let img_behind = r.render_items(&[opaque(), behind()], CLEAR);
    check(&img_behind, [204, 0, 0], "behind");

    // (b) caller-order invariance: opaque block first, transparent block
    // second, regardless of the caller's interleaving (byte-identical).
    let inv_front = r.render_items(&[front(), opaque()], CLEAR);
    assert_eq!(
        img_front, inv_front,
        "item order changed the frame: opaque-first/transparent-last blocks broken"
    );
    let inv_behind = r.render_items(&[behind(), opaque()], CLEAR);
    assert_eq!(img_behind, inv_behind, "caller-order invariance (behind)");

    // (c) sort direction: near-first caller order must composite far-first.
    let near = || item(&quad, 0.5, GREEN, true);
    let far = || item(&quad, -0.5, BLUE, true);
    let want = over(BLACK8, [0.0, 0.0, 0.8], 0.5);
    let want = over(want, [0.0, 0.8, 0.0], 0.5); // green (near) over blue (far)
    let nf = r.render_items(&[near(), far()], CLEAR);
    let fnf = r.render_items(&[far(), near()], CLEAR);
    check(&nf, want, "sort near-first");
    assert_eq!(nf, fnf, "back-to-front sort not normalising caller order");

    // (d) depth-write=false + stable tie-break: coplanar translucent pair —
    // if the blend pipeline wrote depth, the second quad would fail the
    // strict Less test against the first and never blend. Both must blend,
    // in caller order (stable sort keeps original index on equal depth).
    let green = || item(&quad, 0.0, GREEN, true);
    let blue_t = || item(&quad, 0.0, BLUE, true);
    let gr = r.render_items(&[green(), blue_t()], CLEAR);
    let want_gr = over(over(BLACK8, [0.0, 0.8, 0.0], 0.5), [0.0, 0.0, 0.8], 0.5);
    check(&gr, want_gr, "coplanar pair green-first");
    // depth-write=true would leave blue out: blue channel 0 instead of 51.
    assert!(
        px(&gr, W, W / 2, H / 2)[2] > 25,
        "second coplanar translucent quad did not blend — depth-write suspected: {:?}",
        px(&gr, W, W / 2, H / 2)
    );
    let rg = r.render_items(&[blue_t(), green()], CLEAR);
    let want_rg = over(over(BLACK8, [0.0, 0.0, 0.8], 0.5), [0.0, 0.8, 0.0], 0.5);
    check(&rg, want_rg, "coplanar pair blue-first");
    assert_ne!(
        gr, rg,
        "tie-break must follow caller order (frames identical)"
    );

    std::fs::write(artifact("quads.rgba"), &img_front).expect("write artifact");
    eprintln!(
        "quad gates: front={:?} behind={:?} gr={:?} rg={:?}",
        px(&img_front, W, W / 2, H / 2),
        px(&img_behind, W, W / 2, H / 2),
        px(&gr, W, W / 2, H / 2),
        px(&rg, W, W / 2, H / 2)
    );
}

#[test]
fn ring_occluded_by_opaque_planet() {
    // Rings fixture pattern without the ephemeris: procedural annulus
    // (rings.rs, model XY plane) + uv_sphere planet at the origin, camera
    // 0.3 rad above the ring plane -> the far ring half projects INSIDE the
    // planet disc (behind it), the near half crosses in front.
    const W: u32 = 320;
    const H: u32 = 320;
    const EL: f64 = 0.3;
    const D: f64 = 8.0;
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    r.set_camera(Vec3::new(0.0, D * EL.cos(), D * EL.sin()));
    let planet = r.upload_mesh(&renderer::uv_sphere(24, 48));
    let ring = r.upload_mesh(&renderer::ring_mesh(1.24, 2.27, 96));
    let planet_item = || DrawItem {
        mesh: &planet,
        transform: ModelTransform::IDENTITY,
        albedo: RED,
        textures: None,
        light_dir: [0.0, 0.0, 1.0],
        lit: false,
        light_override: false,
        transparent: false,
        dome: false,
    };
    let ring_item = || DrawItem {
        mesh: &ring,
        transform: ModelTransform::IDENTITY,
        albedo: [1.0, 1.0, 1.0, 1.0],
        textures: None,
        light_dir: [0.0, 0.0, 1.0],
        lit: false,
        light_override: false,
        transparent: true,
        dome: false,
    };
    let img_p = r.render_items(&[planet_item()], CLEAR);
    let img_r = r.render_items(&[ring_item()], CLEAR);
    // Caller order scrambled on purpose: policy must normalise it.
    let img_both = r.render_items(&[ring_item(), planet_item()], CLEAR);
    std::fs::write(artifact("ring_planet.rgba"), &img_both).expect("write artifact");

    let on_planet = |x: u32, y: u32| px(&img_p, W, x, y) != [0, 0, 0, 255];
    let on_ring = |x: u32, y: u32| px(&img_r, W, x, y) != [0, 0, 0, 255];
    let (cx, cy) = (W / 2, H / 2);

    // With this camera the far ring half projects BELOW centre, the near
    // half above (view-up tilts forward); the windows sit well inside the
    // planet disc (silhouette radius ~48 px) and away from its limb.
    let mut far_gate = 0usize;
    let mut far_ok = 0usize;
    let mut near_gate = 0usize;
    let mut near_ok = 0usize;
    for y in (cy + 8)..(cy + 40) {
        for x in (cx.saturating_sub(16))..(cx + 16) {
            if !(on_planet(x, y) && on_ring(x, y)) {
                continue;
            }
            far_gate += 1;
            // Planet occludes the far half exactly: byte-identical to the
            // planet-only frame (a translucent depth-write or an
            // un-occluded far half would tint these px).
            if px(&img_both, W, x, y) == px(&img_p, W, x, y) {
                far_ok += 1;
            }
        }
    }
    for y in (cy - 40)..(cy - 8) {
        for x in (cx.saturating_sub(16))..(cx + 16) {
            if !(on_planet(x, y) && on_ring(x, y)) {
                continue;
            }
            near_gate += 1;
            // Near half blends IN FRONT: opaque-white ring over the red
            // planet reads as pure white (alpha=1 => dst weight 0).
            if px(&img_both, W, x, y) == [255, 255, 255, 255] {
                near_ok += 1;
            }
        }
    }
    eprintln!(
        "ring/planet: far {far_ok}/{far_gate} occluded, near {near_ok}/{near_gate} composited"
    );
    assert!(
        far_gate >= 15,
        "far-ring overlap window too small: {far_gate}"
    );
    assert_eq!(
        far_ok,
        far_gate,
        "{}/{far_gate} far-ring px NOT occluded by the opaque planet (depth-test/order broken)",
        far_gate - far_ok
    );
    assert!(
        near_gate >= 15,
        "near-ring overlap window too small: {near_gate}"
    );
    assert_eq!(
        near_ok,
        near_gate,
        "{}/{near_gate} near-ring px NOT composited in front of the planet",
        near_gate - near_ok
    );
}
