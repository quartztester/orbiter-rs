//! Issue #33 tier-2 class-ABI probe: MSVC thiscall/vtable plumbing between a
//! PE32 addon and the LIVE Rust host, measured in three stages:
//!
//!   1. `class_entry`  — local-only proof of the exact asm pattern every
//!      brokered class member needs (vptr object, `[vtable+4*idx]` dispatch,
//!      `this` in ECX, doubles through ST(0)). Deterministic: 325 / 750.
//!   2. `vessel_entry` — the same shape ACROSS the socket: the brokered
//!      `?GetMass@VESSEL@@QBENXZ` thiscall export must serve the host's
//!      live VESSEL record (5.671e6 exists only in legacy_broker), and
//!      SetEmptyMass(777.25)->GetEmptyMass must observe the mutation.
//!   3. `mfd_entry`    — real PylonMFD driven past InitModule: spec
//!      capture -> the addon's own MFD-create callback. Measurement, not a
//!      gate: how far it gets is printed for the tier-2 cost verdict.
//!
//! Same skip-gate chain as legacy_broker_probe.rs (ORBITER_LEGACY_PROBE=1
//! + docker + image; stage 3 additionally needs the Pylon fixtures).
//!
//! Gated runs are CPU-heavy: each test spins its own wine container under
//! a fixed `timeout 60` inside. Measured: 8 in parallel all hit EXIT=124.
//! Run the gated suite with `-- --test-threads=1`.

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

fn docker_probe_ready() -> Option<()> {
    if !cfg!(unix) {
        eprintln!("SKIP: wine probe path is unix-only");
        return None;
    }
    if std::env::var("ORBITER_LEGACY_PROBE").is_err() {
        eprintln!("SKIP: set ORBITER_LEGACY_PROBE=1 to run the tier-2 class probe (issue #33)");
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

fn spawn_broker(log_path: &Path, envs: &[(&str, &str)]) -> (Child, u16) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_legacy_broker"))
        .arg("0")
        .env("ORBITER_BROKER_LOG", log_path)
        .envs(envs.iter().map(|(k, v)| (*k, *v)))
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

fn probe_run(work: &Path, port: u16, fixtures: Option<&Path>, script: &str) -> String {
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
    let dbg = std::env::var("CLASS_PROBE_DEBUG").is_ok();
    if dbg {
        let mut argv: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for (k, v) in cmd.get_envs() {
            argv.push(format!("ENV {}={:?}", k.to_string_lossy(), v));
        }
        eprintln!("DOCKER_ARGV: {argv:?}");
    }
    let out = cmd
        .arg("wine32mgw:probe")
        .args(["bash", "-c", script])
        .output()
        .expect("run class probe container");
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        text.push_str(&format!("EXIT={:?}\n", out.status.code()));
        if dbg {
            text.push_str("STDERR:\n");
            text.push_str(&String::from_utf8_lossy(&out.stderr));
        }
    }
    text
}

/// brokered exe + the class fixture DLL (same lld recipe as #32; the
/// fixture is class_probe.c + class_probe_t.s thunks — the earlier
/// hand-asm class_probe.s was superseded, C bodies bind reliably)
const BUILD_BROKER_AND_CLASS: &str = "set -e; cd /w; \
     BROKER=1 sh /s/mkstub.sh /s/orbiter.def broker.rsp; \
     i686-w64-mingw32-gcc -c broker_stubs.s -o broker_stubs.o; \
     lld-link /MACHINE:X86 /DLL /NOENTRY /SAFESEH:NO broker_stubs.o \
         broker_exports.o broker_client.o @broker.rsp \
         /IMPLIB:Orbiter.exe.lib /OUT:Orbiter.exe \
         /LIBPATH:/usr/i686-w64-mingw32/lib libws2_32.a libkernel32.a libmsvcrt.a; \
     i686-w64-mingw32-gcc -static -o loadprobe32.exe /s/loadprobe.c; \
     i686-w64-mingw32-gcc -c /s/class_probe.c -o cp_raw.o; \
     i686-w64-mingw32-objcopy --remove-section .drectve cp_raw.o cp.o; \
     i686-w64-mingw32-gcc -c /s/class_probe_t.s -o cpt.o; \
     i686-w64-mingw32-gcc -c /s/class_probe_c.c -o cpc_raw.o; \
     i686-w64-mingw32-objcopy --remove-section .drectve cpc_raw.o cpc.o; \
     lld-link /MACHINE:X86 /DLL /NOENTRY /SAFESEH:NO cp.o cpt.o cpc.o \
         /EXPORT:class_entry /EXPORT:vessel_entry /EXPORT:mfd_slot_entry \
         /EXPORT:mfd_entry /EXPORT:rev_entry /EXPORT:rev_msgproc_x \
         /EXPORT:rev_cb2_x /EXPORT:draw_entry /EXPORT:draw_cb_x \
        /EXPORT:pyupd_entry /OUT:class_probe.dll Orbiter.exe.lib \
         /LIBPATH:/usr/i686-w64-mingw32/lib libkernel32.a libuser32.a \
         libgdi32.a libmsvcrt.a; \
     wineboot --init >/dev/null 2>&1 || true";

fn wine_call(work: &Path, port: u16, fixtures: Option<&Path>, entry: &str) -> String {
    probe_run(
        work,
        port,
        fixtures,
        &format!(
            "{BUILD_BROKER_AND_CLASS}; \
             WINEDEBUG=-all timeout 60 wine /w/loadprobe32.exe /w/class_probe.dll \
                 call {entry} 2>/dev/null"
        ),
    )
}

#[test]
fn thiscall_fixture_local_vtable_pattern() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let work = std::env::temp_dir().join(format!("orbiter_class_local_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log, &[]); // no RPC, but keep the exe honest
    let out = wine_call(&work, port, None, "class_entry");
    let _ = broker.kill();
    eprintln!("CLASS_LOCAL_OUT:\n{out}");
    assert!(
        out.contains("CALL_OK class_entry ret=7"),
        "thiscall fixture crashed or mis-returned:\n{out}"
    );
    assert!(
        out.contains("THISCALL m0=325 m1=750"),
        "MSVC vtable dispatch pattern wrong (want 325/750):\n{out}"
    );
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn getmass_rpc_roundtrip_host_handle_table() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let work = std::env::temp_dir().join(format!("orbiter_class_rpc_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log, &[]);
    let out = wine_call(&work, port, None, "vessel_entry");
    let _ = broker.kill();
    eprintln!("CLASS_RPC_OUT:\n{out}");
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    eprintln!("CLASS_RPC_TRACE:\n{trace}");
    assert!(
        out.contains("CALL_OK vessel_entry ret=7"),
        "class RPC fixture crashed:\n{out}"
    );
    let line = out
        .lines()
        .find(|l| l.starts_with("VESSELRT "))
        .unwrap_or("");
    // 5671000: exists only in the host handle table (not a fixture constant)
    assert!(
        line.contains("mass=5671000.0000"),
        "host-served mass missing from roundtrip:\n{out}"
    );
    assert!(
        line.contains("empty=4200000.0000"),
        "empty mass wrong:\nline"
    );
    // SetEmptyMass mutated the HOST record: 777.25 came FROM the fixture
    // and must come BACK from the host on the re-read.
    assert!(
        line.contains("empty2=777.2500"),
        "SetEmptyMass->GetEmptyMass roundtrip broken:\n{out}"
    );
    assert!(line.contains("cls=ISS"), "class-name string return:\n{out}");
    // class sids = orbiter.def ordinal | 0x10000, measured from the live
    // trace: GetMass@343, GetEmptyMass@298, GetClassNameA@268,
    // SetEmptyMass@582 (the def is the only source for these numbers).
    for sid in [65879, 65834, 65804, 66118] {
        assert!(
            trace.contains(&format!("BROKER_CALL {sid} ")),
            "class sid {sid} never reached the live host:\n{trace}"
        );
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn fake_mfd2_vtable_slot_sweep() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let work = std::env::temp_dir().join(format!("orbiter_class_vtbl_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log, &[]);
    let out = wine_call(&work, port, None, "mfd_slot_entry");
    let _ = broker.kill();
    eprintln!("VTBL_SWEEP_OUT:\n{out}");
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    eprintln!("VTBL_SWEEP_TRACE:\n{trace}");
    // The DATA export must serve a real 20-slot vtable image; every slot
    // logged {slot, this} and answered without faulting.
    assert!(
        out.contains("CALL_OK mfd_slot_entry ret=7"),
        "fake ??_7MFD2 vtable sweep died:\n{out}"
    );
    for s in 0..20 {
        assert!(
            trace.contains(&format!("BROKER_CALL 65649 len=16")),
            "vtable slot RPC missing:\n{trace}"
        );
        assert!(
            trace.contains(&format!("slot={s}")),
            "slot {s} never logged:\n{trace}"
        );
    }
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn pylonmfd_deeper_call_slot_survival() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let Some(fx) = pylon_fixtures() else { return };
    let work = std::env::temp_dir().join(format!("orbiter_class_pylon_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log, &[]);
    let out = probe_run(
        &work,
        port,
        Some(&fx),
        &format!(
            "{BUILD_BROKER_AND_CLASS}; cp /f/pylonmfd/Release/PylonMFD.dll /w/; \
             WINEDEBUG=-all timeout 60 wine /w/loadprobe32.exe /w/class_probe.dll \
                 call mfd_entry 2>/dev/null"
        ),
    );
    let _ = broker.kill();
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    // MEASUREMENT: survive InitModule + spec capture is the floor we pin;
    // the create-callback depth is printed for the issue verdict, not
    // asserted (it is exactly the number #33 asks us to measure).
    eprintln!("PYLON_DEEP_OUT:\n{out}");
    eprintln!("PYLON_DEEP_TRACE:\n{trace}");
    assert!(
        out.contains("MFDPROBE survived InitModule"),
        "tier-2 exe broke the #32 InitModule baseline:\n{out}"
    );
    assert!(
        trace.contains("BROKER_CALL 66602 "),
        "registerMFDMode spec capture missing (ord 1066 | 0x10000):\n{trace}"
    );
    let _ = std::fs::remove_dir_all(&work);
}

// ---- issue #34 tier E: REVERSE-call dispatch + MFD2 base semantics ----

#[test]
fn reverse_call_msgproc_open_roundtrip() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let work = std::env::temp_dir().join(format!("orbiter_rev_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log, &[("BROKER_MFDOPEN", "1")]);
    let out = wine_call(&work, port, None, "rev_entry");
    let _ = broker.kill();
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    eprintln!("REV_OUT:\n{out}");
    eprintln!("REV_TRACE:\n{trace}");
    assert!(
        out.contains("CALL_OK rev_entry ret=7"),
        "reverse-call fixture died or its self-checks failed:\n{out}\ntrace:\n{trace}"
    );
    // fixture-side observations of the host-fired reverse call: msgproc
    // executed once with OPENEDEX, base ctor filled 464x272 + vessel=1
    let line = out
        .lines()
        .find(|l| l.starts_with("REVPROBE "))
        .unwrap_or("");
    assert!(
        line.contains("mode=7"),
        "registerMFDMode answer wrong:\n{line}"
    );
    assert!(
        line.contains("calls=1"),
        "msgproc not executed once:\n{line}"
    );
    assert!(line.contains("msg=4"), "OPENEDEX message wrong:\n{line}");
    assert!(
        line.contains("w=464 h=272 W=464 H=272"),
        "MFD2 base fields (S2) not filled:\n{line}"
    );
    assert!(line.contains("pv=1"), "vessel handle not stored:\n{line}");
    // 0xC0FFEE+7 = 12648437: thiscall reverse variant (ecx set, callee pops)
    assert!(
        line.contains("cb2=12648437"),
        "thiscall reverse wrong:\n{line}"
    );
    assert!(line.contains("handle="), "tagged handle missing:\n{line}");
    // host-side trace: reverse frames + the ctor RPC the msgproc fired
    assert!(
        trace.contains("BROKER_REV -> addr="),
        "no reverse request in trace:\n{trace}"
    );
    assert!(
        trace.contains("BROKER_REV <-"),
        "no reverse reply in trace:\n{trace}"
    );
    assert!(
        trace.contains("MFD-ctor this="),
        "ctor RPC missing:\n{trace}"
    );
    assert!(trace.contains("w=464 h=272"), "ctor dims missing:\n{trace}");
    assert!(
        trace.contains("MFD2 created obj="),
        "created object missing:\n{trace}"
    );
    assert!(
        trace.contains("vtable="),
        "reverse memory-read op missing:\n{trace}"
    );
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn pylonmfd_reverse_open_measurement() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let Some(fx) = pylon_fixtures() else { return };
    let work = std::env::temp_dir().join(format!("orbiter_rev_pylon_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let (mut broker, port) = spawn_broker(&log, &[("BROKER_MFDOPEN", "1")]);
    let out = probe_run(
        &work,
        port,
        Some(&fx),
        &format!(
            "{BUILD_BROKER_AND_CLASS}; cp /f/pylonmfd/Release/PylonMFD.dll /w/; \
             WINEDEBUG=-all timeout 60 wine /w/loadprobe32.exe /w/class_probe.dll \
                 call mfd_entry 2>/dev/null"
        ),
    );
    let _ = broker.kill();
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    // MEASUREMENT test: how far the real PylonMFD gets when the host
    // REVERSE-calls its registered msgproc with OAPI_MSG_MFD_OPENEDEX.
    eprintln!("REV_PYLON_OUT:\n{out}");
    eprintln!("REV_PYLON_TRACE:\n{trace}");
    // With BROKER_MFDOPEN the open sequence fires DURING InitModule's
    // registerMFDMode, and real PylonMFD fastfails after the base-ctor RPC
    // (#34 S2 measured divergence, pylonmfd+0x5a1a), so the no-env test
    // owns the "survived InitModule" floor. This test pins the REVERSE
    // depth: openspec write-op + msgproc call + real ??0MFD@@ ctor RPC.
    assert!(
        trace.contains("BROKER_CALL 66602 "),
        "registerMFDMode spec capture missing:\n{trace}"
    );
    assert!(
        trace.contains("BROKER_REV -> addr="),
        "host never fired the reverse OPENEDEX:\n{trace}"
    );
    assert!(
        trace.contains("BROKER_REV <-") && trace.contains("args=[464, 272, "),
        "openspec write-op roundtrip missing:\n{trace}"
    );
    assert!(
        trace.contains("BROKER_CALL 65571 "),
        "real Pylon ??0MFD@@ ctor RPC never reached the host (S2 depth):\n{trace}"
    );
    let _ = std::fs::remove_dir_all(&work);
}

// ---- issue #34 slice B: S3 draw-capture mechanism (reverse thiscall) ----

#[test]
fn s3_reverse_draw_capture() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let work = std::env::temp_dir().join(format!("orbiter_s3_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let out_bmp = work.join("mfd_capture.bmp");
    let _ = std::fs::remove_file(&out_bmp);
    let out_str = out_bmp.display().to_string();
    let (mut broker, port) = spawn_broker(
        &log,
        &[
            ("BROKER_MFDOPEN", "1"),
            ("ORBITER_BROKER_OUT", out_str.as_str()),
        ],
    );
    // OWN fixture painter over the identical reverse channel (the real
    // Pylon Update(HDC) shares this transport; label: mechanism proof).
    let out = wine_call(&work, port, None, "draw_entry");
    let _ = broker.kill();
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    eprintln!("S3_OUT:\n{out}");
    eprintln!("S3_TRACE:\n{trace}");
    assert!(
        out.contains("CALL_OK draw_entry ret=7"),
        "S3 fixture died or painted <500 non-black px:\n{out}"
    );
    // the host must have REVERSE-thiscalled the callback...
    assert!(
        trace.contains("BROKER_DRAW -> addr="),
        "host never reverse-thiscalled the draw callback:\n{trace}"
    );
    // ...and written the uploaded surface as a BMP
    let bytes = std::fs::read(&out_bmp).expect("ORBITER_BROKER_OUT BMP missing");
    assert_eq!(&bytes[0..2], b"BM", "not a BMP:\n{out}");
    let px = &bytes[54..];
    assert!(px.len() >= 464 * 272 * 4, "short surface: {}", px.len());
    let nonblack = px
        .chunks_exact(4)
        .filter(|p| p[0] | p[1] | p[2] != 0)
        .count();
    eprintln!("S3 host-side nonblack={nonblack}");
    assert!(nonblack > 500, "captured BMP is ~black: {nonblack} px");
    let _ = std::fs::remove_dir_all(&work);
}

// ---- issue #34 slice C: REAL Pylon pixels (Update dispatch on the live obj)

#[test]
fn pylonmfd_update_pixels() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let Some(fx) = pylon_fixtures() else { return };
    let work = std::env::temp_dir().join(format!("orbiter_pyupd_{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let log = work.join("broker_calls.log");
    let out_bmp = work.join("pylon_capture.bmp");
    let out_bmp2 = work.join("pylon_capture.bmp.1");
    let _ = std::fs::remove_file(&out_bmp);
    let _ = std::fs::remove_file(&out_bmp2);
    let out_str = out_bmp.display().to_string();
    let (mut broker, port) = spawn_broker(
        &log,
        &[
            ("BROKER_MFDOPEN", "1"),
            ("ORBITER_BROKER_OUT", out_str.as_str()),
        ],
    );
    let out = probe_run(
        &work,
        port,
        Some(&fx),
        &format!(
            "{BUILD_BROKER_AND_CLASS}; cp /f/pylonmfd/Release/PylonMFD.dll /w/; \
             WINEDEBUG=-all timeout 60 wine /w/loadprobe32.exe /w/class_probe.dll \
                 call pyupd_entry 2>/dev/null"
        ),
    );
    let _ = broker.kill();
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    eprintln!("PYUPD_OUT:\n{out}");
    eprintln!("PYUPD_TRACE:\n{trace}");
    assert!(
        out.contains("PYUPD obj="),
        "live Pylon object never reached the fixture:\n{out}\ntrace:\n{trace}"
    );
    assert!(
        out.contains("f=0 nonblack=") && out.contains("f=1 nonblack="),
        "both draw frames must complete (crash = bounded first-divergence, \
         last trace line is the death point):\n{out}\ntrace:\n{trace}"
    );
    let read_px = |p: &Path| -> Vec<u8> {
        let bytes = std::fs::read(p).unwrap_or_else(|e| panic!("{} missing: {e}", p.display()));
        assert_eq!(&bytes[0..2], b"BM", "{} not a BMP", p.display());
        bytes[54..].to_vec()
    };
    let px1 = read_px(&out_bmp);
    let px2 = read_px(&out_bmp2);
    let nb = |px: &[u8]| {
        px.chunks_exact(4)
            .filter(|p| p[0] | p[1] | p[2] != 0)
            .count()
    };
    let (n1, n2) = (nb(&px1), nb(&px2));
    eprintln!("PYUPD host-side nonblack f0={n1} f1={n2}");
    assert!(n1 > 500, "frame 0 BMP ~black: {n1} px");
    assert!(n2 > 500, "frame 1 BMP ~black: {n2} px");
    // two-state proof: the frames differ because the HOST state changed
    // (focus record ISS -> PYLON-TEST), not because the fixture redrew.
    assert_ne!(px1, px2, "two host vessel states produced identical pixels");
    let _ = std::fs::remove_dir_all(&work);
}
