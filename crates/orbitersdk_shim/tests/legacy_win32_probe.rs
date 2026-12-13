//! Legacy Win32 (x86-32) binary-addon load probe — issue #29 spike.
//!
//! Tiered proof that binary-only legacy addon DLLs (PE32 i386, imports the
//! classic Orbiter.exe API with MSVC-decorated names) load and execute
//! under wine-in-docker against a generated stub `Orbiter.exe`
//! (`scripts/wine_probe/mkstub.sh` + `orbiter.def`, 112 unique decorated
//! exports; oapiGetOrbiterVersion is linked to return the magic constant
//! below so an addon->host round trip is observable). The measured tier
//! verdicts and the lld/gcc/gas stub-link pitfalls this spike hit are
//! recorded in scratch/issue29_findings.md (result: T1-T4 all pass).
//!
//! Capability gates (same skip-print style as sdk2024_addons.rs):
//!   * unix + `ORBITER_LEGACY_PROBE=1` (opt-in; default run = SKIP-pass)
//!   * docker CLI + `wine32mgw:probe` image (scripts/wine_probe/Dockerfile.mingw)
//!   * Pylon binary fixtures for T3/T4 at $ORBITER_PYLON_DIR (default
//!     /root/workspace/addon_candidates/Pylon; machine-local, never
//!     committed — skip-printed when absent)
//!
//! T1/T2 need no fixtures: the own-classic fixture is built from
//! scripts/wine_probe/classic_probe.c inside the container.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Value the stub's oapiGetOrbiterVersion export is built to return
/// (MKSTUB_MAGIC, scripts/wine_probe/mkstub.sh). The value exists nowhere
/// but the stub export body, so a probe printing ret=20160 proves the
/// addon->host import thunk executed end to end.
const MAGIC: i32 = 20160;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn harness_dir() -> PathBuf {
    repo_root().join("scripts/wine_probe")
}

/// None = skip (reason printed). Checks env gate, docker CLI + probe image.
fn docker_probe_ready() -> Option<()> {
    if !cfg!(unix) {
        eprintln!("SKIP: wine probe path is unix-only");
        return None;
    }
    // shortcut: WIP harness for issue #29 — opt-in until the broker lands.
    if std::env::var("ORBITER_LEGACY_PROBE").is_err() {
        eprintln!(
            "SKIP: set ORBITER_LEGACY_PROBE=1 to run the legacy Win32 wine probe (issue #29 WIP)"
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

/// Path to the Pylon DLL fixtures (T3/T4), or None with a printed skip.
fn pylon_fixtures() -> Option<PathBuf> {
    let dir = std::env::var("ORBITER_PYLON_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/root/workspace/addon_candidates/Pylon"));
    if !dir.join("pylonmfd/Release/PylonMFD.dll").is_file()
        || !dir.join("pylon/Release/pylon3.dll").is_file()
    {
        eprintln!("SKIP: Pylon binary fixtures absent under {}", dir.display());
        return None;
    }
    Some(dir)
}

/// One container session: builds loadprobe32.exe + the magic-return stub
/// Orbiter.exe (+ Orbiter.lib import lib) with mingw/lld inside the image,
/// runs `fixture_cmd` (shell, runs with CWD=/w; /s=harness ro, /f=fixtures
/// ro when given) to materialise the DLL under test, then runs the wine
/// probe with `probe_args` as loadprobe32.exe's argv tail. Returns probe
/// stdout; `EXIT=...` appended on non-zero container exit.
fn wine_probe(fixture_cmd: &str, probe_args: &str, fixture_dir: Option<&Path>) -> String {
    // temp_dir()+PID: unique per test process, never a bare /tmp path.
    let work = std::env::temp_dir().join(format!("orbiter_wine_probe_{}", std::process::id()));
    std::fs::create_dir_all(&work).expect("create probe work dir");
    let script = format!(
        "set -e; wineboot --init >/dev/null 2>&1 || true; \
         i686-w64-mingw32-gcc -static -o /w/loadprobe32.exe /s/loadprobe.c; \
         cd /w; \
         MKSTUB_MAGIC='?oapiGetOrbiterVersion@@YAHXZ={MAGIC}' \
             sh /s/mkstub.sh /s/orbiter.def export.rsp > stub.s; \
         i686-w64-mingw32-gcc -c stub.s -o stub.o; \
         lld-link /MACHINE:X86 /DLL /NOENTRY /SAFESEH:NO stub.o @export.rsp \
             /IMPLIB:Orbiter.lib /OUT:Orbiter.exe; \
         {fixture_cmd}; \
         WINEDEBUG=-all wine /w/loadprobe32.exe {probe_args} 2>/dev/null; exit $?",
    );
    let mut cmd = Command::new("docker");
    cmd.args(["run", "--rm"])
        .arg("-v")
        .arg(format!("{}:/s:ro", harness_dir().display()))
        .arg("-v")
        .arg(format!("{}:/w", work.display()));
    if let Some(f) = fixture_dir {
        cmd.arg("-v").arg(format!("{}:/f:ro", f.display()));
    }
    let out = cmd
        .arg("wine32mgw:probe")
        .args(["bash", "-c", &script])
        .output()
        .expect("run wine probe container");
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        text.push_str(&format!(
            "EXIT={:?} stderr={}\n",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .last()
                .unwrap_or("")
        ));
    }
    text
}

/// T1/T2 fixture: hand asm (gcc would emit the asm() label for the
/// decorated import UNQUOTED and gas rejects it), linked against the stub
/// import lib so the PE32 output carries a REAL named Orbiter.exe import.
const OWN_FIXTURE_CMD: &str = "i686-w64-mingw32-gcc -c /s/classic_probe.s -o cp.o; \
     lld-link /MACHINE:X86 /DLL /NOENTRY /SAFESEH:NO cp.o \
     /EXPORT:probe_entry /OUT:classic_probe.dll Orbiter.lib";

/// The measured stub export surface: 112 unique decorated names (136 import
/// lines, 24 duplicated across the two DLLs). A regressed .def silently
/// breaks name resolution, so pin the count.
#[test]
fn stub_def_exports_the_measured_surface() {
    let def = std::fs::read_to_string(harness_dir().join("orbiter.def")).expect("orbiter.def");
    let n = def
        .lines()
        .filter(|l| l.trim_start().starts_with('"'))
        .count();
    assert_eq!(
        n, 112,
        "orbiter.def export count changed; re-measure issue #29"
    );
}

/// mkstub.sh must emit BOTH the full decorated label and the
/// one-'@'-component-stripped alias: lld resolves /EXPORT through its x86
/// symbol lookup, which searches the stripped form — without the alias the
/// stub never links and every LoadLibrary dies with err=126 (the exact
/// failure this spike was created from; do not 'simplify' it back).
#[test]
#[cfg_attr(
    windows,
    ignore = "mkstub.sh needs sh+binutils; wine legs are unix-only"
)]
fn mkstub_emits_lld_lookup_aliases() {
    let rsp = std::env::temp_dir().join(format!("orbiter_mkstub_rsp_{}", std::process::id()));
    let out = Command::new("sh")
        .arg(harness_dir().join("mkstub.sh"))
        .arg(harness_dir().join("orbiter.def"))
        .arg(&rsp)
        .output()
        .expect("run mkstub.sh");
    assert!(out.status.success(), "mkstub.sh failed: {:?}", out.stderr);
    let asm = String::from_utf8_lossy(&out.stdout);
    assert!(
        asm.contains("\"?oapiGetOrbiterVersion@@YAHXZ\":")
            && asm.contains("\"?oapiGetOrbiterVersion@\":"),
        "mkstub.sh lost the full-name or stripped-alias label (lld /EXPORT needs both)"
    );
    let _ = std::fs::remove_file(rsp);
}

/// T1: our own mingw-built classic-style PE32 DLL (import table really
/// binds ?oapiGetOrbiterVersion@@YAHXZ to Orbiter.exe) maps into wine.
/// Measured: LOAD_OK.
#[test]
fn t_legacy_t1_own_classic_dll_loads() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let out = wine_probe(OWN_FIXTURE_CMD, "classic_probe.dll", None);
    assert!(
        out.contains("LOAD_OK"),
        "T1 own classic fixture: expected LOAD_OK, got:\n{out}"
    );
}

/// T2: calling the fixture's entry executes the addon->host import thunk
/// and the magic survives the trip back. Measured: CALL_OK ret=20160.
#[test]
fn t_legacy_t2_oapi_round_trip_magic() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let out = wine_probe(OWN_FIXTURE_CMD, "classic_probe.dll call probe_entry", None);
    assert!(
        out.contains(&format!("CALL_OK probe_entry ret={MAGIC}")),
        "T2 oapi round-trip: expected CALL_OK probe_entry ret={MAGIC}, got:\n{out}"
    );
}

/// T3: the real Pylon release binaries map into wine against the ret-0
/// stub — the loader needs only name import resolution, not behavior.
/// Measured: LOAD_OK for both; each DLL's real entry export is present
/// (PylonMFD: InitModule; pylon3: classic vessel DLLCLBK ovcInit).
#[test]
fn t_legacy_t3_pylon_dlls_load() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let Some(fx) = pylon_fixtures() else { return };
    for (dll_rel, entry) in [
        ("pylonmfd/Release/PylonMFD", "InitModule"),
        ("pylon/Release/pylon3", "ovcInit"),
    ] {
        let name = std::path::Path::new(dll_rel)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let cp = format!("cp /f/{dll_rel}.dll /w/{name}.dll");
        let out = wine_probe(&cp, &format!("{name}.dll"), Some(&fx));
        assert!(
            out.contains("LOAD_OK"),
            "T3 {dll_rel}: expected LOAD_OK, got:\n{out}"
        );
        // a zero (missing) export prints '-> 0x00000000'
        assert!(
            out.contains(&format!("export {entry} -> 0x1"))
                || out.contains(&format!("export {entry} -> 0x7")),
            "T3 {dll_rel}: {entry} export missing/zero:\n{out}"
        );
    }
}

/// T4: the real addon entry point EXECUTES: PylonMFD's InitModule(NULL)
/// runs against the stub bodies and returns through the oapi it calls —
/// the magic 20160 leaks out as its return value, proving callback into
/// the host happened. Measured: CALL_OK InitModule ret=20160. Deeper
/// lifecycle (clbkMFDFunc with real MFD2 objects, vtable tier) NOT
/// attempted — MSVC class-layout emulation is the open cost, findings.
#[test]
fn t_legacy_t4_pylon_initmodule_runs() {
    let Some(()) = docker_probe_ready() else {
        return;
    };
    let Some(fx) = pylon_fixtures() else { return };
    let cp = "cp /f/pylonmfd/Release/PylonMFD.dll /w/PylonMFD.dll";
    let out = wine_probe(cp, "PylonMFD.dll call InitModule", Some(&fx));
    // No SEH in posix-threads mingw: a hard crash surfaces as no CALL line
    // + non-zero EXIT= appended by the harness.
    assert!(
        out.contains("CALL_OK InitModule"),
        "T4 InitModule did not survive the stub call: got:\n{out}"
    );
    let line = out
        .lines()
        .find(|l| l.starts_with("CALL_OK"))
        .unwrap_or("")
        .to_string();
    eprintln!("T4_INITMODULE_VERDICT: {line} (magic leak ret={MAGIC} expected)");
}
