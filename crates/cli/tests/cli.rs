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

/// NVIDIA driver floor: the 3rd concurrent wgpu device in the session
/// SIGSEGVs (PLAN T13 note). The test harness runs tests in parallel
/// threads, so every GPU-spawning test must share one mutex.
fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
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
    assert!(
        stdout.contains("GL-01S"),
        "vessel name missing in:\n{stdout}"
    );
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
    assert!(
        stdout.contains("VESSEL GL-01S"),
        "no vessel row in:\n{stdout}"
    );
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
    let scn_path = std::env::temp_dir().join(format!("orbiter_rs_leo_{}.scn", std::process::id()));
    std::fs::write(
        &scn_path,
        "BEGIN_DESC\nleo\nEND_DESC\nBEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 57492.0\n\
         END_ENVIRONMENT\nBEGIN_FOCUS\n  Ship Leo\nEND_FOCUS\nBEGIN_VESSEL Leo\n  CLASSNAME DG-S\n\
         STATUS\n  {\n    BASE Earth\n    BASE_STATE\n    {\n      Pos 6771000.0 0.0 0.0\n      Vel 0.0 7673.0 0.0\n    }\n  }\n\
         END_VESSEL\n",
    )
    .unwrap();
    let (code, stdout, stderr) = run(&[
        "simulate",
        scn_path.to_str().unwrap(),
        "--dt",
        "10",
        "--steps",
        "9",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    // Parse start/end |pos| from the two state lines.
    let radii: Vec<f64> = stdout
        .lines()
        .filter(|l| l.contains("pos = ("))
        .map(|l| {
            let nums: Vec<f64> = l
                .split('(')
                .nth(1)
                .unwrap()
                .split(')')
                .next()
                .unwrap()
                .split(',')
                .map(|p| p.trim().parse().unwrap())
                .collect();
            (nums[0] * nums[0] + nums[1] * nums[1] + nums[2] * nums[2]).sqrt()
        })
        .collect();
    assert_eq!(radii.len(), 2, "expected start+end pos rows:\n{stdout}");
    assert!(
        radii[0] > 6.7e6 && radii[0] < 6.9e6,
        "start radius {}",
        radii[0]
    );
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
    assert!(
        stderr.contains("error"),
        "no error line in stderr:\n{stderr}"
    );
}

#[test]
fn help_exits_zero() {
    let (code, stdout, _stderr) = run(&["help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("usage"), "no usage text in:\n{stdout}");
}

#[test]
fn render_msh_writes_textured_png() {
    let _gpu = gpu_lock();
    let out =
        std::env::temp_dir().join(format!("orbiter_cli_render_msh_{}.png", std::process::id()));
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
    // No GPU/driver on this CI leg (windows/mac without native adapter):
    // renderer returns Err(NoAdapter) -> cli exit 1 with this message. Skip.
    if stderr.contains("no compatible GPU adapter") {
        eprintln!("SKIP: no GPU adapter on this leg: {stderr}");
        return;
    }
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
    let path =
        std::env::temp_dir().join(format!("orbiter_cli_mesh_test_{}.scn", std::process::id()));
    std::fs::write(&path, scn).unwrap();
    let (code, stdout, stderr) = run(&["info", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Cyl.msh"), "mesh ref missing in:\n{stdout}");
    assert!(
        stdout.contains("groups="),
        "mesh counts missing in:\n{stdout}"
    );
}

// --- T11: flight-model + surface-frame simulate flags -------------------------

fn speeds(stdout: &str) -> Vec<f64> {
    stdout
        .lines()
        .filter(|l| l.contains("vel = ("))
        .map(|l| {
            let n: Vec<f64> = l
                .split('(')
                .nth(1)
                .unwrap()
                .split(')')
                .next()
                .unwrap()
                .split(',')
                .map(|p| p.trim().parse().unwrap())
                .collect();
            (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
        })
        .collect()
}

#[test]
fn simulate_burn_prograde_raises_speed_and_burns_fuel() {
    let scn_path = std::env::temp_dir().join(format!("orbiter_rs_burn_{}.scn", std::process::id()));
    std::fs::write(
        &scn_path,
        "BEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 57492.0\nEND_ENVIRONMENT\n\
         BEGIN_SHIPS\nLeo:DG-S\n  STATUS Orbit Earth 400000\nEND\nEND_SHIPS\n",
    )
    .unwrap();
    // defaults: mass 10 t, thrust 10 kN, isp 300 s -> dv ~= 59 m/s over 60 s
    let (code, stdout, stderr) = run(&[
        "simulate",
        scn_path.to_str().unwrap(),
        "--dt",
        "1",
        "--steps",
        "60",
        "--burn",
        "0,60,prograde",
    ]);
    let _ = std::fs::remove_file(&scn_path);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains("BURN : prograde t=[0,60]s"),
        "no burn line:\n{stdout}"
    );
    let v = speeds(&stdout);
    assert_eq!(v.len(), 2, "want start+end vel rows:\n{stdout}");
    assert!(
        v[1] - v[0] > 40.0,
        "prograde burn should raise speed ~59 m/s: start {} end {}",
        v[0],
        v[1]
    );
    assert!(stdout.contains("dv   : "), "no dv summary:\n{stdout}");
    let dv: f64 = stdout
        .lines()
        .find(|l| l.contains("dv   : "))
        .unwrap()
        .split_whitespace()
        .nth(2)
        .unwrap()
        .parse()
        .unwrap();
    assert!((dv - 59.0).abs() < 4.0, "Tsiolkovsky dv {dv}");
    assert!(
        stdout.contains("fuel left 1796"),
        "fuel bookkeeping:\n{stdout}"
    );
}

#[test]
fn simulate_burn_bad_mode_fails() {
    let scn = fixture("solar_system.scn");
    let (code, _stdout, stderr) =
        run(&["simulate", scn.to_str().unwrap(), "--burn", "0,60,sideways"]);
    assert_ne!(code, 0, "bad burn mode must fail");
    assert!(stderr.contains("--burn"), "expected --burn error: {stderr}");
}

/// T14: `--attitude` PD autopilot + `--save-out` scenario persistence.
#[test]
fn simulate_attitude_and_save_out() {
    let scn_path = std::env::temp_dir().join(format!("orbiter_rs_att_{}.scn", std::process::id()));
    let out_path =
        std::env::temp_dir().join(format!("orbiter_rs_att_saved_{}.scn", std::process::id()));
    std::fs::write(
        &scn_path,
        "BEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 57492.0\nEND_ENVIRONMENT\n\
         BEGIN_SHIPS\nLeo:DG-S\n  STATUS Orbit Earth 400000\nEND\nEND_SHIPS\n",
    )
    .unwrap();
    let _ = std::fs::remove_file(&out_path);
    let (code, stdout, stderr) = run(&[
        "simulate",
        scn_path.to_str().unwrap(),
        "--dt",
        "5",
        "--steps",
        "240",
        "--attitude",
        "prograde",
        "--save-out",
        out_path.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_file(&scn_path);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains("ATTITUDE : prograde"),
        "no attitude line:\n{stdout}"
    );
    // nose-velocity angle after 2 h of tracking must be under 1 deg
    let rcs_line = stdout
        .lines()
        .find(|l| l.contains("nose-vel"))
        .expect("no rcs summary line");
    let ang: f64 = rcs_line
        .split("nose-vel")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(ang < 1.0, "nose-vel angle after tracking: {ang} deg");
    assert!(
        stdout.contains("SAVED 1 vessels"),
        "no save line:\n{stdout}"
    );
    // saved file must parse through the scn crate and carry a state
    let saved = std::fs::read_to_string(&out_path).expect("saved scn exists");
    let sc = scn::parse_str(&saved).expect("saved scn must parse");
    assert_eq!(sc.vessels.len(), 1);
    let st = sc.vessels[0].status.as_ref().expect("status");
    assert_eq!(st.text.as_deref(), None); // BASE_STATE form, not legacy line
    assert!(st.base_state.expect("base_state").pos.is_some());
    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn simulate_vessel_at_shows_surface_rotation_speed() {
    let scn = fixture("solar_system.scn");
    let (code, stdout, stderr) = run(&[
        "simulate",
        scn.to_str().unwrap(),
        "--dt",
        "3600",
        "--steps",
        "6",
        "--vessel-at",
        "0,0",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        stdout.contains("surface demo at lat=0 lon=0"),
        "no surface demo:\n{stdout}"
    );
    let speed_line = stdout
        .lines()
        .find(|l| l.contains("speed:"))
        .expect("no speed line");
    let a: Vec<f64> = speed_line
        .split(':')
        .nth(1)
        .unwrap()
        .split("->")
        .map(|s| s.trim().split_whitespace().next().unwrap().parse().unwrap())
        .collect();
    assert!(
        (440.0..490.0).contains(&a[0]),
        "equatorial speed {} not ~465 m/s",
        a[0]
    );
    assert!(
        (a[1] - a[0]).abs() < 0.01,
        "speed drift over 6 h: {} vs {}",
        a[0],
        a[1]
    );
}

/// T13: `render-scene` CLI end-to-end. Exits 0, writes real PNGs (magic
/// bytes) for both focus and `--all` modes. Non-black pixel floor measured
/// in-process from the identical scene render (the image crate here has no
/// JPEG decoder; PNG needs one only via extra features, so count in RAM).
#[test]
fn render_scene_cli_writes_pngs() {
    let _gpu = gpu_lock();
    // Probe the adapter first: without a driver the CLI exits 1 by design,
    // and this test must SKIP (pattern of the renderer GPU tests), not fail.
    if renderer::Renderer::headless(16, 16).is_err() {
        eprintln!("SKIP: no GPU adapter on this leg");
        return;
    }
    let out = std::env::temp_dir().join(format!("t13_cli_earth_{}.png", std::process::id()));
    let all = std::env::temp_dir().join(format!("t13_cli_all_{}.png", std::process::id()));
    let (code, stdout, stderr) = run(&[
        "render-scene",
        "2016-04-14T16:00Z",
        "--focus",
        "Earth",
        "--distance",
        "20000",
        "--out",
        out.to_str().unwrap(),
        "--width",
        "512",
        "--height",
        "512",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}");
    let bytes = std::fs::read(&out).expect("cli wrote PNG");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG magic missing");
    let (code2, _, stderr2) = run(&[
        "render-scene",
        "2016-04-14T16:00Z",
        "--all",
        "--out",
        all.to_str().unwrap(),
    ]);
    assert_eq!(code2, 0, "stderr: {stderr2}");
    assert_eq!(
        &std::fs::read(&all).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n",
        "--all PNG magic missing"
    );
    // No GPU? The CLI errors cleanly; the assert above already skipped past
    // it only if it SUCCEEDED, so measure in-process with skip-on-no-adapter.
    let mut r = match renderer::Renderer::headless(512, 512) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter: {e}");
            return;
        }
    };
    let eph = ephem::Ephemeris::new();
    let mjd = obcore::Mjd::parse_iso8601("2016-04-14T16:00Z").unwrap();
    let dir = std::env::var("ORBITER_ASSETS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/planetary")
        });
    let scene = renderer::SolarSystemScene::new(&r, &dir).expect("textures load");
    let dist = eph.body("Earth").unwrap().radius + 2.0e7;
    let view = renderer::closeup_view(&eph, &mjd, "Earth", dist);
    let px = scene.render(&mut r, &eph, &mjd, &view);
    let lum = |p: &[u8]| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
    let nonblack = px.chunks_exact(4).filter(|p| lum(p) > 1.0).count();
    eprintln!("cli earth 512: nonblack px = {nonblack}");
    assert!(
        nonblack > 10_000,
        "cli scene too dark: {nonblack} non-black px"
    );
}

#[test]
fn base_state_vessel_without_focus_uses_own_base() {
    // T14 e2e found: a BASE_STATE vessel in a scenario WITHOUT BEGIN_FOCUS
    // fell back to the Sun frame and got Sun-slingshotted to 4e21 m.
    // BASE_STATE is base-relative upstream: the vessel's own BASE body
    // must decide the frame. No BEGIN_FOCUS block below on purpose.
    let scn_path =
        std::env::temp_dir().join(format!("orbiter_rs_nofocus_{}.scn", std::process::id()));
    std::fs::write(
        &scn_path,
        "BEGIN_DESC\nnofocus\nEND_DESC\nBEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 57492.0\n\
         END_ENVIRONMENT\nBEGIN_VESSEL Lone\n  CLASSNAME DG-S\n\
         STATUS\n  {\n    BASE Earth\n    BASE_STATE\n    {\n      Pos 6771000.0 0.0 0.0\n      Vel 0.0 7673.0 0.0\n    }\n  }\n\
         END_VESSEL\n",
    )
    .unwrap();
    let (code, stdout, stderr) = run(&[
        "simulate",
        scn_path.to_str().unwrap(),
        "--dt",
        "10",
        "--steps",
        "90",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(!stdout.contains("diverged"), "stdout: {stdout}");
    for l in stdout.lines().filter(|l| l.contains("pos = (")) {
        let nums: Vec<f64> = l
            .split('(')
            .nth(1)
            .unwrap()
            .split(')')
            .next()
            .unwrap()
            .split(',')
            .map(|s| s.trim().parse::<f64>().unwrap())
            .collect();
        let r = (nums[0] * nums[0] + nums[1] * nums[1] + nums[2] * nums[2]).sqrt();
        assert!(
            (r - 6.771e6).abs() < 1e5,
            "BASE-frame vessel left Earth frame: |r| = {r}\n{stdout}"
        );
    }
}

#[test]
fn render_scenario_cli_and_unknown_class_warning() {
    let _gpu = gpu_lock();
    if renderer::Renderer::headless(16, 16).is_err() {
        eprintln!("SKIP: no GPU adapter on this leg");
        return;
    }
    // (d) unknown CLASSNAMEs must warn on stderr, loudly, and still render.
    // T25 flipped the T16-era expectation: DeltaGlider (GL-01/GL-02) and
    // ShuttleA (SH-01) now RESOLVE via the vendored procedural mesh registry,
    // so they must NEVER appear in the unresolved list again. Wheel resolves
    // via T24 (Config/Vessels/Wheel.cfg -> Meshes/Wheel.msh) but ONLY when the
    // ref tree is present (CI has no ref copy -> Wheel + ProjectAlpha_ISS stay
    // unresolved). The T16-era third warning path (Luna-OB1 base Moon "no
    // ephemeris") is DEAD since T17: ELP2000-82 gives the Moon a position.
    let scn_path = fixture("upstream_solar_system.scn");
    let out = std::env::temp_dir().join(format!("t16_cli_system_{}.png", std::process::id()));
    let (code, stdout, stderr) = run(&[
        "render",
        scn_path.to_str().unwrap(),
        "--cam",
        "system",
        "--out",
        out.to_str().unwrap(),
        "--width",
        "512",
        "--height",
        "512",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}\nstdout: {stdout}\n");
    let ref_root = std::path::PathBuf::from(
        std::env::var("ORBITER_REF").unwrap_or_else(|_| "/root/workspace/orbiter-ref".into()),
    );
    let wheel_resolvable = ref_root.join("Config/Vessels/Wheel.cfg").exists()
        && ref_root.join("Meshes/Wheel.msh").exists();
    // Unresolved list parsed from the warning line ONLY (the cfg-scan info
    // log may legitimately mention class names as unsupported-grammar file
    // stems, e.g. Config/GC/DeltaGlider.cfg overrides).
    let unresolved = stderr
        .lines()
        .find(|l| l.contains("unresolved CLASSNAME(s)"))
        .and_then(|l| l.split('[').nth(1))
        .map(|s| s.split(']').next().unwrap_or("").to_string());
    if let Some(list) = &unresolved {
        for resolved_t25 in ["DeltaGlider", "ShuttleA"] {
            assert!(
                !list.contains(resolved_t25),
                "T25 regression: {resolved_t25} must resolve procedurally, unresolved list: {list}"
            );
        }
    }
    if wheel_resolvable {
        // The verbatim fixture carries a bare `Mir`; its class defaults to the
        // name (Vessel.cpp:89) and the Mir mesh shipped in a DLL add-on absent
        // from the ref tree, so EXACTLY Mir may warn. Everything else must resolve.
        let leftovers: Vec<&str> = unresolved
            .as_deref()
            .map(|l| l.split(", ").collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter(|c| *c != "Mir" && !c.is_empty())
            .collect();
        assert!(
            leftovers.is_empty(),
            "every class except the fixture's DLL-only Mir resolves with the ref \
             tree present (ISS/Wheel via .cfg, DG/ShuttleA procedurally) but these warned: {leftovers:?}\n{stderr}"
        );
    } else {
        assert!(
            unresolved.as_deref().is_some_and(|l| l.contains("Wheel")),
            "unresolved-class warning for Wheel missing in stderr:\n{stderr}"
        );
    }
    assert!(
        !(stderr.contains("Luna-OB1") && stderr.contains("no ephemeris")),
        "T17 regression: Luna-OB1 still skipped for missing ephemeris:\n{stderr}"
    );
    assert_eq!(
        &std::fs::read(&out).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n",
        "system PNG magic missing"
    );
    // earth cam smoke on the verbatim ISS fixture.
    let out2 = std::env::temp_dir().join(format!("t16_cli_earth_{}.png", std::process::id()));
    let (code2, stdout2, stderr2) = run(&[
        "render",
        fixture("upstream_iss.scn").to_str().unwrap(),
        "--cam",
        "earth",
        "--out",
        out2.to_str().unwrap(),
        "--width",
        "640",
        "--height",
        "360",
    ]);
    assert_eq!(code2, 0, "stderr: {stderr2}\nstdout: {stdout2}");
    assert!(stdout2.contains("cam=earth"), "stdout: {stdout2}");
    assert_eq!(
        &std::fs::read(&out2).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n",
        "earth PNG magic missing"
    );
}

/// T26: `lua-run` end-to-end on the vendored fixture from crates/script
/// (no GPU; repo-relative paths only).
#[test]
fn lua_run_fixture_ok() {
    let lua =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../script/tests/fixtures/cli_demo.lua");
    let (code, stdout, stderr) = run(&[
        "lua-run",
        lua.to_str().unwrap(),
        "--ticks",
        "2",
        "--dt",
        "60",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        stdout.contains("hello from lua: GL-01L"),
        "setup log missing:\n{stdout}"
    );
    assert!(stdout.contains("tick 60 s"), "tick log missing:\n{stdout}");
    assert_eq!(stdout.matches("tick 60 s").count(), 2, "stdout: {stdout}");
    // a broken script must exit nonzero with an `error:` line, not panic
    let bad =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../script/tests/fixtures/bad_syntax.lua");
    let (code, _stdout, stderr) = run(&["lua-run", bad.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stderr.starts_with("error:"), "stderr: {stderr}");
}

/// T60 (issue #17): `tle-to-scn` end-to-end. Real CelesTrak ISS TLE
/// (fetched 2026-12-12 from
/// https://celestrak.org/NORAD/elements/gp.php?CATNR=25544&FORMAT=TLE,
/// checksums independently verified — see crates/cli/src/tle.rs fixtures).
const ISS_TLE: &str = "ISS (ZARYA)\n\
    1 25544U 98067A   26345.90453227  .00007782  00000+0  14493-3 0  9999\n\
    2 25544  51.6308 140.5419 0007170 119.4032 240.7674 15.49842334599303\n";

fn tmp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("orbiter_rs_tle_{name}_{}.tmp", std::process::id()))
}

#[test]
fn tle_to_scn_round_trips_through_parser_and_bridge() {
    let tle = tmp("in.tle");
    std::fs::write(&tle, ISS_TLE).unwrap();
    let scn_path = tmp("out.scn");
    let (code, stdout, stderr) = run(&[
        "tle-to-scn",
        tle.to_str().unwrap(),
        "--name",
        "ISS",
        "--out",
        scn_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("ELEMENTS"), "no ELEMENTS line:\n{stdout}");
    // The written scenario reloads through the real scn parser…
    let sc = scn::parse_file(scn_path.to_str().unwrap()).expect("emitted scn must parse");
    let v = sc.vessels.iter().find(|v| v.name == "ISS").unwrap();
    let el = v.elements.expect("ELEMENTS modelled");
    // …and the Kepler readback matches the TLE mean elements (1e-9 class):
    let k = el.to_kepler();
    let n = 15.49842334_f64 * std::f64::consts::TAU / 86400.0;
    let a_ref = (3.986004418e14_f64 / (n * n)).cbrt();
    assert!((k.a - a_ref).abs() / a_ref < 1e-9, "a {} vs {a_ref}", k.a);
    assert!((k.e - 0.0007170).abs() < 1e-9);
    assert!((k.i - 51.6308f64.to_radians()).abs() < 1e-9);
    assert!((k.omega_asc - 140.5419f64.to_radians()).abs() < 1e-9);
    assert!((k.arg_peri - 119.4032f64.to_radians()).abs() < 1e-9);
    let two_pi = std::f64::consts::TAU;
    let dm = (k.mean_anom - 240.7674f64.to_radians()).rem_euclid(two_pi);
    assert!(dm.min(two_pi - dm) < 1e-9, "M: {dm}");
    // …and the bridge places the vessel at epoch on a physical LEO radius.
    let mjd = sc.environment.date.unwrap();
    let states = physics::bridge::initial_states(&sc, &planetary::sol(), &mjd);
    let (_, st) = states
        .iter()
        .find(|(n, _)| n == "ISS")
        .expect("bridge must place ISS");
    let r = st.pos.norm();
    assert!((r - a_ref).abs() / a_ref < 1e-3, "|r| {r} vs a {a_ref}");
    let _ = std::fs::remove_file(tle);
    let _ = std::fs::remove_file(scn_path);
}

#[test]
fn tle_to_scn_rejects_bad_checksum_and_verify_flag_passes() {
    let good = tmp("good.tle");
    std::fs::write(&good, ISS_TLE).unwrap();
    let (code, stdout, _stderr) = run(&["tle-to-scn", good.to_str().unwrap(), "--verify-checksum"]);
    assert_eq!(code, 0, "verify on clean TLE must pass: {stdout} {_stderr}");
    assert!(stdout.contains("25544"));
    // flip one digit (checksum stays) -> MOD-10 mismatch -> reject, line report
    let bad = tmp("bad.tle");
    std::fs::write(&bad, ISS_TLE.replace("240.7674", "240.7675")).unwrap();
    let (code, _stdout, stderr) = run(&["tle-to-scn", bad.to_str().unwrap()]);
    assert_eq!(code, 1, "corrupted TLE must fail");
    assert!(
        stderr.contains("line 2") && stderr.contains("checksum"),
        "stderr: {stderr}"
    );
    let _ = std::fs::remove_file(good);
    let _ = std::fs::remove_file(bad);
}

/// T63 (issue #24): `simulate`/`info` resolve addon classes through the
/// startup /Addon scan — addon_demo.scn now loads with production wiring
/// (no test-only registry code). Capability-gated: skips without a C++
/// toolchain or prebuilt Addon/testaddon_vessel.so.
#[test]
fn addon_class_resolves_via_startup_scan_in_cli() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let so = root.join("Addon/testaddon_vessel.so");
    if !so.exists() {
        let ok = std::process::Command::new("bash")
            .arg(root.join("scripts/build_addon.sh"))
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok || !so.exists() {
            eprintln!("SKIP: no C++ toolchain / addon .so");
            return;
        }
    }
    let out = cli()
        .arg("info")
        .arg(fixture("addon_demo.scn"))
        .env("ORBITER_ADDON_DIR", root.join("Addon"))
        .output()
        .expect("orbiter-cli info");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        stdout.contains("CLASS TestVessel resolved via addon testaddon_vessel.so"),
        "expected addon resolution line, got:\n{stdout}"
    );
    // stderr startup line proves the scan (ModulesState) ran.
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        stderr.contains("addons loaded: testaddon_vessel.so[TestVessel]"),
        "expected startup scan line, got:\n{stderr}"
    );
}
