// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T26 script-host integration tests: headless Lua (mlua vendored lua54),
//! no GPU, all fixtures vendored in-repo (paths via CARGO_MANIFEST_DIR —
//! never hardcoded /tmp).

use script::ScriptHost;
use std::path::PathBuf;

fn fixture(name: &str) -> (String, String) {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    (
        p.to_str().unwrap().to_string(),
        std::fs::read_to_string(&p).expect("fixture missing"),
    )
}

/// Load + run a fixture, return (host, log lines).
fn run_fixture(name: &str, ticks: usize, dt: f64) -> ScriptHost {
    let (path, src) = fixture(name);
    let host = ScriptHost::new();
    host.load_script(&path, &src).expect("fixture must load");
    host.run(ticks, dt).expect("fixture must run");
    host
}

// (1) setup chunk runs before ticks; tick(dt) fires once per frame, in order.
#[test]
fn setup_and_tick_run_in_order() {
    let host = run_fixture("order.lua", 3, 0.5);
    assert_eq!(
        host.log_lines(),
        vec!["setup", "tick 0.5", "tick 0.5", "tick 0.5"]
    );
}

// (2) spawn(inline scn text) -> vessel state advances under gravity: a
// 300 km Earth orbit moves ~ orbital-velocity * t while speed stays
// (near-)constant — only gravity changed the state.
#[test]
fn spawn_inline_scn_advances_under_gravity() {
    let host = run_fixture("spawn.lua", 0, 0.0);
    assert_eq!(host.log_lines(), vec!["spawned 1 LUA1"]);
    let (name, start) = host.vessel_states().remove(0);
    assert_eq!(name, "LUA1");
    assert!(
        (start.speed() - 7725.0).abs() < 60.0,
        "circular orbit speed off: {}",
        start.speed()
    );
    host.run(10, 60.0).expect("steps");
    let (_, end) = host.vessel_states().remove(0);
    let moved = (end.pos - start.pos).length_sqr().sqrt();
    assert!(moved > 4.0e5, "vessel did not move: {moved} m");
    assert!(
        (end.speed() - start.speed()).abs() < 2.0,
        "gravity must bend, not dump: {} -> {}",
        start.speed(),
        end.speed()
    );
}

// (3) burn(F, dur): one dt=1 s step of a 1e4 N inertial burn on the default
// 1e4 kg vessel changes v along F by F/m*dt = 1.0 m/s within 1e-6.
#[test]
fn burn_changes_velocity_by_f_over_m_dt() {
    let host = run_fixture("burn.lua", 1, 1.0);
    assert_eq!(host.log_lines(), vec!["queued BURN1"]);
    let (_, end) = host.vessel_states().into_iter().next().expect("vessel");
    // start was an equatorial circular orbit (vz = 0); RK4 thrust + gravity
    // at 1e14 m (g ~ 1.3e-8) leaves the dv_z error far below the 1e-6 gate.
    assert!(
        (end.vel.z - 1.0).abs() < 1e-6,
        "dv_z = {} (want 1.0 +/- 1e-6)",
        end.vel.z
    );
}

// (4) set_mjd/get_mjd roundtrip; warp(secs) advances the clock by secs.
#[test]
fn mjd_roundtrip_and_warp() {
    let host = run_fixture("mjd.lua", 0, 0.0);
    assert_eq!(host.log_lines(), vec!["get1 52000.5", "get2 52001.5"]);
    assert_eq!(host.mjd().0, 52001.5);
}

// (5) bad scripts produce Err(ScriptError), never a panic.
#[test]
fn bad_script_is_clean_error_not_panic() {
    let (path, src) = fixture("bad_syntax.lua");
    let host = ScriptHost::new();
    let e = host.load_script(&path, &src).expect_err("syntax error");
    assert!(e.to_string().contains("bad_syntax.lua"), "{e}");
    // runtime error mid-chunk: also a clean Err
    let e2 = host
        .load_script("runtime.lua", r#"error("boom")"#)
        .expect_err("runtime error");
    assert!(e2.to_string().contains("boom"), "{e2}");
    // the interpreter survives: a good chunk still runs afterwards
    host.load_script("ok.lua", r#"obiter.log("alive")"#)
        .unwrap();
    assert_eq!(host.log_lines(), vec!["alive"]);
}

// (6) sandbox: os/io/require/load/dofile/debug/package are all nil in the
// host environment (os.execute / io.open therefore unreachable).
#[test]
fn sandbox_strips_dangerous_globals() {
    let host = run_fixture("sandbox.lua", 0, 0.0);
    assert_eq!(host.log_lines(), vec!["nil,nil,nil,nil,nil,nil,nil,nil"]);
}
