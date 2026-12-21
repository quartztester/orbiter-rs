// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T79 / issue #26 — "Atlantis draws as a real orbiter, not a fallback
//! sphere". End-to-end mesh chain for the staged SSV addon:
//!   1. build Addon/ext/SSV_Atlantis.so, spawn `Atlantis` through the
//!      production AddonRegistry (same grounded drive as ssv_in_game.rs:
//!      cfg seam + STS-61G scenario block), read the addon's own
//!      `AddMesh` keys back through the shim's OPTIONAL exports — the
//!      hull key `SSV\OV\OV` must be among them (a real requested mesh,
//!      not the fallback path);
//!   2. host-side, every reported key must resolve + parse through
//!      `renderer::host_meshes` (the msh parser path) to real geometry;
//!   3. GPU leg (llvmpipe like T66): the hull mesh draws real triangle
//!      coverage vs the EMPTY-SPACE baseline — silhouette pixels > 1 % of
//!      the frame AND > 10 distinct quantized colours (a tinted sphere
//!      cannot produce both).
//!
//! Capability gates identical to ssv_in_game.rs / t66_addon_meshes.rs:
//! unix + C++ compiler + SSV tree, else honest SKIP.

use obcore::{Mat3, Vec3};
use renderer::{host_meshes, save_png, Renderer};
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Same capability gate as ssv_in_game.rs::prepared_ssv_addon.
fn prepared_ssv_addon() -> Option<PathBuf> {
    if !cfg!(unix) {
        eprintln!("SKIP: SSV addon build path is unix-only");
        return None;
    }
    let raw = std::env::var("SSV_SRC")
        .unwrap_or_else(|_| "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/SSVlib".into());
    let p = PathBuf::from(raw);
    let modules = if p.file_name().is_some_and(|n| n == "SSVlib") {
        p.parent().map(|x| x.to_path_buf()).unwrap_or(p)
    } else {
        p
    };
    if !modules.is_dir() {
        eprintln!("SKIP: SSV tree not reachable ({})", modules.display());
        return None;
    }
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if Command::new(&cxx).arg("--version").output().is_err() {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the SSV addon build");
        return None;
    }
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/build_ssv_addon.sh"))
        .env("CXX", &cxx)
        .output()
        .expect("run scripts/build_ssv_addon.sh");
    if out.status.code() == Some(2) {
        eprintln!(
            "SKIP: build_ssv_addon.sh capability gate: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return None;
    }
    assert!(
        out.status.success(),
        "SSV addon build failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let so = repo_root().join("Addon/ext/SSV_Atlantis.so");
    so.exists().then_some(so)
}

/// T66 silhouette rule: pixels differing (sum-abs > 12) from the empty frame.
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

/// Quantized distinct colours (`shift` bits per channel) among `sel`-flagged px.
fn distinct_q(img: &[u8], sel: &[bool], shift: u8) -> usize {
    img.chunks_exact(4)
        .enumerate()
        .filter(|(i, _)| sel[*i])
        .map(|(_, p)| [p[0] >> shift, p[1] >> shift, p[2] >> shift])
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

#[test]
fn t79_ssv_atlantis_draws_real_meshes() {
    let Some(so) = prepared_ssv_addon() else {
        return;
    };

    // ---- (1) spawn through the production registry (grounded drive) ----
    let dir = std::env::temp_dir().join(format!("orbiter-t79-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&so, dir.join("SSV_Atlantis.so")).unwrap();
    // classic CWD-relative data (same staging as ssv_in_game.rs)
    let ssv_root = repo_root().join("SSV");
    for (src, lit) in [
        ("Config/SSV_RunwayDB.csv", "Config\\SSV_RunwayDB.csv"),
        ("Missions/SSV/STS-61G.json", "Missions\\SSV\\STS-61G.json"),
    ] {
        std::fs::copy(ssv_root.join(src), dir.join(lit)).expect("stage classic-relative data");
    }
    std::env::set_current_dir(&dir).expect("chdir to scan dir (classic CWD)");
    let vessel_cfg = dir.join("Atlantis.cfg");
    std::fs::write(
        &vessel_cfg,
        "EIUDataRecorder TRUE\nRHCRate 0.25\nBrakeRate 1.5\nAlarm1x TRUE\n",
    )
    .unwrap();
    std::env::set_var("ORBITER_VESSEL_CFG", &vessel_cfg);
    std::env::set_var(
        "ORBITER_VESSEL_STATE",
        repo_root().join("crates/orbitersdk_shim/tests/fixtures/ssv_sts61g_atlantis_vessel.scn"),
    );

    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
    let _ = reg.take_log();
    let v = reg.spawn("Atlantis", 52000.0).expect("Atlantis spawn");
    for i in 0..50 {
        reg.pre_step(&v, i as f64 * 0.1, 0.1, 0, 59000.0);
        reg.post_step(&v, i as f64 * 0.1, 0.1);
    }
    std::env::remove_var("ORBITER_VESSEL_CFG");
    std::env::remove_var("ORBITER_VESSEL_STATE");

    // mesh readback through the OPTIONAL exports: real requested keys,
    // hull present, nothing resolved to a fallback/synthetic name.
    let keys = reg.mesh_names(&v);
    eprintln!("T79 Atlantis: addon AddMesh keys = {} names", keys.len());
    assert!(!keys.is_empty(), "Atlantis attached NO meshes");
    assert!(
        keys.iter().any(|k| k.eq_ignore_ascii_case("SSV\\OV\\OV")),
        "hull mesh key SSV\\OV\\OV missing from {keys:?}"
    );

    // ---- (2) host-side: keys resolve + parse through the msh parser ----
    // One honest, pinned exception: PanelA15 is TRUNCATED in the vendor
    // tree (declares `TEXTURES 4`, the file ends after 2 names + EOF —
    // measured, only such file in all of SSV/Meshes). That parse reject is
    // a vendor-file finding, not a parser bug; everything else must parse.
    const VENDOR_TRUNCATED: [&str; 1] = ["SSV\\OV\\PanelA15"];
    let mut hull: Option<msh::Mesh> = None;
    for k in &keys {
        match host_meshes::resolve_mesh(k) {
            Some(m) => {
                assert!(
                    m.groups.iter().any(|g| !g.indices.is_empty()),
                    "mesh {k:?} parsed with zero triangles"
                );
                if k.eq_ignore_ascii_case("SSV\\OV\\OV") {
                    hull = Some(m);
                }
            }
            None => assert!(
                VENDOR_TRUNCATED.iter().any(|t| t.eq_ignore_ascii_case(k)),
                "requested mesh {k:?} does not resolve/parse host-side"
            ),
        }
    }
    let hull = hull.expect("hull mesh parsed");

    // ---- (3) GPU draw leg: hull silhouette vs empty baseline ----
    let mut r = match Renderer::headless(640, 480) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    eprintln!("adapter: {}", r.adapter_name());
    let radius = renderer::mesh_radius(&hull);
    let buckets = host_meshes::bucket_mesh(&hull);
    assert!(
        buckets.len() > 1,
        "hull bucketed into {} part(s)",
        buckets.len()
    );
    let parts: Vec<(renderer::GpuMesh, [f32; 4])> = buckets
        .iter()
        .map(|b| {
            (
                r.upload_mesh(&host_meshes::bucket_mesh_slice(&hull, &b.groups)),
                b.albedo,
            )
        })
        .collect();
    // T25/T66 anchor precedent: model at origin, camera ~2.2 radii out.
    const W: u32 = 640;
    const H: u32 = 480;
    let dist = 2.2 * radius;
    let scale = 1.0 / dist;
    let eye = Vec3::new(1.0, 0.55, 1.4).normalized() * dist;
    let ldir = eye.normalized();
    let items: Vec<renderer::DrawItem> = parts
        .iter()
        .map(|(mesh, albedo)| renderer::DrawItem {
            mesh,
            transform: renderer::ModelTransform::scaled(Mat3::IDENTITY, Vec3::ZERO, scale),
            albedo: *albedo,
            textures: None,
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
    let baseline = r.render_items(&[], [0.0f32; 4]);
    let img = r.render_items(&items, [0.0f32; 4]);
    let sel = silhouette(&baseline, &img);
    let px = sel.iter().filter(|b| **b).count();
    let colors = distinct_q(&img, &sel, 3);
    eprintln!(
        "T79 Atlantis hull: parts={} radius={radius:.1} m silhouette_px={px} distinct>>3={colors}",
        parts.len()
    );
    // Real geometry, not a fallback sphere: non-trivial silhouette (> 1 % of
    // frame) AND > 10 distinct quantized colours (a tinted sphere has few).
    assert!(
        px > (W * H / 100) as usize,
        "Atlantis hull silhouette {px} px too small (frame {})",
        W * H
    );
    assert!(
        colors > 10,
        "Atlantis hull shows only {colors} distinct colours — looks like a \
         tinted sphere, not multi-material real geometry"
    );
    let out = repo_root().join("shots/t79_atlantis_hull.png");
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).ok();
    }
    save_png(&out, W, H, &img).expect("save shot png");
    eprintln!("T79 Atlantis: wrote {}", out.display());
    drop(v);
    std::fs::remove_dir_all(&dir).ok();
}
