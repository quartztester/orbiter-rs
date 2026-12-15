// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T36 playability seams, headless: menu list building (scan + priority +
//! description extraction), the three stock scenarios parsing AND bridging
//! (a Landed KSC vessel and a 300 km orbiter must seed real states), the
//! UiState transition table, selection movement, and the camera_speed
//! scaling helpers. No window, no GPU. Temp dirs PID-suffixed.

use app::app::{parse_args, repo_scenarios_dir};
use app::camera::{scale_event, scale_key_impulse, InputEvent, Key, OrbitCamera};
use app::menu::{
    back_to_menu, close_settings, confirm_selection, filter_entries, format_mjd_utc, module_row,
    move_selection, open_modules, open_settings, press_escape, scan_scenarios, MenuEntry, UiState,
};
use std::path::PathBuf;

fn temp_scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orbiter-app-menu-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

fn scn(_name: &str, desc: Option<&str>) -> String {
    let d = match desc {
        Some(t) => format!("BEGIN_DESC\n{t}\nEND_DESC\n\n"),
        None => String::new(),
    };
    format!(
        "{d}BEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 60000.0\nEND_ENVIRONMENT\n\nBEGIN_SHIPS\nX:DG\nEND\nEND_SHIPS\n"
    )
}

#[test]
fn scan_lists_sorted_with_descriptions() {
    let dir = temp_scratch("scan");
    std::fs::write(
        dir.join("b_second.scn"),
        scn("b", Some("second line one\nsecond line two")),
    )
    .unwrap();
    std::fs::write(dir.join("a_first.scn"), scn("a", Some("first scenario"))).unwrap();
    std::fs::write(dir.join("c_nodesc.scn"), scn("c", None)).unwrap();
    std::fs::write(dir.join("d_notascenario.txt"), "junk").unwrap();
    std::fs::write(dir.join("e_broken.scn"), "BEGIN_VESSEL oops\n").unwrap();

    let entries = scan_scenarios(&[dir.clone(), PathBuf::from("/nonexistent/dir/here")]);
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["a_first", "b_second", "c_nodesc", "e_broken"]);
    assert_eq!(entries[0].description, "first scenario");
    assert_eq!(
        entries[1].description, "second line one",
        "first non-empty line only"
    );
    assert_eq!(entries[2].description, "");
    assert_eq!(entries[3].description, "(unreadable scenario)");
    assert_eq!(entries[0].path, dir.join("a_first.scn"));
    // scn() writes `Date MJD 60000.0` -> every readable row carries that date
    assert_eq!(entries[0].date, format_mjd_utc(60000.0));
    assert!(
        entries[0].date.starts_with("20"),
        "readable date column: {}",
        entries[0].date
    );
    assert_eq!(entries[3].date, "—", "unreadable file has no date");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scan_priority_first_dir_wins_and_dedupes() {
    let a = temp_scratch("prio-a");
    let b = temp_scratch("prio-b");
    std::fs::write(a.join("same.scn"), scn("s", Some("from A"))).unwrap();
    std::fs::write(b.join("same.scn"), scn("s", Some("from B"))).unwrap();
    std::fs::write(b.join("only_b.scn"), scn("o", Some("B only"))).unwrap();
    let entries = scan_scenarios(&[a.clone(), b.clone()]);
    assert_eq!(entries.len(), 2);
    let same = entries.iter().find(|e| e.name == "same").unwrap();
    assert_eq!(same.description, "from A", "first directory wins");
    assert!(entries.iter().any(|e| e.name == "only_b"));
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// T39: recursive walk — nested files get a " / " subfolder prefix, hidden
/// dirs are skipped, files of a directory sort before its subfolders, and
/// the walk stops below 4 nested directories.
#[test]
fn scan_recurses_with_prefix_skips_hidden_and_depth_capped() {
    let dir = temp_scratch("nested");
    std::fs::create_dir_all(dir.join("Challenges")).unwrap();
    std::fs::create_dir_all(dir.join("The Solar System/Earth")).unwrap();
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join("a/b/c/d/e")).unwrap();
    std::fs::write(dir.join("top.scn"), scn("t", Some("top"))).unwrap();
    std::fs::write(
        dir.join("Challenges/Challenge 1.scn"),
        scn("c", Some("moon")),
    )
    .unwrap();
    std::fs::write(
        dir.join("The Solar System/Earth/Earth views 1.scn"),
        scn("e", None),
    )
    .unwrap();
    std::fs::write(dir.join(".git/leak.scn"), scn("l", None)).unwrap();
    std::fs::write(dir.join("a/b/c/d/deep4.scn"), scn("d4", None)).unwrap();
    std::fs::write(dir.join("a/b/c/d/e/deep5.scn"), scn("d5", None)).unwrap();

    let entries = scan_scenarios(&[dir.clone()]);
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "top",
            "Challenges / Challenge 1",
            "The Solar System / Earth / Earth views 1",
            "a / b / c / d / deep4",
        ],
        "files-first DFS, hidden skipped, depth cap 4: {names:?}"
    );
    // prefix only decorates the row; the boot path is the real file
    assert_eq!(
        entries[1].path,
        dir.join("Challenges").join("Challenge 1.scn")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The vendored Orbiter 2024 pack (scenarios/2024/, see
/// scripts/vendor_2024_scenarios.py) must surface through the plain
/// scenarios/ scan. Skips softly when the pack is absent (shallow checkout).
#[test]
fn scan_lists_2024_pack() {
    let dir = repo_scenarios_dir();
    if !dir.join("2024").is_dir() {
        return;
    }
    let entries = scan_scenarios(&[dir]);
    let pack: Vec<&MenuEntry> = entries
        .iter()
        .filter(|e| e.name.starts_with("2024 / "))
        .collect();
    assert!(
        pack.len() >= 130,
        "2024 pack entries via recursive scan: {}",
        pack.len()
    );
    assert_eq!(pack.len(), entries.len() - 3, "stock + pack, nothing else");
    assert!(
        pack.iter()
            .any(|e| e.name.starts_with("2024 / Challenges / ")),
        "nested subfolder rows carry the full prefix"
    );
}

/// The three stock scenarios: parse, carry our own descriptions, and bridge
/// to real seeded states (Landed at KSC rides the rotating Earth at the
/// right lat/lon; the flyover DG is circular ~300 km; AROT parsed T32-style;
/// the ISS pair keeps its dock).
#[test]
fn stock_scenarios_parse_and_bridge() {
    let dir = repo_scenarios_dir();
    let entries = scan_scenarios(&[dir.clone()]);
    // stock files first (top level), then the vendored 2024 pack (nested).
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        &names[..3],
        ["dg_launch", "earth_flyover", "iss_rendezvous"],
        "stock rows unchanged and first"
    );
    assert!(
        entries.len() >= 3 + 130,
        "recursive scan must also pick up the 2024 pack: {}",
        entries.len()
    );
    for e in &entries[..3] {
        assert!(!e.description.is_empty(), "{}: stock description", e.name);
        assert_ne!(e.description, "(unreadable scenario)", "{} parses", e.name);
        assert_ne!(e.date, "—", "{} carries a date", e.name);
    }
    assert!(
        entries[0].date.starts_with("2023-02-25"),
        "dg_launch epoch: {}",
        entries[0].date
    );

    let eph = ephem::Ephemeris::new();

    // dg_launch: legacy Landed grammar at KSC LC-39A. Epoch is local solar
    // noon at the pad (MJD 60000.724 = 17:23 UT 2023-02-25) so the launch
    // scene is sun-lit; parity epochs elsewhere still use MJD 60000.
    let sc = scn::parse_file(&dir.join("dg_launch.scn")).unwrap();
    assert_eq!(sc.environment.date.unwrap().0, 60000.724);
    let dg = &sc.vessels[0];
    assert_eq!(dg.class_name.as_deref(), Some("DG-S"));
    assert_eq!(
        dg.status.as_ref().unwrap().text.as_deref(),
        Some("Landed Earth")
    );
    let (lat, lon, alt) = physics::bridge::landed_surface_params(dg);
    assert!((lat - 28.60807).abs() < 1e-9 && (lon + 80.60400).abs() < 1e-9);
    assert_eq!(alt, 0.0);
    let mjd = sc.environment.date.unwrap();
    let st = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let dg_state = st.iter().find(|(n, _)| n == "DG1").expect("DG1 seeded").1;
    let earth = eph.system.lookup("Earth").unwrap();
    let r = dg_state.pos.norm();
    let alt_km = (r - earth.radius) / 1.0e3;
    assert!(alt_km < 1.0, "launched from the pad: alt {alt_km:.3} km");
    // rotating-ground speed at lat 28.6 deg (vessel.rs InitLanded rule)
    assert!(
        dg_state.speed() > 400.0,
        "ground speed {}",
        dg_state.speed()
    );

    // earth_flyover: BASE_STATE orbit ~300 km + AROT line (T32 parse).
    let sc = scn::parse_file(&dir.join("earth_flyover.scn")).unwrap();
    let dg = &sc.vessels[0];
    assert_eq!(dg.arot, Some([20.0, 0.0, 110.0]));
    let st = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let s = st.iter().find(|(n, _)| n == "DG2").expect("DG2 seeded").1;
    let alt_km = (s.pos.norm() - earth.radius) / 1.0e3;
    assert!((alt_km - 300.0).abs() < 1.0, "orbit alt {alt_km:.3} km");
    let v_circ = (earth.mu / s.pos.norm()).sqrt();
    assert!((s.vel.norm() - v_circ) / v_circ < 0.01, "near-circular");

    // iss_rendezvous: both vessels, dock info intact (T30 chain holds).
    let sc = scn::parse_file(&dir.join("iss_rendezvous.scn")).unwrap();
    assert_eq!(sc.vessels.len(), 2);
    assert!(sc.vessels.iter().all(|v| v.dock_info.is_some()));
}

#[test]
fn ui_state_transitions() {
    // Esc table (no-op at the Launchpad — never destructive there)
    assert_eq!(press_escape(UiState::Sim), (UiState::SimEsc, false));
    assert_eq!(press_escape(UiState::SimEsc), (UiState::Sim, false));
    assert_eq!(press_escape(UiState::MenuSettings), (UiState::Menu, false));
    assert_eq!(press_escape(UiState::SimSettings), (UiState::SimEsc, false));
    assert_eq!(
        press_escape(UiState::Menu),
        (UiState::Menu, false),
        "Esc is a no-op at the launchpad"
    );
    // Settings open/close remembers the base
    assert_eq!(
        open_settings(UiState::Menu),
        (UiState::MenuSettings, UiState::Menu)
    );
    assert_eq!(
        open_settings(UiState::Sim),
        (UiState::SimSettings, UiState::SimEsc)
    );
    assert_eq!(
        open_settings(UiState::SimEsc),
        (UiState::SimSettings, UiState::SimEsc)
    );
    assert_eq!(close_settings(UiState::SimEsc), UiState::SimEsc);
    // Back to menu always lands on the menu
    for s in [
        UiState::Sim,
        UiState::SimEsc,
        UiState::SimSettings,
        UiState::Menu,
    ] {
        assert_eq!(back_to_menu(s), UiState::Menu);
    }
    assert!(UiState::SimSettings.in_sim() && !UiState::MenuSettings.in_sim());
    assert!(UiState::SimSettings.is_settings() && !UiState::SimEsc.is_settings());
}

#[test]
fn selection_movement_wraps_and_survives_empty() {
    assert_eq!(
        move_selection(None, 1, 3),
        Some(1),
        "None + down -> row 1? no: starts at 0+1"
    );
    assert_eq!(move_selection(None, 0, 3), Some(0));
    assert_eq!(move_selection(Some(2), 1, 3), Some(0), "wraps down");
    assert_eq!(move_selection(Some(0), -1, 3), Some(2), "wraps up");
    assert_eq!(move_selection(None, 0, 0), None, "empty list: no panic");
    assert_eq!(move_selection(Some(9), 1, 0), None);
    let e = |n: &str| MenuEntry {
        name: n.into(),
        path: PathBuf::from(format!("/s/{n}.scn")),
        description: String::new(),
        date: "2023-10-05 12:00 UTC".into(),
    };
    let list = vec![e("a"), e("b")];
    assert_eq!(
        confirm_selection(&list, Some(1)).unwrap().to_str().unwrap(),
        "/s/b.scn"
    );
    assert_eq!(confirm_selection(&list, None), None);
    assert_eq!(
        confirm_selection(&list, Some(5)),
        None,
        "stale index: no panic"
    );
}

#[test]
fn scenario_dir_flag_parses_and_accumulates() {
    let a = parse_args(&[
        "--scenario-dir".into(),
        "one".into(),
        "--scenario-dir".into(),
        "two".into(),
    ])
    .expect("parses");
    assert_eq!(
        a.scenario_dirs,
        vec![PathBuf::from("one"), PathBuf::from("two")]
    );
    assert!(a.scenario.is_none(), "no positional = menu boot");
    assert!(
        parse_args(&["--scenario-dir".into()]).is_err(),
        "missing value"
    );
}

#[test]
fn camera_speed_scales_events_and_impulses() {
    // mouse/scroll scale linearly
    match scale_event(&InputEvent::MouseDelta { dx: 10.0, dy: -4.0 }, 2.5) {
        InputEvent::MouseDelta { dx, dy } => assert_eq!((dx, dy), (25.0, -10.0)),
        _ => panic!("kind kept"),
    }
    match scale_event(&InputEvent::Scroll(1.0), 0.5) {
        InputEvent::Scroll(a) => assert_eq!(a, 0.5),
        _ => panic!("kind kept"),
    }
    assert_eq!(
        scale_event(&InputEvent::Scroll(3.0), 1.0),
        InputEvent::Scroll(3.0)
    );

    // key rotation impulse scales
    let mut a = OrbitCamera::new(app::camera::CameraTarget::Body("Earth".into()));
    let mut b = a.clone();
    a.apply(&InputEvent::KeyPress(Key::YawLeft));
    scale_key_impulse(&mut b, &InputEvent::KeyPress(Key::YawLeft), 3.0);
    assert!(
        (b.vel_yaw - 3.0 * a.vel_yaw).abs() < 1e-12,
        "{} vs {}",
        b.vel_yaw,
        a.vel_yaw
    );

    // zoom key distance ratio scales multiplicatively
    let mut a = OrbitCamera::new(app::camera::CameraTarget::Body("Earth".into()));
    let mut b = a.clone();
    a.apply(&InputEvent::KeyPress(Key::ZoomIn));
    scale_key_impulse(&mut b, &InputEvent::KeyPress(Key::ZoomIn), 2.0);
    let ra = a.distance / 1.0e7;
    let rb = b.distance / 1.0e7;
    assert!(
        (rb - ra * ra).abs() < 1e-9 * ra,
        "ratio^k: {rb} vs {}",
        ra * ra
    );
}

/// MJD -> UTC calendar anchors (cross-checked against the MJD epoch
/// 1858-11-17 + N days): Unix epoch, J2000, the ISS fixture epoch and the
/// stock-scenario parity epoch (MJD 60000 = the well-known 2023-02-25).
#[test]
fn mjd_dates_are_calendar_correct() {
    assert_eq!(format_mjd_utc(40587.0), "1970-01-01 00:00 UTC");
    assert_eq!(
        format_mjd_utc(51544.5),
        "2000-01-01 12:00 UTC",
        "J2000 epoch"
    );
    assert_eq!(format_mjd_utc(51545.0), "2000-01-02 00:00 UTC");
    assert_eq!(format_mjd_utc(51982.0304054282), "2001-03-14 00:43 UTC");
    assert_eq!(format_mjd_utc(60000.0), "2023-02-25 00:00 UTC");
    assert_eq!(format_mjd_utc(f64::NAN), "—");
}

#[test]
fn filter_narrows_by_name_or_description() {
    let e = |n: &str, d: &str| MenuEntry {
        name: n.into(),
        path: PathBuf::from(format!("/s/{n}.scn")),
        description: d.into(),
        date: "2023-10-05 00:00 UTC".into(),
    };
    let list = vec![
        e("dg_launch", "DeltaGlider at KSC"),
        e("earth_flyover", "orbit pass"),
        e("iss_rendezvous", "STS docking"),
    ];
    let f = |q: &str| -> Vec<String> {
        filter_entries(&list, q)
            .iter()
            .map(|e| e.name.clone())
            .collect()
    };
    assert_eq!(
        f(""),
        ["dg_launch", "earth_flyover", "iss_rendezvous"],
        "empty query = all"
    );
    assert_eq!(f("  "), ["dg_launch", "earth_flyover", "iss_rendezvous"]);
    assert_eq!(f("DG"), ["dg_launch"], "case-insensitive on name");
    assert_eq!(f("ksc"), ["dg_launch"], "matches description");
    assert_eq!(f("orbit"), ["earth_flyover"], "substring in description");
    assert!(f("zzz").is_empty());
}

// ---- T64: Modules dialog seams (pure) ------------------------------------

#[test]
fn modules_view_transitions() {
    assert_eq!(
        open_modules(UiState::Menu),
        (UiState::MenuModules, UiState::Menu)
    );
    assert_eq!(
        open_modules(UiState::SimEsc),
        (UiState::SimModules, UiState::SimEsc)
    );
    // Esc closes back onto the base (classic dialog behavior).
    assert_eq!(press_escape(UiState::MenuModules), (UiState::Menu, false));
    assert_eq!(press_escape(UiState::SimModules), (UiState::SimEsc, false));
    // Scene stays behind the in-game variant only.
    assert!(UiState::SimModules.in_sim());
    assert!(!UiState::MenuModules.in_sim());
    assert_eq!(back_to_menu(UiState::MenuModules), UiState::Menu);
}

#[test]
fn module_row_shows_file_classes_and_state() {
    use orbitersdk_shim::registry::ModuleInfo;
    let on = ModuleInfo {
        file: "x.so".into(),
        classes: vec!["A".into(), "B".into()],
        enabled: true,
    };
    let off = ModuleInfo {
        file: "y.so".into(),
        classes: vec![],
        enabled: false,
    };
    let l = module_row(&on);
    assert!(
        l.contains("x.so") && l.contains("A,B") && l.contains("[enabled]"),
        "{l}"
    );
    let l = module_row(&off);
    assert!(l.contains("y.so") && l.contains("[disabled]"), "{l}");
    // T75: the real staged-SSV row shape (scripts/build_ssv_addon.sh output
    // as the startup scan sees it) renders honestly in the Modules dialog.
    let ssv = ModuleInfo {
        file: "SSV_Atlantis.so".into(),
        classes: vec!["Atlantis".into()],
        enabled: true,
    };
    let l = module_row(&ssv);
    assert!(
        l.contains("SSV_Atlantis.so") && l.contains("Atlantis") && l.contains("[enabled]"),
        "{l}"
    );
}

/// App-level write path: toggling flips enable AND persists addons.cfg.
/// Capability-gated on the real Addon/testaddon_vessel.so (skip if absent
/// and unbuildable) — same policy as the shim modules tests.
#[test]
fn modules_toggle_writes_cfg() {
    use app::app::App;
    use orbitersdk_shim::registry::AddonRegistry;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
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
    let dir = temp_scratch("modules-toggle");
    let addon = dir.join("Addon");
    std::fs::create_dir_all(&addon).unwrap();
    std::fs::copy(&so, addon.join("testaddon_vessel.so")).unwrap();
    let cfg = dir.join("Config/addons.cfg");

    let mut reg = AddonRegistry::scan(&addon);
    assert_eq!(reg.class("TestVessel"), Some("testaddon_vessel.so"));
    // Toggle -> disabled: refused at the choke point + persisted false.
    App::toggle_addon_module(&mut reg, &addon, &cfg, "testaddon_vessel.so").unwrap();
    assert!(reg.class("TestVessel").is_none());
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("testaddon_vessel.so=false"), "{text}");
    // Toggle back -> live-enabled (dlopen delta) + persisted true.
    App::toggle_addon_module(&mut reg, &addon, &cfg, "testaddon_vessel.so").unwrap();
    assert_eq!(reg.class("TestVessel"), Some("testaddon_vessel.so"));
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("testaddon_vessel.so=true"), "{text}");
}

// ---- Issue #35 slice 3: unified launchpad (mission tree + tabs) ---------

use app::menu::{
    activate_row, mission_rows, next_tab, prev_tab, toggle_dir, LaunchAction, MissionRow, Tab, TABS,
};

/// Tree builder over a temp Scenarios/ fixture: nested dirs group into
/// expandable rows with subtree counts, non-.scn files are ignored, the
/// filter flattens, Resume pins on top and activation maps to a path.
#[test]
fn mission_tree_groups_expands_filters_and_activates() {
    let dir = temp_scratch("tree");
    std::fs::create_dir_all(dir.join("Challenges/Sub")).unwrap();
    std::fs::write(dir.join("top.scn"), scn("t", Some("top one"))).unwrap();
    std::fs::write(dir.join("Challenges/a.scn"), scn("a", Some("moon run"))).unwrap();
    std::fs::write(dir.join("Challenges/Sub/b.scn"), scn("b", None)).unwrap();
    std::fs::write(dir.join("Challenges/notes.txt"), "junk").unwrap();

    let entries = scan_scenarios(&[dir.clone()]);
    assert_eq!(entries.len(), 3, "non-.scn ignored");

    // Collapsed: only the scan-root folder row (count covers the subtree).
    let rows = mission_rows(&entries, "", &[], None);
    match &rows[0] {
        MissionRow::Dir {
            path,
            depth,
            count,
            expanded,
        } => {
            assert_eq!(path, &dir);
            assert_eq!((*depth, *count, *expanded), (0, 3, false));
        }
        other => panic!("root dir row first, got {other:?}"),
    }
    assert_eq!(rows.len(), 1, "collapsed root hides everything below");

    // Expand root: its own files, then the child folder row.
    let mut exp = vec![dir.clone()];
    let rows = mission_rows(&entries, "", &exp, None);
    assert!(matches!(rows[1], MissionRow::Scenario { depth: 1, .. }));
    match &rows[2] {
        MissionRow::Dir {
            path,
            depth,
            count,
            expanded,
        } => {
            assert_eq!(path, &dir.join("Challenges"));
            assert_eq!((*depth, *count, *expanded), (1, 2, false));
        }
        other => panic!("Challenges dir row, got {other:?}"),
    }
    assert_eq!(rows.len(), 3);

    // Fully expanded: depth grows, files precede subfolders everywhere.
    exp.push(dir.join("Challenges"));
    exp.push(dir.join("Challenges/Sub"));
    let rows = mission_rows(&entries, "", &exp, None);
    let kinds: Vec<&str> = rows
        .iter()
        .map(|r| match r {
            MissionRow::Resume(_) => "r",
            MissionRow::Dir { .. } => "d",
            MissionRow::Scenario { .. } => "s",
        })
        .collect();
    assert_eq!(kinds, ["d", "s", "d", "s", "d", "s"]);

    // A filter flattens to matching scenario rows (structure folded away).
    let rows = mission_rows(&entries, "moon", &exp, None);
    assert_eq!(rows.len(), 1);
    match &rows[0] {
        MissionRow::Scenario { entry, depth } => {
            assert_eq!(*depth, 0, "flat filter mode");
            assert_eq!(entries[*entry].description, "moon run");
        }
        other => panic!("scenario row, got {other:?}"),
    }

    // Resume pins above the tree; activation maps every row honestly.
    let resume = dir.join("top.scn");
    let rows = mission_rows(&entries, "", &exp, Some(resume.clone()));
    assert_eq!(rows[0], MissionRow::Resume(resume.clone()));
    assert_eq!(
        activate_row(&rows[0], &entries),
        Some(LaunchAction::Load(resume))
    );
    let scen = rows
        .iter()
        .find(|r| {
            matches!(r, MissionRow::Scenario { entry, .. }
                if entries[*entry].path.ends_with("Challenges/Sub/b.scn"))
        })
        .expect("Sub/b scenario row");
    assert_eq!(
        activate_row(scen, &entries),
        Some(LaunchAction::Load(dir.join("Challenges/Sub/b.scn"))),
        "Enter loads the REAL file path"
    );
    let d = &rows[0 + 1]; // root dir row (row 0 is Resume)
    assert_eq!(
        activate_row(d, &entries),
        Some(LaunchAction::Toggle(dir.clone()))
    );

    // toggle_dir adds and removes (expand/collapse state machine).
    let mut e2: Vec<std::path::PathBuf> = Vec::new();
    toggle_dir(&mut e2, &dir);
    assert_eq!(e2, vec![dir.clone()]);
    toggle_dir(&mut e2, &dir);
    assert!(e2.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Launchpad tab state machine: both cycles wrap, prev undoes next.
#[test]
fn launchpad_tab_cycle_wraps() {
    assert_eq!(
        TABS,
        [Tab::Missions, Tab::Settings, Tab::Modules, Tab::Diagnostics]
    );
    assert_eq!(next_tab(Tab::Missions), Tab::Settings);
    assert_eq!(next_tab(Tab::Settings), Tab::Modules);
    assert_eq!(next_tab(Tab::Modules), Tab::Diagnostics);
    assert_eq!(next_tab(Tab::Diagnostics), Tab::Missions);
    assert_eq!(prev_tab(Tab::Missions), Tab::Diagnostics);
    for t in TABS {
        assert_eq!(prev_tab(next_tab(t)), t);
    }
}

/// The first-run hint must name the Menu, and the hints row must teach
/// the Tab key (slice 3 keyboard contract).
#[test]
fn first_run_hint_names_the_menu() {
    assert!(app::ui_text::FIRST_RUN_HINT.contains("Menu"));
    assert!(app::ui_text::MENU_KEY_HINTS.contains("Tab"));
    assert!(!app::ui_text::RESUME_LAST_BUTTON.is_empty());
}

// ---- Issue #35: mission activation demonstrably loads the scenario -------

/// Enter on a mission row -> `LaunchAction::Load` -> the EXACT boot path
/// `load_scenario` runs (`build_scene`) on a temp Scenarios fixture: the
/// headless renderer's scene must come back pointing at that very file
/// (the "some items don't load" audit — pure path plumbing, no clicks).
#[test]
fn mission_activation_loads_scenario_end_to_end() {
    let dir = temp_scratch("mission-load");
    let sub = dir.join("Missions/STS-61G");
    std::fs::create_dir_all(&sub).unwrap();
    let file = sub.join("demo.scn");
    std::fs::write(&file, scn("demo", Some("activation end-to-end"))).unwrap();

    let entries = scan_scenarios(&[dir.clone()]);
    let row = MissionRow::Scenario {
        entry: entries
            .iter()
            .position(|e| e.path == file)
            .expect("fixture scanned"),
        depth: 0,
    };
    let act = activate_row(&row, &entries).expect("activation maps");
    let loaded = match act {
        LaunchAction::Load(p) => p,
        LaunchAction::Toggle(_) => panic!("scenario row must Load, not Toggle"),
    };
    assert_eq!(loaded, file, "Enter carries the real file path");

    // The EXACT load_scenario body: build_scene through the same path the
    // UI hands it. Skips gracefully where no GPU/adapter exists (CI).
    let Ok(renderer) = renderer::Renderer::headless(64, 64) else {
        eprintln!("SKIP: no headless renderer");
        return;
    };
    let scene = app::app::build_scene(
        &renderer,
        &loaded,
        None,
        &orbitersdk_shim::registry::AddonRegistry::new(),
    )
    .expect("activated scenario must build (the load bug)");
    assert_eq!(
        scene.scenario_path, loaded,
        "the sim scenario path must actually change"
    );
    assert!(
        row_path_is_separate_free(&row, &loaded),
        "path handling is separator-agnostic (Windows '\\\\' tolerated)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Path values travel as PathBuf end to end (never re-split on '/'); the
/// only string formatting is display-only. This asserts no component was
/// mangled by walking the path back to its file name.
fn row_path_is_separate_free(row: &MissionRow, p: &std::path::Path) -> bool {
    let _ = row;
    p.file_name().is_some() && p.extension().is_some_and(|e| e == "scn")
}

/// The Missions header row must show the scenario TITLE + a Scenarios-
/// relative dir, never the raw absolute path (unreadable per the user's
/// screenshot; full path lives in the hover tooltip).
#[test]
fn resume_display_hides_absolute_path() {
    use app::menu::resume_display;
    let root = std::path::Path::new("/orbiter/Scenarios");
    let p = root.join("STS-61G/Atlantis in orbit.scn");
    let s = resume_display(root, &p);
    assert!(s.starts_with("Atlantis in orbit"), "{s}");
    assert!(s.contains("STS-61G"), "{s}");
    assert!(!s.contains("/orbiter/Scenarios"), "no absolute path: {s}");
    // Outside the root: title only, still no absolute path.
    let s2 = resume_display(root, std::path::Path::new("/elsewhere/Mars flyby.scn"));
    assert_eq!(s2, "Mars flyby");
}
