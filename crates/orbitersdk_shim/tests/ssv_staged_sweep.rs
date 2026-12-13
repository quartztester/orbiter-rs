// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T74 (issue #24): the STAGED SSV tree — a copy of the module sources
//! (scripts/ssv_stage.sh -> build/ssv_staged/) with patches/ssv-msvc-isms.patch
//! applied — sweeps to ZERO errors across all 313 TUs. The raw tree keeps its
//! raw pins (ssv_module_sweep.rs: 178 errors, both compiler walls documented
//! there and re-asserted here on a single TU); the raw checkout is NEVER
//! written to, staging is copy-then-patch.
//!
//! Why a patch and not a compiler flag/force-include (both walls re-verified
//! here):
//!   1. SSVlib Subsystem.h:442 mem-inits the DEPENDENT base Subsystem<TVessel>
//!      by the bare template name — an MSVC-only lookup extension. The minimal
//!      repro (tests/fixtures/ctad_repro.cpp) is rejected by gcc-12,
//!      conda-forge gcc-14.4 at c++17 AND c++20, and clang++-14 c++20, so the
//!      "gcc >= 14 fixes it" theory is FALSE; a force-include macro cannot
//!      work because the token sequence `Subsystem(a,b)` is also the ctor
//!      declaration (Subsystem.h:98) and the out-of-class definition (:254),
//!      where macro expansion breaks compilation.
//!   2. Five call sites pass rvalues to SSV's own member
//!      dps::SimpleGPCSoftware::WriteCOMPOOL_VD(unsigned, VECTOR3&) /
//!      WriteCOMPOOL_VS(unsigned, VECTOR3&) (StateVectorSoftware.cpp x3,
//!      OMSBurnSoftware.cpp x1 [VS overload, VGO / VGOMAG :2129],
//!      GNCUtilities.cpp x1); member lookup admits no overload slot, so the
//!      parameter becomes `const VECTOR3&` — read-only definitions, verified.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Same helper as ssv_module_sweep.rs — no other /root assumptions; absent
/// tree (CI, windows/macos) skips cleanly.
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

fn gxx() -> bool {
    Command::new("g++").arg("--version").output().is_ok()
}

/// Stage (wipe-and-restage idempotent) + staged sweep; returns module ->
/// (files, errors) parsed from the script's stdout. None = capability skip.
fn stage_and_sweep() -> Option<(
    std::collections::BTreeMap<String, (usize, usize)>,
    usize,
    usize,
)> {
    let root = ssv_modules_root()?;
    if !gxx() {
        eprintln!("SKIP: g++ absent");
        return None;
    }
    let repo = repo_root();
    let stage = Command::new("bash")
        .arg(repo.join("scripts/ssv_stage.sh"))
        .env(
            "SSV_SRC",
            root.join("SSVlib"), // keep the one SSV path source in one place
        )
        .output()
        .expect("ssv_stage.sh runs");
    assert!(
        stage.status.success(),
        "ssv_stage.sh failed: {}",
        String::from_utf8_lossy(&stage.stderr)
    );
    let sweep = Command::new("bash")
        .arg(repo.join("scripts/ssv_module_sweep_staged.sh"))
        .arg(repo.join("build/ssv_sweep_staged.json"))
        .output()
        .expect("staged sweep runs");
    assert!(
        sweep.status.success(),
        "staged sweep failed: {}",
        String::from_utf8_lossy(&sweep.stderr)
    );
    let txt = String::from_utf8_lossy(&sweep.stdout).into_owned();
    let mut mods = std::collections::BTreeMap::new();
    let mut total = (0usize, 0usize);
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("TOTAL errors=") {
            let (e, f) = rest.split_once(" files=").expect("TOTAL line shape");
            total = (e.parse().unwrap(), f.parse().unwrap());
        } else {
            let it: Vec<&str> = line.split_whitespace().collect();
            if it.len() == 3 && it[1].parse::<usize>().is_ok() {
                mods.insert(
                    it[0].to_string(),
                    (it[1].parse().unwrap(), it[2].parse().unwrap()),
                );
            }
        }
    }
    Some((mods, total.0, total.1))
}

/// THE T74 GATE: staged tree = 0 errors / 313 TUs, every module at zero.
#[test]
fn staged_ssv_tree_is_zero_errors() {
    let Some((mods, errors, files)) = stage_and_sweep() else {
        eprintln!("SKIP: SSV tree (SSV_SRC) or g++ absent");
        return;
    };
    assert_eq!(files, 313, "staged TU count must match the raw sweep");
    assert_eq!(
        errors, 0,
        "staged tree must hold at ZERO errors (patches/ssv-msvc-isms.patch \
         clears both documented walls); drift: {mods:?}"
    );
    for (m, (_, e)) in &mods {
        assert_eq!(*e, 0, "staged module {m} regressed");
    }
}

/// Both tests coexist: the raw checkout is byte-untouched (staging copies),
/// so its raw pins still stand — re-assert the raw Atlantis.cpp wall on one
/// cheap TU: exactly 1 error, and it IS Subsystem.h:442 (full raw tree pin =
/// ssv_module_sweep.rs, TOTAL 178).
#[test]
fn raw_tree_pins_unchanged_walls_still_stand() {
    let Some(root) = ssv_modules_root() else {
        eprintln!("SKIP: SSV tree absent");
        return;
    };
    if !gxx() {
        eprintln!("SKIP: g++ absent");
        return;
    }
    let repo = repo_root();
    // raw sources still hold BOTH wall tokens (patch applied only to copies)
    let sub = std::fs::read_to_string(root.join("SSVlib/include/Subsystem.h")).unwrap();
    assert!(
        sub.contains(": Subsystem(_director, \"[Empty]\")"),
        "raw Subsystem.h was modified — staging must be copy-then-patch"
    );
    let gpc = std::fs::read_to_string(root.join("OV/dps/Software/SimpleGPCSoftware.h")).unwrap();
    assert!(
        gpc.contains("inline void WriteCOMPOOL_VD(unsigned int addr, VECTOR3& val)"),
        "raw SimpleGPCSoftware.h was modified"
    );
    // raw Atlantis.cpp: exactly the one documented CTAD-class error
    let gen = Command::new("bash")
        .arg(repo.join("scripts/ssv_gen_meshres.sh"))
        .output()
        .unwrap();
    assert!(gen.status.success());
    let out = Command::new("g++")
        .args([
            "-fsyntax-only",
            "-std=c++14",
            "-w",
            "-fpermissive",
            "-DORBITERSDK_MSVC_MINMAX",
        ])
        .arg("-include")
        .arg(repo.join("crates/orbitersdk_shim/include/orbitersdk_compat.h"))
        .arg("-I")
        .arg(root.join("SSVlib/include"))
        .arg("-I")
        .arg(root.join("cJSON/inc"))
        .arg("-I")
        .arg(repo.join("crates/orbitersdk_shim/include"))
        .arg("-I")
        .arg(repo.join("build/compat-inc"))
        .arg("-I")
        .arg(repo.join("build/geninc"))
        .arg("-I")
        .arg(repo.join("build/meshres/OV"))
        .arg("-I")
        .arg(root.join("OV"))
        .arg(root.join("OV/Atlantis.cpp"))
        .output()
        .expect("g++ runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let n = stderr.lines().filter(|l| l.contains("error:")).count();
    assert_eq!(
        n, 1,
        "raw Atlantis.cpp must sit at EXACTLY the 1-error raw pin, got {n}"
    );
    assert!(
        stderr.contains("Subsystem.h:442"),
        "raw Atlantis.cpp's sole error must be the Subsystem.h:442 wall"
    );
    // staged Atlantis.cpp: that same TU, patched, compiles clean
    let stage = Command::new("bash")
        .arg(repo.join("scripts/ssv_stage.sh"))
        .env("SSV_SRC", root.join("SSVlib"))
        .output()
        .expect("ssv_stage.sh runs");
    assert!(stage.status.success(), "ssv_stage.sh failed");
    let staged = Command::new("g++")
        .args([
            "-fsyntax-only",
            "-std=c++14",
            "-w",
            "-fpermissive",
            "-DORBITERSDK_MSVC_MINMAX",
        ])
        .arg("-include")
        .arg(repo.join("crates/orbitersdk_shim/include/orbitersdk_compat.h"))
        .arg("-I")
        .arg(repo.join("build/ssv_staged/SSVlib/include"))
        .arg("-I")
        .arg(repo.join("build/ssv_staged/cJSON/inc"))
        .arg("-I")
        .arg(repo.join("crates/orbitersdk_shim/include"))
        .arg("-I")
        .arg(repo.join("build/compat-inc"))
        .arg("-I")
        .arg(repo.join("build/geninc"))
        .arg("-I")
        .arg(repo.join("build/meshres/OV"))
        .arg("-I")
        .arg(repo.join("build/ssv_staged/OV"))
        .arg(repo.join("build/ssv_staged/OV/Atlantis.cpp"))
        .output()
        .expect("g++ runs");
    let s = String::from_utf8_lossy(&staged.stderr);
    let n2 = s.lines().filter(|l| l.contains("error:")).count();
    assert_eq!(
        n2, 0,
        "staged Atlantis.cpp must compile clean, got {n2}: {s}"
    );
}

/// WHY the patch exists: the dependent-base mem-init repro is rejected by
/// EVERY compiler this project gates on (gcc-12 here; re-verified across
/// -std=c++14/17/20). Soft by design: if a future compiler accepts the
/// pattern (MSVC-style), that only shrinks the patch's necessity — note it,
/// do not fail.
#[test]
fn ctad_repro_still_rejected_by_host_gcc() {
    if !gxx() {
        eprintln!("SKIP: g++ absent");
        return;
    }
    let fixture = repo_root().join("crates/orbitersdk_shim/tests/fixtures/ctad_repro.cpp");
    // repo_root() canonicalizes; on Windows that yields a verbatim `\\?\D:\`
    // path the MSYS g++ front-end mangles (CI saw `\\ctad_repro.cpp`). The
    // stripped form is what cc1plus parses.
    let fixture_arg = {
        let s = fixture.display().to_string();
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
    };
    for std_ in ["c++14", "c++17", "c++20"] {
        let out = Command::new("g++")
            .args(["-fsyntax-only", "-w"])
            .arg(format!("-std={std_}"))
            .arg(&fixture_arg)
            .output()
            .expect("g++ runs");
        if out.status.success() {
            eprintln!(
                "NOTE: host g++ now ACCEPTS the dependent-base mem-init under \
                 -std={std_}; the Subsystem.h hunk of patches/ssv-msvc-isms.patch \
                 may someday be droppable — investigate before deleting."
            );
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            // Rejection wording is vendor-flavored: gcc says "does not have
            // any field named", clang (incl. Apple's /usr/bin/g++) says
            // "does not name a non-static data member or base class". The
            // test asserts REJECTION, not phrasing — but not any error: the
            // file must be found and the initializer specifically rejected,
            // else a path/toolchain breakage would silently "pass".
            assert!(
                !err.contains("No such file or directory"),
                "fixture not found under {std_}: {err}"
            );
            assert!(
                err.contains("does not have any field named")
                    || err.contains("does not name a non-static data member"),
                "unexpected rejection text under {std_}: {err}"
            );
        }
    }
}

/// Link proofs: staged ZERO-error TUs must link into loadable .so against
/// the shim (build/so_t74/: Atlantis.cpp single TU — the first linkable OV
/// file — LCC module, + 2 OV samples).
#[test]
fn t74_link_proofs_build() {
    let Some((_, errors, _)) = stage_and_sweep() else {
        eprintln!("SKIP: SSV tree (SSV_SRC) or g++ absent");
        return;
    };
    assert_eq!(errors, 0);
    let repo = repo_root();
    let build = Command::new("bash")
        .arg(repo.join("scripts/build_t74_linkproofs.sh"))
        // gcc-canonical like the sweep itself (ssv_module_sweep.rs policy:
        // clang coverage lives in the shim crate build, not the SSV sweeps)
        .env("CXX", "g++")
        .output()
        .expect("link-proof script runs");
    assert!(
        build.status.success(),
        "build_t74_linkproofs.sh failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let dir = repo.join("build/so_t74");
    for so in ["Atlantis.so", "LCC.so", "SimpleGPCSystem.so", "Mission.so"] {
        let p = dir.join(so);
        let meta = std::fs::metadata(&p).unwrap_or_else(|e| panic!("{so}: {e}"));
        assert!(meta.len() > 10_000, "{so} suspiciously small");
    }
    // Atlantis.so must actually define the OV class machinery (not an empty shell)
    let nm = Command::new("nm")
        .args(["-D", "--defined-only"])
        .arg(dir.join("Atlantis.so"))
        .output()
        .expect("nm runs");
    let defined = String::from_utf8_lossy(&nm.stdout);
    assert!(
        defined.contains("Atlantis"),
        "Atlantis.so defines no Atlantis symbols"
    );
}
