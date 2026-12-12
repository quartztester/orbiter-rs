// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T67 (issue #24 milestone 2) regression gate: per-module `-fsyntax-only`
//! error baselines for the SSV *module* trees (everything except SSVlib,
//! which ssvlib_compat_sweep.rs pins at zero). BEFORE T67 the wall was
//! ~2.5k errors; T67 added the classic SRB/OTS/IUS surface (COLOUR4,
//! LightEmitter, DEVMESHHANDLE, GROUPEDITSPEC, PARTICLESTREAMSPEC 2010
//! layout, clbkVisual*/clbkPostCreation, oapi* texture/mesh-edit fns),
//! taking SRB, OTS and IUS_SRM1 to ZERO.
//!
//! Baselines below are exact T67 measurements, re-measured by
//! scripts/ssv_module_sweep.sh. Rule: only shrink goes down — a module may
//! drop to fewer errors (header work), never more (regression). SRB/OTS/
//! IUS_SRM1 are pinned at exactly 0. Skips when the (external, read-only)
//! SSV checkout or a C++ compiler is absent; `SSV_SRC` (as in
//! ssvlib_compat_sweep.rs, default /root/workspace/SSV) overrides location.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn ssv_modules_root() -> Option<PathBuf> {
    // SSV_SRC in ssvlib_compat_sweep.rs points at .../Space Shuttle Vessel/
    // SSVlib; accept either that or its parent for this test.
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

fn cxx() -> Option<String> {
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    Command::new(&cxx)
        .arg("--version")
        .output()
        .is_ok()
        .then_some(cxx)
}

fn collect_cpp(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("module dir readable") {
        let p = e.ok().map(|e| e.path());
        if let Some(p) = p {
            if p.is_dir() {
                collect_cpp(&p, out);
            } else if p.extension().is_some_and(|x| x == "cpp") {
                out.push(p);
            }
        }
    }
}

/// module -> (files, T67 baseline error count; ZERO_MODULES stay at 0).
/// "T67 baseline, only shrink goes down."
fn baselines() -> Vec<(&'static str, usize, usize)> {
    vec![
        ("SRB", 1, 0),
        ("OTS", 1, 0),
        ("IUS_SRM1", 1, 0),
        ("ET", 1, 1),
        ("OBSS", 1, 1),
        ("MLP", 1, 1),
        ("Xenon_Lights", 1, 1),
        ("IUS_SRM2", 2, 2),
        ("Centaur", 2, 2),
        ("LCC", 2, 2),
        ("LC39", 1, 1),
        ("SLC6", 1, 1),
        ("VAB", 4, 4),
        ("CT", 13, 13),
        ("(root)", 2, 128),
        ("OV", 279, 1946),
    ]
}

#[test]
fn ssv_module_error_baselines_only_shrink() {
    let (Some(root), Some(cxx)) = (ssv_modules_root(), cxx()) else {
        eprintln!("SKIP: SSV tree (SSV_SRC) or C++ compiler absent");
        return;
    };
    let inc = repo_root()
        .join("crates/orbitersdk_shim/include")
        .canonicalize()
        .unwrap();
    let compat = inc.join("orbitersdk_compat.h");
    let ssvlibinc = root.join("SSVlib/include");
    let cjsoninc = root.join("cJSON/inc");

    // Gather TU lists per module (recursive; OV subdirs roll up into OV).
    let mut entries: Vec<_> = std::fs::read_dir(&root)
        .expect("SSV modules root readable")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    // (module, TU) pairs compiled in parallel below
    let mut jobs: Vec<(String, PathBuf)> = Vec::new();
    for e in entries {
        if !e.is_dir() {
            continue;
        }
        let name = e.file_name().unwrap().to_string_lossy().into_owned();
        // SSVlib pinned by ssvlib_compat_sweep.rs; Mission Editor is C#;
        // utils/cJSON/Chute are build tools or vendored C, not modules.
        if matches!(
            name.as_str(),
            "SSVlib"
                | "Mission Editor"
                | "utils"
                | "cJSON"
                | "Chute"
                | "docs"
                | "Meshes"
                | "Config"
                | "Doc"
                | "Install"
                | "Missions"
                | "Scenarios"
                | "Sound"
                | "Textures"
        ) {
            continue;
        }
        let mut files = Vec::new();
        collect_cpp(&e, &mut files);
        for f in files {
            jobs.push((name.clone(), f));
        }
    }
    // root-level TUs (BaseSSVPad.cpp, T0UmbilicalReference.cpp) -> "(root)"
    for e in std::fs::read_dir(&root).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() && p.extension().is_some_and(|x| x == "cpp") {
            jobs.push(("(root)".into(), p));
        }
    }

    // 313 TUs: compile on several threads (the tree exists on dev boxes
    // only; keeping the gate under a minute matters more than determinism
    // of error ORDER — we only sum counts).
    let (compat, ssvlibinc, cjsoninc, inc, cxx) = (&compat, &ssvlibinc, &cjsoninc, &inc, &cxx);
    let nthreads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);
    let chunks: Vec<Vec<(String, PathBuf)>> = (0..nthreads)
        .map(|_| Vec::new())
        .collect::<Vec<_>>()
        .into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            for (j, job) in jobs.iter().enumerate() {
                if j % nthreads == i {
                    c.push(job.clone());
                }
            }
            c
        })
        .collect();
    let mut partials: Vec<std::collections::BTreeMap<String, (usize, usize)>> =
        std::thread::scope(|s| {
            let handles: Vec<_> = chunks
                .iter()
                .map(|chunk| {
                    s.spawn(move || {
                        let mut local: std::collections::BTreeMap<String, (usize, usize)> =
                            Default::default();
                        for (name, f) in chunk {
                            let out = Command::new(cxx)
                                .args(["-fsyntax-only", "-std=c++14", "-w", "-fpermissive"])
                                .arg("-include")
                                .arg(compat)
                                .arg("-I")
                                .arg(ssvlibinc)
                                .arg("-I")
                                .arg(cjsoninc)
                                .arg("-I")
                                .arg(inc)
                                .arg("-I")
                                .arg(f.parent().unwrap())
                                .arg(f)
                                .output()
                                .expect("c++ runs");
                            let n = String::from_utf8_lossy(&out.stderr)
                                .lines()
                                .filter(|l| l.contains("error:"))
                                .count();
                            let e = local.entry(name.clone()).or_default();
                            e.0 += 1;
                            e.1 += n;
                        }
                        local
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
    let mut actual: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    for part in partials.drain(..) {
        for (k, v) in part {
            let e = actual.entry(k).or_default();
            e.0 += v.0;
            e.1 += v.1;
        }
    }

    for (module, files, baseline) in baselines() {
        let (af, ae) = actual
            .get(module)
            .unwrap_or_else(|| panic!("module {module} missing from SSV tree"));
        assert_eq!(*af, files, "module {module} TU count drifted from T67");
        if baseline == 0 {
            assert_eq!(*ae, 0, "module {module} must stay at ZERO errors");
        } else {
            assert!(
                *ae <= baseline,
                "module {module}: {ae} errors > T67 baseline {baseline} \
                 (T67 baseline, only shrink goes down)"
            );
        }
    }
}
