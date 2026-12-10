// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Integration tests: drive the built `orbiter-cli` binary end-to-end.

use std::path::PathBuf;
use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_orbiter-cli"))
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn run(args: &[&str]) -> (i32, String, String) {
    let out = cli().args(args).output().expect("binary did not run");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn info_solar_system_ok() {
    let (code, stdout, stderr) = run(&["info", &fixture("solar_system.scn").to_str().unwrap()]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("GL-01S"), "vessel name missing in:\n{stdout}");
    assert!(stdout.contains("MJD 57492"), "date missing in:\n{stdout}");
}

#[test]
fn simulate_solar_system_ok() {
    let scn = fixture("solar_system.scn");
    let (code, stdout, stderr) = run(&[
        "simulate",
        scn.to_str().unwrap(),
        "--dt",
        "100",
        "--steps",
        "10",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("MJD"), "no MJD in:\n{stdout}");
    assert!(stdout.contains("VESSEL GL-01S"), "no vessel row in:\n{stdout}");
    // Landed vessels must be surface-fixed, never free-fallen (M3 does ground).
    assert!(
        stdout.contains("surface-fixed"),
        "landed vessel was integrated, not surface-fixed:\n{stdout}"
    );
}

#[test]
fn simulate_orbit_vessel_stays_bounded() {
    // Real orbital state: LEO circular 6771 km, 90 s of RK4. Must move,
    // stay near the same radius, and never diverge.
    let scn_path = std::env::temp_dir().join("orbiter_rs_leo.scn");
    std::fs::write(
        &scn_path,
        "BEGIN_DESC\nleo\nEND_DESC\nBEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 57492.0\n\
         END_ENVIRONMENT\nBEGIN_FOCUS\n  Ship Leo\nEND_FOCUS\nBEGIN_VESSEL Leo\n  CLASSNAME DG-S\n\
         STATUS\n  {\n    BASE Earth\n    BASE_STATE\n    {\n      Pos 6771000.0 0.0 0.0\n      Vel 0.0 7673.0 0.0\n    }\n  }\n\
         END_VESSEL\n",
    )
    .unwrap();
    let (code, stdout, stderr) = run(&["simulate", scn_path.to_str().unwrap(), "--dt", "10", "--steps", "9"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    // Parse start/end |pos| from the two state lines.
    let radii: Vec<f64> = stdout
        .lines()
        .filter(|l| l.contains("pos = ("))
        .map(|l| {
            let nums: Vec<f64> = l
                .split('(').nth(1).unwrap()
                .split(')').next().unwrap()
                .split(',').map(|p| p.trim().parse().unwrap()).collect();
            (nums[0] * nums[0] + nums[1] * nums[1] + nums[2] * nums[2]).sqrt()
        })
        .collect();
    assert_eq!(radii.len(), 2, "expected start+end pos rows:\n{stdout}");
    assert!(radii[0] > 6.7e6 && radii[0] < 6.9e6, "start radius {}", radii[0]);
    assert!(
        ((radii[1] / radii[0]) - 1.0).abs() < 1e-3,
        "LEO radius drifted: start {} end {}",
        radii[0],
        radii[1]
    );
    assert!(stdout.contains("end"), "no end state:\n{stdout}");
    let _ = std::fs::remove_file(scn_path);
}

#[test]
fn bodies_lists_earth_and_luna() {
    let (code, stdout, stderr) = run(&["bodies"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Earth"), "no Earth in:\n{stdout}");
    assert!(stdout.contains("Luna"), "no Luna in:\n{stdout}");
}

#[test]
fn info_missing_file_fails() {
    let (code, _stdout, stderr) = run(&["info", "/nonexistent/path/absent.scn"]);
    assert_ne!(code, 0, "expected non-zero exit");
    assert!(stderr.contains("error"), "no error line in stderr:\n{stderr}");
}

#[test]
fn help_exits_zero() {
    let (code, stdout, _stderr) = run(&["help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("usage"), "no usage text in:\n{stdout}");
}

#[test]
fn render_msh_writes_textured_png() {
    let out = std::env::temp_dir().join("orbiter_cli_render_msh.png");
    let _ = std::fs::remove_file(&out);
    let (code, stdout, stderr) = run(&[
        "render-msh",
        &fixture("D3D9Sphere.msh").to_str().unwrap(),
        "--texture",
        &fixture("stripes.dds").to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    let bytes = std::fs::read(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    assert_eq!(code, 0, "exit nonzero. stderr: {stderr} stdout: {stdout}");
    assert!(stdout.contains("RENDERED"), "no result line: {stdout}");
    assert_eq!(
        &bytes[..8.min(bytes.len())],
        b"\x89PNG\r\n\x1a\n",
        "bad png magic ({} bytes)",
        bytes.len()
    );
}

#[test]
fn render_msh_requires_out() {
    let (code, _stdout, stderr) =
        run(&["render-msh", &fixture("D3D9Sphere.msh").to_str().unwrap()]);
    assert_ne!(code, 0);
    assert!(stderr.contains("--out"), "expected --out error: {stderr}");
}

#[test]
fn info_resolves_mesh_refs() {
    let root = std::env::var("ORBITER_REF")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/root/workspace/orbiter-ref"));
    if !root.join("Meshes/Cyl.msh").is_file() {
        eprintln!("SKIP: reference tree not present at {}", root.display());
        return;
    }
    let scn = "BEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 57492.5\nEND_ENVIRONMENT\n\
               BEGIN_SHIPS\nGL-01S:DG-S\n  MESH Meshes/Cyl.msh\n  STATUS Landed Earth\nEND\nEND_SHIPS\n";
    let path = std::env::temp_dir().join("orbiter_cli_mesh_test.scn");
    std::fs::write(&path, scn).unwrap();
    let (code, stdout, stderr) = run(&["info", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Cyl.msh"), "mesh ref missing in:\n{stdout}");
    assert!(stdout.contains("groups="), "mesh counts missing in:\n{stdout}");
}
