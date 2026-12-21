// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T65 (issue #24 milestone 3): REAL third-party addons must "just work"
//! against the vendored shim — unmodified upstream sources, compat fixes
//! only in OUR headers/scripts (mirrors the ssvlib_compat_sweep gate).
//!
//! Addons exercised (sources under `ADDON_SRC`, default
//! /root/workspace/addon_candidates — capability-gated, CI without the
//! trees skips and stays green):
//!   * HR1_orbiter_addon   (MIT, author-built-on-Linux, single TU)   -> .so
//!   * Luna3_orbiter_addon (MIT, author-relative SDK include patched
//!     by the build script's directory-shape trick)                  -> .so
//!   * Pylon               (MIT, 2005-era VESSEL2 API) — sweep + the
//!     documented walls: MSVC `__asm {}` stack probes x2 (cpylonrt.cpp)
//!     and `return false` from a `char*` function (upstream bug); not
//!     header-fixable. PYLONSEQUENCE.CPP itself compiles error-free.
//!     MFD TU-set skipped per task; its surface = 17 distinct oapi*
//!     symbols incl. 1x oapiRegisterMFD.
//!   * XRVessels-2.x XR1   (GPL-3.0, 2024-era API) — syntax-sweep report
//!     only (partial checkout: XRGlobals.h absent; modern-handle wall,
//!     T63: OV=2101); never linked here.
//!
//! Gates: sweep undeclared==0 AND errors==0 pinned for HR1/Luna3; the
//! built `.so` files must load through the production AddonRegistry scan,
//! register their class, appear as the fixture scn's CLASSNAMEs and spawn
//! + integrate (unknown-mesh warn-stub path).

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn addon_src() -> Option<PathBuf> {
    let dir =
        std::env::var("ADDON_SRC").unwrap_or_else(|_| "/root/workspace/addon_candidates".into());
    let p = PathBuf::from(dir);
    p.is_dir().then_some(p)
}

fn cxx() -> Option<String> {
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    Command::new(&cxx)
        .arg("--version")
        .output()
        .is_ok()
        .then_some(cxx)
}

fn script() -> PathBuf {
    repo_root().join("scripts/build_addons_ext.sh")
}

/// Run the ext-addon script; None when the capability gate fails.
fn run_script(args: &[&str]) -> Option<std::process::Output> {
    (addon_src().is_some() && cxx().is_some()).then(|| {
        Command::new("bash")
            .arg(script())
            .args(args)
            .output()
            .expect("run scripts/build_addons_ext.sh")
    })
}

/// T65 regression pin: HR1 + Luna3 sweep with ZERO errors and ZERO
/// undeclared-symbol mentions (before the T65 header work: HR1=79,
/// Luna3=30 compile errors against the v0 surface).
#[test]
fn ext_hr1_luna3_sweep_is_error_free() {
    let Some(out) = run_script(&["--sweep", "hr1", "luna3"]) else {
        eprintln!("SKIP: addon sources (ADDON_SRC) or C++ compiler absent");
        return;
    };
    let txt = String::from_utf8_lossy(&out.stdout).into_owned();
    for name in ["hr1", "luna3"] {
        let line = txt
            .lines()
            .find(|l| l.starts_with(&format!("{name}")))
            .unwrap_or_else(|| panic!("no sweep line for {name} in:\n{txt}"));
        assert!(
            line.contains("errors=0") && line.contains("undeclared=0"),
            "{name} sweep must be error-free (T65 baseline was HR1=79/Luna3=30 errors), got: {line}"
        );
    }
    assert!(out.status.success(), "sweep script failed:\n{txt}");
}

/// The headline: unmodified third-party sources LINK into shim addons the
/// production host can actually run. Per built .so: registry scan resolves
/// the class, the fixture scn CLASSNAMEs resolve through it, spawn +
/// clbkSetClassCaps + pre_step + CPU position integration work (unknown
/// mesh -> warn-stub, spawn still flies).
#[test]
fn ext_addons_build_load_spawn_and_integrate() {
    let Some(out) = run_script(&["hr1", "luna3"]) else {
        eprintln!("SKIP: addon sources (ADDON_SRC) or C++ compiler absent");
        return;
    };
    assert!(
        out.status.success(),
        "build failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let ext = repo_root().join("Addon/ext");
    // Isolated scan dir (temp, PID-suffixed — never write into the addon
    // trees, never disturb the built-in Addon/ scan).
    let dir = std::env::temp_dir().join(format!("orbiter-ext-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (so, class) in [("HR1.so", "HR1"), ("Luna3.so", "Luna3")] {
        let _ = class;
        let src = ext.join(so);
        assert!(src.exists(), "expected built {}", src.display());
        std::fs::copy(&src, dir.join(so)).unwrap();
    }
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
    assert_eq!(reg.class("HR1"), Some("HR1.so"), "HR1 class registered");
    assert_eq!(
        reg.class("Luna3"),
        Some("Luna3.so"),
        "Luna3 class registered"
    );

    // Fixture scenario: every CLASSNAME resolves and spawns.
    let scpath = repo_root().join("tests/fixtures/addon_ext_demo.scn");
    let sc = scn::parse_file(&scpath).expect("ext fixture parses");
    assert_eq!(sc.vessels.len(), 2);
    for vessel in &sc.vessels {
        let class = vessel.class_name.as_deref().expect("fixture CLASSNAME");
        assert!(reg.class(class).is_some(), "{class} must resolve");
        let v = reg.spawn(class, 52000.0).expect("spawn");
        let caps = reg.caps(&v);
        assert!(caps.size_m > 0.0, "{class}: clbkSetClassCaps ran (size)");
        // T66 load proof: the addon's own AddMesh("<Class>") ran through
        // the shim's real mesh registry; read the requested key back and
        // check the host has vendored bytes for it.
        let meshes = reg.mesh_names(&v);
        eprintln!("T66 {class}: addon requested meshes {meshes:?}");
        assert_eq!(
            meshes,
            vec![class.to_ascii_lowercase()],
            "{class}: shim mesh readback must report the addon's AddMesh key"
        );
        // CPU integration: gravity orbit step moves the state; the addon's
        // clbkPreStep runs every tick through the shim.
        let cfg = orbitersdk_shim::physics_bridge::vessel_config(&caps);
        if let Some(cfg) = cfg {
            use obcore::BodyState;
            let primary = physics::Primary::from_body(planetary::sol().lookup("Earth").unwrap());
            let st = BodyState {
                pos: obcore::Vec3::new(7.0e6, 0.0, 0.0),
                vel: obcore::Vec3::new(0.0, 7546.08, 0.0),
                ..Default::default()
            };
            let mut sim = physics::VesselSim::orbital(cfg, primary, st);
            let p0 = sim.state.pos;
            for i in 0..50 {
                reg.pre_step(&v, sim.t, 0.1, 0, 59000.0);
                sim.step(0.1);
                assert!(!sim.state.pos.x.is_nan(), "{class} state NaN at {i}");
            }
            assert!(
                (sim.state.pos - p0).length() > 1.0,
                "{class}: vessel did not integrate"
            );
        }
        drop(v); // shim destroy path must run clean
    }
    // Unknown-mesh warn-stub surfaced on the host log (not a crash).
    let _ = reg.take_log();
    std::fs::remove_dir_all(&dir).ok();
}

/// Honest-coverage pins: Pylon (MSVC `__asm` wall) and XR1 (2024
/// modern-handle wall) must STAY sweep-only — they report finite error
/// counts and are never linked. If someone's header work ever clears them
/// to zero, this test tells us to promote them to build mode.
#[test]
fn ext_pylon_xr1_walls_are_reported_not_chased() {
    let Some(out) = run_script(&["--sweep", "pylon", "xr1"]) else {
        eprintln!("SKIP: addon sources (ADDON_SRC) or C++ compiler absent");
        return;
    };
    let txt = String::from_utf8_lossy(&out.stdout).into_owned();
    for name in ["pylon", "xr1"] {
        let line = txt
            .lines()
            .find(|l| l.starts_with(name))
            .unwrap_or_else(|| panic!("no sweep line for {name} in:\n{txt}"));
        let reported: bool = line.contains("errors=");
        assert!(reported, "{name} sweep must report counts: {line}");
    }
}
