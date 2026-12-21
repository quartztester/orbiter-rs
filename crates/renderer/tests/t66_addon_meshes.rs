// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T66 / issue #24 milestone 4 — "launch game, addon vessel VISIBLE".
//!
//! End-to-end mesh chain, one honest gate (prepared ext `.so` = the same
//! capability gate as `orbitersdk_shim/tests/ext_addons.rs`: ADDON_SRC
//! tree + C++ compiler; without them the leg SKIPS and CI stays green):
//!   1. build HR1.so + Luna3.so from UNMODIFIED addon sources, load them
//!      through the production `AddonRegistry`, spawn each class and read
//!      the addon's own `AddMesh("<Class>")` key back through the shim's
//!      T66 exports;
//!   2. every reported key resolves to vendored bytes
//!      (`renderer::addon_meshes`) — the class meshes the draw path uses;
//!   3. GPU leg (llvmpipe like T25): each class draws real triangle
//!      coverage — hull-anchored frame vs the EMPTY-SPACE baseline frame
//!      (no items at all), silhouette pixels counted, no golden pixels
//!      pinned. Existing goldens (rings_clouds & co.) are untouched: this
//!      test draws nothing any golden frame contains.

use obcore::{Mat3, Vec3};
use renderer::{save_png, Renderer};
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Same capability gate as ext_addons.rs: sources + compiler, else None.
fn prepared_ext_so() -> Option<PathBuf> {
    let src =
        std::env::var("ADDON_SRC").unwrap_or_else(|_| "/root/workspace/addon_candidates".into());
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    if !Path::new(&src).is_dir() || Command::new(&cxx).arg("--version").output().is_err() {
        eprintln!("SKIP: addon sources (ADDON_SRC) or C++ compiler absent");
        return None;
    }
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/build_addons_ext.sh"))
        .args(["hr1", "luna3"])
        .output()
        .expect("run scripts/build_addons_ext.sh");
    if !out.status.success() {
        eprintln!(
            "SKIP: ext addon build failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return None;
    }
    Some(repo_root().join("Addon/ext"))
}

/// Quantized distinct colours (`shift` bits per channel) among `sel`-flagged px.
fn distinct_q(img: &[u8], sel: &[bool], shift: u8) -> usize {
    img.chunks_exact(4)
        .enumerate()
        .filter(|(i, _)| sel[*i])
        .map(|(_, p)| [p[0] >> shift, p[1] >> shift, p[2] >> shift])
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// Pixels differing (sum-abs > 12) between the empty-space baseline and
/// the mesh frame (T25 silhouette rule).
fn silhouette(a: &[u8], b: &[u8]) -> Vec<bool> {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .map(|(x, y)| {
            (x[0] as i32 - y[0] as i32).abs()
                + (x[1] as i32 - y[1] as i32).abs()
                + (x[2] as i32 - y[2] as i32).abs()
                > 12
        })
        .collect()
}

#[test]
fn t66_addon_vessels_render() {
    let Some(ext) = prepared_ext_so() else {
        return;
    };
    // Isolated scan dir (never disturb the built-in Addon/ scan).
    let dir = std::env::temp_dir().join(format!("orbiter-t66-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for so in ["HR1.so", "Luna3.so"] {
        std::fs::copy(ext.join(so), dir.join(so)).unwrap();
    }

    // ---- (1)+(2) addon .so -> requested mesh keys -> vendored bytes ----
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
    let mut requested = Vec::new();
    for class in ["HR1", "Luna3"] {
        let v = reg.spawn(class, 52000.0).expect("addon class spawns");
        let keys = reg.mesh_names(&v);
        eprintln!("T66 {class}: addon AddMesh keys = {keys:?}");
        assert!(
            keys.iter()
                .any(|k| renderer::addon_meshes::addon_mesh_for_key(k).is_some()),
            "{class}: requested mesh keys {keys:?} resolve to NO vendored mesh"
        );
        requested.extend(keys);
        drop(v);
    }
    assert!(requested.contains(&"hr1".to_string()));
    assert!(requested.contains(&"luna3".to_string()));
    std::fs::remove_dir_all(&dir).ok();

    // ---- (3) GPU draw leg: hull-anchored silhouette vs empty baseline ----
    let mut r = match Renderer::headless(640, 480) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    eprintln!("adapter: {}", r.adapter_name());
    let scpath = repo_root().join("tests/fixtures/addon_ext_demo.scn");
    let sc = scn::parse_file(&scpath).expect("addon fixture parses");
    // Zero asset roots: resolution rides the vendored/procedural tables.
    let models = renderer::VesselModels::new(&r, &[], &sc.vessels);
    assert!(
        models.unresolved.is_empty(),
        "addon classes must resolve to vendored meshes, unresolved = {:?}",
        models.unresolved
    );

    const W: u32 = 640;
    const H: u32 = 480;
    let clear = [0.0f32; 4];
    for class in ["HR1", "Luna3"] {
        let (parts, radius) = models.model(class).expect("model present");
        assert!(parts.len() >= 1, "{class}: no mesh parts");
        // T25 anchor precedent: model at origin, camera ~2.2 radii out,
        // world scaled to unit sphere for the camera frame.
        let dist = 2.2 * radius;
        let scale = 1.0 / dist;
        let eye = Vec3::new(1.0, 0.55, 1.4).normalized() * dist;
        let ldir = eye.normalized();
        let rot = Mat3::IDENTITY;
        let items: Vec<renderer::DrawItem> = parts
            .iter()
            .map(|p| renderer::DrawItem {
                mesh: &p.mesh,
                transform: renderer::ModelTransform::scaled(rot, Vec3::ZERO, scale),
                albedo: p.albedo,
                textures: p.textures.as_ref(),
                light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32],
                lit: true,
                light_override: true,
                transparent: false,
                dome: false,
            })
            .collect();
        r.set_camera_full(
            eye * scale,
            Vec3::ZERO,
            Vec3::Y,
            0.05,
            4.0,
            45f64.to_radians() as f32,
        );
        let baseline = r.render_items(&[], clear);
        let img = r.render_items(&items, clear);
        let sel = silhouette(&baseline, &img);
        let px = sel.iter().filter(|b| **b).count();
        let colors = distinct_q(&img, &sel, 3);
        eprintln!(
            "T66 {class}: parts={} radius={radius:.1} m silhouette_px={px} distinct>>3={colors}",
            parts.len()
        );
        // Non-trivial silhouette: > 1 % of the 640x480 frame.
        assert!(
            px > (W * H / 100) as usize,
            "{class}: mesh silhouette {px} px too small (frame {})",
            W * H
        );
        let out = repo_root().join("shots").join(format!("t66_{}.png", class));
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d).ok();
        }
        save_png(&out, W, H, &img).expect("save shot png");
        eprintln!("T66 {class}: wrote {}", out.display());
    }
}
