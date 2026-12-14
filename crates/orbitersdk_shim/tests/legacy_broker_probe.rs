//! Issue #32 broker v0 probe: a PE32 addon's Orbiter.exe imports must reach
//! a LIVE Rust host process over TCP and come back with real values.
//!
//! Proves, in order:
//!   * the generated brokered Orbiter.exe (genbroker.py tiers A/B) answers
//!     oapiGetOrbiterVersion=20168, oapiGetFocusObject=1, and
//!     oapiGetObjectName="ISS" from the host (crates/app/tests/hud.rs pins
//!     the repo's real fixture vessel name "ISS");
//!   * two consecutive oapiGetSimTime calls DIFFER — a baked ret-stub
//!     (issue #29) physically cannot fake a moving clock, so a delta proves
//!     the host process was alive on the other end of the socket;
//!   * the real PylonMFD.dll InitModule(NULL) survives against the BROKERED
//!     Orbiter.exe, and the server-side log shows which ordinals ran.
//!
//! Gates copy legacy_win32_probe.rs exactly: opt-in env var, docker CLI +
//! image present, fixtures present; every unmet gate prints SKIP and
//! passes.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn harness_dir() -> PathBuf {
    repo_root().join("scripts/wine_probe")
}

/// None = skip (reason printed). Same gate chain as legacy_win32_probe.rs.
fn docker_probe_ready() -> Option<()> {
    if !cfg!(unix) {
        eprintln!("SKIP: wine probe path is unix-only");
        return None;
    }
    if std::env::var("ORBITER_LEGACY_PROBE").is_err() {
        eprintln!(
            "SKIP: set ORBITER_LEGACY_PROBE=1 to run the legacy broker probe (issue #32 WIP)"
        );
        return None;
    }
    let ok = Command::new("docker")
        .args(["image", "inspect", "wine32mgw:probe"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!(
            "SKIP: no docker CLI or wine32mgw:probe image (scripts/wine_probe/Dockerfile.mingw)"
        );
        return None;
    }
    Some(())
}

fn pylon_fixtures() -> Option<PathBuf> {
    let dir = std::env::var("ORBITER_PYLON_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/root/workspace/addon_candidates/Pylon"));
    if !dir.join("pylonmfd/Release/PylonMFD.dll").is_file() {
        eprintln!("SKIP: Pylon binary fixtures absent under {}", dir.display());
        return None;
    }
    Some(dir)
}

/// The live host: our own legacy_broker bin, ephemeral port, ordinal log
/// into `log_path` so the container run's full call trace is inspectable.
fn spawn_broker(log_path: &Path) -> (Child, u16) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_legacy_broker"))
        .arg("0")
        .env("ORBITER_BROKER_LOG", log_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn legacy_broker");
    let port = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(std::result::Result::ok)
        .find_map(|l| {
            l.strip_prefix("BROKER_LISTEN ")
                .map(|p| p.trim().to_owned())
        })
        .and_then(|p| p.parse().ok())
        .expect("BROKER_LISTEN line");
    (child, port)
}

/// One container session on the host network (the broker listens on the
/// host's loopback; measured: docker bridge connections to host ports are
/// firewalled on the probe machine, --network host is the reliable route).
fn broker_probe_run(work: &Path, port: u16, fixtures: Option<&Path>, script: &str) -> String {
    let mut cmd = Command::new("docker");
    cmd.args(["run", "--rm", "--network", "host"])
        .arg("-e")
        .arg(format!("ORBITER_BROKER_PORT={port}"))
        .arg("-v")
        .arg(format!("{}:/s:ro", harness_dir().display()))
        .arg("-v")
        .arg(format!("{}:/w", work.display()));
    if let Some(f) = fixtures {
        cmd.arg("-v").arg(format!("{}:/f:ro", f.display()));
    }
    let out = cmd
        .arg("wine32mgw:probe")
        .args(["bash", "-c", script])
        .output()
        .expect("run broker probe container");
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        text.push_str(&format!("EXIT={:?}\n", out.status.code()));
    }
    text
}

/// Build the brokered Orbiter.exe (BROKER=1 mkstub.sh + same lld /EXPORT
/// recipe) + its import lib, plus the probe addon DLL, then run it.
const BUILD_BROKER_AND_PROBE: &str = "set -e; cd /w; \
     BROKER=1 sh /s/mkstub.sh /s/orbiter.def broker.rsp; \
     i686-w64-mingw32-gcc -c broker_stubs.s -o broker_stubs.o; \
     lld-link /MACHINE:X86 /DLL /NOENTRY /SAFESEH:NO broker_stubs.o \
         broker_exports.o broker_client.o @broker.rsp \
         /IMPLIB:Orbiter.exe.lib /OUT:Orbiter.exe \
         /LIBPATH:/usr/i686-w64-mingw32/lib libws2_32.a libkernel32.a libmsvcrt.a; \
     i686-w64-mingw32-gcc -static -o loadprobe32.exe /s/loadprobe.c; \
     i686-w64-mingw32-gcc -c /s/broker_probe.c -o bp.o; \
     i686-w64-mingw32-gcc -c /s/broker_probe_thunks.s -o bpt.o; \
     lld-link /MACHINE:X86 /DLL /NOENTRY /SAFESEH:NO bp.o bpt.o \
         /EXPORT:broker_entry /OUT:broker_probe.dll Orbiter.exe.lib \
         /LIBPATH:/usr/i686-w64-mingw32/lib libkernel32.a; \
     wineboot --init >/dev/null 2>&1 || true";

fn field<'a>(hay: &'a str, key: &str) -> Option<&'a str> {
    hay.lines()
        .find_map(|l| l.strip_prefix(&format!("BROKER {key}=")))
}

#[test]
fn broker_round_trip_live_host() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let work = std::env::temp_dir().join(format!("orbiter_broker_probe_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log);
    let out = broker_probe_run(
        &work,
        port,
        None,
        &format!(
            "{BUILD_BROKER_AND_PROBE}; \
             WINEDEBUG=-all timeout 60 wine /w/loadprobe32.exe /w/broker_probe.dll \
                 call broker_entry 2>/dev/null"
        ),
    );
    let _ = broker.kill();
    eprintln!("{out}");

    // values exist only inside the live server's dispatch table
    assert_eq!(
        field(&out, "version"),
        Some("20168"),
        "version not live-served:\n{out}"
    );
    assert_eq!(
        field(&out, "focus"),
        Some("1"),
        "focus handle not live-served:\n{out}"
    );
    assert_eq!(
        field(&out, "name"),
        Some("ISS"),
        "name writeback not live-served:\n{out}"
    );
    // the clock must MOVE: two consecutive calls differ (baked stub returns
    // the same bytes forever; only a live host advances)
    let t0 = field(&out, "simtime0").unwrap_or("");
    let t1 = field(&out, "simtime1").unwrap_or("");
    assert!(!t0.is_empty() && !t1.is_empty(), "no simtime lines:\n{out}");
    assert_ne!(t0, t1, "simtime frozen => host not live:\n{out}");
    let d: f64 = t1.parse::<f64>().unwrap() - t0.parse::<f64>().unwrap();
    assert!(d > 0.0 && d < 1.0, "simtime delta implausible: {d} days");
    assert!(
        out.contains("CALL_OK broker_entry"),
        "probe entry crashed:\n{out}"
    );

    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    eprintln!("BROKER_TRACE(round_trip):\n{trace}");
    for ord in [970, 995, 925, 966] {
        assert!(
            trace.contains(&format!("BROKER_CALL {ord} ")),
            "ordinal {ord} never reached the live host:\n{trace}"
        );
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn pylon_initmodule_survives_brokered_exe() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let Some(fx) = pylon_fixtures() else { return };
    let work = std::env::temp_dir().join(format!("orbiter_broker_pylon_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log);
    let out = broker_probe_run(
        &work,
        port,
        Some(&fx),
        &format!(
            "{BUILD_BROKER_AND_PROBE}; cp /f/pylonmfd/Release/PylonMFD.dll /w/PylonMFD.dll; \
             WINEDEBUG=-all timeout 60 wine /w/loadprobe32.exe /w/PylonMFD.dll \
                 call InitModule 2>/dev/null"
        ),
    );
    let _ = broker.kill();
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    eprintln!("PYLON_INITMODULE_OUT:\n{out}");
    eprintln!("PYLON_INITMODULE_ORDINALS:\n{trace}");
    assert!(
        out.contains("LOAD_OK"),
        "PylonMFD load failed brokered:\n{out}"
    );
    assert!(
        out.contains("CALL_OK InitModule"),
        "InitModule(NULL) crashed vs BROKERED exe:\n{out}"
    );
    // issue #29 magic leak (ret=20160 from a baked stub) must be GONE: the
    // value the addon returns now comes from executing real code paths
    assert!(
        !out.contains("ret=20160"),
        "stale issue-#29 magic leaked — exe was not brokered:\n{out}"
    );
    assert!(
        trace.contains("BROKER_CALL 970 "),
        "InitModule never called oapiGetOrbiterVersion on the live host:\n{trace}"
    );
    let _ = std::fs::remove_dir_all(&work);
}
