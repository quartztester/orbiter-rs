// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T36 Launchpad (main menu) + overlay-menu logic — pure data, zero egui/winit/wgpu:
//! scenario scanning ([`scan_scenarios`]), the [`UiState`] transition table
//! and selection movement, all headless-testable (tests/menu.rs). The egui
//! painting of these states lives in `app.rs` (the only GPU-facing module).

use std::path::{Path, PathBuf};

/// One selectable Launchpad row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    /// Display name (file stem, e.g. "dg_launch").
    pub name: String,
    /// Full path to the `.scn` (what the boot path is called with).
    pub path: PathBuf,
    /// First non-empty line of the scenario's DESCRIPTION block ("" if the
    /// file has none; "(unreadable scenario)" when parsing failed).
    pub description: String,
    /// Scenario epoch from the `Date MJD` line, formatted
    /// "YYYY-MM-DD HH:MM UTC" ("—" when the scenario has no Date).
    pub date: String,
}

/// Format an MJD as a readable UTC timestamp. Pure days/time split:
/// MJD 40587 == Unix epoch 1970-01-01 00:00 (calendar math via the standard
/// civil-from-days algorithm; pinned by the J2000 anchor in tests).
pub fn format_mjd_utc(mjd: f64) -> String {
    if !mjd.is_finite() {
        return "—".to_string();
    }
    let days = mjd.floor() - 40587.0;
    let secs = ((mjd - mjd.floor()) * 86400.0).floor().max(0.0) as i64;
    // Howard Hinnant civil_from_days (z shifted to the 0000-03-01 epoch).
    let z = days as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11], 0 == March
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        secs / 3600,
        (secs % 3600) / 60
    )
}

/// Issue #38: MET (mission elapsed time) seconds as `H+:MM:SS` (hours may
/// exceed 24; negative when reverse time runs past the scenario start).
/// Pure; pinned by tests/issue38_time_panel.rs.
pub fn format_met_secs(secs: f64) -> String {
    if !secs.is_finite() {
        return "—".to_string();
    }
    let t = secs.abs().floor() as i64;
    format!(
        "{}{:02}:{:02}:{:02}",
        if secs < 0.0 { "-" } else { "" },
        t / 3600,
        (t % 3600) / 60,
        t % 60
    )
}

/// Issue #38: MET clock — seconds since the scenario-load epoch (the host
/// has no separate sim clock; `Scene::start_mjd` captured at load is the
/// start MJD, so reverse flow can drive this negative, honestly).
pub fn met_seconds(start_mjd: f64, mjd: f64) -> f64 {
    (mjd - start_mjd) * 86400.0
}

/// Issue #38: one-frame snapshot of the time panel content for the egui
/// pass (`app.rs` computes it from the Scene — egui never borrows the
/// Scene directly, same pattern as the HUD `lines`/`mfd` vectors).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimePanelSnap {
    /// Panel open (O toggle).
    pub open: bool,
    /// Signed warp rate (0 = paused, neg = reverse).
    pub warp: f64,
    /// Mission clock: scenario MJD as UTC text (`format_mjd_utc`).
    pub mjd_utc: String,
    /// MET since scenario load, `H+:MM:SS` (`format_met_secs`).
    pub met: String,
}

/// Build [`TimePanelSnap`] (pure; pinned by tests/issue38_time_panel.rs).
pub fn time_panel_snap(open: bool, start_mjd: f64, mjd: f64, warp: f64) -> TimePanelSnap {
    TimePanelSnap {
        open,
        warp,
        mjd_utc: format_mjd_utc(mjd),
        met: format_met_secs(met_seconds(start_mjd, mjd)),
    }
}

/// First non-empty, trimmed line of free text ("" when none).
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

/// Collect `*.scn` under `dir` recursively: sorted files of a directory
/// first, then subdirectories (sorted, hidden ones skipped) in DFS order.
/// `rel` is the display prefix ("dir / sub"); the walk stops below
/// `depth` = 4 nested directories (upstream packs nest two levels deep).
fn walk_scn(dir: &Path, rel: &str, depth: usize, out: &mut Vec<(PathBuf, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = Vec::new();
    let mut sub: Vec<(PathBuf, String)> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let fname = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if depth < 4 && !fname.starts_with('.') {
                sub.push((
                    p.clone(),
                    if rel.is_empty() {
                        fname
                    } else {
                        format!("{rel}/{fname}")
                    },
                ));
            }
        } else if p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("scn")) {
            files.push(p);
        }
    }
    files.sort();
    out.extend(files.into_iter().map(|p| (p, rel.to_string())));
    sub.sort();
    for (d, r) in sub {
        walk_scn(&d, &r, depth + 1, out);
    }
}

/// Scan `dirs` (in priority order) for `*.scn` files, recursing into
/// subdirectories (depth cap 4, hidden dirs skipped): one row per file,
/// each directory's sorted files before its subfolders; the FIRST directory
/// listing a name wins (a --scenario-dir entry shadows the repo default).
/// Nested files get their subfolders as display prefix ("Challenges /
/// Challenge 1 ..."). Missing directories are skipped. A file that fails to
/// parse is still listed (it is loadable by nothing, but the user sees why
/// it is there) with `"(unreadable scenario)"`.
pub fn scan_scenarios(dirs: &[PathBuf]) -> Vec<MenuEntry> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<MenuEntry> = Vec::new();
    for dir in dirs {
        let mut found: Vec<(PathBuf, String)> = Vec::new();
        walk_scn(dir, "", 0, &mut found);
        for (path, rel) in found {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = if rel.is_empty() {
                stem
            } else {
                format!("{} / {stem}", rel.replace('/', " / "))
            };
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            let (description, date) = match scn::parse_file(&path) {
                Ok(sc) => {
                    let description = sc
                        .description
                        .as_ref()
                        .map(|d| first_line(&d.text))
                        .unwrap_or_default();
                    let date = sc
                        .environment
                        .date
                        .map(|m| format_mjd_utc(m.0))
                        .unwrap_or_else(|| "—".to_string());
                    (description, date)
                }
                Err(_) => ("(unreadable scenario)".to_string(), "—".to_string()),
            };
            out.push(MenuEntry {
                name,
                path,
                description,
                date,
            });
        }
    }
    out
}

/// Indices of rows whose name or description contains `query`
/// (case-insensitive; empty query = everything, order preserved).
pub fn filter_indices(entries: &[MenuEntry], query: &str) -> Vec<usize> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return (0..entries.len()).collect();
    }
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.name.to_ascii_lowercase().contains(&q)
                || e.description.to_ascii_lowercase().contains(&q)
        })
        .map(|(i, _)| i)
        .collect()
}

/// Launchpad filter box: rows whose name or description contains `query`
/// (case-insensitive; empty query = everything, order preserved).
pub fn filter_entries<'a>(entries: &'a [MenuEntry], query: &str) -> Vec<&'a MenuEntry> {
    filter_indices(entries, query)
        .into_iter()
        .map(|i| &entries[i])
        .collect()
}

// ---- Issue #35 slice 3: unified Launchpad (tabs + mission tree) ----------

/// Tab of the single-panel Launchpad (Missions | Settings | Modules |
/// Diagnostics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Missions,
    Settings,
    Modules,
    Diagnostics,
}

/// Tab order as painted in the tab strip.
pub const TABS: [Tab; 4] = [Tab::Missions, Tab::Settings, Tab::Modules, Tab::Diagnostics];

/// Tab-key cycle (wraps both directions).
pub fn next_tab(t: Tab) -> Tab {
    match t {
        Tab::Missions => Tab::Settings,
        Tab::Settings => Tab::Modules,
        Tab::Modules => Tab::Diagnostics,
        Tab::Diagnostics => Tab::Missions,
    }
}

/// Shift+Tab cycle.
pub fn prev_tab(t: Tab) -> Tab {
    match t {
        Tab::Missions => Tab::Diagnostics,
        Tab::Settings => Tab::Missions,
        Tab::Modules => Tab::Settings,
        Tab::Diagnostics => Tab::Modules,
    }
}

/// Tab-strip label: plain `base`, or "base (N)" when errors+warnings > 0
/// (the Diagnostics tab flags itself; pure so tests pin the format).
pub fn tab_label(base: &str, errors: usize, warnings: usize) -> String {
    let n = errors + warnings;
    if n > 0 {
        format!("{base} ({n})")
    } else {
        base.to_string()
    }
}

/// One visible row of the mission tree (Launchpad Missions tab).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MissionRow {
    /// Pinned "Resume last flight" row (path of the last loaded scenario).
    Resume(PathBuf),
    /// Folder row: subtree scenario count + open/closed state.
    Dir {
        path: PathBuf,
        depth: usize,
        count: usize,
        expanded: bool,
    },
    /// Scenario row: index into the scanned `entries` (title/date live
    /// there — description is the parsed title line, cheap header read)
    /// + tree depth for indenting (0 in flat filter mode).
    Scenario { entry: usize, depth: usize },
}

/// Add/remove a folder in the expanded set.
pub fn toggle_dir(expanded: &mut Vec<PathBuf>, dir: &Path) {
    match expanded.iter().position(|p| p == dir) {
        Some(i) => drop(expanded.remove(i)),
        None => expanded.push(dir.to_path_buf()),
    }
}

/// What activating (Enter / click) a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchAction {
    /// Boot this scenario (same path as Run / the CLI scenario arg).
    Load(PathBuf),
    /// Open/close this folder.
    Toggle(PathBuf),
}

/// Enter/click semantics for one row (`None` = stale scenario index).
pub fn activate_row(row: &MissionRow, entries: &[MenuEntry]) -> Option<LaunchAction> {
    match row {
        MissionRow::Resume(p) => Some(LaunchAction::Load(p.clone())),
        MissionRow::Dir { path, .. } => Some(LaunchAction::Toggle(path.clone())),
        MissionRow::Scenario { entry, .. } => entries
            .get(*entry)
            .map(|e| LaunchAction::Load(e.path.clone())),
    }
}

type DirMap = std::collections::BTreeMap<PathBuf, Vec<usize>>;

/// Direct child folders of `d` in scan order (dirs holding no direct
/// scenarios in between collapse: the deepest path segment wins the row
/// label, so the tree stays honest without empty middle rows).
fn child_dirs(dirs: &DirMap, d: &Path) -> Vec<PathBuf> {
    let mut c: Vec<PathBuf> = dirs
        .keys()
        .filter(|k| *k != d && k.starts_with(d))
        .filter(|k| {
            !dirs
                .keys()
                .any(|m| m != *k && m != d && k.starts_with(m) && m.starts_with(d))
        })
        .cloned()
        .collect();
    c.sort_by_key(|k| {
        (
            k.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            k.to_string_lossy().into_owned(),
        )
    });
    c
}

/// Scenarios in `d` + every descendant folder.
fn scn_count(dirs: &DirMap, d: &Path) -> usize {
    dirs.get(d).map(|v| v.len()).unwrap_or(0)
        + child_dirs(dirs, d)
            .iter()
            .map(|c| scn_count(dirs, c))
            .sum::<usize>()
}

fn emit_rows(
    dirs: &DirMap,
    expanded: &[PathBuf],
    d: &Path,
    depth: usize,
    out: &mut Vec<MissionRow>,
) {
    let exp = expanded.iter().any(|p| p == d);
    out.push(MissionRow::Dir {
        path: d.to_path_buf(),
        depth,
        count: scn_count(dirs, d),
        expanded: exp,
    });
    if !exp {
        return;
    }
    if let Some(files) = dirs.get(d) {
        out.extend(files.iter().map(|i| MissionRow::Scenario {
            entry: *i,
            depth: depth + 1,
        }));
    }
    for c in child_dirs(dirs, d) {
        emit_rows(dirs, expanded, &c, depth + 1, out);
    }
}

/// Visible Missions rows. `resume` (Some only when the file still exists)
/// pins the first row; a non-empty filter flattens to matching scenarios
/// (folder folding ignored — search outranks structure); an empty filter
/// renders the folder tree: one Dir row per directory holding scenarios
/// (sorted by folder name, files before subfolders), children visible
/// only under expanded parents.
pub fn mission_rows(
    entries: &[MenuEntry],
    filter: &str,
    expanded: &[PathBuf],
    resume: Option<PathBuf>,
) -> Vec<MissionRow> {
    let mut out = Vec::new();
    if let Some(p) = resume {
        out.push(MissionRow::Resume(p));
    }
    if !filter.trim().is_empty() {
        out.extend(
            filter_indices(entries, filter)
                .into_iter()
                .map(|entry| MissionRow::Scenario { entry, depth: 0 }),
        );
        return out;
    }
    let mut dirs: DirMap = Default::default();
    for (i, e) in entries.iter().enumerate() {
        let d = e.path.parent().map(Path::to_path_buf).unwrap_or_default();
        dirs.entry(d).or_default().push(i);
    }
    let mut roots: Vec<PathBuf> = dirs
        .keys()
        .filter(|k| !dirs.keys().any(|m| m != *k && k.starts_with(m)))
        .cloned()
        .collect();
    roots.sort();
    for r in roots {
        emit_rows(&dirs, expanded, &r, 0, &mut out);
    }
    out
}

/// "Resume last flight" row subtitle (issue #35): scenario TITLE plus its
/// directory relative to the Scenarios root ("Atlantis in orbit  (Space
/// Shuttle Vessel / Theoretical missions / STS-61G)"); paths outside the
/// root degrade to the bare title (the full path lives in a tooltip).
pub fn resume_display(root: &Path, path: &Path) -> String {
    let title = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rel_dir = path
        .strip_prefix(root)
        .ok()
        .and_then(|rel| rel.parent())
        .map(|d| d.display().to_string().replace(['/', '\\'], " / "))
        .unwrap_or_default();
    if rel_dir.trim().is_empty() {
        title
    } else {
        format!("{title}  ({rel_dir})")
    }
}

/// Which screen the app is painting / routing input to. `Menu` is the T36
/// boot state when no scenario is given; `Sim` is the classic boot state;
/// the `*Esc`/`*Settings` variants are overlays on top of their base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiState {
    /// Launchpad (scenario list + filter + Run/Settings, T36).
    Menu,
    /// Flying a scenario, no overlay.
    Sim,
    /// Sim with the Esc overlay menu open.
    SimEsc,
    /// Settings page opened from the main menu.
    MenuSettings,
    /// Settings page opened from the Sim Esc overlay.
    SimSettings,
    /// T64 Modules (addon enable) dialog opened from the Launchpad.
    MenuModules,
    /// T64 Modules dialog opened from the Sim Esc overlay.
    SimModules,
    /// Diagnostics log page opened from the Sim Esc overlay (the Launchpad
    /// shows it as a panel tab instead; Esc closes it back to the overlay).
    SimDiagnostics,
}

impl UiState {
    /// True when a scene is loaded underneath (input/sim-stepping active
    /// only in plain `Sim`; the scene still DRAWS behind the Sim overlays).
    pub fn in_sim(self) -> bool {
        matches!(
            self,
            UiState::Sim
                | UiState::SimEsc
                | UiState::SimSettings
                | UiState::SimModules
                | UiState::SimDiagnostics
        )
    }

    /// True when the settings page is up (over either base state).
    pub fn is_settings(self) -> bool {
        matches!(self, UiState::MenuSettings | UiState::SimSettings)
    }
}

/// Escape pressed: Sim -> overlay, overlay -> Sim, settings -> its base.
/// At the Launchpad Esc does nothing (the classic Launchpad never quits
/// from Escape — Q is the quit key). Always returns `quit = false`.
pub fn press_escape(s: UiState) -> (UiState, bool) {
    match s {
        UiState::Sim => (UiState::SimEsc, false),
        UiState::SimEsc => (UiState::Sim, false),
        UiState::MenuSettings => (UiState::Menu, false),
        UiState::SimSettings => (UiState::SimEsc, false),
        UiState::MenuModules => (UiState::Menu, false),
        UiState::SimModules => (UiState::SimEsc, false),
        UiState::SimDiagnostics => (UiState::SimEsc, false),
        UiState::Menu => (UiState::Menu, false),
    }
}

/// SETTINGS opened from `s`: returns `(settings state, base to return to)`.
pub fn open_settings(s: UiState) -> (UiState, UiState) {
    match s {
        UiState::Menu | UiState::MenuSettings => (UiState::MenuSettings, UiState::Menu),
        _ => (UiState::SimSettings, UiState::SimEsc),
    }
}

/// Close the settings page back onto the state it was opened from.
pub fn close_settings(from: UiState) -> UiState {
    from
}

/// T64 MODULES opened from `s`: returns `(modules state, base to return
/// to)` — same shape as [`open_settings`] (classic Launchpad Modules
/// button; the Esc overlay offers it too so addons are enable-able
/// in-game after launch).
pub fn open_modules(s: UiState) -> (UiState, UiState) {
    match s {
        UiState::Menu | UiState::MenuModules => (UiState::MenuModules, UiState::Menu),
        _ => (UiState::SimModules, UiState::SimEsc),
    }
}

/// Diagnostics opened from the Sim Esc overlay (the Launchpad has it as a
/// panel tab, so no Menu-base variant). Same shape as [`open_settings`].
pub fn open_diagnostics(_s: UiState) -> (UiState, UiState) {
    (UiState::SimDiagnostics, UiState::SimEsc)
}

/// T64 Modules dialog row label: "file — ClassA,ClassB [enabled]"
/// (disabled rows show "[disabled]"; classes are empty until a
/// start-disabled module is enabled — see shim ModuleInfo docs).
pub fn module_row(m: &orbitersdk_shim::registry::ModuleInfo) -> String {
    format!(
        "{} \u{2014} {} [{}]",
        m.file,
        if m.classes.is_empty() {
            "\u{2014}".to_string()
        } else {
            m.classes.join(",")
        },
        if m.enabled { "enabled" } else { "disabled" }
    )
}

/// "Back to main menu" from any state (the app drops the scene to match).
pub fn back_to_menu(_s: UiState) -> UiState {
    UiState::Menu
}

/// Menu list selection after `delta` arrow presses, wrapping; `None` in,
/// `None` out when the list is empty (never panics).
pub fn move_selection(cur: Option<usize>, delta: i32, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let n = len as i64;
    let base = cur.unwrap_or(0) as i64;
    let wrapped = ((base + delta as i64).rem_euclid(n)) as usize;
    Some(wrapped)
}

/// Row to load when Enter is pressed (`None` = nothing selected).
pub fn confirm_selection(entries: &[MenuEntry], sel: Option<usize>) -> Option<&Path> {
    sel.and_then(|i| entries.get(i)).map(|e| e.path.as_path())
}

/// Keybinding help rows, mirroring `app::key_action` + the app's own
/// menu/Esc key handling EXACTLY (menu text must never invent bindings).
/// `(keys, action)` pairs, painted verbatim in the Launchpad help table.
/// Keys stay here (ids); action prose is owned by [`crate::ui_text`]
/// (issue #20 string table).
pub const KEYMAP: &[(&str, &str)] = &[
    ("C", crate::ui_text::PILOT_TOGGLE_ACTION),
    ("W/S, Up/Down", crate::ui_text::FLY_PITCH_ACTION),
    ("A/D, Left/Right", crate::ui_text::FLY_YAW_ACTION),
    ("Z / V", crate::ui_text::FLY_ROLL_ACTION),
    ("W/S + A/D (look)", crate::ui_text::CAM_ORBIT_KEYS_ACTION),
    ("Q / E", crate::ui_text::CAM_ZOOM_WHEEL_ACTION),
    ("mouse wheel", crate::ui_text::CAM_ZOOM_WHEEL_ACTION),
    ("mouse drag (look)", crate::ui_text::CAM_ORBIT_ACTION),
    ("T / G", crate::ui_text::THROTTLE_UP_DOWN),
    ("X", crate::ui_text::ENGINE_CUTOFF_ACTION),
    ("P / R / H", crate::ui_text::PRO_RET_HOLD_ACTION),
    ("[ / ]", crate::ui_text::WARP_SLOWER_FASTER),
    ("O", crate::ui_text::TIME_PANEL_ACTION),
    ("F", crate::ui_text::FOCUS_NEXT_ACTION),
    ("F9", crate::ui_text::SAVE_SCENARIO_ACTION),
    ("Esc", crate::ui_text::MENU_OVERLAY_ACTION),
    ("M", crate::ui_text::MODULES_ACTION),
];

/// T45 (issue #1) default gamepad bindings, mirroring
/// `pad_registry::{axis_role, button_action}` EXACTLY (display text must
/// never invent bindings; tests/gamepad.rs pins the parity). Pad ids
/// follow the XInput-style 1-based order documented in `pad_registry`.
/// Keys stay here (ids); action prose is owned by [`crate::ui_text`].
pub const PADMAP: &[(&str, &str)] = &[
    ("left stick X", crate::ui_text::PAD_ROLL_ACTION),
    ("left stick Y", crate::ui_text::PAD_PITCH_ACTION),
    ("right stick X", crate::ui_text::PAD_YAW_ACTION),
    ("right stick Y", crate::ui_text::PAD_THROTTLE_ANALOG_ACTION),
    ("LT / RT", crate::ui_text::THROTTLE_UP_DOWN),
    ("A", crate::ui_text::PAD_AP_CYCLE_ACTION),
    ("B", crate::ui_text::PAD_CUTOFF_ACTION),
    ("X", crate::ui_text::PAD_PROGRADE_ACTION),
    ("Y", crate::ui_text::PAD_BRAKE_ACTION),
    ("Start", crate::ui_text::PAD_MENU_ACTION),
];
