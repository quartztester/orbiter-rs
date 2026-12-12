// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T58 (issue #12) v1 surface tests: vec operators, camera closures,
//! coroutine scheduler, version constants, read-only freeze — each with its
//! sandbox check. Fixtures live in tests/fixtures (paths via
//! CARGO_MANIFEST_DIR).

use script::{CameraHooks, ScriptHost};
use std::path::PathBuf;
use std::rc::Rc;

fn run_fixture(name: &str, ticks: usize, dt: f64) -> ScriptHost {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let src = std::fs::read_to_string(&p).expect("fixture missing");
    let host = ScriptHost::new();
    host.load_script(p.to_str().unwrap(), &src)
        .expect("fixture must load");
    host.run(ticks, dt).expect("fixture must run");
    host
}

// (V1-1) vec operator overloads via shared-metatable; .x/.y/.z raw fields
// (v0 contract) keep working on host-provided vectors too.
#[test]
fn v1_vec_operators_keep_fields() {
    let host = run_fixture("v1_vec.lua", 0, 0.0);
    assert_eq!(
        host.log_lines(),
        vec![
            "add 11 22 33",
            "sub 9 18 27",
            "mul 2 4 6 5.0 10.0 15.0",
            "unm -1 -2 -3",
            "tostring vec(1, 2, 3)",
            "vec*vec false true",
            "fields number number number",
            "hostvec number number",
        ]
    );
}

// (V1-2) camera: headless defaults exist (no nils), set_pos/track echo to
// the host for a later windowed embedder; nil clears tracking; bad args
// reject cleanly.
#[test]
fn v1_camera_headless_defaults_and_echo() {
    let host = run_fixture("v1_camera.lua", 0, 0.0);
    assert_eq!(
        host.log_lines(),
        vec![
            "mode headless",
            "pos 0.0 0.0 0.0",
            "echo 7.0 8.0 9.0",
            "tracked",
            "track bad arg -> false",
        ]
    );
    assert_eq!(host.camera_mode(), "headless");
    assert_eq!(host.camera_pos().x, 7.0);
    assert_eq!(host.camera_track().as_deref(), Some("CAM1"));
    // track(nil) clears
    host.load_script("clear.lua", "obiter.camera.track(nil)")
        .expect("clear");
    assert_eq!(host.camera_track(), None);
    // sandbox probe: stdlib stays closed even after camera use
    host.load_script("probe.lua", "obiter.log(type(os) .. ',' .. type(io))")
        .expect("probe");
    assert_eq!(host.log_lines().last().map(String::as_str), Some("nil,nil"));
}

// (V1-3) embedder wiring is optional but works: hooks override mode/pos.
#[test]
fn v1_camera_hooks_override_when_wired() {
    let host = ScriptHost::new();
    host.set_camera_hooks(CameraHooks {
        mode: Rc::new(|| "orbit".to_string()),
        pos: Rc::new(|| obcore::Vec3::new(1.0, 2.0, 3.0)),
    });
    host.load_script(
        "cam.lua",
        "obiter.log(obiter.camera.mode() .. ' ' .. obiter.camera.pos().y)",
    )
    .expect("load");
    assert_eq!(host.log_lines(), vec!["orbit 2.0"]);
}

// (V1-4) coroutine scheduler: two tasks interleave in a fixed order
// (earliest wake, registration-order tie-break). Run twice → identical:
// the scheduler is a pure function of the MJD clock, no wall clock anywhere.
#[test]
fn v1_coroutine_tasks_interleave_deterministically() {
    let a = run_fixture("v1_tasks.lua", 3, 1.0);
    let want = vec![
        "A1".to_string(),
        "registered".to_string(),
        "A2".to_string(),
        "B1".to_string(),
        "A3".to_string(),
    ];
    assert_eq!(a.log_lines(), want);
    let b = run_fixture("v1_tasks.lua", 3, 1.0);
    assert_eq!(
        a.log_lines(),
        b.log_lines(),
        "scheduler must be deterministic"
    );
}

// (V1-5) sleep_until absolute target; scheduler stays frozen during warp and
// catches up on the next step.
#[test]
fn v1_sleep_until_wakes_on_step_not_warp() {
    let host = run_fixture("v1_sleep_until.lua", 1, 1.0);
    assert_eq!(
        host.log_lines(),
        vec!["warped 52001.0000", "woke 52001.0000"]
    );
}

// (V1-6) task bodies are validated: past sleep_until, bare yield and
// sleep-outside-a-task are clean errors, never panics.
#[test]
fn v1_task_misuse_is_clean_error() {
    let h = ScriptHost::new();
    let e = h
        .load_script("t.lua", "obiter.task(function() obiter.sleep_until(1) end)")
        .expect_err("past target");
    assert!(e.to_string().contains("sleep_until"), "{e}");
    let e = h
        .load_script("t.lua", "obiter.task(function() coroutine.yield() end)")
        .expect_err("bare yield");
    assert!(e.to_string().contains("sleep"), "{e}");
    let e = h
        .load_script("t.lua", "obiter.sleep(1)")
        .expect_err("yield outside coroutine");
    assert!(e.to_string().contains("yield"), "{e}");
}

// (V1-7) an error inside a task body surfaces from step as `task #N`.
#[test]
fn v1_task_error_propagates_from_step() {
    let host = run_fixture("v1_task_error.lua", 0, 0.0);
    let e = host.run(1, 1.0).expect_err("task error must surface");
    assert!(e.to_string().contains("task #0"), "{e}");
    assert!(e.to_string().contains("task boom"), "{e}");
}

// (V1-8) version constants (real _VERSION passthrough) + freeze: every
// assignment to obiter/camera is rejected 'read-only', metatable hidden.
#[test]
fn v1_lua_version_reported_and_tables_frozen() {
    let host = run_fixture("v1_version_freeze.lua", 0, 0.0);
    assert_eq!(
        host.log_lines(),
        vec![
            "ver Lua 5.4 504",
            "pkg string",
            "false true false true false true",
            "still Lua 5.4",
            "mt hidden false",
        ]
    );
}

// (V1-9) the v1 surfaces must not re-open stdlib: os/io/load/require (and
// loadfile/dofile/debug/package) are STILL nil, pure subset intact.
#[test]
fn v1_surfaces_do_not_reopen_sandbox() {
    let host = run_fixture("v1_sandbox.lua", 0, 0.0);
    assert_eq!(
        host.log_lines(),
        vec!["nil,nil,nil,nil,nil,nil,nil,nil,table,table,table,table,true,true,true,true,true"]
    );
}
