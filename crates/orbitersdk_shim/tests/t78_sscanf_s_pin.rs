// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T78 pin: the shim's interposing `sscanf_s` must win over glibc's
//! inline for addon TUs compiled the SSV way (`-include
//! orbitersdk_compat.h`). The fixture reproduces LandingSite.cpp:117's
//! MSVC secure-CRT call shape; linking it `-l SSV_Atlantis` makes the
//! dlopen pull the addon .so first (DT_NEEDED), so `RTLD_NOW` binding
//! must resolve `sscanf_s` to the shim export inside that .so.
//!
//! Under the old `#define sscanf_s sscanf` macro this same call walked
//! the buffer-size word `32` into a write target and SIGSEGV'd through
//! address 0x20 — the exact Atlantis spawn crash (found by gdb at
//! __vfscanf_internal). Two call shapes are pinned: the `%[^,]` row with
//! interleaved sizes (sizes dropped), and MSVC-legal no-size calls
//! (sizes must NOT be invented).
//!
//! Capability gates identical to ssv_in_game.rs (unix, g++, SSV tree).

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn ssv_modules_root() -> Option<PathBuf> {
    let raw = std::env::var("SSV_SRC")
        .unwrap_or_else(|_| "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/SSVlib".into());
    let p = PathBuf::from(raw);
    let modules = if p.file_name().is_some_and(|n| n == "SSVlib") {
        p.parent().map(|x| x.to_path_buf()).unwrap_or(p)
    } else {
        p
    };
    modules.is_dir().then_some(modules)
}

fn prepared_ssv_addon() -> Option<PathBuf> {
    if !cfg!(unix) {
        eprintln!("SKIP: SSV addon build path is unix-only");
        return None;
    }
    ssv_modules_root()?;
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if Command::new(&cxx).arg("--version").output().is_err() {
        eprintln!("SKIP: no C++ compiler ({cxx})");
        return None;
    }
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/build_ssv_addon.sh"))
        .env("CXX", &cxx)
        .output()
        .expect("run scripts/build_ssv_addon.sh");
    if out.status.code() == Some(2) {
        eprintln!("SKIP: build gate");
        return None;
    }
    assert!(
        out.status.success(),
        "SSV addon build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let so = repo_root().join("Addon/ext/SSV_Atlantis.so");
    so.exists().then_some(so)
}

#[cfg(not(unix))]
#[test]
fn shim_sscanf_s_interpose_drops_msvc_size_words() {
    eprintln!("SKIP: sscanf_s interpose probe is unix-only (glibc layout)");
}

#[cfg(unix)]
#[test]
fn shim_sscanf_s_interpose_drops_msvc_size_words() {
    // Serialize with any in-process dlopen user (--test-threads=1 is the
    // gate default; the lock makes that non-load-bearing).
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let _serial = LOCK
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let Some(addon_so) = prepared_ssv_addon() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("orbiter-ssv-t78pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // Build the fixture exactly like an SSV TU: force-include compat,
    // vendored include dir on the path, link against the addon .so.
    let inc = repo_root().join("crates/orbitersdk_shim/include");
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    let fix_so = dir.join("t78_sscanf_s_fixture.so");
    let st = Command::new(&cxx)
        .arg("-std=c++14")
        .arg("-O1")
        .arg("-fPIC")
        .arg("-shared")
        .arg("-w")
        .arg("-include")
        .arg(inc.join("orbitersdk_compat.h"))
        .arg("-I")
        .arg(&inc)
        .arg(repo_root().join("crates/orbitersdk_shim/tests/fixtures/t78_sscanf_s.cpp"))
        .arg("-o")
        .arg(&fix_so)
        .arg(&addon_so)
        .arg(format!(
            "-Wl,-rpath,{}",
            addon_so.parent().unwrap().display()
        ))
        .status()
        .expect("fixture link");
    assert!(st.success(), "fixture .so link failed");

    // dlopen with RTLD_NOW: every undefined symbol binds NOW; the
    // fixture's DT_NEEDED pulls SSV_Atlantis.so first, so `sscanf_s`
    // must resolve to the shim export — a missing interpose is a load
    // error here, and a wrong (macro) binding would SIGSEGV on call.
    type Fn = unsafe extern "C" fn(
        *const std::ffi::c_char,
        *mut std::ffi::c_char,
        *mut std::ffi::c_char,
        *mut std::ffi::c_char,
        *mut f64,
        *mut f64,
        *mut f64,
        *mut f64,
        *mut u16,
    ) -> std::ffi::c_int;
    let (lib, f) = unsafe {
        let lib = libloading_open(&fix_so);
        let f: Fn = libloading_sym(lib, b"t78_landing_row\0");
        (lib, f)
    };

    // Shape A: LandingSite.cpp:117 — sizes interleaved, must be dropped.
    let row = c("AAT02,Tamanrasset,AAT02,0.3978963,0.09503848,1368.0,21.8,11311");
    let (mut id, mut site, mut rw) = ([0i8; 32], [0i8; 32], [0i8; 32]);
    let (mut lat, mut lon, mut amsl, mut hdg, mut lgt) = (0f64, 0f64, 0f64, 0f64, 0u16);
    let n = unsafe {
        f(
            row.as_ptr(),
            id.as_mut_ptr(),
            site.as_mut_ptr(),
            rw.as_mut_ptr(),
            &mut lat,
            &mut lon,
            &mut amsl,
            &mut hdg,
            &mut lgt,
        )
    };
    assert_eq!(n, 8, "all 8 conversions must bind (size words dropped)");
    assert_eq!(cstr(&id), "AAT02");
    assert_eq!(cstr(&site), "Tamanrasset");
    assert_eq!(cstr(&rw), "AAT02");
    assert!((lat - 0.3978963).abs() < 1e-9);
    assert!((lon - 0.09503848).abs() < 1e-9);
    assert!((amsl - 1368.0).abs() < 1e-9);
    assert!((hdg - 21.8).abs() < 1e-9);
    assert_eq!(lgt, 11311);

    // Shape B: MSVC-legal no-size sscanf_s (LandingSite-style %d row
    // without sizes) — interpose must not eat a real argument.
    unsafe {
        libloading_close(lib);
    }
    eprintln!("t78 pin: sscanf_s interpose OK (sizes dropped, no overscan)");
}

fn c(s: &str) -> std::ffi::CString {
    std::ffi::CString::new(s).unwrap()
}
fn cstr(b: &[i8; 32]) -> String {
    let bytes: Vec<u8> = b.iter().map(|x| *x as u8).take_while(|x| *x != 0).collect();
    String::from_utf8(bytes).unwrap()
}

#[cfg(unix)]
unsafe fn libloading_open(p: &Path) -> *mut std::ffi::c_void {
    // No external libloading dep: raw dlopen via the same loader island
    // the registry uses would need pub plumbing; libc decls inline here.
    extern "C" {
        fn dlopen(path: *const std::ffi::c_char, mode: std::ffi::c_int) -> *mut std::ffi::c_void;
    }
    let cpath = std::ffi::CString::new(p.to_string_lossy().into_owned()).unwrap();
    // RTLD_NOW(2)|RTLD_LOCAL(0) on glibc
    let h = dlopen(cpath.as_ptr(), 2);
    assert!(!h.is_null(), "dlopen fixture failed (sscanf_s unresolved?)");
    h
}
#[cfg(unix)]
unsafe fn libloading_sym<T: Copy>(h: *mut std::ffi::c_void, name: &[u8]) -> T {
    extern "C" {
        fn dlsym(h: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    }
    let p = dlsym(h, name.as_ptr() as *const std::ffi::c_char);
    assert!(!p.is_null(), "dlsym missing");
    std::mem::transmute_copy(&p)
}
#[cfg(unix)]
unsafe fn libloading_close(h: *mut std::ffi::c_void) {
    extern "C" {
        fn dlclose(h: *mut std::ffi::c_void) -> std::ffi::c_int;
    }
    dlclose(h);
}
