// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T68 re-pin (issue #24 milestone 2): the T67 numbers counted `error:`
//! lines only, and a missing include (meshres_*.h generated at MSVC prebuild
//! upstream; DrawAPI.h; MSVC-style backslash includes) ABORTED the TU at the
//! first fatal — one counted line hid the real wall behind it. T68 builds
//! SSV's own ssvmeshc natively (scripts/ssv_gen_meshres.sh), replays its
//! vcxproj prebuild to produce build/meshres/*, adds build/compat-inc
//! backslash aliases and the DrawAPI.h/GDI shim surface, so every module now
//! compiles to its true syntax wall. Baselines below are the T68
//! re-measurements re-pinned at T69 (COMPOOL/XRSound/AnimState unmasking —
//! see baselines(); scripts/ssv_module_sweep.sh re-measures) UNDER THOSE
//! HEADERS — rule unchanged: only shrink goes down; SRB/OTS/IUS_SRM1/OBSS
//! pinned at 0, plus a dedicated single-TU pin for OV/Atlantis.cpp.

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
    // Baselines are gcc-canonical (curly-quote tallies are gcc
    // diagnostics); honoring CXX made a clang leg report spurious
    // baseline drift (ef74e75 follow-up). Clang coverage lives in the
    // shim crate build, not this sweep.
    let cxx = "g++".to_string();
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

/// module -> (files, T69 baseline error count; ZERO_MODULES stay at 0).
/// "T69 re-pin: COMPOOL.h (HALS2CPP replay), vendored XRSound.h and the
/// AnimState/BEACONLIGHTSPEC/handle/MESHVIS surface removed fatal-include
/// aborts and whole-class declaration errors across the tree. Counts that
/// ROSE (OV especially) are un-masked true walls — a fatal missing include
/// counts 1 and hides everything behind it (OV dps/GPC TUs aborted at
/// COMPOOL.h for the whole milestone). Counts that fell did so honestly.
/// Rule unchanged: only shrink goes down from here."
fn baselines() -> Vec<(&'static str, usize, usize)> {
    // T71 re-pin: the ssvmeshc CRLF fix (MSVC text-mode read strips CR; our
    // compat driver now normalizes the .msh input) made the generated
    // meshres_* symbols match upstream (GRP_X_VC, not GRP_X__VC) — this
    // dissolved the vc-group/MATERIAL naming wall tree-wide. OV 3945->1548.
    // T71b re-pin: groundpad/CT vocabulary round (VC hotspots + _R,
    // MESHGROUPEX/oapiMeshGroupEx, AddSpotLight/AddBeacon/SetVisibility,
    // GetAttachmentId/GetFlightStatus/GetClassNameA/GetYaw/GetGravityRef,
    // SetCameraShiftRange/moment scales, GetMeshTemplate/vccVis, global
    // pos/heading/time helpers, CALLBACK, strcpy_s) turned (root), ET, MLP
    // and Xenon_Lights ZERO; OV 1548->1262, CT 59->2 (the last CT/OV delta
    // came from max/min as MSVC MACROS after a comprehensive stdlib
    // pre-include shield — bare max/min shadowed by class members need the
    // macro, and later-parsed <unordered_map> etc. need the shield).
    // Zeros hold. Only shrink from here.
    // T72 re-pin: Surface/Sketchpad class round — DrawAPI.h now ships in
    // the Orbitersdk.h chain (incomplete oapi::Sketchpad 122->0), typed
    // GROUPEDITSPEC::Vtx + NTVERTEX normals (CISS 'void* not pointer-to-
    // object' 240->0), GDI batch (SetTextColor/Arc/TextOut/XFORM...),
    // oapiCreateSurfaceEx/OAPISURFACE_*, oapiCreateFontEx/oapiReleaseFont,
    // HUD_SURFACE/oapiSetHUD*, oapiGetMeshGroup, trivial VESSEL4 getters
    // (GetPitch/GetBank/GetAngularVel/...), global G, strcat_s 2/3-arg,
    // MFDAPI.h alias header, and mps fwd-decls in the force-included compat
    // header (SSV MSVC-PCH include order). OV 1262->361, tree 1273->403.
    // COUNTS THAT ROSE (LCC 2->16, IUS_SRM2 2->11, Centaur 2->10) are
    // un-masked true walls: the literal `MFDAPI.h: No such file` fatal abort
    // counted 1 per TU and hid everything behind it (T69 precedent). Only
    // shrink from here.
    // T73 re-pin: fixable-tail round. GDI batch #2 (LOWORD/HIWORD,
    // CreateFont charset/quality/pitch constants, GetDC/SetGraphicsMode/
    // GM_*/SRCPAINT/SRCAND/LOGBRUSH/HOLLOW_BRUSH), MFD surface completion
    // (MFDBUTTONMENU record + mnu tables, OAPI_MSG_MFD_*, MFD2 W/H/Title/
    // InvalidateDisplay, Register/Open/GetMode/SendKey/ProcessButton
    // fns), Sketchpad release/clear + 2024 CreateFontEx form, global
    // FontStyle enum (macro-poisoned `FontStyle::FONT_NORMAL` fixed),
    // REFFRAME + vector getters (Get*Vector/GetEquPos/GetPMI/HorizonRot/
    // GetAnimation...), VESSELSTATUS2 2005 counters, classic docking rig
    // (ODS), pad dialogs (DlgCtrl.h alias + oapi*Dialog + WM_*/IDC*),
    // lua\ shim headers (VAB), meshres subdir dirs + case-variant alias,
    // MSVC secure-str overload set, OAPI_KEY_F*/ESCAPE/SPACE, dot().
    // LC39/SLC6/VAB/LCC/IUS_SRM2/Centaur reach FULL ZERO (linkable,
    // build/so_t73/). OV 361->176: 171 CTAD + 5 'MSVC legacy rvalue-to-
    // non-const-ref binding' (SSV-internal member WriteCOMPOOL_VD signatures,
    // no overload slot exists — same compiler-wall class as CTAD, gcc-12
    // AND clang-14 reject under -fpermissive -fms-extensions; probe
    // verified). Tree 403->178. CT 2 = its two CTAD-pure files.
    vec![
        ("SRB", 1, 0),
        ("OTS", 1, 0),
        ("IUS_SRM1", 1, 0),
        ("OBSS", 1, 0),
        ("(root)", 2, 0),
        ("ET", 1, 0),
        ("MLP", 1, 0),
        ("Xenon_Lights", 1, 0),
        ("LC39", 1, 0),
        ("SLC6", 1, 0),
        ("VAB", 4, 0),
        ("IUS_SRM2", 2, 0),
        ("Centaur", 2, 0),
        ("LCC", 2, 0),
        ("CT", 13, 2),
        ("OV", 279, 176),
    ]
}

/// T69 single-TU pin: OV/Atlantis.cpp (issue #24 headline file).
/// Its ONE counted error is the fatal `#include <gcCoreAPI.h>` (D3D9Client's
/// classic-era gcCore SDK: SetupCustomCamera/WorldMatrix/CUSTOMCAM_DEFAULTS)
/// — genuinely absent from SSV and from the 2024 MIT tree (which ships only
/// the incompatible v2 gcCore.h). COMPOOL.h (HALS2CPP replay) and XRSound.h
/// (vendored MIT) already resolved; behind the abort sit 394 further errors,
/// the 2016 VC/HUD/MFD surface (VCHUDSPEC, HUDPAINTSPEC, MFDBUTTONMENU,
/// EXTMFDSPEC, NOTEHANDLE/DOCKHANDLE/CAMERAHANDLE, clbkVCMouseEvent family).
/// Pin is 1 = "exactly the gcCoreAPI wall, nothing else new". When a classic
/// gcCoreAPI re-declaration + the VC surface land, re-pin to 0.
/// T70 re-pin: the gcCoreAPI wall is GONE (include/gcCoreAPI.h re-declared
/// from SSV usage: gcGetCoreInterface/gcCore::{SetupCustomCamera,
/// DeleteCustomCamera,WorldMatrix}/CUSTOMCAM_DEFAULTS, warn-stub host).
/// T71 re-pin: 101 -> 1. The single-tu pin runs the REAL sweep flags, so
/// after (a) the ssvmeshc CRLF fix (generated GRP_*/MAT_* names now match
/// upstream), (b) SSVOptions double config getters (oapiReadItem_float
/// double overload), (c) mps fwd-decls for the SSME.h friend-injection
/// MSVC-ism (compat header), (d) AddExhaust/AddExhaustStream handle vs
/// UINT return split, (e) SetCameraMovement/SetAttachmentParams const-arg
/// signatures, (f) PSSpec amin/amax/ATM_PLIN, MFD_LANDING +
/// oapiDisableMFDMode, EXTMFDSPEC/GROUPREQUESTSPEC/MATERIAL records, the
/// GDI LoadBitmap/CreateDC stubs, VK scan-code fixes for the duplicate
/// OAPI_KEY aliases, VESSEL2 as real VESSEL4 base, and ~20 re-declared
/// vessel members, Atlantis.cpp stands at ONE error: SSVlib Subsystem.h:442
/// `EmptySubsystem<T> : Subsystem(...)` — unqualified dependent base in a
/// mem-initializer, an MSVC-ism gcc rejects even under -fpermissive
/// -fms-extensions and at -std=c++17/20 (CTAD-in-mem-init needs gcc >= 14;
/// this host has 12.2) and that lives in read-only SSVlib -> documented
/// hard wall. Pin 1 = exactly that error, nothing else.
#[test]
fn atlantis_single_tu_pin() {
    let Some(root) = ssv_modules_root() else {
        eprintln!("SKIP: SSV tree absent");
        return;
    };
    if !std::path::Path::new("/usr/bin/g++").exists()
        && std::process::Command::new("g++")
            .arg("--version")
            .output()
            .is_err()
    {
        eprintln!("SKIP: g++ absent");
        return;
    }
    let gen = repo_root().join("scripts/ssv_gen_meshres.sh");
    assert!(Command::new("bash")
        .arg(&gen)
        .output()
        .unwrap()
        .status
        .success());
    let f = root.join("OV/Atlantis.cpp");
    let out = Command::new("g++")
        .args([
            "-fsyntax-only",
            "-std=c++14",
            "-w",
            "-fpermissive",
            "-DORBITERSDK_MSVC_MINMAX",
        ])
        .arg("-include")
        .arg(repo_root().join("crates/orbitersdk_shim/include/orbitersdk_compat.h"))
        .arg("-I")
        .arg(root.join("SSVlib/include"))
        .arg("-I")
        .arg(root.join("cJSON/inc"))
        .arg("-I")
        .arg(repo_root().join("crates/orbitersdk_shim/include"))
        .arg("-I")
        .arg(repo_root().join("build/compat-inc"))
        .arg("-I")
        .arg(repo_root().join("build/geninc"))
        .arg("-I")
        .arg(repo_root().join("build/meshres/OV"))
        .arg("-I")
        .arg(root.join("OV"))
        .arg(&f)
        .output()
        .expect("g++ runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let n = stderr.lines().filter(|l| l.contains("error:")).count();
    assert!(
        n <= 1,
        "Atlantis.cpp: {n} errors > T71 pin 1 (sole allowed error: SSVlib \
         Subsystem.h:442 MSVC mem-init wall; only shrink goes down); first: {}",
        stderr.lines().find(|l| l.contains("error:")).unwrap_or("")
    );
    if n == 1 {
        let sole = stderr.lines().find(|l| l.contains("error:")).unwrap_or("");
        assert!(
            sole.contains("Subsystem.h:442"),
            "Atlantis.cpp's single remaining error must be the documented \
             SSVlib Subsystem.h:442 wall, got: {sole}"
        );
    }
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
    // T68: meshres_*.h headers + backslash-include aliases (generated from the
    // read-only SSV tree by our own replay of its MSVC prebuild step).
    let gen = repo_root().join("scripts/ssv_gen_meshres.sh");
    let genout = Command::new("bash")
        .arg(&gen)
        .output()
        .expect("gen script runs");
    assert!(
        genout.status.success(),
        "ssv_gen_meshres.sh failed: {}",
        String::from_utf8_lossy(&genout.stderr)
    );
    let meshres = repo_root().join("build/meshres");
    let compatinc = repo_root().join("build/compat-inc");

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
    let (meshres, compatinc) = (&meshres, &compatinc);
    let rootp = &root;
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
                            // meshres include dirs: generated headers live per
                            // top-level module; subdirs (OV/vc) roll up to it.
                            let dir = f.parent().unwrap();
                            let rel = dir.strip_prefix(rootp).unwrap_or(dir);
                            let first = rel.components().next();
                            let mut cmd = Command::new(cxx);
                            let out = cmd
                                .args([
                                    "-fsyntax-only",
                                    "-std=c++14",
                                    "-w",
                                    "-fpermissive",
                                    "-DORBITERSDK_MSVC_MINMAX",
                                ])
                                .arg("-include")
                                .arg(compat)
                                .arg("-I")
                                .arg(ssvlibinc)
                                .arg("-I")
                                .arg(cjsoninc)
                                .arg("-I")
                                .arg(inc)
                                .arg("-I")
                                .arg(compatinc)
                                .arg("-I")
                                .arg(repo_root().join("build/geninc"))
                                .arg("-I")
                                .arg(meshres.join(rel))
                                .arg("-I")
                                .arg(match first {
                                    Some(c) => meshres.join(c.as_os_str()),
                                    None => meshres.clone(),
                                })
                                .arg("-I")
                                .arg(dir)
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
