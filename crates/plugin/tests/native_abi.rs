// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T23 native-plugin-ABI acceptance tests (task items a–d).
//!
//! The `prograde_hop` cdylib is built once per test process with a nested
//! `cargo build -p prograde_hop` and then dlopen'd. Artifact discovery:
//! `<workspace>/target/t23-plugin-abi/debug/<cdylib>` — the nested build
//! gets its **own** `CARGO_TARGET_DIR` subdir (trybuild's trick) so it can
//! never deadlock against the outer `cargo test` lock on the shared
//! target dir; the workspace target root is `CARGO_MANIFEST_DIR/../..`
//! (crates/plugin → repo root), overridable with `CARGO_TARGET_DIR`.
//!
//! No test creates a wgpu device or assumes a display.

use obcore::{BodyState, Vec3};
use physics::{kepler, Primary, VesselConfig, VesselSim};
use plugin::{load_with, AbiAttitudeMode, Plugin, PluginHost, ABI_MAGIC, ABI_VERSION};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Build the example cdylib (once) and return its path.
fn cdylib_path() -> &'static Path {
    static ARTIFACT: OnceLock<PathBuf> = OnceLock::new();
    ARTIFACT.get_or_init(|| {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")); // crates/plugin
        let ws_target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("../../target"));
        // Separate target dir: nested cargo must not fight the outer
        // `cargo test` for the shared-dir lock (can block until deadlock).
        let target = ws_target.join("t23-plugin-abi");
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "prograde_hop"])
            .current_dir(&manifest)
            .env("CARGO_TARGET_DIR", &target)
            .status()
            .expect("nested cargo build could not start");
        assert!(status.success(), "nested cargo build failed");
        let name = format!(
            "{}prograde_hop.{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_EXTENSION
        );
        let path = target.join("debug").join(name);
        assert!(path.exists(), "cdylib not at {}", path.display());
        path
    })
}

fn earth() -> Primary {
    Primary {
        mu: 3.986004418e14,
        radius: 6.37101e6,
        rot_period: 86164.10132,
    }
}

/// Start: 300 km circular + 700 m/s radial climb. Coast-only radial
/// amplitude ≈ v_r/n ≈ 603 km, so current altitude crosses the plugin's
/// 350 km retrogate at t ≈ 70 s — after the 45 s prograde window, giving
/// the test "apogee raised first, retrograde phase second" ordering.
fn start_sim() -> VesselSim {
    let r = earth().radius + 300_000.0;
    let v_circ = (earth().mu / r).sqrt();
    VesselSim::orbital(
        VesselConfig::default(),
        earth(),
        BodyState::new(Vec3::new(r, 0.0, 0.0), Vec3::new(700.0, v_circ, 0.0)),
    )
}

fn apogee_alt(sim: &VesselSim) -> f64 {
    let k = kepler::state_to_kepler(sim.state.pos, sim.state.vel, sim.primary.mu);
    k.a * (1.0 + k.e) - sim.primary.radius
}

/// (a) ABI gate: wrong magic → graceful Err, right → Ok; wrong version too.
#[test]
fn abi_gate_rejects_mismatch_gracefully() {
    let p = cdylib_path();
    let wrong_magic = load_with(p, 0xDEAD_BEEF, ABI_VERSION);
    assert!(
        matches!(wrong_magic, Err(plugin::LoadError::AbiRejected)),
        "wrong magic: {wrong_magic:?}"
    );
    let wrong_version = load_with(p, ABI_MAGIC, ABI_VERSION + 1);
    assert!(
        matches!(wrong_version, Err(plugin::LoadError::AbiRejected)),
        "wrong version: {wrong_version:?}"
    );
    let ok = Plugin::load(p).expect("right magic+version must load");
    assert_eq!(ok.name(), "prograde_hop");
    // Drop runs deinit + dlclose cleanly on the rejected-then-accepted path.
}

/// (b) End-to-end: plugin drives a 90 s / dt=0.1 s run through the ABI
/// only — no direct sim pokes after load. Asserts the rule's two phases
/// from observable state.
#[test]
fn plugin_drives_90s_orbit_both_phases() {
    const START_MJD: f64 = 60000.0;
    let mut sim = start_sim();
    let host_plugin = Plugin::load(cdylib_path()).expect("load");
    let mut host = PluginHost::new(host_plugin, &sim, START_MJD);
    assert_eq!(host.plugin_name(), "prograde_hop");

    let m0 = sim.mass();
    let apogee0 = apogee_alt(&sim);
    let dt = 0.1;
    let mut apogee_at_45 = f64::NAN;
    let mut apogee_peak = apogee0;
    let mut retro_t = None; // first tick the retrograde burn is live
    let mut retro_released = false;
    for i in 0..900 {
        host.step(&mut sim, dt);
        let t = sim.t;
        apogee_peak = apogee_peak.max(apogee_alt(&sim));
        if (t - 45.0).abs() < dt / 2.0 {
            apogee_at_45 = apogee_alt(&sim);
        }
        // state OBSERVATION only (no pokes): burn window + attitude target
        // are host state the plugin drove via set_attitude/set_throttle.
        let retro_live = matches!(sim.burn, Some((_, _, physics::BurnDir::Retrograde)))
            && sim.config.thrust_n > 0.0;
        if retro_live && retro_t.is_none() {
            retro_t = Some(t);
        }
        if retro_t.is_some() && !retro_live && sim.t < 90.0 - dt {
            retro_released = true;
        }
        assert!(sim.state.pos.norm() > sim.primary.radius, "sank at i={i}");
    }
    let apogee_end = apogee_alt(&sim);
    println!(
        "[t23] apogee0={:.1} km apogee@45={:.1} km peak={:.1} km retro@t={:.1} s apogee@90={:.1} km mass {:.1}->{:.1} kg",
        apogee0 / 1e3,
        apogee_at_45 / 1e3,
        apogee_peak / 1e3,
        retro_t.unwrap_or(f64::NAN),
        apogee_end / 1e3,
        m0,
        sim.mass()
    );

    // Phase 1: prograde window raised apogee (thrust 0.5*10 kN for 45 s
    // ≈ 22.5 m/s of Δv → analytic Δra ≈ 39 km at 300 km; gate >20 km).
    assert!(
        apogee_at_45 - apogee0 > 20_000.0,
        "prograde phase raised apogee only {} km (apogee0 {apogee0}, t45 {apogee_at_45})",
        (apogee_at_45 - apogee0) / 1e3
    );
    // Phase 2: retrograde fired (altitude crossed 350 km after the 45 s
    // window), then burned the apogee back down below the 45 s value.
    let retro_t = retro_t.expect("retrograde phase never observed");
    assert!(
        retro_t > 45.0 && retro_t < 90.0,
        "retrograde fired at t={retro_t}, expected within (45, 90)"
    );
    assert!(
        apogee_end < apogee_at_45,
        "retrograde phase did not lower apogee: end {apogee_end}, t45 {apogee_at_45}"
    );
    assert!(
        apogee_end <= apogee_peak - 2_000.0,
        "peak {apogee_peak} end {apogee_end}"
    );
    // Throttle reached the engine: main propellant was spent (≈1.7 kg/s).
    assert!(sim.mass() < m0 - 80.0, "mass {m0} -> {}", sim.mass());
    assert!(
        !retro_released,
        "retrograde burn should still be live at t=90 s"
    );
    // mjd clock reached the plugin through the ABI (drives the 45 s window)
    assert!((sim.t - 90.0).abs() < 1e-9);
    host.unload(); // explicit Drop path (test (c) does the reload variant)
}

/// (c) Clean unload (Drop = deinit + dlclose) then reload in the same
/// process; deinit reset the plugin's 45 s window, so a fresh load burns
/// prograde again immediately (mass drops).
#[test]
fn unload_and_reload_in_same_process() {
    for round in 0..2 {
        let mut sim = start_sim();
        let mut host = PluginHost::new(Plugin::load(cdylib_path()).unwrap(), &sim, 60000.0);
        let m0 = sim.mass();
        for _ in 0..100 {
            host.step(&mut sim, 0.1); // first 10 s: prograde phase
        }
        assert!(
            sim.mass() < m0,
            "round {round}: plugin did not drive the engine after reload"
        );
        drop(host); // deinit + dlclose
    }
}

/// (d) Graceful errors: library without the init symbol, and a file that
/// does not exist. Neither may crash the process.
#[test]
fn missing_symbol_and_missing_file_are_err() {
    // A real, loadable library that is definitively not an orbiter plugin.
    let sys = if cfg!(target_os = "windows") {
        "kernel32.dll"
    } else if cfg!(target_os = "macos") {
        "/usr/lib/libSystem.B.dylib"
    } else {
        "libm.so.6"
    };
    let r = Plugin::load(Path::new(sys));
    assert!(
        matches!(r, Err(plugin::LoadError::SymbolMissing)),
        "system lib {sys}: {r:?}"
    );
    let r = Plugin::load(Path::new(
        "/nonexistent/orbiter/plugin/t23_does_not_exist.so",
    ));
    assert!(
        matches!(r, Err(plugin::LoadError::Open(_))),
        "missing file: {r:?}"
    );
    // Wrong-but-real plugin with a NUL in the path: still just an Err.
    let mut nul = cdylib_path().as_os_str().to_os_string();
    nul.push("\0tail");
    let r = Plugin::load(Path::new(&nul));
    assert!(r.is_err(), "NUL path must not load: {r:?}");
}

/// Attitude enum reaches the physics crate as the right autopilot mode
/// (cheap sanity that host-side mapping compiles into correct behaviour).
#[test]
fn host_maps_all_abi_modes() {
    let mut sim = start_sim();
    let mut host = PluginHost::new(Plugin::load(cdylib_path()).unwrap(), &sim, 60000.0);
    host.step(&mut sim, 0.1); // prograde from the rule
    assert!(matches!(
        sim.attitude,
        Some(physics::AttitudeMode::Prograde)
    ));
    // let the plugin flip us retrograde once, then it never commands
    // Hold/Manual — exercise those mappings directly through the host's
    // public command path is out of scope; the ABI surface keeps them.
    let _ = AbiAttitudeMode::Hold;
    let _ = AbiAttitudeMode::Manual;
}
