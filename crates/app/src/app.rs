// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! The ONLY winit/wgpu-facing module of the app crate (task rule): winit
//! event loop + window, a surface-capable [`renderer::Renderer`], the
//! scenario -> [`renderer::scenario_items`] render loop, camera input
//! events -> [`renderer::RenderView`], and a minimal egui HUD overlay.
//!
//! egui integration approach (documented decision): `egui-wgpu` 0.38 pins
//! `wgpu` 30 while this workspace is on `wgpu` 31 — two wgpu majors cannot
//! share one device/queue, so instead of a second GPU stack the app keeps
//! `egui` + `egui-winit` (pure CPU tessellation + winit input) and paints
//! the tessellated primitives with the small [`EguiPainter`] below on the
//! renderer's existing device/queue. The painter mirrors egui-wgpu's
//! contract exactly: 20-byte pos/uv/Uint32-color vertices, premultiplied
//! One/OneMinusSrcAlpha blend, gamma framebuffer (non-sRGB swapchain),
//! scissor per primitive. `Primitive::Clear`/`Callback` are skipped (the
//! HUD only emits label/panel meshes).
//!
//! Headless rule: everything that can touch a window lives behind [`run`];
//! the logic it drives is in `camera.rs`/`hud.rs`, fully tested headless.

use crate::camera::{self, CameraTarget, OrbitCamera};
use crate::config::{Config, PresentChoice};
use crate::controls::{self, Attitude, Controls, Event as CEvent, KeyAction};
use crate::hud::{self, Hud};
use crate::menu::{self, MenuEntry, UiState};
use crate::pad_registry;
use crate::ui_text;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// Parsed command line:
/// `orbiter-app [scn] [--vessel NAME] [--width N] [--height N] [--shot OUT.png]
/// [--frames N] [--capture OUT.png] [--input-script FRAME:KEY[+...]]
/// [--save-dir DIR] [--scenario-dir DIR]`.
/// T36: the scenario is OPTIONAL — without one the app boots to the main
/// menu (scenario list from `scenarios/` + every `--scenario-dir`).
#[derive(Clone, Debug)]
pub struct Args {
    pub scenario: Option<std::path::PathBuf>,
    pub vessel: Option<String>,
    pub width: u32,
    pub height: u32,
    /// T20b: render one headless frame to this PNG and exit (no window).
    pub shot: Option<std::path::PathBuf>,
    /// T22: exit (exit 0) after this many real window frames.
    pub frames: Option<u32>,
    /// T22: on the last frame, read back the surface frame incl. the egui
    /// HUD to this PNG (windowed path only; pairs with `--frames`).
    pub capture: Option<std::path::PathBuf>,
    /// `--input-script FRAME:KEY[+...]` playtest feed (`^KEY` = release).
    pub input_script: Option<String>,
    /// T27: F9 scenario saves land here (default: directory of the loaded
    /// scenario, filename `<stem>_saved_<unixts>.scn`). CLI wins over the
    /// persisted `save_dir` setting.
    pub save_dir: Option<std::path::PathBuf>,
    /// T36: extra scenario search directories (repeatable), listed before
    /// the repo `scenarios/` dir in the main menu.
    pub scenario_dirs: Vec<std::path::PathBuf>,
    /// T36: true when `--width`/`--height` were passed (CLI then wins over
    /// the persisted `resolution` setting).
    pub resolution_explicit: bool,
}

/// Fixtures root: exe-sibling `fixtures/` (zip layout, staged by
/// assemble_dist_win.sh) when present, else the compile-time dev checkout
/// path. The baked CARGO_MANIFEST_DIR path does not exist on user machines.
pub fn fixtures_root() -> std::path::PathBuf {
    let dev = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    crate::paths::pick_fixtures_root(crate::paths::exe_dir().as_deref(), &dev)
}

fn repo_fixture(name: &str) -> std::path::PathBuf {
    fixtures_root().join(name)
}

/// T36: repo `scenarios/` dir shipped in-tree (stock scenario files).
pub fn repo_scenarios_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios")
}

impl Default for Args {
    fn default() -> Self {
        Args {
            scenario: None,
            vessel: None,
            width: 1280,
            height: 720,
            shot: None,
            frames: None,
            capture: None,
            input_script: None,
            save_dir: None,
            scenario_dirs: Vec::new(),
            resolution_explicit: false,
        }
    }
}

/// Parse argv (after the program name). `Err(message)` = usage error.
pub fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut i = 0;
    while i < argv.len() {
        let flag = argv[i].as_str();
        let next = |what: &str| -> Result<String, String> {
            argv.get(i + 1)
                .cloned()
                .ok_or_else(|| format!("{what} needs a value"))
        };
        match flag {
            "--vessel" => a.vessel = Some(next("--vessel")?),
            "--shot" => a.shot = Some(std::path::PathBuf::from(next("--shot")?)),
            "--capture" => a.capture = Some(std::path::PathBuf::from(next("--capture")?)),
            "--input-script" => {
                let s = next("--input-script")?;
                parse_script(&s)?; // validate now; stored raw for App::new
                a.input_script = Some(s);
            }
            "--save-dir" => a.save_dir = Some(std::path::PathBuf::from(next("--save-dir")?)),
            "--scenario-dir" => a
                .scenario_dirs
                .push(std::path::PathBuf::from(next("--scenario-dir")?)),
            "--frames" => {
                a.frames = Some(
                    next("--frames")?
                        .parse()
                        .map_err(|_| "--frames: bad number")?,
                )
            }
            "--width" => {
                a.width = next("--width")?
                    .parse()
                    .map_err(|_| "--width: bad number")?;
                a.resolution_explicit = true;
            }
            "--height" => {
                a.height = next("--height")?
                    .parse()
                    .map_err(|_| "--height: bad number")?;
                a.resolution_explicit = true;
            }
            s if s.starts_with("--") => return Err(format!("unknown option {s:?}")),
            s => {
                a.scenario = Some(std::path::PathBuf::from(s));
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    if a.width == 0 || a.height == 0 {
        return Err("width/height must be > 0".into());
    }
    // --capture alone: capture on the first drawn frame.
    if a.capture.is_some() && a.frames.is_none() {
        a.frames = Some(1);
    }
    Ok(a)
}

/// Class/mesh/texture asset roots for the class-cfg scan (see ClassAssets).
pub fn meshes_dir() -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = if let Some(r) = std::env::var("ORBITER_REF").ok() {
        vec![std::path::PathBuf::from(r)]
    } else {
        vec![repo_fixture("")]
    };
    // SSV host content joins the ClassAssets roots: `ClassAssets::scan`
    // indexes every .dds/.jpg/.png base-name found under the roots, and SSV
    // material tables name textures `SSV\OV\foo.dds` while the files live
    // under SSV/Textures/SSV/OV/ — the base-name index bridges that.
    // $ORBITER_MESH_ROOT (set to the exe-sibling SSV/Meshes by
    // paths::apply_defaults) wins; the repo SSV/ checkout is the fallback.
    if let Some(r) = std::env::var_os("ORBITER_MESH_ROOT") {
        let p = std::path::PathBuf::from(r);
        if p.is_dir() {
            v.push(p.clone());
            if let Some(sib) = p.parent().map(|d| d.join("Textures")) {
                if sib.is_dir() {
                    v.push(sib);
                }
            }
        }
    }
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for sub in ["SSV/Meshes", "SSV/Textures"] {
        let p = base.join(sub);
        if p.is_dir() && !v.iter().any(|e| e == &p) {
            v.push(p);
        }
    }
    // Class .cfg roots (release fix): vessel class defs live under a Config
    // tree (Config/Vessels/*.cfg, Config/Earth/SSV/*.cfg — the scan is
    // recursive so nesting is fine). $ORBITER_CONFIG_ROOT is set exe-relative
    // by paths::apply_defaults in the zip layout; an SSV dev checkout keeps
    // Config/ beside Meshes/; the repo SSV/ checkout is the last fallback.
    // ClassAssets::scan merges them with the mesh roots above.
    let mut push_root = |p: std::path::PathBuf| {
        if p.is_dir() && !v.contains(&p) {
            v.push(p);
        }
    };
    if let Some(r) = std::env::var_os("ORBITER_CONFIG_ROOT") {
        push_root(std::path::PathBuf::from(r));
    }
    if let Some(cfg) = std::env::var_os("ORBITER_MESH_ROOT")
        .map(std::path::PathBuf::from)
        .and_then(|p| p.parent().map(|d| d.join("Config")))
    {
        push_root(cfg);
    }
    push_root(base.join("SSV/Config"));
    v
}

fn assets_dir() -> std::path::PathBuf {
    std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
}

/// Parse a `--input-script` feed: `FRAME:KEY[+FRAME:KEY...]`, where `KEY`
/// is a bound key name (`W`, `T`, `C`, `Up`…) and `^KEY` denotes RELEASE.
/// Events replay through `App::route_key` — the exact classify/route path
/// of real keyboard input — when the drawn frame index reaches FRAME.
/// (e) `--shot` CI tests unaffected: absent flag = empty queue.
pub fn parse_script(text: &str) -> Result<Vec<(u64, KeyAction, bool)>, String> {
    fn key_name_code(name: &str) -> Option<KeyCode> {
        Some(match name {
            "Up" => KeyCode::ArrowUp,
            "Down" => KeyCode::ArrowDown,
            "Left" => KeyCode::ArrowLeft,
            "Right" => KeyCode::ArrowRight,
            "Space" => KeyCode::Space,
            "Tab" => KeyCode::Tab,
            "Enter" => KeyCode::Enter,
            "Escape" => KeyCode::Escape,
            "F1" => KeyCode::F1,
            "F9" => KeyCode::F9,
            "[" => KeyCode::BracketLeft,
            "]" => KeyCode::BracketRight,
            s if s.chars().count() == 1 => match s.to_ascii_uppercase().as_str() {
                "A" => KeyCode::KeyA,
                "B" => KeyCode::KeyB,
                "C" => KeyCode::KeyC,
                "D" => KeyCode::KeyD,
                "E" => KeyCode::KeyE,
                "F" => KeyCode::KeyF,
                "G" => KeyCode::KeyG,
                "H" => KeyCode::KeyH,
                "I" => KeyCode::KeyI,
                "J" => KeyCode::KeyJ,
                "K" => KeyCode::KeyK,
                "L" => KeyCode::KeyL,
                "M" => KeyCode::KeyM,
                "N" => KeyCode::KeyN,
                "O" => KeyCode::KeyO,
                "P" => KeyCode::KeyP,
                "Q" => KeyCode::KeyQ,
                "R" => KeyCode::KeyR,
                "S" => KeyCode::KeyS,
                "T" => KeyCode::KeyT,
                "U" => KeyCode::KeyU,
                "V" => KeyCode::KeyV,
                "W" => KeyCode::KeyW,
                "X" => KeyCode::KeyX,
                "Y" => KeyCode::KeyY,
                "Z" => KeyCode::KeyZ,
                _ => return None,
            },
            _ => return None,
        })
    }
    let mut out = Vec::new();
    if text.trim().is_empty() {
        return Ok(out);
    }
    for item in text.split('+') {
        let (f, k) = item
            .split_once(':')
            .ok_or_else(|| format!("--input-script item {item:?}: expected FRAME:KEY"))?;
        let frame: u64 = f
            .trim()
            .parse()
            .map_err(|_| format!("--input-script item {item:?}: bad frame"))?;
        let k = k.trim();
        let (pressed, k) = match k.strip_prefix('^') {
            Some(rest) => (false, rest),
            None => (true, k),
        };
        let code = key_name_code(k)
            .ok_or_else(|| format!("--input-script item {item:?}: unknown key {k:?}"))?;
        let action = key_action(&winit::keyboard::PhysicalKey::Code(code))
            .ok_or_else(|| format!("--input-script item {item:?}: key {k:?} is unbound"))?;
        out.push((frame, action, pressed));
    }
    out.sort_by_key(|e| e.0);
    Ok(out)
}

/// Map a physical key to a logical action (T20b binding table; `None` =
/// unbound key -> no event -> no effect). Camera actions feed
/// [`crate::camera`], the rest [`crate::controls`].
pub fn key_action(key: &PhysicalKey) -> Option<KeyAction> {
    let PhysicalKey::Code(code) = *key else {
        return None;
    };
    Some(match code {
        // camera / pilot: WASD + arrows (Look mode camera, Pilot mode
        // vessel attitude — see `controls::classify`); Q/E zoom in/out
        KeyCode::KeyA | KeyCode::ArrowLeft => KeyAction::YawLeft,
        KeyCode::KeyD | KeyCode::ArrowRight => KeyAction::YawRight,
        KeyCode::KeyW | KeyCode::ArrowUp => KeyAction::PitchUp,
        KeyCode::KeyS | KeyCode::ArrowDown => KeyAction::PitchDown,
        KeyCode::KeyE => KeyAction::ZoomOut,
        // Q is zoom-in. It used to hard-quit mid-flight (the "Q/E crash");
        // quit now lives ONLY in the Esc menu (Quit button).
        KeyCode::KeyQ => KeyAction::ZoomIn,
        // Pilot-mode extras on free keys: C toggles Pilot/Look, Z/V roll
        // (Look mode: no-ops).
        KeyCode::KeyC => KeyAction::PilotToggle,
        KeyCode::KeyZ => KeyAction::RollLeft,
        KeyCode::KeyV => KeyAction::RollRight,
        // flight
        KeyCode::KeyT => KeyAction::ThrottleUp,
        KeyCode::KeyG => KeyAction::ThrottleDown,
        KeyCode::KeyX => KeyAction::Cutoff,
        KeyCode::KeyP => KeyAction::AttitudePrograde,
        KeyCode::KeyR => KeyAction::AttitudeRetrograde,
        KeyCode::KeyH => KeyAction::AttitudeHold,
        KeyCode::BracketLeft => KeyAction::WarpSlower,
        KeyCode::BracketRight => KeyAction::WarpFaster,
        KeyCode::KeyF => KeyAction::FocusNext,
        // T43 (issue #3): AP cycle + parking brake. Upstream's DG AP zone
        // A/E/S/D/Q/W is fully occupied here (WASD camera, Q quit, E zoom),
        // so the whole mode set cycles on one free key (N); B toggles the
        // parking brake (upstream DG uses B for the airbrake, which this
        // physics does not implement).
        KeyCode::KeyN => KeyAction::ApCycle,
        KeyCode::KeyB => KeyAction::BrakeToggle,
        // T44 (issue #5): U undocks the focus vessel (upstream default is
        // Ctrl+D, Keymap.cpp:184 — D is camera yaw here); K toggles the
        // docking debug draw (hardpoint frames + capture cones, the
        // diagnostic intent of upstream PR 743).
        KeyCode::KeyU => KeyAction::UndockFocus,
        KeyCode::KeyK => KeyAction::DockDebugToggle,
        KeyCode::KeyL => KeyAction::LightsToggle,
        // Issue #38: O toggles the time modulation panel (free key — the
        // panel carries the presets, so no comma/period/F1-F4 needed).
        KeyCode::KeyO => KeyAction::TimePanelToggle,
        // T27: F9 saves the live sim to a .scn (F1..F8/F10.. unbound)
        KeyCode::F9 => KeyAction::Save,
        _ => return None,
    })
}

/// Join sims whose scenario records carry DOCKINFO into rigid pairs (T30).
/// Shared by the windowed init path; kept free-standing so the app's
/// integration tests can prove docking survives into F9 saves (the CLI had
/// this wiring from T30; the app silently lacked it and lost docks on save).
pub fn wire_docks(sims: &mut [(String, physics::VesselSim)], scenario: &scn::Scenario) {
    for pair in physics::bridge::dock_links(scenario) {
        let child = sims.iter().position(|(n, _)| *n == pair.vessel);
        let parent = sims.iter().position(|(n, _)| *n == pair.partner);
        if let (Some(c), Some(p)) = (child, parent) {
            if c == p {
                continue;
            }
            let psim = sims[p].1.clone();
            sims[c]
                .1
                .dock_to(&psim, &pair.partner, &pair.own_port, &pair.partner_port);
        }
    }
}

// ---------------------------------------------------------------------------
// egui paint pass (workspace wgpu 31; see module docs for why hand-rolled)
// ---------------------------------------------------------------------------

const EGUI_SHADER: &str = r#"
struct Locals {
    screen_size: vec2<f32>,
    _pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> locals: Locals;

@group(1) @binding(0) var r_tex: texture_2d<f32>;
@group(1) @binding(1) var r_sampler: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>, // premultiplied gamma 0-1
};

@vertex
fn vs_main(
    @location(0) a_pos: vec2<f32>,
    @location(1) a_uv: vec2<f32>,
    @location(2) a_color: u32,
) -> VOut {
    var o: VOut;
    o.uv = a_uv;
    o.color = vec4<f32>(
        f32(a_color & 255u),
        f32((a_color >> 8u) & 255u),
        f32((a_color >> 16u) & 255u),
        f32((a_color >> 24u) & 255u),
    ) / 255.0;
    o.pos = vec4<f32>(
        2.0 * a_pos.x / locals.screen_size.x - 1.0,
        1.0 - 2.0 * a_pos.y / locals.screen_size.y,
        0.0,
        1.0,
    );
    return o;
}

@fragment
fn fs_main(i: VOut) -> @location(0) vec4<f32> {
    return i.color * textureSample(r_tex, r_sampler, i.uv);
}
"#;

/// Painter uniform "screen size" in **egui points**: physical pixels /
/// pixels_per_point — exactly egui-wgpu's `ScreenDescriptor::screen_size_in_points`.
/// egui tessellates vertices in logical points and egui-winit maps the
/// pointer physical -> points by dividing by pixels_per_point, so the
/// shader's `2.0 * a_pos / screen_size - 1.0` must run against the POINTS
/// size. Feeding physical pixels here offset every widget relative to the
/// cursor by a factor of the display scale (issue #35 click-offset bug).
/// Single source of truth: the passed pixels_per_point is
/// `out.pixels_per_point` == `window.scale_factor() * ctx.zoom_factor()`.
pub fn egui_screen_size_points(size_px: [u32; 2], pixels_per_point: f32) -> [f32; 2] {
    let s = pixels_per_point.max(0.1);
    [size_px[0] as f32 / s, size_px[1] as f32 / s]
}

/// Apply egui's ctrl+wheel / pinch `zoom_delta()` to the global UI zoom.
/// egui 0.38 computes the delta but never applies it to `zoom_factor`
/// (only `egui::Scene` consumes it), so the app owns this step. Clamp
/// mirrors `Config::ui_zoom` validation so a persisted value never loads
/// as corrupt.
pub fn apply_zoom_delta(ctx: &egui::Context) {
    let delta = ctx.input(|i| i.zoom_delta());
    if delta != 1.0 {
        let z = (ctx.zoom_factor() * delta).clamp(0.25, 4.0);
        ctx.set_zoom_factor(z);
    }
}

/// Boot window size in physical pixels (issue #36). Precedence:
/// explicit `--width/--height` > persisted `config.resolution` >
/// 75% of the primary monitor > 1280x720 (the classic default, kept
/// for headless/odd-driver probes that report no monitor).
/// shortcut: winit 0.30 has no work-area API, so 75% of the FULL
/// monitor size approximates "comfortably inside the work area"
/// (a taskbar strip is ~5% of a 1080p screen); upgrade if winit
/// ever exposes the monitor work area.
pub fn default_window_size(
    explicit: Option<(u32, u32)>,
    config_resolution: Option<(u32, u32)>,
    primary_monitor_size: Option<(u32, u32)>,
) -> (u32, u32) {
    if let Some(size) = explicit.or(config_resolution) {
        return size;
    }
    match primary_monitor_size {
        Some((w, h)) => (w * 3 / 4, h * 3 / 4),
        None => (1280, 720),
    }
}

/// Theme accent colour: active/hovered strokes, selection, headers.
pub const ACCENT: egui::Color32 = egui::Color32::from_rgb(90, 160, 220);

/// Settings resolution combo list (issue #37): unique adapter video
/// modes, largest area first, capped at 12; an empty probe
/// (headless/odd drivers) falls back to the classic hardcoded list.
/// Pure extraction of the shaping `resumed` used to do inline, so the
/// combo contents are headless-testable.
pub fn unique_modes(modes: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    let mut mons = modes;
    mons.sort_by(|a, b| (b.0 * b.1).cmp(&(a.0 * a.1)));
    mons.dedup();
    mons.truncate(12);
    if mons.is_empty() {
        vec![(1920, 1080), (1600, 900), (1280, 720)]
    } else {
        mons
    }
}

/// Launchpad scroll-area height cap in POINTS (issue #37). egui sizes
/// are points = physical px / pixels_per_point, so capping against the
/// point-space screen height makes the panel follow the OS scale factor
/// and UI zoom automatically (the fixed 300 pt list overflowed the
/// screen at 220% zoom on a 720 px window). 55% leaves room for the
/// header/tab/filter/Run chrome; a 96 pt floor keeps the panel usable,
/// and the cap never exceeds the screen itself.
pub fn fit_panel_height(preferred: f32, screen_height_points: f32) -> f32 {
    if screen_height_points.is_finite() && screen_height_points > 0.0 {
        preferred
            .min((screen_height_points * 0.55).max(96.0))
            .min(screen_height_points)
    } else {
        preferred
    }
}

/// `fit_panel_height` against the live egui screen height (points —
/// already divided by pixels_per_point, so it tracks DPI scale + zoom).
fn panel_fit(ui: &egui::Ui, preferred: f32) -> f32 {
    fit_panel_height(preferred, ui.ctx().viewport_rect().height())
}

/// One-pass restrained dark theme (no assets). ALL egui style knobs live
/// here so later slices can tune the look centrally (issue #35 slice 2).
pub fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    {
        let style = &mut style;
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = egui::Color32::from_rgb(17, 19, 23);
        v.window_fill = egui::Color32::from_rgb(26, 29, 35);
        v.faint_bg_color = egui::Color32::from_rgb(31, 34, 41);
        v.extreme_bg_color = egui::Color32::from_rgb(12, 13, 16);
        v.hyperlink_color = ACCENT;
        v.window_corner_radius = egui::CornerRadius::same(6);
        v.menu_corner_radius = egui::CornerRadius::same(6);
        v.selection.bg_fill = ACCENT.linear_multiply(0.30);
        v.widgets.noninteractive.fg_stroke.color = egui::Color32::from_rgb(216, 222, 230);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::same(6);
        }
        v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(38, 42, 50);
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(60, 66, 76));
        v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(47, 53, 64);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(56, 92, 128);
        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, ACCENT);
        // Roomier hit targets/rows, slightly larger default body text.
        style.spacing.item_spacing.y = 5.0;
        style.spacing.button_padding = egui::vec2(7.0, 5.0);
        style.spacing.window_margin = egui::Margin::same(10);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
    }
    // Windows hands egui a system_theme (often Light); ship the same look
    // for both so the pass always wins.
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

/// One atlas write planned from an egui `TexturesDelta` (issue #35 atlas
/// fix). Pure decision output of [`atlas_uploads`]: egui 0.38 delivers font
/// atlas growth and zoom/DPI re-rasterization as PARTIAL deltas
/// (`pos = Some`); a painter that uploads only the whole-texture delta draws
/// glyph UVs against a stale atlas -> random missing glyphs (user screenshot).
#[derive(Debug, PartialEq, Eq)]
pub struct AtlasUpload {
    pub id: egui::TextureId,
    /// `None` = whole-texture replacement; `Some(pos)` = patch at this px.
    pub pos: Option<[usize; 2]>,
    /// Patch/full size in px.
    pub size: [usize; 2],
}

/// Plan the texture uploads this frame's delta requires (pure fn;
/// tests/issue35_atlas.rs pins boot-full + zoom-partial both planning).
pub fn atlas_uploads(delta: &egui::TexturesDelta) -> Vec<AtlasUpload> {
    #[expect(clippy::iter_over_hash_type)] // epaint's own set is a HashMap
    delta
        .set
        .iter()
        .flat_map(|(id, ds)| {
            ds.iter().map(move |d| AtlasUpload {
                id: *id,
                pos: d.pos,
                size: d.image.resolution(),
            })
        })
        .collect()
}

struct EguiTexture {
    /// Kept so the atlas texture outlives `bind` (the bind group holds raw
    /// resource references, not wgpu-rs strong handles).
    #[allow(dead_code)]
    texture: wgpu::Texture,
    #[allow(dead_code)]
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    /// Texture extent in px (bounds-check for partial atlas updates).
    size: [u32; 2],
}

/// Paints tessellated egui meshes over the scene (module docs).
struct EguiPainter {
    pipeline: wgpu::RenderPipeline,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: EguiTexture,
    textures: std::collections::HashMap<egui::TextureId, EguiTexture>,
    uniform: wgpu::Buffer,
    uniform_bind: wgpu::BindGroup,
    /// AUDIT_PERF F3: grow-only per-frame mesh buffers, reused across
    /// frames (recreated only when the frame needs more bytes than ever).
    vbuf: Option<wgpu::Buffer>,
    ibuf: Option<wgpu::Buffer>,
}

const COPY_ALIGN: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

impl EguiPainter {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("egui"),
            source: wgpu::ShaderSource::Wgsl(EGUI_SHADER.into()),
        });
        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui-uniform"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui-texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("egui"),
            bind_group_layouts: &[Some(&uniform_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("egui"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 20, // pos f32x2 + uv f32x2 + color u32
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 16,
                            shader_location: 2,
                        },
                    ],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None, // egui is winding-inconsistent on purpose
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // egui vertices + atlas are premultiplied alpha.
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("egui"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("egui-uniform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui-uniform"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let white = Self::upload_rgba(
            device,
            queue,
            &tex_bgl,
            &sampler,
            [1, 1],
            &[255, 255, 255, 255],
        );
        EguiPainter {
            pipeline,
            tex_bgl,
            sampler,
            white,
            textures: Default::default(),
            uniform,
            uniform_bind,
            vbuf: None,
            ibuf: None,
        }
    }

    /// AUDIT_PERF F3: keep one VERTEX/INDEX buffer per painter, grow-only;
    /// the frame's payload is written in place otherwise. (write_buffer
    /// lands at submit time, so primitives pack into disjoint offsets
    /// within the frame instead of sharing offset 0.)
    fn reuse_buf(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: &mut Option<wgpu::Buffer>,
        data: &[u8],
        usage: wgpu::BufferUsages,
        label: &str,
    ) {
        let need = data.len().max(4) as u64;
        if slot.as_ref().map_or(0, |b| b.size()) < need {
            *slot = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: need,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        queue.write_buffer(slot.as_ref().unwrap(), 0, data);
    }

    fn make_bind(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui-tex"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    /// Padding rows to COPY_ALIGN + one write_texture covering [w,h] px of
    /// tightly-packed RGBA `rgba` into `tex` at `origin`.
    fn write_rgba(
        queue: &wgpu::Queue,
        tex: &wgpu::Texture,
        resolution: [u32; 2],
        origin: [u32; 2],
        rgba: &[u8],
    ) {
        let [w, h] = [resolution[0].max(1), resolution[1].max(1)];
        // write_texture demands COPY_BYTES_PER_ROW_ALIGNMENT-padded rows.
        let bpr = (w * 4).next_multiple_of(COPY_ALIGN) as usize;
        let mut padded = vec![0u8; bpr * h as usize];
        let src_row = (w * 4) as usize;
        for y in 0..h as usize {
            let from = &rgba[y * src_row..(y * src_row + src_row).min(rgba.len())];
            padded[y * bpr..y * bpr + from.len()].copy_from_slice(from);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: origin[0],
                    y: origin[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr as u32),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
    }

    fn upload_rgba(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        resolution: [u32; 2],
        rgba: &[u8],
    ) -> EguiTexture {
        let [w, h] = [resolution[0].max(1), resolution[1].max(1)];
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("egui-atlas"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self::write_rgba(queue, &texture, [w, h], [0, 0], rgba);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = Self::make_bind(device, bgl, &view, sampler);
        EguiTexture {
            texture,
            view,
            bind,
            size: [w, h],
        }
    }

    /// Apply every delta by reference (capture painter: main painter still
    /// drains afterwards). Same logic as [`Self::set_textures`].
    fn set_textures_ref(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        delta: &egui::TexturesDelta,
    ) {
        for up in atlas_uploads(delta) {
            let img = match delta.set.get(&up.id).and_then(|ds| {
                ds.iter()
                    .find(|d| d.pos == up.pos && d.image.resolution() == up.size)
                    .map(|d| &d.image)
            }) {
                Some(img) => img,
                None => continue,
            };
            // ImageData is Color-only in this build (Height sits behind
            // egui's extra_renderer feature) — plain irrefutable let, as
            // the original painter had it.
            let egui::ImageData::Color(cimg) = img;
            let rgba: Vec<u8> = cimg.pixels().iter().flat_map(|c| c.to_array()).collect();
            let [w, h] = [up.size[0] as u32, up.size[1] as u32];
            match up.pos {
                None => {
                    let tex = Self::upload_rgba(
                        device,
                        queue,
                        &self.tex_bgl,
                        &self.sampler,
                        [w, h],
                        &rgba,
                    );
                    self.textures.insert(up.id, tex);
                }
                Some(pos) => {
                    let [px, py] = [pos[0] as u32, pos[1] as u32];
                    if let Some(t) = self.textures.get(&up.id) {
                        // epaint guarantees the patch fits the allocated
                        // texture (textures.rs debug_assert); check for
                        // release-mode safety.
                        if px + w <= t.size[0] && py + h <= t.size[1] {
                            Self::write_rgba(queue, &t.texture, [w, h], [px, py], &rgba);
                        }
                    }
                }
            }
        }
    }

    /// Apply egui's texture delta every frame (boot font atlas + every
    /// later partial re-rasterization). Takes `&mut`: epaint 0.38 asserts
    /// on drop if deltas were never removed, so we clear once every
    /// painter has applied (egui-wgpu does the same).
    fn set_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        delta: &mut egui::TexturesDelta,
    ) {
        self.set_textures_ref(device, queue, &*delta);
        for id in &delta.free {
            self.textures.remove(id);
        }
        delta.clear();
    }

    /// Paint the tessellated primitives; returns (draw calls, triangles)
    /// so the T22 capture path can prove HUD presence numerically.
    fn draw(
        &mut self,
        pass: &mut wgpu::RenderPass,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        primitives: &[egui::ClippedPrimitive],
        size_px: [u32; 2],
        pixels_per_point: f32,
    ) -> (usize, usize) {
        let mut stats = (0usize, 0usize);
        if primitives.is_empty() || size_px[0] == 0 || size_px[1] == 0 {
            return stats;
        }
        let pts = egui_screen_size_points(size_px, pixels_per_point);
        let u: [f32; 4] = [pts[0], pts[1], 0.0, 0.0];
        let bytes: Vec<u8> = u.iter().flat_map(|v| v.to_le_bytes()).collect();
        queue.write_buffer(&self.uniform, 0, &bytes);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bind, &[]);
        // AUDIT_PERF F3: collect the visible meshes, pack every primitive
        // into ONE vertex + ONE index buffer write, draw with
        // mesh-relative slices. Buffers are retained across frames.
        let mut vis: Vec<(&egui::epaint::Mesh, u32, u32, u32, u32)> = Vec::new();
        for cp in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &cp.primitive else {
                continue; // Clear/Callback: unused by the panel HUD
            };
            if mesh.vertices.is_empty() || mesh.indices.is_empty() {
                continue;
            }
            // Scissor: points -> physical px, clamped to the frame.
            let s = pixels_per_point;
            let x0 = (cp.clip_rect.min.x * s)
                .clamp(0.0, size_px[0] as f32)
                .round() as u32;
            let y0 = (cp.clip_rect.min.y * s)
                .clamp(0.0, size_px[1] as f32)
                .round() as u32;
            let x1 = (cp.clip_rect.max.x * s)
                .clamp(0.0, size_px[0] as f32)
                .round() as u32;
            let y1 = (cp.clip_rect.max.y * s)
                .clamp(0.0, size_px[1] as f32)
                .round() as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            vis.push((mesh, x0, y0, x1 - x0, y1 - y0));
        }
        let mut vdata: Vec<u8> = Vec::new();
        let mut idata: Vec<u8> = Vec::new();
        // (v_off, i_off, n_idx) per visible primitive.
        let mut spans: Vec<(u64, u64, u32)> = Vec::with_capacity(vis.len());
        for (mesh, ..) in &vis {
            let v_off = vdata.len() as u64;
            let i_off = idata.len() as u64;
            vdata.extend(mesh.vertices.iter().flat_map(|v| {
                [v.pos.x, v.pos.y, v.uv.x, v.uv.y]
                    .into_iter()
                    .flat_map(|f| f.to_le_bytes())
                    .chain(v.color.to_array())
            }));
            idata.extend(mesh.indices.iter().flat_map(|i| i.to_le_bytes()));
            spans.push((v_off, i_off, mesh.indices.len() as u32));
        }
        Self::reuse_buf(
            device,
            queue,
            &mut self.vbuf,
            &vdata,
            wgpu::BufferUsages::VERTEX,
            "egui-vertices",
        );
        Self::reuse_buf(
            device,
            queue,
            &mut self.ibuf,
            &idata,
            wgpu::BufferUsages::INDEX,
            "egui-indices",
        );
        let (vb, ib) = (self.vbuf.as_ref().unwrap(), self.ibuf.as_ref().unwrap());
        for ((mesh, x0, y0, sw, sh), (v_off, i_off, n_idx)) in vis.into_iter().zip(spans) {
            pass.set_scissor_rect(x0, y0, sw, sh);
            let tex = self.textures.get(&mesh.texture_id).unwrap_or(&self.white);
            pass.set_bind_group(1, &tex.bind, &[]);
            pass.set_vertex_buffer(0, vb.slice(v_off..v_off + mesh.vertices.len() as u64 * 20));
            pass.set_index_buffer(
                ib.slice(i_off..i_off + n_idx as u64 * 4),
                wgpu::IndexFormat::Uint32,
            );
            pass.draw_indexed(0..n_idx, 0, 0..1);
            stats.0 += 1;
            stats.1 += n_idx as usize / 3;
        }
        stats
    }
}

// ---------------------------------------------------------------------------
// winit application
// ---------------------------------------------------------------------------

pub struct Scene {
    // pub trio: the `landed_pad_ride` regression test drives the real
    // boot + step sequence (same test-access precedent as `scenario_path`).
    pub eph: ephem::Ephemeris,
    pub mjd: obcore::Mjd,
    pub scenario: scn::Scenario,
    /// T27: where the scenario came from (save-dir default + file stem).
    /// pub: the mission-activation test asserts this actually changes on
    /// menu Enter (issue #35 "items don't load").
    pub scenario_path: std::path::PathBuf,
    scene: renderer::SolarSystemScene,
    models: renderer::VesselModels,
    /// T42: uploaded KSC scenery meshes (Earth-anchored static structures).
    scenery: renderer::SceneryModels,
    camera: OrbitCamera,
    hud: Hud,
    controls: Controls,
    /// One bridge-seeded flight sim per simulatable vessel (name -> sim),
    /// stepped each frame at `dt * warp` (T20b HUD telemetry source).
    pub sims: Vec<(String, physics::VesselSim)>,
    /// Index into `hud.summary.vessels` of the focused vessel.
    focus_idx: Option<usize>,
    /// T44 (issue #5): K-toggle — draw hardpoint frames + capture cones
    /// for undocked vessels (diagnostic intent of upstream PR 743).
    debug_dock: bool,
    /// T44: uploaded debug meshes (node sphere, axis + cone cones); built
    /// lazily on first toggle so the K-off path uploads nothing.
    debug_meshes: Option<DebugDockMeshes>,
    /// T44: last emitted capture-reject (HUD one-shot: repaint only when
    /// pair-or-reason changes).
    last_dock_reject: Option<(String, String, physics::RejectReason)>,
    /// T48 (issue #8): L-toggle — draws exterior light emitters for
    /// registry classes (`renderer::emitters::VESSEL_LIGHT_MOUNTS`).
    /// OFF by default, so every pre-T48 frame is byte-identical.
    lights_on: bool,
    /// T48: uploaded glow meshes (sphere in `node`, beam cone in `cone`;
    /// `axis` unused here — the T44 struct fits, reuse over duplication).
    light_meshes: Option<DebugDockMeshes>,
    /// Engine-plume cone (uploaded once; renderer::emitters::plume_items
    /// draws one per vessel per frame, throttle-scaled, always on).
    plume_mesh: Option<renderer::GpuMesh>,
    /// T57 (issue #13): native animation clock (module: `renderer::animation`).
    /// Stepped unconditionally in the frame step section — dock state is not
    /// an input anywhere on this type (the upstream #227 regression gate).
    anim: renderer::animation::AnimHost,
    /// T80 (issue #24): live addon vessel handles (name -> instance),
    /// spawned at scenario load by [`spawn_addon_vessels`]; pumped with
    /// clbkPreStep/clbkPostStep in [`step_addon_sims`] every frame.
    addon_vessels: Vec<(String, orbitersdk_shim::registry::AddonVessel)>,
    /// T80: addon main-engine nominal thrust (N) per vessel, adopted from
    /// the addon's caps once usable — the throttle-sync baseline that
    /// native vessels take from `VesselConfig::default().thrust_n`.
    addon_nominal: Vec<(String, f64)>,
    /// Pilot-mode chase settle state: (vessel name, eye, target) in metres,
    /// render frame. None = snap on the next frame (scenario load, mode
    /// toggle, focus change).
    chase: Option<(String, obcore::Vec3, obcore::Vec3)>,
    /// Last resolved camera target (F6 fallback when one frame's live
    /// lookup fails; see `draw_frame`).
    last_target_pos: Option<obcore::Vec3>,
    /// Chase distance (m); Pilot-mode wheel / Q-E drive it.
    chase_dist: f64,
    /// Issue #38: O-toggle — Orbiter-style time modulation panel open.
    time_panel_open: bool,
    /// Issue #38: MJD captured at scenario load — the MET zero
    /// (`menu::met_seconds(start_mjd, mjd)`). Measured: the shim's
    /// `sim_time` reports each `VesselSim::t` (seconds since that sim was
    /// bridge-seeded at load, app `pre_step(v, sim.t, dt, 0)`), so there
    /// is no global start clock to reuse — MET is defined as
    /// `scene.mjd - start_mjd`, riding the SAME `mjd` the frame loop
    /// advances by `dt_sim` (no second time source).
    start_mjd: obcore::Mjd,
}

/// T44: GPU meshes for the docking debug draw (see [`Scene::debug_dock`]).
struct DebugDockMeshes {
    node: renderer::GpuMesh,
    axis: renderer::GpuMesh,
    cone: renderer::GpuMesh,
}

/// T44: sim index of the focused vessel (the same `focus_idx -> name ->
/// sims` resolution the ApCycle/Undock command paths repeat).
fn focus_sim_index(scene: &Scene) -> Option<usize> {
    scene.focus_idx.and_then(|i| {
        scene
            .hud
            .summary
            .vessels
            .get(i)
            .and_then(|n| scene.sims.iter().position(|(s, _)| s == n))
    })
}

/// Latch one RCS axis level — the SINGLE latch array shared by the gamepad
/// axes and the Pilot-mode keyboard (`controls::classify` emits keyboard
/// attitude as `Command::PadAxis`, so both feed `RcsInput::from_levels`
/// through this one path). Throttle is handled by the pad path itself.
pub fn latch_rcs_axis(latch: &mut [f64; 3], axis: pad_registry::PadAxis, level: f64) {
    match axis {
        pad_registry::PadAxis::Roll => latch[0] = level,
        pad_registry::PadAxis::Pitch => latch[1] = level,
        pad_registry::PadAxis::Yaw => latch[2] = level,
        pad_registry::PadAxis::Throttle => (),
    }
}

/// `probe frame=N evt=... mode=... thr=... q=w x y z` on stdout: the
/// machine-readable playtest channel (tests/playtest.rs asserts attitude /
/// throttle deltas from these lines — sim state, never pixels).
fn probe_line(scene: &Scene, frame: u64, tag: &str) {
    let mode = if scene.controls.mode == controls::Mode::Pilot {
        "PILOT"
    } else {
        "LOOK"
    };
    let thr = scene.controls.throttle;
    // Playability fields (tests/playability.rs): sim epoch, warp rate, orbit
    // camera state, focus index, time-panel flag. All `key=value` prefixed so
    // the playtest.rs parser (which consumes the three bare quat numbers)
    // ignores them.
    // dock=1 while the focus vessel is docked (T: docking assertion for the
    // windowed tests, replacing log heuristics on the DOCK notice).
    let docked = focus_sim_index(scene)
        .and_then(|i| scene.sims.get(i))
        .is_some_and(|(_, s)| s.is_docked());
    let extra = format!(
        " mjd={:.9} warp={:.1} yaw={:.6} pit={:.6} dist={:.1} chase={:.1} fi={} panel={} dock={}",
        scene.mjd.0,
        scene.controls.warp,
        scene.camera.yaw,
        scene.camera.pitch,
        scene.camera.distance,
        scene.chase_dist,
        scene.focus_idx.map_or(-1, |i| i as i64),
        scene.time_panel_open as u8,
        docked as u8,
    );
    match focus_sim_index(scene).and_then(|i| scene.sims.get(i)) {
        Some((_, s)) => {
            let q = s.att();
            println!(
                "probe frame={frame} {tag} mode={mode} thr={thr:.4} q={:.10} {:.10} {:.10} {:.10} v={:.3} thrN={:.1} posx={:.1} posy={:.1} posz={:.1} alt={:.2}{extra}",
                q.s, q.v.x, q.v.y, q.v.z,
                s.state.vel.length(),
                s.config.thrust_n,
                s.state.pos.x,
                s.state.pos.y,
                s.state.pos.z,
                // surface altitude above the primary sphere — the frozen-
                // vessel guards in tests/playtest.rs key on pos*/alt.
                s.state.distance() - s.primary.radius,
            );
        }
        None => println!("probe frame={frame} {tag} mode={mode} thr={thr:.4} q=none{extra}"),
    }
}

/// HUD velocity readout pair (LIVEQA-5): `(shown km/s, inertial secondary)`.
/// While the sim's surface altitude (the SAME metric as the probe line's
/// `alt=`: `distance − primary radius`) is under a few metres, the shown
/// value is surface-relative — co-rotation `ω ẑ × pos` subtracted, the pad
/// convention `VesselSim::advect_surface` seeds — and the inertial speed is
/// returned as the secondary (`Some`) so it stays visible. In orbit: inertial
/// shown, no secondary (`None`).
/// shortcut: altitude-only landed regime; the 10 m threshold covers gear/pad
/// offsets of the clamped touchdown path. Upgrade to a proper sim contact
/// flag if surface flight ever adds one.
pub fn hud_speed_km_s(s: &physics::VesselSim) -> (f64, Option<f64>) {
    let ins = s.state.speed() / 1.0e3;
    if s.state.distance() - s.primary.radius > 10.0 {
        return (ins, None);
    }
    let w = if s.primary.rot_period != 0.0 {
        std::f64::consts::TAU / s.primary.rot_period
    } else {
        0.0
    };
    let ground = obcore::Vec3::new(-w * s.state.pos.y, w * s.state.pos.x, 0.0);
    ((s.state.vel - ground).length() / 1.0e3, Some(ins))
}

/// Startup camera for `target`: the `render --cam earth` 800 km limb framing
/// when the base body has an ephemeris, else `OrbitCamera` defaults. Shared
/// by the windowed path and [`shot`] so both draw the same opening frame.
fn startup_camera(
    eph: &ephem::Ephemeris,
    mjd: &obcore::Mjd,
    scenario: &scn::Scenario,
    target: &CameraTarget,
) -> OrbitCamera {
    let mut camera = OrbitCamera::new(target.clone());
    if let Some(pos) = camera::resolve_target_pos(eph, mjd, scenario, target) {
        if let Some(ev) = renderer::earth_view(eph, mjd, "Earth", &pos) {
            // NaN guard: a target sitting exactly on the Earth limb basis
            // (target pos == Earth pos) makes earth_view divide by zero.
            if (ev.eye - ev.target).norm().is_finite() && ev.up.length().is_finite() {
                camera = OrbitCamera::from_view(target.clone(), &ev);
                camera.min_distance = 100.0;
                camera.max_distance = 3.0e11;
                // earth_view's planes are sized for ONE launch-frame
                // distance; from_view would freeze them into the orbit
                // camera forever (far_m = 9*distance -> Moon/Sun
                // far-clipped at every LEO zoom; near_m = 0.05*distance ->
                // near-clip hole in the planet front cap when dollying in).
                // The orbit camera spans 100 m .. 3e11 m, so use the same
                // generous defaults OrbitCamera::new ships with.
                camera.near = 0.001;
                camera.far = 500.0;
            }
        }
    }
    camera
}

/// Startup focus target: `--vessel NAME` overrides the scenario focus,
/// scenario vessels beat plain body names.
fn startup_target(
    scenario: &scn::Scenario,
    summary: &hud::ScenarioSummary,
    vessel: Option<&str>,
) -> CameraTarget {
    let focus = vessel
        .map(str::to_string)
        .or_else(|| summary.focus.clone())
        // Scenario focus naming a vessel that is not in BEGIN_SHIPS (e.g.
        // Galileo flyby scns focusing "GL-01" with vessel "Galileo"): fall
        // back to the first scenario vessel, not a bare body.
        .or_else(|| scenario.vessels.first().map(|v| v.name.clone()))
        .unwrap_or_else(|| "Earth".into());
    if scenario.vessels.iter().any(|v| v.name == focus) {
        CameraTarget::Vessel(focus)
    } else {
        CameraTarget::Body(focus)
    }
}

/// Mirror the AGC bridge's throttle model (agc/server.rs `apply`): scale
/// `config.thrust_n` from nominal, open an open-ended burn window when the
/// throttle comes up, close it on cutoff.
fn sync_flight(sim: &mut physics::VesselSim, throttle: f64, nominal_thrust: f64) {
    sim.config.thrust_n = throttle * nominal_thrust;
    if throttle <= 0.0 {
        sim.burn = None;
    } else if sim.burn.is_none() {
        // On the surface the main engine thrusts along the LIVE hull axis
        // (`BurnDir::Body`): a `Prograde` snap would pin the thrust to the
        // horizontal, so `thrust_exceeds_weight` (the clamp-release gate,
        // thrust_along_normal > g) could never open and the pad could never
        // be left — pitch-up with the Up arrow now nets the thrust vector
        // against the ground normal, takeoff at T·sin(pitch)/m > g like any
        // wingless rocket plane (T/W 1.196 for the DG: clears at ~57°).
        let grounded = sim.state.pos.norm() <= sim.primary.radius * (1.0 + 1e-6);
        let dir = match sim.attitude {
            Some(physics::AttitudeMode::Retrograde) => physics::BurnDir::Retrograde,
            Some(physics::AttitudeMode::Radial) => physics::BurnDir::Radial,
            _ if grounded => physics::BurnDir::Body,
            _ => physics::BurnDir::Prograde,
        };
        sim.burn = Some((sim.t, f64::INFINITY, dir));
    }
}

/// Unix seconds (std-only timestamp for save filenames; 1970 clock, so
/// always > 0 on any sane post-2001 system).
fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// T27: persist the live sim to `<dir>/<stem>_saved_<unixts>.scn` (dir
/// default: the loaded scenario's directory) via `physics::persist::
/// to_scn_text` — the same writer the CLI `--save-out` uses. Same-second
/// collisions get `_1`, `_2`, … suffixes (`create_new` loop, race-free).
/// The F9 keybinding (`Command::Save`) calls exactly this function.
pub fn save_scenario(
    scenario: &scn::Scenario,
    scenario_path: &std::path::Path,
    sims: &[(String, physics::VesselSim)],
    mjd: obcore::Mjd,
    focus: Option<&str>,
    save_dir: Option<&std::path::Path>,
    addon_state: &[(&str, &str)],
) -> Result<std::path::PathBuf, String> {
    let dir = match save_dir {
        Some(d) => d.to_path_buf(),
        None => scenario_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from(".")),
    };
    let stem = scenario_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "scenario".into());
    let focus_body = physics::bridge::focus_body(scenario);
    let list: Vec<physics::persist::ScnVessel> = sims
        .iter()
        .map(|(name, sim)| {
            let body = scenario
                .vessels
                .iter()
                .find(|v| v.name == *name)
                .map(|v| physics::bridge::primary_body(v, focus_body.as_deref()))
                .unwrap_or("Sol");
            (name.as_str(), body, sim)
        })
        .collect();
    // CLASSNAME records ride along so a reload keeps class-owned behavior
    // (addon class lookup, engine-spec table); vessels without a declared
    // class save none, exactly like the original block.
    let classes: Vec<(&str, &str)> = sims
        .iter()
        .filter_map(|(name, _)| {
            scenario
                .vessels
                .iter()
                .find(|v| v.name == *name)
                .and_then(|v| v.class_name.as_deref())
                .map(|c| (name.as_str(), c))
        })
        .collect();
    // Issue #4: a focus that no longer names a live vessel is dropped by
    // physics::persist::to_scn_text (null-focus save guard lives there).
    let text = physics::persist::to_scn_text_addon(&list, mjd, focus, addon_state, &classes);
    let ts = unix_seconds();
    // F5 (arch audit): an unbounded probe loop + unreachable!() meant an
    // unwritable save dir (Settings typo, read-only FS) hung the whole
    // game at 100% CPU on F9 instead of reporting the failure.
    for n in 0u32..64 {
        let fname = if n == 0 {
            format!("{stem}_saved_{ts}.scn")
        } else {
            format!("{stem}_saved_{ts}_{n}.scn")
        };
        let path = dir.join(fname);
        // shortcut: probe-and-create loop (collisions are per-second rare);
        // upgrade to O_EXCL temp+rename if saves ever get concurrent.
        if std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .is_ok()
        {
            std::fs::write(&path, text.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            return Ok(path);
        }
    }
    Err(format!("{}: cannot create save file", dir.display()))
}

/// T80 (issue #24): bridge-seed one flight sim per simulatable vessel —
/// the exact sequence `build_scene` runs (kept as a free fn so headless
/// tests drive the SAME seeding path without a GPU).
pub fn seed_sims(
    scenario: &scn::Scenario,
    eph: &ephem::Ephemeris,
    mjd: &obcore::Mjd,
) -> Vec<(String, physics::VesselSim)> {
    let focus_body = physics::bridge::focus_body(scenario);
    physics::bridge::initial_states(scenario, &eph.system, mjd)
        .into_iter()
        .filter_map(|(vname, st)| {
            let v = scenario.vessels.iter().find(|x| x.name == vname)?;
            let base = physics::bridge::primary_body(v, focus_body.as_deref());
            let body = eph.system.lookup(base)?;
            let mut sim = physics::VesselSim::orbital(
                physics::VesselConfig::default(),
                physics::Primary::from_body(body),
                st,
            );
            // T44: class docking ports (DG's nose port is upstream
            // geometry, DeltaGlider.cpp:1023; others one origin port).
            sim.hardpoints =
                physics::hardpoints_for_class(v.class_name.as_deref().unwrap_or(&v.name));
            // T61 (issue #15): scenario-declared touchdown gear (empty
            // unless the vessel records TOUCHDOWN lines = clamp path).
            sim.touchdown_points = physics::bridge::touchdown_points(v);
            // Pad pose at seed time: `HEADING` → local-vertical + heading,
            // exactly the pose the scn restore path (persist) gives a landed
            // hull. Without it the sim starts on identity attitude: a Body-
            // direction burn from the pad thrusts along inertial +Z and the
            // live-driven hull pitches oddly off local vertical.
            if physics::persist::vessel_is_landed(v) {
                sim.state.quat = Some(physics::persist::landed_quat(
                    eph, &body.name, scenario, v, mjd,
                ));
            }
            Some((vname, sim))
        })
        .collect()
}

/// Curated real-world main-engine specs for DLL classes whose class .cfg
/// carries no ENGINE section — verified across the shipped trees: no cfg
/// under `Config/` (orbiter-ref) or `SSV/Config/Vessels/` mentions
/// MAXTHRUST, and `Config/GC/DeltaGlider.cfg` is a GC shader override with
/// no ENGINE block, so a class table is REQUIRED for these to fly. Values
/// (thrust N, Isp s, empty kg, propellant kg):
/// - DG family: upstream DeltaGlider docs/source — 300 kN, Isp 300,
///   4 461 kg empty, 21 000 kg propellant.
/// - SSV OV: OV lightweight ~78 t, 2x OMD 2 403 N @ Isp 316 s, ~8.3 t OMS
///   propellant (published Shuttle OV figures; SSME/SRB ascent stack is
///   ET-docked hardware this point-mass main engine does not model).
/// - Centaur G/G': 2x RL10 ~66.7 kN @ Isp 444 s, ~2.2 t dry, ~18.2 t
///   propellant (Centaur G' stage figures).
fn class_engine_table(class: &str) -> Option<(f64, f64, f64, f64)> {
    let c = class.to_ascii_lowercase();
    Some(match c.as_str() {
        "deltaglider" | "dg" | "dg-s" | "dg-s2" | "deltasonglider" => {
            (300.0e3, 300.0, 4_461.0, 21_000.0)
        }
        "ssv_ov" => (4_806.0, 316.0, 78_000.0, 8_350.0),
        "ssv_centaurg" | "ssv_centaurgprime" => (133_400.0, 444.0, 2_200.0, 18_200.0),
        _ => return None,
    })
}

/// Wire real engine specs into the seeded sims (issue: "T does nothing"):
/// the class cfg's ENGINE section when one exists, else the curated class
/// table; one loud WARN per class that ends on `VesselConfig::default()`.
/// Addon-backed vessels are skipped — `step_addon_sims` adopts their real
/// caps from the DLL every frame and must keep that precedence.
/// `pub` (test-only consumer): the mass-threading regression test drives
/// this exact app function without a scenario boot.
pub fn apply_engine_specs(
    sims: &mut [(String, physics::VesselSim)],
    scenario: &scn::Scenario,
    models: &renderer::VesselModels,
    addon_names: &[String],
) {
    let mut warned: Vec<String> = Vec::new();
    for (name, sim) in sims.iter_mut() {
        if addon_names.iter().any(|a| a == name) {
            continue;
        }
        let class = scenario
            .vessels
            .iter()
            .find(|v| &v.name == name)
            .and_then(|v| v.class_name.as_deref())
            .unwrap_or(name.as_str());
        let spec = models
            .engine_spec(class)
            .map(|e| (e.thrust_n, e.isp_s, e.empty_kg, e.fuel_kg))
            .or_else(|| class_engine_table(class).map(|(t, i, dry, f)| (t, i, Some(dry), f)));
        match spec {
            Some((thrust_n, isp_s, empty_kg, fuel_kg)) => {
                let empty =
                    empty_kg.unwrap_or_else(|| (sim.config.mass - sim.config.fuel_mass).max(1.0));
                let total = empty + fuel_kg;
                sim.config.thrust_n = thrust_n;
                sim.config.isp_s = isp_s;
                sim.config.mass = total;
                sim.config.fuel_mass = fuel_kg;
                sim.fuel = fuel_kg;
                // keep the default inertia rule (mass * k^2, k = 10 m) at
                // the new mass so RCS/AP tuning scales with the vessel.
                sim.config.inertia_diag =
                    obcore::Vec3::new(total * 100.0, total * 100.0, total * 100.0);
            }
            None => {
                if !warned.iter().any(|w| w == class) {
                    warned.push(class.to_string());
                    crate::applog::warn(format!(
                        "no engine spec for class '{class}': vessels of this class fly on \
                         VesselConfig defaults (thrust 10 kN, mass 10 t, fuel 1 t)"
                    ));
                }
            }
        }
    }
    // A2 (AUDIT_TODOS): an F9 save carries each vessel's CURRENT propellant
    // mass as a `FUEL` record (physics::persist::to_scn_text). The spec fill
    // above is the fresh-scenario full tank; on a reload the saved value
    // wins, so a partially-burned vessel does not come back with full
    // tanks. Runs after the fill (it must) and also for addon-backed
    // vessels, whose sim.fuel is never adopted from DLL caps.
    for (name, sim) in sims.iter_mut() {
        if let Some(f) = scenario
            .vessels
            .iter()
            .find(|x| &x.name == name)
            .and_then(physics::persist::saved_fuel_kg)
        {
            sim.fuel = f;
        }
    }
}

/// Pitch / heading in degrees of the vessel nose (+Z) in the local frame of
/// its primary (pitch from the local horizontal, heading clockwise from
/// local north; inertial ẑ = spin axis). PILOT-mode HUD feedback: the chase
/// cam rotates with the vessel, so arrow-key attitude changes are otherwise
/// invisible on screen. Deterministic (pure function of the sim state).
fn local_pitch_heading(s: &physics::VesselSim) -> (f64, f64) {
    let nose = s.att().to_mat3() * obcore::Vec3::Z;
    let up = s.state.pos.normalized();
    // east vanishes at the poles; heading falls back to 0 there.
    let east = obcore::Vec3::Z.cross(up);
    let pitch = nose.dot(up).clamp(-1.0, 1.0).asin().to_degrees();
    let heading = if east.length_sqr() < 1e-12 {
        0.0
    } else {
        let east = east.normalized();
        let north = up.cross(east);
        let h = nose.dot(east).atan2(nose.dot(north)).to_degrees();
        if h < 0.0 {
            h + 360.0
        } else {
            h
        }
    };
    (pitch, heading)
}

/// T80: temporarily point a process-global host seam env var at this
/// spawn, restoring the previous value on drop (classic host seams are
/// per-vessel; the shim reads them at set_caps/spawn time; app is
/// single-threaded, so save/restore around each spawn is sound).
struct EnvSeam(&'static str, Option<std::ffi::OsString>);

impl EnvSeam {
    fn set(key: &'static str, val: Option<&std::path::Path>) -> Self {
        let prev = std::env::var_os(key);
        match val {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
        EnvSeam(key, prev)
    }
}

impl Drop for EnvSeam {
    fn drop(&mut self) {
        match &self.1 {
            Some(v) => std::env::set_var(self.0, v),
            None => std::env::remove_var(self.0),
        }
    }
}

/// T80: the verbatim VESSEL block of `name` from raw scenario text —
/// lines between the `NAME[:CLASS]` header inside BEGIN_SHIPS..END_SHIPS
/// and its `END` (both terminators excluded, exactly what the classic
/// host feeds clbkLoadStateEx). None if the vessel has no block.
fn vessel_block(scn_text: &str, name: &str) -> Option<String> {
    let mut inside = false;
    let mut started = false;
    let mut out = String::new();
    for line in scn_text.lines() {
        let t = line.trim();
        if !started {
            if t == "BEGIN_SHIPS" {
                inside = true;
                started = true;
            }
            continue;
        }
        if inside {
            let head = t.split(':').next().unwrap_or("");
            if head.eq_ignore_ascii_case(name) {
                inside = false; // header seen; collect until END
                continue;
            }
        } else if t == "END" {
            return Some(out);
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if started && !inside && !out.is_empty() {
        Some(out)
    } else {
        None
    }
}

/// T80 (issue #24): THE game-side addon spawn (same choke point as cli's
/// `class()` consult): every scenario vessel whose class an ENABLED addon
/// registers AND that got a bridge sim spawns through the shim with its
/// in-memory scenario block. Host seams per spawn: the vessel .cfg is the
/// classic `Config/Vessels/<class>.cfg` (user-authored, like upstream),
/// else a `.cfg` sitting next to the addon dir; absent -> classic no-cfg
/// path. Empty registry / no addon classes = empty Vec, zero behavior
/// change for stock scenarios.
pub fn spawn_addon_vessels(
    scenario: &scn::Scenario,
    sims: &[(String, physics::VesselSim)],
    mjd: obcore::Mjd,
    addons: &orbitersdk_shim::registry::AddonRegistry,
    scn_text: &str,
) -> Vec<(String, orbitersdk_shim::registry::AddonVessel)> {
    use orbitersdk_shim::registry as reg;
    if addons.modules().is_empty() {
        return Vec::new(); // hot path unchanged with no addons installed
    }
    let mut out = Vec::new();
    for v in &scenario.vessels {
        let class = v.class_name.as_deref().unwrap_or(&v.name);
        if addons.class(class).is_none() {
            continue;
        }
        if !sims.iter().any(|(n, _)| *n == v.name) {
            continue;
        }
        // Classic vessel-cfg search (first hit): Config/Vessels/<class>.cfg
        // (the exact upstream location), then the addon dir and its ext/.
        let cfg_dir = reg::addons_cfg_path()
            .parent()
            .map(|p| p.join("Vessels"))
            .unwrap_or_else(|| std::path::PathBuf::from("Config/Vessels"));
        let addon_dir = reg::default_addon_dir();
        let cfg = [
            cfg_dir.join(format!("{class}.cfg")),
            addon_dir.join(format!("{class}.cfg")),
            addon_dir.join("ext").join(format!("{class}.cfg")),
        ]
        .into_iter()
        .find(|p| p.is_file());
        let _seam = EnvSeam::set("ORBITER_VESSEL_CFG", cfg.as_deref());
        // A1 (AUDIT_TODOS): a save written by this app stores the vessel's
        // clbkSaveState capture as an `ADDON_STATE` record — feed that
        // decoded block into clbkLoadStateEx so the DLL restores its own
        // state (classic reload). A classic BEGIN_SHIPS block, when both
        // exist, is fed first and the saved state overrides it line-wise.
        let mut block = vessel_block(scn_text, &v.name);
        if let Some((_, payload)) = v
            .unknown
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("ADDON_STATE"))
        {
            if let Some(saved) = physics::persist::decode_addon_block(payload) {
                block = Some(match block {
                    Some(b) => b + &saved,
                    None => saved,
                });
            }
        }
        let spawned = match block {
            Some(block) => {
                // R2-A1c: SSV creates its subsystems only in
                // clbkLoadStateEx on the `MISSION` line (Atlantis.cpp:1048;
                // registry T77 note) — feeding a block without one SIGBUSes
                // inside PayloadBay::CreateAttachments (measured:
                // iss_rendezvous.scn `STS-101:Atlantis`). Keep the native
                // sim for those vessels (pre-T80 behaviour).
                // shortcut: MISSION-less SSV spawns via the no-block path
                // would crash too; upgrade if such a scenario ships.
                let ssv_without_mission = addons
                    .class(class)
                    .is_some_and(|f| f.to_ascii_lowercase().contains("ssv"))
                    && !block
                        .lines()
                        .any(|l| l.trim_start().split_whitespace().next() == Some("MISSION"));
                if ssv_without_mission {
                    eprintln!(
                        "warning: addon class {class} vessel {vname} has no MISSION line — SSV spawn skipped, native sim kept",
                        vname = v.name
                    );
                    None
                } else {
                    addons.spawn_from_block(class, mjd.0, &block)
                }
            }
            None => addons.spawn(class, mjd.0),
        };
        drop(_seam);
        match spawned {
            Some(av) => out.push((v.name.clone(), av)),
            None => eprintln!(
                "warning: addon class {class} spawn failed for {vname}",
                vname = v.name
            ),
        }
    }
    out
}

/// T81 (issue #24): the DRAW half of the addon vessel — every spawned addon
/// vessel's real hull, resolved host-side from its own `AddMesh` keys (the
/// shim's optional readback) and registered into `models` under the vessel's
/// class, so `scenario_items` draws it per frame through the same
/// `VesselModels` slot + transform path as native classes. Hull pick rule:
/// the largest resolvable `.msh` among the keys — addon constructors add
/// sub-meshes (VC, panels) around the hull, but the hull dwarfs them by
/// orders of magnitude (measured: SSV OV.msh 21.4 MB vs next 0.65 MB).
/// Sub-meshes need classic group transforms and stay deferred (issue #24).
/// Returns `(class, hull key)` per attachment; empty addon list = no-op, so
/// native-only scenarios are untouched.
pub fn attach_addon_hulls(
    renderer: &renderer::Renderer,
    models: &mut renderer::VesselModels,
    scenario: &scn::Scenario,
    addon_vessels: &[(String, orbitersdk_shim::registry::AddonVessel)],
    addons: &orbitersdk_shim::registry::AddonRegistry,
) -> Vec<(String, String)> {
    let mut attached: Vec<(String, String)> = Vec::new();
    for (name, v) in addon_vessels {
        let Some(sv) = scenario.vessels.iter().find(|x| &x.name == name) else {
            continue;
        };
        let class = sv.class_name.as_deref().unwrap_or(name);
        if attached.iter().any(|(c, _)| c.eq_ignore_ascii_case(class)) {
            continue; // same class already attached
        }
        let hull = addons
            .mesh_names(v)
            .iter()
            .filter_map(|k| Some((renderer::host_meshes::resolve_mesh_file(k)?, k.clone())))
            .max_by_key(|(p, _)| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
            .and_then(|(_, k)| renderer::host_meshes::resolve_mesh(&k).map(|m| (k, m)));
        if let Some((key, mesh)) = hull {
            models.register_class_mesh(renderer, class, mesh);
            attached.push((class.to_string(), key));
        }
    }
    attached
}

/// T80 (issue #24): THE app's per-frame sim step, extracted verbatim from
/// `draw_frame` (throttle sync -> RK4 substeps -> docked re-derivation)
/// and extended with the addon lifecycle: for every addon-backed vessel,
/// `clbkPreStep` runs before and `clbkPostStep` after each substep on the
/// sim's own clock, and the physics body adopts `physics_bridge::
/// vessel_config` from the addon's live caps (SSV defers its real mass to
/// the first pre-step — the adopt is per-frame, matching classic
/// UpdateMassAndCoG). With empty addon vectors this is byte-identical to
/// the pre-T80 inline sequence (native goldens pinned by the t80 test).
pub fn step_addon_sims(
    sims: &mut [(String, physics::VesselSim)],
    addon_vessels: &mut [(String, orbitersdk_shim::registry::AddonVessel)],
    addon_nominal: &mut Vec<(String, f64)>,
    addons: &orbitersdk_shim::registry::AddonRegistry,
    focus_name: Option<&str>,
    throttle: f64,
    dt_sim: f64,
    mjd: f64,
) {
    // Issue #38 measurement: the old `(dt_sim / 10.0).ceil().max(1.0)`
    // degenerated for NEGATIVE dt_sim (reverse time): ceil of a negative
    // ratio is <= 0, max pinned it at 1, so a reverse warp 1000x frame
    // integrated one single -250 s RK4 step. abs() restores the 10 s
    // substep cap for reverse flow; positive frames are byte-identical.
    let mut n_sub = (dt_sim.abs() / 10.0).ceil().max(1.0) as usize;
    // Paused frame (dt_sim == 0): do NOT pump clbkPreStep/step at all —
    // mods that tick internal state per call (not per dt) drifted while
    // paused, and the RK4 gravity evals were wasted CPU.
    if dt_sim == 0.0 {
        n_sub = 0;
    }
    let dt = dt_sim / n_sub as f64;
    if let Some(i) = focus_name.and_then(|n| sims.iter().position(|(s, _)| s == n)) {
        let nominal = addon_nominal
            .iter()
            .find(|(an, _)| Some(an.as_str()) == focus_name)
            .map(|(_, t)| *t)
            .unwrap_or_else(|| physics::VesselConfig::default().thrust_n);
        sync_flight(&mut sims[i].1, throttle, nominal);
    }
    for (name, sim) in sims.iter_mut() {
        let av = addon_vessels
            .iter_mut()
            .find(|(an, _)| an == name)
            .map(|(_, v)| &*v);
        for _ in 0..n_sub {
            if let Some(v) = av {
                let cmd = addons.pre_step(v, sim.t, dt, 0, mjd);
                // F2 (arch audit): the shim's documented contract is that
                // pre_step RETURNS the addon-commanded throttle; it was
                // discarded, so oapiSetThrottle from any DLL had zero
                // effect. 0 = no command (DLL never called SetThrottle, or
                // cleared) and must not clobber keyboard throttle — only a
                // positive command takes over, applied AFTER the pre-loop
                // keyboard sync so the addon's autopilot wins per contract.
                if cmd > 0.0 {
                    let nominal = addon_nominal
                        .iter()
                        .find(|(an, _)| an == name)
                        .map(|(_, t)| *t)
                        .unwrap_or_else(|| physics::VesselConfig::default().thrust_n);
                    sync_flight(sim, cmd.clamp(0.0, 1.0), nominal);
                }
            }
            sim.step(dt);
            if let Some(v) = av {
                addons.post_step(v, sim.t, dt);
            }
        }
    }
    // Adopt the addon-reported body (mass 0 until the addon's first
    // UpdateMassAndCoG -> stays on default config until caps are usable).
    for (name, sim) in sims.iter_mut() {
        let Some((_, v)) = addon_vessels.iter().find(|(an, _)| an == name) else {
            continue;
        };
        let Some(cfg) = orbitersdk_shim::physics_bridge::vessel_config(&addons.caps(v)) else {
            continue;
        };
        sim.config.mass = cfg.mass;
        sim.config.fuel_mass = cfg.fuel_mass;
        sim.config.engine_dir = cfg.engine_dir;
        sim.config.main_lever_arm = cfg.main_lever_arm;
        sim.config.isp_s = cfg.isp_s;
        sim.config.rcs_thrust_n = cfg.rcs_thrust_n;
        sim.config.rcs_arm_m = cfg.rcs_arm_m;
        // Adopted caps win over any seeded nominal (native spec / class
        // table value pre-seeded by build_scene): override, do not skip.
        // Zero guard (windows-ssv-edge "T does nothing"): a caps main
        // thrust of 0 N used to latch `thrust_n = throttle * 0` forever —
        // sync_flight has no floor, so a non-positive nominal is never
        // adopted and a positive one re-adopts every frame.
        match addon_nominal.iter_mut().find(|(n, _)| n == name) {
            Some(e) => {
                if cfg.thrust_n > 0.0 {
                    e.1 = cfg.thrust_n;
                }
            }
            None if cfg.thrust_n > 0.0 => {
                addon_nominal.push((name.clone(), cfg.thrust_n));
            }
            None => (),
        }
    }
    // T44: docked children re-derive from their (now stepped) partner every
    // frame (DockLink coupling contract, SuperVessel.cpp:942-948).
    for c in 0..sims.len() {
        let Some(partner) = sims[c].1.dock.as_ref().map(|d| d.partner.clone()) else {
            continue;
        };
        let Some(p) = sims.iter().position(|(n, _)| *n == partner) else {
            continue;
        };
        if p == c {
            continue;
        }
        let psim = sims[p].1.clone();
        sims[c].1.apply_dock(&psim);
    }
}

/// T36: THE single scenario boot path (args boot, `--shot` and every main-
/// menu load go through here): parse the `.scn`, build GPU scene + vessel
/// models on `renderer`, bridge-seed one flight sim per simulatable vessel,
/// wire docks, set the startup camera/focus. Pure wgpu-side: the renderer
/// outlives the Scene, so dropping a Scene (back-to-menu) frees only the
/// scenario's GPU resources.
pub fn build_scene(
    renderer: &renderer::Renderer,
    path: &std::path::Path,
    vessel: Option<&str>,
    addons: &orbitersdk_shim::registry::AddonRegistry,
) -> Result<Scene, Box<dyn std::error::Error>> {
    let scenario = scn::parse_file(path)?;
    let eph = ephem::Ephemeris::new();
    // shortcut: scenarios without a Date render at the VSOP epoch,
    // same fallback as the CLI; upgrade when scenario defaults land.
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let scene =
        renderer::SolarSystemScene::new(renderer, &assets_dir().join("textures/planetary"))?;
    let mut models = renderer::VesselModels::new(renderer, &meshes_dir(), &scenario.vessels);
    // Diagnostics: the class-cfg scan line (classes + ignored files), the
    // unresolved CLASSNAME(s) and unresolved texture names were both
    // eprintln'd during the scan/loads above — mirror them into the
    // user-visible log (the GUI build has no console).
    for w in renderer::take_warnings() {
        crate::applog::warn(w);
    }
    crate::applog::info(format!(
        "scenario loaded: {} ({} vessel(s), {} unresolved class(es))",
        path.display(),
        scenario.vessels.len(),
        models.unresolved.len()
    ));
    // T42: KSC launch-complex structures (upload once; placement is
    // recomputed per frame from the Earth-rotation state).
    let scenery = renderer::SceneryModels::new(renderer);
    eprintln!(
        "adapter: {} | scenario: {}",
        renderer.adapter_name(),
        path.display()
    );
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "scenario".into());
    let summary = hud::summarize(&name, &scenario, &eph);
    let target = startup_target(&scenario, &summary, vessel);
    let camera = startup_camera(&eph, &mjd, &scenario, &target);
    let mut hud = Hud::new(summary);
    hud.hint = true; // game path only (Hud::new default keeps headless tests inert)
                     // Bridge-seed one flight sim per simulatable vessel (T20b HUD).
    let mut sims = seed_sims(&scenario, &eph, &mjd);
    // World-drift fix (dg_launch): a scn-landed hull starts with the T43
    // parking brake engaged so `step`'s ground clamp pins it to the
    // CO-ROTATING ground (v = ω ẑ×r, slip <= BRAKE_MAX_SLIP). Without it
    // the hull free-slides inertially at its seed ground speed while the
    // Earth-anchored scenery tracks `ephem::rotation_angle(mjd)`, so the
    // pad slid out from under the chase camera (~1 km/18 s at KSC lat).
    // `seed_sims` itself stays brake-free: `dg_launch_flight` drives it
    // straight into the full-throttle slide path, which the brake must not
    // pin. The frame loop releases the brake the moment throttle opens.
    for (name, sim) in sims.iter_mut() {
        if scenario
            .vessels
            .iter()
            .any(|v| &v.name == name && physics::persist::vessel_is_landed(v))
        {
            sim.parking_brake = true;
        }
    }
    // T30 wiring for the app path: scenario DOCKINFO joins vessels
    // into a rigid pair (previously only the CLI docked — the app's
    // "docked" pair drifted apart and F9 saves lost the dock).
    wire_docks(&mut sims, &scenario);
    // T80 (issue #24): scenario vessels whose CLASSNAME an enabled addon
    // registers spawn through the shim (same class() choke point as cli),
    // fed their VESSEL block straight from this scenario's text in memory.
    let scn_text = std::fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let addon_vessels = spawn_addon_vessels(&scenario, &sims, mjd, addons, &scn_text);
    if !addon_vessels.is_empty() {
        eprintln!(
            "addon vessels: {}",
            addon_vessels
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    // T81 (issue #24): spawned addon vessels draw their REAL hull — resolved
    // from each vessel's own AddMesh keys into the native VesselModels slot
    // (same split_parts upload + scenario_items transform path). No addon
    // vessels = no-op, so native-only frames stay byte-identical.
    for (class, key) in attach_addon_hulls(renderer, &mut models, &scenario, &addon_vessels, addons)
    {
        eprintln!("addon hull {class}: {key}");
    }
    if let CameraTarget::Vessel(n) = &target {
        hud.focused = Some(n.clone());
    }
    // Real engine specs (issue: "T does nothing" on launch): parsed cfg
    // ENGINE sections first, curated DLL class table as fallback, loud WARN
    // per class still on defaults. The per-vessel nominal for the throttle
    // model seeds from the same values; addon-backed vessels override their
    // entry from the DLL caps every frame (step_addon_sims keeps precedence).
    let addon_names: Vec<String> = addon_vessels.iter().map(|(n, _)| n.clone()).collect();
    apply_engine_specs(&mut sims, &scenario, &models, &addon_names);
    let addon_nominal: Vec<(String, f64)> = sims
        .iter()
        .map(|(n, s)| (n.clone(), s.config.thrust_n))
        .collect();
    let focus_idx = hud
        .focused
        .as_ref()
        .and_then(|f| hud.summary.vessels.iter().position(|v| v == f));
    // R2-B1: pre-build the animated blink part-sets (see AnimHost::warm)
    // so warp-driven beacon flips are cache-hit buffer swaps, never a
    // mid-session whole-class re-upload.
    renderer::animation::AnimHost::new().warm(renderer, &mut models);
    Ok(Scene {
        eph,
        mjd,
        scenario_path: path.to_path_buf(),
        scenario,
        scene,
        models,
        scenery,
        camera,
        hud,
        controls: Controls::default(),
        sims,
        focus_idx,
        debug_dock: false,
        debug_meshes: None,
        last_dock_reject: None,
        lights_on: false,
        anim: Default::default(),
        light_meshes: None,
        plume_mesh: None,
        addon_vessels,
        addon_nominal,
        chase: None,
        last_target_pos: None,
        chase_dist: camera::CHASE_DIST0,
        time_panel_open: false,
        start_mjd: mjd,
    })
}

/// Actions the egui menu layers request; executed after the frame by the
/// App so egui never touches wgpu state directly.
enum UiAction {
    Load(std::path::PathBuf),
    OpenSettings,
    CloseSettings,
    Resume,
    Save,
    BackToMenu,
    Quit,
    /// T36 graphics: resize the live window (`request_inner_size`).
    Resize(u32, u32),
    /// T36 graphics: toggle borderless fullscreen on the live window.
    SetFullscreen(bool),
    /// T64: open the Modules dialog (Launchpad button / M key / Esc).
    OpenModules,
    /// T64: toggle enable state of one addon module (writes addons.cfg).
    ToggleModule(String),
    /// T64: close the Modules dialog back to its base state.
    CloseModules,
    /// Issue #35 slice 3: switch the Launchpad panel tab.
    SelectTab(menu::Tab),
    /// Issue #35 slice 3: open/close one folder in the Missions tree.
    ToggleDir(std::path::PathBuf),
    /// Issue #35 slice 3: nudge UI zoom (Settings +/- buttons; the
    /// per-frame mirror below persists the result like Ctrl+wheel does).
    Zoom(f64),
    /// Issue #35 slice 3: reset every setting to defaults (zoom and
    /// fullscreen re-applied live; window size / present mode need restart).
    ResetSettings,
    /// Diagnostics page: open from the Esc overlay / close back to it
    /// (the Launchpad shows the same body as a panel tab, no action).
    OpenDiagnostics,
    CloseDiagnostics,
    /// Issue #38: time panel preset (signed rate; neg = reverse).
    SetWarp(f64),
    /// Issue #38: time panel pause/resume toggle.
    TogglePauseTime,
}

/// Full widget body of the Diagnostics page (tab / Esc-overlay page):
/// the AppLog ring as monospace text (newest last, scroll pinned to
/// bottom), Copy-all pushing the EXACT same string through
/// `ctx.copy_text` (egui-winit turns it into `OutputCommand::CopyText` ->
/// system clipboard in `handle_platform_output`), and Clear (ring only —
/// the file log keeps history).
fn diagnostics_tab(ui: &mut egui::Ui) {
    let text = crate::applog::text();
    egui::ScrollArea::vertical()
        .id_salt("orbiter-diag-scroll")
        .max_height(panel_fit(ui, 420.0))
        .auto_shrink([false, true])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.monospace(text.as_str());
        });
    ui.horizontal(|ui| {
        if ui.button(ui_text::COPY_LOG_BUTTON).clicked() {
            ui.ctx().copy_text(text.clone());
        }
        if ui.button(ui_text::CLEAR_LOG_BUTTON).clicked() {
            crate::applog::clear();
        }
        ui.weak(egui::RichText::new(ui_text::LOG_FILE_NOTE).small());
    });
}

/// Full widget body of the Launchpad Settings tab (issue #35 slice 3).
/// Every row changes real, persisted behavior: HUD strip, camera speed,
/// save dir, UI zoom, resolution (from live monitor video modes, applied
/// via `UiAction::Resize`), borderless fullscreen (applied live) and the
/// present mode, which is honestly labelled as needing a restart.
fn settings_tab(
    ui: &mut egui::Ui,
    config: &mut Config,
    monitors: &[(u32, u32)],
    acts: &mut Vec<UiAction>,
    pads_txt: &str,
) {
    ui.checkbox(&mut config.show_hud, ui_text::SHOW_HUD_CHECK);
    ui.add(
        egui::DragValue::new(&mut config.camera_speed)
            .speed(0.05)
            .range(0.1..=10.0)
            .prefix(ui_text::CAMERA_SPEED_PREFIX)
            .suffix(ui_text::CAMERA_SPEED_SUFFIX),
    );
    let mut dir = config
        .save_dir
        .as_ref()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(ui_text::SAVE_DIR_LABEL);
        let resp = ui.add_sized(
            [320.0, 20.0],
            egui::TextEdit::singleline(&mut dir).hint_text(ui_text::SAVE_DIR_HINT),
        );
        if resp.changed() {
            let t = dir.trim().to_string();
            config.save_dir = (!t.is_empty()).then(|| std::path::PathBuf::from(&t));
        }
    });
    // UI scale: current % + buttons (same clamp as Ctrl+wheel and the
    // Config validation; the per-frame zoom mirror persists the result).
    ui.horizontal(|ui| {
        ui.label(ui_text::UI_SCALE_LABEL);
        if ui.button("-").clicked() {
            acts.push(UiAction::Zoom(-0.1));
        }
        ui.label(format!("{:.0}%", config.ui_zoom * 100.0));
        if ui.button("+").clicked() {
            acts.push(UiAction::Zoom(0.1));
        }
    });
    if ui.button(ui_text::RESET_SETTINGS_BUTTON).clicked() {
        acts.push(UiAction::ResetSettings);
    }
    ui.separator();
    ui.strong(ui_text::GRAPHICS_HEADER);
    // Resolution: real monitor video modes (read once at window
    // creation); applies live (winit request_inner_size) + persists.
    let old_res = config
        .resolution
        .map(|(w, h)| format!("{w}x{h}"))
        .unwrap_or_else(|| "1280x720".into());
    let mut sel_res = old_res.clone();
    egui::ComboBox::from_id_salt("orbiter-resolution")
        .selected_text(old_res.clone())
        .show_ui(ui, |ui| {
            for (rw, rh) in monitors {
                let r = format!("{rw}x{rh}");
                ui.selectable_value(&mut sel_res, r.clone(), r);
            }
        });
    if sel_res != old_res {
        if let Some((w, h)) = sel_res
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        {
            config.resolution = Some((w, h));
            acts.push(UiAction::Resize(w, h));
        }
    }
    // Fullscreen: applies live + persists.
    let fs = ui.checkbox(&mut config.fullscreen, ui_text::FULLSCREEN_CHECK);
    if fs.changed() {
        acts.push(UiAction::SetFullscreen(config.fullscreen));
    }
    // Present mode: chosen here, applied when the swapchain is created
    // -> honest label.
    let old_pm = match config.present {
        PresentChoice::Vsync => "vsync",
        PresentChoice::Immediate => "immediate",
        PresentChoice::Mailbox => "mailbox",
    }
    .to_string();
    let mut sel_pm = old_pm.clone();
    egui::ComboBox::from_id_salt("orbiter-present")
        .selected_text(old_pm.clone())
        .show_ui(ui, |ui| {
            for p in ["vsync", "immediate", "mailbox"] {
                ui.selectable_value(&mut sel_pm, p.to_string(), p);
            }
        });
    if sel_pm != old_pm {
        config.present = match sel_pm.as_str() {
            "immediate" => PresentChoice::Immediate,
            "mailbox" => PresentChoice::Mailbox,
            _ => PresentChoice::Vsync,
        };
    }
    ui.label(
        egui::RichText::new(ui_text::PRESENT_MODE_NOTE)
            .weak()
            .small(),
    );
    if let Some(p) = Config::path() {
        ui.label(
            egui::RichText::new(ui_text::SAVED_ON_CHANGE.replace("{}", &p.display().to_string()))
                .weak()
                .small(),
        );
    }
    // Keybinding + gamepad tables (moved here from the old flat menu).
    ui.separator();
    ui.label(ui_text::KEYS_HEADER);
    egui::Grid::new("orbiter-keymap").show(ui, |ui| {
        for (k, a) in menu::KEYMAP {
            ui.weak(*k);
            ui.label(*a);
            ui.end_row();
        }
    });
    ui.separator();
    ui.label(ui_text::GAMEPAD_HEADER);
    egui::Grid::new("orbiter-padmap").show(ui, |ui| {
        for (k, a) in menu::PADMAP {
            ui.weak(*k);
            ui.label(*a);
            ui.end_row();
        }
    });
    ui.label(egui::RichText::new(pads_txt).weak().small());
}

/// Windowed app state; `None` until winit's Resumed creates the window.
pub struct App {
    /// T63: addons discovered at startup (see [`Self::addon_modules`]).
    pub addons: orbitersdk_shim::registry::AddonRegistry,
    args: Args,
    /// T36: persisted settings (HUD on/off, camera speed, save dir).
    config: Config,
    /// T36: which screen is up (menu / sim / overlays).
    ui: UiState,
    /// State to return to when the settings page closes.
    settings_from: UiState,
    /// Main-menu (Launchpad) scenario rows (rescanned on every entry).
    entries: Vec<MenuEntry>,
    selected: Option<usize>,
    /// T36 Launchpad filter box text (narrows the scenario list live).
    filter: String,
    /// T64: state to return to when the Modules dialog closes.
    modules_from: UiState,
    /// T64: selected row in the Modules dialog list.
    modules_sel: Option<usize>,
    /// Issue #35 slice 3: active tab of the unified Launchpad panel.
    tab: menu::Tab,
    /// Issue #35 slice 3: expanded folders in the Missions tree
    /// (session-only: re-open what you need, no config churn).
    expanded: Vec<std::path::PathBuf>,
    /// Issue #35 slice 3: unique monitor video modes (largest first, cap
    /// 12), read once at window creation for the resolution combo.
    monitors: Vec<(u32, u32)>,
    /// T36: renderer moved OUT of Scene — it owns the window surface and
    /// must survive scenario load/unload (menu <-> sim round trips).
    renderer: Option<renderer::Renderer>,
    scene: Option<Scene>,
    window: Option<Arc<Window>>,
    egui_state: Option<egui_winit::State>,
    egui_ctx: egui::Context,
    painter: Option<EguiPainter>,
    /// T22: egui pipeline built for the OFFSCREEN capture format
    /// (Rgba8Unorm), used only to re-paint the HUD into `--capture` PNGs.
    capture_painter: Option<EguiPainter>,
    /// T22: frames drawn / per-frame wall ms (for `--frames`/timing report).
    frame_no: u64,
    frame_ms: Vec<f64>,
    last: Option<Instant>,
    exit: bool,
    /// T45 (issue #1): gamepad detection/routing state (pure module,
    /// generic over winit `DeviceId`).
    pads: pad_registry::PadRegistry<winit::event::DeviceId>,
    /// T45: last latched pad axis levels (roll, pitch, yaw) applied to the
    /// focus vessel's RCS bits every frame.
    pad_rcs: [f64; 3],
    /// T45: signed throttle ramp rate from stick-Y/triggers, folded into
    /// `controls.throttle` per frame at `PAD_THROTTLE_RATE`.
    pad_throttle: f64,
    /// `--input-script` playtest queue: (frame, action, pressed), sorted.
    script: std::collections::VecDeque<(u64, controls::KeyAction, bool)>,
    /// Issue #35 slice 2: last `ModifiersChanged` state — winit's
    /// `MouseWheel` carries no modifiers, and Ctrl+wheel must reach the
    /// UI zoom (apply_zoom_delta) instead of the camera zoom.
    mods: winit::event::Modifiers,
}

impl App {
    pub fn new(args: Args) -> Self {
        // Validate the playtest feed BEFORE `args` moves into the struct.
        let script: std::collections::VecDeque<(u64, controls::KeyAction, bool)> = args
            .input_script
            .as_deref()
            .map(|s| {
                parse_script(s)
                    .unwrap_or_else(|e| {
                        eprintln!("error: {e}");
                        Vec::new()
                    })
                    .into()
            })
            .unwrap_or_default();
        // T63 (issue #24): startup /Addon/*.so scan. The in-game enable UI
        // is a later milestone; addon_modules() is the accessor it (and
        // tests) read. Empty /Addon -> empty list, no behavior change.
        let addons = orbitersdk_shim::registry::startup_scan();
        // Diagnostics: one row per module row (enabled/disabled + classes)
        // and one WARN per `.so`/`.dll` that never made the list (the shim
        // only stderr-logs those — invisible on the GUI build).
        for m in addons.modules() {
            crate::applog::info(format!(
                "addon {}: classes=[{}] {}",
                m.file,
                m.classes.join(","),
                if m.enabled { "enabled" } else { "disabled" }
            ));
        }
        for dir in [
            orbitersdk_shim::registry::default_addon_dir(),
            orbitersdk_shim::registry::default_addon_dir().join("ext2024"),
        ] {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for p in rd.flatten().map(|e| e.path()) {
                let Some(file) = p.file_name().map(|s| s.to_string_lossy().into_owned()) else {
                    continue;
                };
                let so = p.extension().is_some_and(|x| x == "so" || x == "dll");
                if so && !addons.modules().iter().any(|m| m.file == file) {
                    crate::applog::warn(format!("addon {file}: failed to load (see stderr)"));
                }
            }
        }
        // Issue #35 slice 2: theme + persisted UI zoom applied before the
        // first frame so no default-style frame ever reaches the painter.
        let config = Config::load();
        let egui_ctx = egui::Context::default();
        apply_theme(&egui_ctx);
        egui_ctx.set_zoom_factor(config.ui_zoom as f32);
        App {
            args,
            config,
            ui: UiState::Menu,
            settings_from: UiState::Menu,
            entries: Vec::new(),
            selected: None,
            filter: String::new(),
            modules_from: UiState::Menu,
            modules_sel: None,
            tab: menu::Tab::Missions,
            expanded: Vec::new(),
            monitors: Vec::new(),
            renderer: None,
            scene: None,
            window: None,
            egui_state: None,
            egui_ctx,
            painter: None,
            capture_painter: None,
            frame_no: 0,
            frame_ms: Vec::new(),
            last: None,
            exit: false,
            pads: pad_registry::PadRegistry::new(),
            pad_rcs: [0.0; 3],
            pad_throttle: 0.0,
            mods: Default::default(),
            addons,
            script,
        }
    }

    /// ModulesState of the startup addon scan (file + class names per .so).
    pub fn addon_modules(&self) -> &[orbitersdk_shim::registry::ModuleInfo] {
        self.addons.modules()
    }

    /// T64: toggle one module and persist the FULL enable state — the
    /// single write path shared by the dialog's keys and mouse clicks.
    /// Enable dlopens now; disable refuses resolution now (see shim
    /// `AddonRegistry::set_enabled` for the residency semantics).
    pub fn toggle_addon_module(
        reg: &mut orbitersdk_shim::registry::AddonRegistry,
        addon_dir: &std::path::Path,
        cfg_path: &std::path::Path,
        file: &str,
    ) -> Result<(), String> {
        let now = !reg.is_enabled(file);
        reg.set_enabled(addon_dir, file, now)?;
        reg.write_cfg(cfg_path)
    }

    /// Scenario search path: `--scenario-dir` dirs first (they shadow),
    /// then `Scenarios/` next to the exe (issue #35 packaged layout), then
    /// the repo `scenarios/` dir.
    fn scenario_dirs(&self) -> Vec<std::path::PathBuf> {
        let mut v = self.args.scenario_dirs.clone();
        if let Some(d) = crate::paths::exe_dir()
            .map(|b| b.join("Scenarios"))
            .filter(|p| p.is_dir())
        {
            v.push(d);
        }
        v.push(repo_scenarios_dir());
        v
    }

    /// Effective F9/overlay save dir: CLI `--save-dir` wins, then the
    /// persisted setting, then the scenario's own directory (inner default).
    fn effective_save_dir(&self) -> Option<std::path::PathBuf> {
        self.args
            .save_dir
            .clone()
            .or_else(|| self.config.save_dir.clone())
    }

    /// Apply a UiState transition, dropping the scene + rescanning menu
    /// entries when leaving any sim state for the plain menu.
    fn apply_ui(&mut self, next: UiState) {
        // F3 (input audit): pad axis events are dropped while ui != Sim, so
        // a stick/trigger released under the Esc/settings overlay left its
        // latch running the sim (throttle ramped to full behind the menu).
        // Clear the latches on EVERY state transition; held keys re-latch
        // with their next event.
        self.pad_rcs = [0.0; 3];
        self.pad_throttle = 0.0;
        if !next.in_sim() && self.scene.is_some() {
            self.scene = None;
        }
        if next == UiState::Menu && self.ui != UiState::Menu {
            self.entries = menu::scan_scenarios(&self.scenario_dirs());
            self.selected = menu::move_selection(None, 0, self.entries.len());
            self.filter.clear();
        }
        if matches!(next, UiState::MenuModules | UiState::SimModules)
            && !matches!(self.ui, UiState::MenuModules | UiState::SimModules)
        {
            self.modules_sel = menu::move_selection(None, 0, self.addons.modules().len());
        }
        self.ui = next;
    }

    /// Menu Enter / row click: the EXACT boot path `build_scene`, same as
    /// an args boot (the menu only chooses the path).
    fn load_scenario(&mut self, path: &std::path::Path) {
        let Some(renderer) = self.renderer.as_ref() else {
            return;
        };
        match build_scene(renderer, path, self.args.vessel.as_deref(), &self.addons) {
            Ok(scene) => {
                self.scene = Some(scene);
                self.ui = UiState::Sim;
                // Slice 3: pin this as "Resume last flight" (persisted).
                self.config.last_scenario = Some(path.to_path_buf());
                if let Err(e) = self.config.save() {
                    eprintln!("warning: settings: {e}");
                }
            }
            Err(e) => {
                crate::applog::error(format!("scenario load failed {}: {e}", path.display()));
                for w in renderer::take_warnings() {
                    crate::applog::warn(w);
                }
                eprintln!("error: scenario: {e}")
            }
        }
    }

    /// Overlay button / UiAction dispatcher (runs after the egui frame).
    fn run_action(&mut self, action: UiAction) {
        match action {
            UiAction::Load(p) => self.load_scenario(&p),
            UiAction::OpenSettings => {
                let (settings, from) = menu::open_settings(self.ui);
                self.settings_from = from;
                self.ui = settings;
            }
            UiAction::CloseSettings => self.ui = menu::close_settings(self.settings_from),
            UiAction::CloseModules => {
                let base = self.modules_from;
                self.apply_ui(base);
            }
            UiAction::OpenModules => {
                let (next, from) = menu::open_modules(self.ui);
                self.apply_ui(next);
                self.modules_from = from;
            }
            UiAction::OpenDiagnostics => {
                let (next, _from) = menu::open_diagnostics(self.ui);
                self.ui = next;
            }
            UiAction::CloseDiagnostics => self.ui = UiState::SimEsc,
            UiAction::ToggleModule(file) => {
                let dir = orbitersdk_shim::registry::default_addon_dir();
                let cfg = orbitersdk_shim::registry::addons_cfg_path();
                if let Err(e) = Self::toggle_addon_module(&mut self.addons, &dir, &cfg, &file) {
                    eprintln!("warning: modules: {e}");
                }
            }
            UiAction::Resume => self.ui = UiState::Sim,
            // Issue #38: time panel presets fold into controls.warp — the
            // one time source the frame loop already multiplies by dt.
            UiAction::SetWarp(rate) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.controls.set_rate(rate);
                }
            }
            UiAction::TogglePauseTime => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.controls.toggle_pause();
                }
            }
            UiAction::Save => {
                let dir = self.effective_save_dir();
                let speed = self.config.camera_speed;
                if let Some(scene) = self.scene.as_mut() {
                    Self::run_command(scene, controls::Command::Save, dir.as_deref(), speed);
                }
            }
            UiAction::BackToMenu => {
                let next = menu::back_to_menu(self.ui);
                self.apply_ui(next);
            }
            UiAction::Quit => self.exit = true,
            UiAction::SelectTab(t) => {
                self.tab = t;
                if t == menu::Tab::Modules {
                    self.modules_sel = menu::move_selection(None, 0, self.addons.modules().len());
                }
            }
            UiAction::ToggleDir(p) => menu::toggle_dir(&mut self.expanded, &p),
            UiAction::Zoom(d) => {
                let z = (self.egui_ctx.zoom_factor() as f64 + d).clamp(0.25, 4.0) as f32;
                self.egui_ctx.set_zoom_factor(z);
            }
            UiAction::ResetSettings => {
                self.config.reset();
                if let Err(e) = self.config.save() {
                    eprintln!("warning: settings: {e}");
                }
                // Live-reapply what can be; window size + present mode
                // honestly wait for the next launch.
                self.egui_ctx.set_zoom_factor(self.config.ui_zoom as f32);
                if let Some(win) = &self.window {
                    win.set_fullscreen(if self.config.fullscreen {
                        Some(winit::window::Fullscreen::Borderless(None))
                    } else {
                        None
                    });
                }
            }
            UiAction::Resize(w, h) => {
                if let Some(win) = &self.window {
                    // winit 0.30: request_inner_size resizes in place; the
                    // per-frame resize_surface + Outdated handling in
                    // begin_surface_frame does the rest.
                    let _ = win.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
                }
            }
            UiAction::SetFullscreen(on) => {
                if let Some(win) = &self.window {
                    win.set_fullscreen(if on {
                        Some(winit::window::Fullscreen::Borderless(None))
                    } else {
                        None
                    });
                }
            }
        }
    }

    /// Extract the pressed physical key from a window event, plus the
    /// auto-repeat flag (None for non-key/press events).
    fn pressed_key(event: &WindowEvent) -> Option<(KeyCode, bool)> {
        if let WindowEvent::KeyboardInput {
            event:
                winit::event::KeyEvent {
                    physical_key: PhysicalKey::Code(code),
                    state: ElementState::Pressed,
                    repeat,
                    ..
                },
            ..
        } = event
        {
            Some((*code, *repeat))
        } else {
            None
        }
    }

    /// Raw device events: mouse motion -> camera orbit delta (winit
    /// delivers mouse deltas only as DeviceEvents), and T45 (issue #1)
    /// gamepad `Motion`/`Button`/`Removed` routed through the pure
    /// [`crate::pad_registry::PadRegistry`] into the same controls
    /// pipeline. Device identity:
    /// winit 0.30 has no gamepad module — pads surface ONLY on this
    /// generic channel (see `pad_registry` docs).
    fn on_device_event(
        &mut self,
        device_id: winit::event::DeviceId,
        event: &winit::event::DeviceEvent,
    ) {
        use winit::event::DeviceEvent as DE;
        match event {
            DE::MouseMotion { delta } => {
                // F2 (input audit): on X11 winit forwards EVERY XInput2
                // analog valuator as MouseMotion ("we assume every device
                // with analog axes is a pointing device" — winit
                // event_processor.rs:1448), so a gamepad's first left-stick
                // move used to permanently block its own DeviceId via
                // note_non_pad. Registration stays gated on axis >= 2 (a
                // mouse never emits Motion there), and a device that is
                // already a registered pad must not also drive the camera
                // through this pointer path (X11 double-feed).
                // T36: camera input only reaches the camera in the plain
                // sim state (menu/overlays own the mouse — egui already
                // received the event).
                if self.pads.is_pad(&device_id) || self.ui != UiState::Sim {
                    return;
                }
                let dir = self.effective_save_dir();
                let speed = self.config.camera_speed;
                if let Some(scene) = self.scene.as_mut() {
                    let ev = CEvent::MouseDelta {
                        dx: delta.0,
                        dy: delta.1,
                    };
                    let cmd = scene
                        .controls
                        .apply(controls::classify(&ev, scene.controls.mode));
                    Self::run_command(scene, cmd, dir.as_deref(), speed);
                }
            }
            DE::MouseWheel { .. } | DE::Key(_) => self.pads.note_non_pad(&device_id),
            DE::Added => (), // also fires for mice/keyboards; pads are classified on first motion
            DE::Removed => {
                if self.pads.device_removed(&device_id) {
                    // Active pad unplugged: a re-attach re-registers on the
                    // pad's next event; labels refresh via the HUD sync in
                    // draw_frame.
                    self.pad_rcs = [0.0; 3];
                    self.pad_throttle = 0.0;
                }
            }
            DE::Motion { axis, value } => {
                let tuning = pad_registry::PadTuning {
                    deadzone: self.config.gamepad_deadzone,
                    sensitivity: self.config.gamepad_sensitivity,
                };
                let ev = self.pads.axis(&device_id, *axis, *value, &tuning);
                if let Some(ev) = ev {
                    if self.ui != UiState::Sim {
                        return;
                    }
                    // Field-precise borrows so the pad latches coexist with
                    // the live `scene` borrow (same pattern as the key path).
                    let dir = self.effective_save_dir();
                    let speed = self.config.camera_speed;
                    let Self {
                        scene,
                        pad_rcs,
                        pad_throttle,
                        ..
                    } = self;
                    if let Some(scene) = scene.as_mut() {
                        let cmd = scene
                            .controls
                            .apply(controls::classify(&ev, scene.controls.mode));
                        match cmd {
                            controls::Command::PadAxis { axis, level } => {
                                if axis == pad_registry::PadAxis::Throttle {
                                    *pad_throttle = level
                                } else {
                                    latch_rcs_axis(pad_rcs, axis, level)
                                }
                            }
                            controls::Command::ModeChanged(_) => *pad_rcs = [0.0; 3],
                            _ => Self::run_command(scene, cmd, dir.as_deref(), speed),
                        }
                    }
                }
            }
            DE::Button { button, state } => {
                let ev =
                    self.pads
                        .button(&device_id, *button, matches!(state, ElementState::Pressed));
                if let Some(ev) = ev {
                    // Start opens/closes the Esc menu from any sim screen.
                    if ev == CEvent::PadMenu {
                        let (next, quit) = menu::press_escape(self.ui);
                        self.apply_ui(next);
                        if quit {
                            self.exit = true;
                        }
                        return;
                    }
                    if self.ui != UiState::Sim {
                        return;
                    }
                    let dir = self.effective_save_dir();
                    let speed = self.config.camera_speed;
                    if let Some(scene) = self.scene.as_mut() {
                        let cmd = scene
                            .controls
                            .apply(controls::classify(&ev, scene.controls.mode));
                        Self::run_command(scene, cmd, dir.as_deref(), speed);
                    }
                }
            }
        }
    }

    fn on_window_event(&mut self, event: &WindowEvent) {
        // egui sees every event in every state (menu widgets, text fields).
        let Some(window) = self.window.clone() else {
            return;
        };
        if let Some(st) = self.egui_state.as_mut() {
            let _ = st.on_window_event(&window, event);
        }
        if let WindowEvent::ModifiersChanged(m) = event {
            self.mods = *m;
        }
        // T36 keyboard routing per UiState, BEFORE flight controls.
        if let Some((code, repeat)) = Self::pressed_key(event) {
            // Escape is the menu key everywhere (press_escape table).
            if code == KeyCode::Escape && !repeat {
                // Slice 3: opening the overlay once retires the first-run
                // "Press Esc for the Menu" hint (persisted).
                if self.ui == UiState::Sim && self.config.first_run_help {
                    self.config.first_run_help = false;
                    if let Err(e) = self.config.save() {
                        eprintln!("warning: settings: {e}");
                    }
                }
                let (next, quit) = menu::press_escape(self.ui);
                self.apply_ui(next);
                if quit {
                    self.exit = true;
                }
                return;
            }
            match self.ui {
                UiState::Menu => {
                    if repeat {
                        return; // no auto-repeat zoomies in the list
                    }
                    let text_focus = self.egui_ctx.memory(|m| m.focused().is_some());
                    // Slice 3: Tab cycles the panel; M jumps to Modules
                    // (both go through the action so selection re-inits).
                    if code == KeyCode::Tab && !text_focus {
                        self.run_action(UiAction::SelectTab(menu::next_tab(self.tab)));
                        return;
                    }
                    if code == KeyCode::KeyM && !text_focus {
                        self.run_action(UiAction::SelectTab(menu::Tab::Modules));
                        return;
                    }
                    match self.tab {
                        menu::Tab::Settings => {
                            // egui owns the widgets (Q-quit removed — quit
                            // is the Esc-menu Quit button only).
                            let _ = text_focus;
                        }
                        // Diagnostics tab: buttons only (egui owns it).
                        menu::Tab::Diagnostics => (),
                        // Modules tab: same arrow/Enter list navigation as
                        // the T64 dialog (Enter/Space toggles enable).
                        menu::Tab::Modules => {
                            let n = self.addons.modules().len();
                            match code {
                                KeyCode::ArrowUp => {
                                    self.modules_sel =
                                        menu::move_selection(self.modules_sel, -1, n);
                                }
                                KeyCode::ArrowDown => {
                                    self.modules_sel = menu::move_selection(self.modules_sel, 1, n);
                                }
                                KeyCode::Enter | KeyCode::Space => {
                                    if let Some(f) = self
                                        .modules_sel
                                        .and_then(|i| self.addons.modules().get(i))
                                        .map(|m| m.file.clone())
                                    {
                                        self.run_action(UiAction::ToggleModule(f));
                                    }
                                }
                                _ => (),
                            }
                        }
                        // Missions tab: the tree (Up/Down select, Left/Right
                        // fold, Enter = Run folder-toggle or scenario load).
                        menu::Tab::Missions => {
                            let resume = self.config.last_scenario.clone().filter(|p| p.is_file());
                            let rows = menu::mission_rows(
                                &self.entries,
                                &self.filter,
                                &self.expanded,
                                resume,
                            );
                            match code {
                                KeyCode::ArrowUp if !text_focus => {
                                    self.selected =
                                        menu::move_selection(self.selected, -1, rows.len());
                                }
                                KeyCode::ArrowDown if !text_focus => {
                                    self.selected =
                                        menu::move_selection(self.selected, 1, rows.len());
                                }
                                KeyCode::ArrowRight if !text_focus => {
                                    if let Some(menu::MissionRow::Dir { path, .. }) =
                                        rows.get(self.selected.unwrap_or(usize::MAX))
                                    {
                                        if !self.expanded.iter().any(|p| p == path) {
                                            menu::toggle_dir(&mut self.expanded, path);
                                        }
                                    }
                                }
                                KeyCode::ArrowLeft if !text_focus => {
                                    if let Some(menu::MissionRow::Dir { path, .. }) =
                                        rows.get(self.selected.unwrap_or(usize::MAX))
                                    {
                                        if self.expanded.iter().any(|p| p == path) {
                                            menu::toggle_dir(&mut self.expanded, path);
                                        }
                                    }
                                }
                                // Enter == "Run" (unfocuses the filter box first).
                                KeyCode::Enter => {
                                    let act = self
                                        .selected
                                        .and_then(|i| rows.get(i))
                                        .and_then(|r| menu::activate_row(r, &self.entries));
                                    self.egui_ctx.memory_mut(|m| {
                                        if let Some(id) = m.focused() {
                                            m.surrender_focus(id);
                                        }
                                    });
                                    match act {
                                        Some(menu::LaunchAction::Load(p)) => {
                                            self.load_scenario(&p);
                                        }
                                        Some(menu::LaunchAction::Toggle(p)) => {
                                            menu::toggle_dir(&mut self.expanded, &p);
                                        }
                                        None => (),
                                    }
                                }
                                _ => (),
                            }
                        }
                    }
                    return;
                }
                // T64 Modules dialog: list navigation (same arrow/Enter
                // convention as the Launchpad list; Enter/Space toggles).
                UiState::MenuModules | UiState::SimModules => {
                    if repeat {
                        return;
                    }
                    let n = self.addons.modules().len();
                    match code {
                        KeyCode::ArrowUp => {
                            self.modules_sel = menu::move_selection(self.modules_sel, -1, n);
                        }
                        KeyCode::ArrowDown => {
                            self.modules_sel = menu::move_selection(self.modules_sel, 1, n);
                        }
                        KeyCode::Enter | KeyCode::Space => {
                            if let Some(f) = self
                                .modules_sel
                                .and_then(|i| self.addons.modules().get(i))
                                .map(|m| m.file.clone())
                            {
                                self.run_action(UiAction::ToggleModule(f));
                            }
                        }
                        KeyCode::KeyQ => self.exit = true,
                        _ => (),
                    }
                    return;
                }
                // Overlays: all keys are swallowed until the overlay closes
                // (Q-quit removed — the overlay's Quit button is the way out).
                UiState::SimEsc
                | UiState::SimSettings
                | UiState::MenuSettings
                | UiState::SimDiagnostics => {
                    let text_focus = self.egui_ctx.memory(|m| m.focused().is_some());
                    // T64: M opens Modules from the Esc overlay too.
                    if code == KeyCode::KeyM && self.ui == UiState::SimEsc && !text_focus {
                        self.run_action(UiAction::OpenModules);
                        return;
                    }
                    return;
                }
                // F7 (input audit): this guard blocked Q/E camera zoom
                // whenever a time-panel button kept egui focus (one click
                // = the key "randomly stopped working"). No text field
                // exists in UiState::Sim, so there is nothing to protect.
                UiState::Sim => {}
            }
        }
        match event {
            // Ctrl+wheel is the UI zoom gesture (draw_frame ->
            // apply_zoom_delta); keep it out of the camera. F5 (input
            // audit): wheel also reached the hidden camera whenever egui
            // owned the pointer (time-panel/Esc-overlay scrolling zoomed
            // the scene at the same time) — gate to plain Sim + no egui
            // pointer grab.
            WindowEvent::MouseWheel { delta, .. }
                if !self.mods.state().control_key()
                    && self.ui == UiState::Sim
                    && !self.egui_ctx.egui_wants_pointer_input() =>
            {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64,
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
                };
                self.route_event(CEvent::Scroll(d));
            }
            WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        physical_key,
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                // Presses AND releases: releases zero the Pilot-mode
                // attitude latch (see `controls::classify`).
                if let Some(action) = key_action(physical_key) {
                    let pressed = matches!(state, ElementState::Pressed);
                    // F4 (input audit): OS auto-repeat (~30 Hz) used to
                    // reach every action in Sim — held C/O/F/X toggles
                    // thrashed modes/panels/focus and re-snapped the chase
                    // cam every 33 ms. Repeats only help actions that
                    // accumulate per event (throttle ramp); Look rotation
                    // is level-latched (F6) and needs none.
                    if *repeat && !matches!(action, KeyAction::ThrottleUp | KeyAction::ThrottleDown)
                    {
                        return;
                    }
                    self.route_key(action, pressed);
                }
            }
            _ => (),
        }
    }

    /// Route one logical control event through classify + command exec —
    /// the SINGLE path shared by real keyboard input and the
    /// `--input-script` playtest harness.
    fn route_event(&mut self, ev: CEvent) {
        let Self {
            scene,
            pad_rcs,
            args,
            config,
            exit,
            frame_no,
            ..
        } = self;
        let Some(scene) = scene.as_mut() else {
            return;
        };
        let dir = args.save_dir.clone().or_else(|| config.save_dir.clone());
        let speed = config.camera_speed;
        let cmd = scene
            .controls
            .apply(controls::classify(&ev, scene.controls.mode));
        match cmd {
            controls::Command::PadAxis { axis, level } => latch_rcs_axis(pad_rcs, axis, level),
            // Mode switch: drop stale attitude levels (they are mode-local).
            controls::Command::ModeChanged(_) => *pad_rcs = [0.0; 3],
            c => Self::run_command(scene, c, dir.as_deref(), speed),
        }
        if cmd == controls::Command::Quit {
            *exit = true;
        }
        // The startup key hint is one-time: the first key press dismisses it.
        if matches!(ev, CEvent::Key(_)) {
            scene.hud.hint = false;
            // LIVEQA-7: the first-run "Press Esc for the Menu" hint too —
            // any control input means the player is playing, not reading
            // chrome (previously only opening the Esc overlay retired it).
            if config.first_run_help {
                config.first_run_help = false;
                if let Err(e) = config.save() {
                    eprintln!("warning: settings: {e}");
                }
            }
        }
        // Machine-readable playtest probe (tests/playtest.rs): every routed
        // event reports the focus vessel's attitude + throttle after routing.
        probe_line(scene, *frame_no + 1, &format!("evt={ev:?}"));
    }

    fn route_key(&mut self, action: controls::KeyAction, pressed: bool) {
        self.route_event(if pressed {
            CEvent::Key(action)
        } else {
            CEvent::KeyRelease(action)
        });
    }

    /// Feed every `--input-script` event whose frame has arrived (the frame
    /// about to be drawn is `frame_no + 1`) through `route_key`.
    fn pump_script(&mut self) {
        let frame = self.frame_no + 1;
        while self.script.front().is_some_and(|(f, _, _)| *f <= frame) {
            let (_, action, pressed) = self.script.pop_front().expect("just checked");
            self.route_key(action, pressed);
        }
    }

    /// Execute a controls command against the scene (+ quit flag).
    /// `camera_speed` is the T36 settings multiplier.
    fn run_command(
        scene: &mut Scene,
        cmd: controls::Command,
        save_dir: Option<&std::path::Path>,
        camera_speed: f64,
    ) {
        match cmd {
            controls::Command::Camera(ev) => {
                if scene.controls.mode == controls::Mode::Pilot {
                    // Pilot: only the distance ops survive (wheel + Q/E drive
                    // the chase distance). Orbit keys and mouse drag belong
                    // to Look mode — drag is DISABLED in Pilot (the simplest
                    // choice that reads well: no fight with the fixed chase
                    // offset, no re-settle logic).
                    let steps = match &ev {
                        camera::InputEvent::Scroll(a) => Some(*a * camera_speed),
                        camera::InputEvent::KeyPress(camera::Key::ZoomIn) => Some(camera_speed),
                        camera::InputEvent::KeyPress(camera::Key::ZoomOut) => Some(-camera_speed),
                        _ => None,
                    };
                    if let Some(a) = steps {
                        scene.chase_dist = (scene.chase_dist * (-a * camera::SCROLL_GAIN).exp())
                            .clamp(camera::CHASE_MIN, camera::CHASE_MAX);
                    }
                } else {
                    match &ev {
                        camera::InputEvent::KeyPress(_) => {
                            camera::scale_key_impulse(&mut scene.camera, &ev, camera_speed)
                        }
                        _ => scene.camera.apply(&camera::scale_event(&ev, camera_speed)),
                    }
                }
            }
            controls::Command::SetAttitude(m) => {
                let idx = scene.focus_idx.and_then(|i| {
                    scene
                        .hud
                        .summary
                        .vessels
                        .get(i)
                        .and_then(|n| scene.sims.iter().position(|(s, _)| s == n))
                });
                if let Some(i) = idx {
                    scene.sims[i].1.attitude = Some(match m {
                        Attitude::Prograde => physics::AttitudeMode::Prograde,
                        Attitude::Retrograde => physics::AttitudeMode::Retrograde,
                        // H latches the current attitude (agc "hold" rule)
                        Attitude::Hold => physics::AttitudeMode::Hold(scene.sims[i].1.att()),
                    });
                }
            }
            controls::Command::Focus => {
                if let Some(i) = controls::next_focus(
                    &scene.hud.summary.vessels,
                    scene.focus_idx.or(scene
                        .hud
                        .summary
                        .focus
                        .as_ref()
                        .and_then(|f| scene.hud.summary.vessels.iter().position(|v| v == f))),
                ) {
                    scene.focus_idx = Some(i);
                    let name = scene.hud.summary.vessels[i].clone();
                    scene.hud.focused = Some(name.clone());
                    // Issue #18: swap only the target — orbit state (mode,
                    // yaw/pitch/zoom/velocity) must persist through the cycle.
                    scene.camera.retarget(CameraTarget::Vessel(name));
                    // Chase cam re-snaps onto the new focus vessel.
                    scene.chase = None;
                }
            }
            controls::Command::ApCycle | controls::Command::BrakeToggle => {
                let idx = scene.focus_idx.and_then(|i| {
                    scene
                        .hud
                        .summary
                        .vessels
                        .get(i)
                        .and_then(|n| scene.sims.iter().position(|(s, _)| s == n))
                });
                if let Some(i) = idx {
                    match cmd {
                        controls::Command::ApCycle => {
                            physics::autopilot::cycle_ap(&mut scene.sims[i].1)
                        }
                        _ => scene.sims[i].1.parking_brake = !scene.sims[i].1.parking_brake,
                    }
                }
            }
            controls::Command::Save => {
                let focus = scene.hud.focused.clone();
                // A1 (AUDIT_TODOS): capture each addon vessel's DLL state
                // (clbkSaveState through the shim capture stream) and write
                // it into the save as a versioned one-line ADDON_STATE
                // record; spawn_addon_vessels feeds it back on reload.
                let addon_blobs: Vec<(String, String)> = scene
                    .addon_vessels
                    .iter()
                    .filter_map(|(n, v)| {
                        v.save_state()
                            .map(|b| (n.clone(), physics::persist::encode_addon_block(&b)))
                    })
                    .collect();
                let addon_state: Vec<(&str, &str)> = addon_blobs
                    .iter()
                    .map(|(n, p)| (n.as_str(), p.as_str()))
                    .collect();
                match save_scenario(
                    &scene.scenario,
                    &scene.scenario_path,
                    &scene.sims,
                    scene.mjd,
                    focus.as_deref(),
                    save_dir,
                    &addon_state,
                ) {
                    Ok(p) => println!("saved scenario: {}", p.display()),
                    Err(e) => eprintln!("error: save: {e}"),
                }
            }
            controls::Command::DockDebug => scene.debug_dock = !scene.debug_dock,
            // Issue #38: O — scene-local chrome toggle (like DockDebug);
            // the panel itself is painted in the egui pass.
            controls::Command::TimePanel => scene.time_panel_open = !scene.time_panel_open,
            // T48 (issue #8): L — classic vocabulary state line on the
            // existing notice slot (persists until the next event).
            controls::Command::Lights => {
                scene.lights_on = !scene.lights_on;
                scene.hud.notice = Some(format!(
                    "LIGHTS {}",
                    if scene.lights_on { "ON" } else { "OFF" }
                ));
            }
            controls::Command::Undock => {
                if let Some(i) = focus_sim_index(scene) {
                    let name = scene.sims[i].0.clone();
                    if scene.sims[i].1.is_docked() {
                        scene.sims[i].1.undock();
                        scene.hud.notice = Some(format!("DOCK {name} undocked (U)"));
                        scene.last_dock_reject = None;
                    } else {
                        scene.hud.notice = Some(format!("DOCK {name} is not docked"));
                    }
                }
            }
            controls::Command::ModeChanged(_) => {
                scene.chase = None;
                // F6: the release of a held Look key routes through Pilot
                // classify (Pilot attitude) and never reaches the camera —
                // drop the levels on mode switch so they can't stick.
                scene.camera.level_yaw = 0.0;
                scene.camera.level_pitch = 0.0;
            }
            controls::Command::Quit | controls::Command::None => (),
            // T45: pad axis levels and the Start-menu transition are owned
            // by `App::apply_pad_command` / `on_device_event` — they never
            // reach the scene-level command executor.
            controls::Command::PadAxis { .. } | controls::Command::PadMenu => (),
        }
    }

    #[allow(deprecated)] // stable Area ids across frames: Id::unique would churn egui memory
    fn draw_frame(&mut self) {
        // `--input-script` playtest events fire before this frame steps.
        self.pump_script();
        // Physical-response playtests (tests/playtest.rs): with `--frames`
        // every frame reports the focus-vessel probe — gating on a
        // non-empty script stopped probing once the last event fired, so
        // post-script Δv/rotation windows had no rows.
        if self.args.frames.is_some() {
            if let Some(scene) = self.scene.as_ref() {
                probe_line(scene, self.frame_no + 1, "tick");
            }
        }
        // One destructuring let: disjoint &mut fields, so the renderer,
        // scene, egui state and painter can be used side by side.
        let Self {
            args,
            config,
            ui,
            entries,
            selected,
            filter,
            addons,
            modules_sel,
            tab,
            expanded,
            monitors,
            renderer,
            scene,
            window,
            egui_state,
            egui_ctx,
            painter,
            capture_painter,
            frame_no,
            frame_ms,
            last,
            exit,
            pads,
            pad_rcs,
            pad_throttle,
            ..
        } = self;
        let (Some(renderer), Some(window)) = (renderer.as_mut(), window.clone()) else {
            return;
        };
        let now = Instant::now();
        let dt = last
            .map(|t| now.duration_since(t).as_secs_f64())
            .unwrap_or(1.0 / 60.0);
        *last = Some(now);
        let _pf = physics::prof::begin(0);
        let size = window.inner_size();
        let (w, h) = (size.width, size.height);
        if w == 0 || h == 0 {
            return; // minimised
        }

        // --- sim step + scene items (only while a scene is underneath) ---
        // NOTE: `items` (DrawItem<'a>) borrows the scene for its lifetime, so
        // ALL scene reads (HUD text too) happen inside this one block.
        // The sky pass textures borrow the same way -> owned here, filled in
        // the scene block, alive until `draw_items_on_surface` below. (The
        // `None` init only extends the borrow scope; it is never read.)
        #[allow(unused_assignments)]
        let mut atmo: Option<renderer::sky::Atmosphere> = None;
        let mut items = Vec::new();
        let mut frame_view: Option<renderer::RenderView> = None;
        let mut lines: Vec<String> = Vec::new();
        let mut mfd: Vec<String> = Vec::new();
        // Issue #38: time panel snapshot (painted by the egui pass below).
        let mut tp = menu::TimePanelSnap::default();
        if let Some(scene) = scene.as_mut().filter(|_| ui.in_sim()) {
            let _psb = physics::prof::begin(2);
            scene.camera.update(dt.min(0.25));
            scene.hud.frame(dt);
            // Time-warp: step every vessel sim dt*warp (10 s RK4 substeps)
            // and advance the scene MJD with it — warp moves the whole
            // solar system.
            let dt_sim = dt.min(0.25) * scene.controls.warp;
            // T45 (issue #1): gamepad throttle axis ramps the throttle
            // (`PAD_THROTTLE_RATE` at full deflection, dt of REAL time),
            // and the latched roll/pitch/yaw levels drive the focus
            // vessel's RCS bits (`RcsInput::from_levels` engages a
            // thruster for any nonzero level; the deadzone already zeroed
            // the near-centre band).
            if *pad_throttle != 0.0 {
                // dt.min(0.25) like every other per-frame consumer: after a
                // hitch/OS-sleep a full-deflection axis used to slam the
                // throttle to 1.0 in one frame.
                scene.controls.throttle =
                    (*pad_throttle * controls::PAD_THROTTLE_RATE * dt.min(0.25)
                        + scene.controls.throttle)
                        .clamp(0.0, 1.0);
            }
            // World-drift fix, launch half: opening the throttle means the
            // pilot wants to move — disengage the seed-time parking brake
            // (upstream: throttle on wheels overcomes ground hold). Once
            // released it stays released, so closing the throttle mid-roll
            // does not re-pin the hull.
            if scene.controls.throttle > 0.0 {
                if let Some(i) = focus_sim_index(scene) {
                    scene.sims[i].1.parking_brake = false;
                }
            }
            // Latch -> RCS bits every frame (pad sticks AND Pilot keyboard,
            // both via `pad_rcs`). Unconditional: releasing a key/stick must
            // zero the bits (the old !=0 guard latched the last deflection
            // forever once thrusters engaged).
            let pad_levels = *pad_rcs;
            if let Some(i) = focus_sim_index(scene) {
                scene.sims[i].1.rcs_input = physics::RcsInput::from_levels(obcore::Vec3::new(
                    pad_levels[1],
                    pad_levels[2],
                    pad_levels[0],
                ));
            }
            // T80: throttle sync + RK4 substeps + docked re-derivation
            // moved verbatim into `step_addon_sims`, which additionally
            // pumps clbkPreStep/clbkPostStep and adopts addon caps for
            // addon-backed vessels (empty addon vecs = the old sequence).
            let focus_name = focus_sim_index(scene)
                .and_then(|i| scene.sims.get(i))
                .map(|(n, _)| n.clone());
            let throttle = scene.controls.throttle;
            {
                let _psa = physics::prof::begin(1);
                step_addon_sims(
                    &mut scene.sims,
                    &mut scene.addon_vessels,
                    &mut scene.addon_nominal,
                    addons,
                    focus_name.as_deref(),
                    throttle,
                    dt_sim,
                    scene.mjd.0,
                );
            }
            // T57 (issue #13): animated groups tick off sim time ONLY —
            // stepped right where docked children were just re-derived, so
            // a docked vessel's blink advances on exactly the same clock as
            // an undocked one (`AnimHost::step` has no dock-state input;
            // upstream 227 froze clbkAnimate for attached vessels).
            {
                let _panim = physics::prof::begin(11);
                scene.anim.step(dt_sim);
                scene.anim.apply(renderer, &mut scene.models);
            }
            // T44 (issue #5): collider-free capture scan, focus-anchored
            // (upstream scans one vessel per frame, Vessel.cpp:7171-7210).
            // On Capture the focus vessel enters the SAME T30 dock_to
            // rigid path — no second rigidity mechanism.
            if let Some(f) = focus_sim_index(scene) {
                match physics::scan_dock_capture(&mut scene.sims, f) {
                    Some(physics::DockEvent::Captured { child, parent }) => {
                        scene.hud.notice = Some(format!("DOCK {child} captured {parent}"));
                        scene.last_dock_reject = None;
                    }
                    Some(physics::DockEvent::Rejected {
                        child,
                        parent,
                        reason,
                    }) => {
                        // one-shot: repaint only when pair/reason changes
                        let now = (child.clone(), parent.clone(), reason);
                        if scene.last_dock_reject.as_ref() != Some(&now) {
                            scene.hud.notice =
                                Some(format!("DOCK {child}->{parent} reject: {reason:?}"));
                            scene.last_dock_reject = Some(now);
                        }
                    }
                    None => (),
                }
            }
            scene.mjd = obcore::Mjd(scene.mjd.0 + dt_sim / 86400.0);
            // HUD telemetry from the stepped focus sim (bridge-seeded states).
            scene.hud.warp = scene.controls.warp;
            let focus_name = scene
                .focus_idx
                .and_then(|i| scene.hud.summary.vessels.get(i).cloned())
                .or_else(|| scene.hud.summary.focus.clone());
            scene.hud.focused = focus_name.clone();
            let sim = focus_name
                .as_deref()
                .and_then(|n| scene.sims.iter().find(|(s, _)| s == n))
                .map(|(_, s)| s);
            scene.hud.alt_km = sim.map(|s| (s.state.distance() - s.primary.radius) / 1.0e3);
            // LIVEQA-5: surface-relative vel + inertial secondary while the
            // focus sim sits at surface altitude (see `hud_speed_km_s`).
            let hud_vel = sim.map(hud_speed_km_s);
            let landed_hud = hud_vel.as_ref().is_some_and(|(_, i)| i.is_some());
            scene.hud.speed_km_s = hud_vel.as_ref().map(|(v, _)| *v);
            scene.hud.ins_km_s = hud_vel.and_then(|(_, i)| i);
            // Live flight readout (issue: 'T does nothing' was invisible —
            // the T20 throttle-% line existed but nothing ever filled it).
            scene.hud.flight = sim.map(|s| hud::FlightReadout {
                alt_m: s.state.distance() - s.primary.radius,
                vel_ms: s.state.speed(),
                throttle_pct: scene.controls.throttle * 100.0,
                mode: if scene.controls.mode == controls::Mode::Pilot {
                    "PILOT".into()
                } else {
                    "LOOK".into()
                },
                warp_dt: dt_sim,
                mjd: scene.mjd.0,
            });
            // PILOT-only attitude numbers (chase cam hides hull rotation).
            scene.hud.att_deg = if scene.controls.mode == controls::Mode::Pilot {
                sim.map(|s| local_pitch_heading(s))
            } else {
                None
            };
            // T45: active-pad tag ("PAD 1"), omitted when no pad is up.
            scene.hud.pad = pads.active_label().map(str::to_string);
            scene.hud.pilot = scene.controls.mode == controls::Mode::Pilot;
            // T43: AP readout (`None` = AP off -> line omitted).
            scene.hud.ap = sim.and_then(|s| s.ap.hud_label());
            // T25 orbit readout: mu/radius come off the sim's Primary (the
            // bridge seeded it from the planetary registry — no extra sol()
            // lookup needed). Unbound/radial states keep the last None.
            // LIVEQA-5: a landed craft's elements are junk telemetry (an
            // ellipse burying periapsis inside the planet) — suppressed
            // while landed, like Orbiter does.
            scene.hud.orbit = if landed_hud {
                None
            } else {
                sim.and_then(|s| {
                    physics::orbital::kepler_elements(
                        s.state.pos,
                        s.state.vel,
                        s.primary.mu,
                        s.primary.radius,
                    )
                })
            };
            // LIVE sim state is the single source for the drawn hulls AND
            // the camera (they must move together — the frozen-pad bug was
            // exactly this split: HUD telemetry read the sim while
            // `resolve_target_pos`/`scenario_items` re-derived the bridge
            // snapshot, so the pad never left frame no matter how far the
            // sim flew). Every stepped sim drives its vessel; the camera
            // follows the focus sim through the SAME live path.
            let live_draw: Vec<(String, obcore::BodyState)> = scene
                .sims
                .iter()
                .map(|(n, s)| (n.clone(), s.state))
                .collect();
            let focus_live = live_draw
                .iter()
                .find(|(n, _)| focus_name.as_deref() == Some(n.as_str()))
                .map(|(_, st)| *st);
            let target_pos = camera::live_target_pos(
                &scene.eph,
                &scene.mjd,
                &scene.scenario,
                &scene.camera.target,
                match (&focus_name, &focus_live) {
                    (Some(n), Some(st)) => Some((n.as_str(), st)),
                    _ => None,
                },
            )
            // F6 (renderer audit): a failed target lookup parked the camera
            // at the SUN's centre for that frame (planet "exploded" to full
            // screen). Keep the previous frame's target instead.
            .unwrap_or(scene.last_target_pos.unwrap_or(obcore::Vec3::ZERO));
            scene.last_target_pos = Some(target_pos);
            lines = scene.hud.lines();
            mfd = scene.hud.mfd_lines();
            tp = menu::time_panel_snap(
                scene.time_panel_open,
                scene.start_mjd.0,
                scene.mjd.0,
                scene.controls.warp,
            );
            let mut view = if scene.controls.mode == controls::Mode::Pilot {
                pilot_view(scene, dt.min(0.25), target_pos, focus_live)
                    .unwrap_or_else(|| scene.camera.render_view(target_pos))
            } else {
                scene.chase = None;
                scene.camera.render_view(target_pos)
            };
            // F1 (renderer audit): never let the eye sit inside a body.
            // F2 (windowed audit): refit scale/near/far to the raised eye —
            // flight_view/pilot_view sized them from the pre-raise distance.
            camera::raise_view(&scene.eph, &scene.mjd, &mut view);
            if std::env::var("ORBITER_DEBUG_DRAW").is_ok() {
                eprintln!(
                    "[cam] view eye={:?} target={:?} up={:?} scale={:?} dt={:.2}",
                    view.eye, view.target, view.up, view.scale, dt,
                );
            }
            items = renderer::scenario_items_live(
                &scene.scene,
                &scene.models,
                &scene.eph,
                &scene.mjd,
                &scene.scenario,
                &view,
                h.max(1),
                // Pilot chase clamps at CHASE_MAX (5 km), where a 17 m hull
                // projects ~2 px and the ship visually vanishes at full
                // zoom-out (LIVEQA-2). Floor hulls with the existing
                // locator_scale convention (min_px 2.0 -> ~4 px speck); it
                // floors at 1.0 so true scale holds whenever it projects
                // larger. Free orbit views keep true scale (planet overviews).
                (scene.controls.mode == controls::Mode::Pilot).then_some(2.0),
                &live_draw,
            );
            // T42: KSC launch complex — Earth-anchored points, always valid
            // to draw (they ride the planet like landed vessels do).
            let placed = renderer::ksc_scenery(&scene.eph, &scene.mjd);
            items.extend(renderer::scenery_items(&scene.scenery, &placed, &view));
            // Atmosphere v0 (crates/renderer/src/sky.rs): day-blue gradient
            // dome + sun disc on the EXISTENT blend pipeline, just inside the
            // starfield dome; night/altitude-gated to alpha 0 (stars show).
            atmo = renderer::sky::Atmosphere::new(renderer, &scene.eph, &scene.mjd, &view);
            if let Some(a) = atmo.as_ref() {
                items.extend(a.items(scene.scene.gpu_sphere(), &view));
            }
            // T48 (issue #8): light emitters on the EXISTING blend pipeline
            // (DrawItem.transparent, pinned translucency policy). Scene
            // emitters (KSC floods/beacon) always draw in v0; vessel
            // exterior lights only with L on. Never distance/size culled
            // (renderer::emitters docs); depth-tested normally, so a planet
            // in front still occludes.
            if scene.light_meshes.is_none() {
                scene.light_meshes = Some(DebugDockMeshes {
                    node: renderer.upload_mesh(&renderer::uv_sphere(8, 12)),
                    axis: renderer
                        .upload_mesh(&renderer::dockdebug::cone_mesh(2f64.to_radians(), 10)),
                    cone: renderer
                        .upload_mesh(&renderer::dockdebug::cone_mesh(20f64.to_radians(), 12)),
                });
            }
            if let Some(lm) = scene.light_meshes.as_ref() {
                let em = renderer::emitters::EmitterMeshes {
                    sphere: &lm.node,
                    cone: &lm.cone,
                };
                let placed_em = renderer::emitters::ksc_emitters(&scene.eph, &scene.mjd);
                items.extend(renderer::emitters::emitter_items(&em, &placed_em, &view));
                if scene.lights_on {
                    let fb = physics::bridge::focus_body(&scene.scenario);
                    for (nm, sim) in scene.sims.iter() {
                        let Some(v) = scene.scenario.vessels.iter().find(|x| &x.name == nm) else {
                            continue;
                        };
                        // Bare-name classname defaults to the vessel name
                        // (upstream Vessel.cpp:89, repo rule).
                        let class = v.class_name.as_deref().unwrap_or(&v.name);
                        if renderer::emitters::mounts_for_class(class).is_empty() {
                            continue;
                        }
                        let base = physics::bridge::primary_body(v, fb.as_deref());
                        let Some(wpos) = renderer::vessel_ecliptic_pos(
                            &scene.eph,
                            &scene.mjd,
                            base,
                            &sim.state.pos,
                        ) else {
                            continue;
                        };
                        let obliq = scene.eph.body(base).map(|b| b.obliquity).unwrap_or(0.0);
                        let rot = obcore::Mat3::rotation_x(obliq) * sim.att().to_mat3();
                        items.extend(renderer::emitters::vessel_light_items(
                            &lm.node, class, rot, wpos, true, &view,
                        ));
                    }
                }
            }
            // Engine exhaust plumes (user report: rockets fired with no
            // effect). One throttle-scaled cone per main engine per vessel,
            // on the SAME blend pipeline; independent of lights_on. Empty
            // builder at throttle ~0 -> burn-off frame identical to pre-
            // plume frames (golden-safe, T48 rule).
            if scene.sims.iter().any(|(_, s)| s.throttle > 0.01) {
                if scene.plume_mesh.is_none() {
                    scene.plume_mesh =
                        Some(renderer.upload_mesh(&renderer::emitters::plume_mesh()));
                }
            }
            if let Some(pm) = scene.plume_mesh.as_ref() {
                let fb = physics::bridge::focus_body(&scene.scenario);
                for (nm, sim) in scene.sims.iter() {
                    // A cut engine (thrust_n zeroed, sim throttle stale at
                    // its last value) must not draw a full-length flame: at
                    // the chase max clamp that flame painted over the hull
                    // and read as a ballooned vessel (LIVEQA-2).
                    if sim.throttle <= 0.01 || sim.config.thrust_n <= 0.0 {
                        continue;
                    }
                    let Some(v) = scene.scenario.vessels.iter().find(|x| &x.name == nm) else {
                        continue;
                    };
                    let class = v.class_name.as_deref().unwrap_or(&v.name);
                    let base = physics::bridge::primary_body(v, fb.as_deref());
                    let Some(wpos) =
                        renderer::vessel_ecliptic_pos(&scene.eph, &scene.mjd, base, &sim.state.pos)
                    else {
                        continue;
                    };
                    let obliq = scene.eph.body(base).map(|b| b.obliquity).unwrap_or(0.0);
                    let rot = obcore::Mat3::rotation_x(obliq) * sim.att().to_mat3();
                    items.extend(renderer::emitters::plume_items(
                        pm,
                        class,
                        sim.throttle,
                        Some(sim.config.engine_dir),
                        rot,
                        wpos,
                        &view,
                    ));
                }
            }
            // T44 (issue #5, K): docking debug draw — hardpoint node,
            // axis pointer and capture cone per undocked port. The
            // collider-free analogue of upstream PR 743's collider debug
            // visuals: it draws the geometry the capture gate actually
            // evaluates (`physics::dockcap::capture_check`).
            if scene.debug_dock {
                if scene.debug_meshes.is_none() {
                    scene.debug_meshes = Some(DebugDockMeshes {
                        node: renderer.upload_mesh(&renderer::uv_sphere(8, 12)),
                        axis: renderer
                            .upload_mesh(&renderer::dockdebug::cone_mesh(2f64.to_radians(), 10)),
                        cone: renderer.upload_mesh(&renderer::dockdebug::cone_mesh(
                            physics::HardpointGeom::default().cone_half_angle,
                            16,
                        )),
                    });
                }
                let geom = physics::HardpointGeom::default();
                let fb = physics::bridge::focus_body(&scene.scenario);
                let mut ports: Vec<renderer::dockdebug::DockPortDebug> = Vec::new();
                for (nm, sim) in scene.sims.iter() {
                    if sim.is_docked() || sim.hardpoints.is_empty() {
                        continue;
                    }
                    let Some(v) = scene.scenario.vessels.iter().find(|x| &x.name == nm) else {
                        continue;
                    };
                    let base = physics::bridge::primary_body(v, fb.as_deref());
                    let Some(wpos) =
                        renderer::vessel_ecliptic_pos(&scene.eph, &scene.mjd, base, &sim.state.pos)
                    else {
                        continue;
                    };
                    let obliq = scene.eph.body(base).map(|b| b.obliquity).unwrap_or(0.0);
                    let rot = obcore::Mat3::rotation_x(obliq) * sim.att().to_mat3();
                    let w = physics::WorldHardpoint::from_body(rot, wpos, &sim.hardpoints[0]);
                    ports.push(renderer::dockdebug::DockPortDebug {
                        pos: w.pos,
                        rot,
                        dir: w.dir,
                        capture_radius: geom.capture_radius,
                        cone_half_angle: geom.cone_half_angle,
                    });
                }
                if let Some(m) = &scene.debug_meshes {
                    items.extend(renderer::dockdebug::dock_debug_items(
                        &m.node,
                        &m.axis,
                        &m.cone,
                        &ports,
                        &view,
                        h.max(1),
                    ));
                }
            }
            frame_view = Some(view);
        }

        renderer.resize_surface(w, h);
        let _pp = physics::prof::begin(3);
        // T22 fix: the solar-system items live in scaled space (1/distance);
        // the camera must go through apply_view (same as `shot`/headless),
        // not raw-metre set_camera_full — the latter framed empty space and
        // the window scene rendered black behind the HUD.
        if let Some(view) = frame_view.as_ref() {
            renderer::apply_view(renderer, view);
        }
        let Some(mut frame) = (match renderer.begin_surface_frame() {
            Ok(f) => f,
            Err(e) => {
                eprintln!("error: {e}");
                *exit = true;
                return;
            }
        }) else {
            window.request_redraw();
            return;
        };
        renderer.draw_items_on_surface(&mut frame, &items, [0.0, 0.0, 0.0, 1.0]);

        // egui pass: HUD / main menu / overlays -> tessellate -> paint.
        let mut hud_stats = (0usize, 0usize);
        let mut hud_frame: Option<(Vec<egui::ClippedPrimitive>, f32)> = None;
        let mut acts: Vec<UiAction> = Vec::new();
        if let (Some(egui_state), Some(painter)) = (egui_state.as_mut(), painter.as_mut()) {
            let raw = egui_state.take_egui_input(&window);
            let ui_state = *ui;
            let config_before = config.clone();
            // Slice 3 Launchpad pre-pass: Resume target (only while the
            // file still exists), the drop-hint dir, the addon dir for
            // Modules rows, and the gamepad status line.
            let resume = config.last_scenario.clone().filter(|p| p.is_file());
            let scen_root = crate::paths::exe_dir()
                .map(|b| b.join("Scenarios"))
                .unwrap_or_else(repo_scenarios_dir);
            let drop_dirs = scen_root.display().to_string();
            let addon_dir = orbitersdk_shim::registry::default_addon_dir();
            let pad_names: Vec<&str> = pads.pads().collect();
            let pads_txt = if pad_names.is_empty() {
                ui_text::NO_PAD_DETECTED.to_string()
            } else {
                ui_text::PADS_LINE.replace("{}", &pad_names.join(", "))
            };
            // Diagnostics tab flags itself with errors+warnings (live).
            let (log_err, log_warn) = crate::applog::counts();
            let diag_label = menu::tab_label(ui_text::TAB_DIAGNOSTICS, log_err, log_warn);
            let mut out = egui_ctx.run_ui(raw, |root| {
                // T36: HUD strip + MFD only in sim states and only when the
                // setting says so (menu/overlays are independent of it).
                if ui_state.in_sim() && config.show_hud {
                    egui::Panel::top("orbiter-hud").show(root, |ui| {
                        // LIVEQA-6: wrapped flow, not a single horizontal
                        // row — the row exceeded any window width and the
                        // trailing cells (mjd … KEY_HELP) clipped off the
                        // right edge. Wrapped rows keep every cell inside.
                        ui.horizontal_wrapped(|ui| {
                            for line in &lines {
                                ui.label(line);
                                ui.separator();
                            }
                            // Regression guard for LIVEQA-6 (pinned by
                            // tests/hud_readout.rs): a wrapped row can never
                            // place content past the panel edge; if someone
                            // reverts to the plain horizontal row, content
                            // runs off-screen and this names it.
                            if ui.cursor().min.x >= ui.max_rect().max.x {
                                eprintln!(
                                    "hudbar-overflow: content x {:.0} >= panel x {:.0}",
                                    ui.cursor().min.x,
                                    ui.max_rect().max.x
                                );
                            }
                        });
                    });
                    // T25 MFD v0: ~360x200 element block, bottom-left.
                    egui::Area::new(egui::Id::new("orbiter-mfd"))
                        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(10.0, -10.0))
                        .default_size([360.0, 200.0])
                        .show(root, |ui| {
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                for line in &mfd {
                                    ui.label(line);
                                }
                            });
                        });
                }
                // Issue #38: Orbiter-style time modulation panel (O), only
                // while actually flying — the Sim overlays swallow keys, so
                // the panel closes itself by staying unpainted there.
                if ui_state == UiState::Sim && tp.open {
                    egui::Area::new(egui::Id::new("orbiter-time-panel"))
                        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-10.0, 60.0))
                        .show(root, |ui| {
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.strong(ui_text::TIME_PANEL_HEADER);
                                ui.label(
                                    controls::warp_state_label(tp.warp)
                                        .unwrap_or_else(|| format!("TIME {}", controls::preset_label(tp.warp))),
                                );
                                ui.label(format!(
                                    "{} {} | {} {}",
                                    ui_text::TIME_MJD_LABEL,
                                    tp.mjd_utc,
                                    ui_text::TIME_MET_LABEL,
                                    tp.met
                                ));
                                if ui
                                    .selectable_label(tp.warp == 0.0, ui_text::TIME_PAUSE_BUTTON)
                                    .clicked()
                                {
                                    acts.push(UiAction::TogglePauseTime);
                                }
                                egui::ScrollArea::vertical()
                                    .id_salt("orbiter-time-scroll")
                                    .max_height(panel_fit(ui, 220.0))
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        for p in controls::WARP_PRESETS {
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .selectable_label(tp.warp == *p, controls::preset_label(*p))
                                                    .clicked()
                                                {
                                                    acts.push(UiAction::SetWarp(*p));
                                                }
                                                let rev = format!("-{}", controls::preset_label(*p));
                                                if ui
                                                    .selectable_label(tp.warp == -*p, rev.as_str())
                                                    .clicked()
                                                {
                                                    acts.push(UiAction::SetWarp(-*p));
                                                }
                                            });
                                        }
                                    });
                                ui.label(
                                    egui::RichText::new(ui_text::TIME_PANEL_HINT)
                                        .weak()
                                        .small(),
                                );
                            });
                        });
                }
                match ui_state {
                    UiState::Menu => {
                        // Issue #35 slice 3: unified Launchpad — one
                        // centered panel with Missions | Settings | Modules
                        // tabs; keyboard Tab cycles, arrows + Enter drive
                        // the focused list (see on_window_event routing).
                        egui::Area::new(egui::Id::new("orbiter-menu"))
                            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                            .show(root, |ui| {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(ui_text::LAUNCHPAD_HEADER)
                                            .strong()
                                            .size(22.0)
                                            .color(ACCENT),
                                    );
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        for (t, label) in menu::TABS.iter().zip([
                                            ui_text::TAB_MISSIONS,
                                            ui_text::SETTINGS_BUTTON,
                                            ui_text::MODULES_BUTTON,
                                            diag_label.as_str(),
                                        ]) {
                                            if ui.selectable_label(*tab == *t, label).clicked() {
                                                acts.push(UiAction::SelectTab(*t));
                                            }
                                        }
                                    });
                                    ui.separator();
                                    match *tab {
                                        menu::Tab::Missions => {
                                            ui.horizontal(|ui| {
                                                ui.label(ui_text::FILTER_LABEL);
                                                ui.add_sized(
                                                    [340.0, 20.0],
                                                    egui::TextEdit::singleline(filter)
                                                        .hint_text(ui_text::FILTER_HINT),
                                                );
                                            });
                                            let rows = menu::mission_rows(
                                                entries,
                                                filter,
                                                expanded,
                                                resume.clone(),
                                            );
                                            // Issue #37: a filter that matches
                                            // nothing said nothing — flag it
                                            // (the pinned Resume row does not
                                            // count as a match).
                                            let no_match = !filter.trim().is_empty()
                                                && rows.iter().all(|r| {
                                                    matches!(r, menu::MissionRow::Resume(_))
                                                });
                                            egui::ScrollArea::vertical()
                                                .max_height(panel_fit(ui, 300.0))
                                                .show(ui, |ui| {
                                                    if entries.is_empty() {
                                                        ui.label(ui_text::NO_SCENARIOS);
                                                        ui.weak(
                                                            ui_text::SCENARIOS_DROP_HINT
                                                                .replace("{}", &drop_dirs),
                                                        );
                                                    } else if no_match {
                                                        ui.label(ui_text::NO_FILTER_MATCH);
                                                    }
                                                    for (i, r) in rows.iter().enumerate() {
                                                        match r {
                                                            menu::MissionRow::Resume(p) => {
                                                                let resp = ui.selectable_label(
                                                                    *selected == Some(i),
                                                                    egui::RichText::new(
                                                                        ui_text::RESUME_LAST_BUTTON,
                                                                    )
                                                                    .strong()
                                                                    .color(ACCENT),
                                                                );
                                                                if resp.hovered() {
                                                                    *selected = Some(i);
                                                                }
                                                                if resp.clicked() {
                                                                    acts.push(UiAction::Load(
                                                                        p.clone(),
                                                                    ));
                                                                }
                                                                // Issue #35: the raw absolute
                                                                // path was unreadable here —
                                                                // show title + Scenarios-relative
                                                                // dir, full path on hover only.
                                                                ui.weak(
                                                                    egui::RichText::new(
                                                                        menu::resume_display(
                                                                            &scen_root, p,
                                                                        ),
                                                                    )
                                                                    .small(),
                                                                );
                                                                resp.on_hover_text(
                                                                    p.display().to_string(),
                                                                );
                                                            }
                                                            menu::MissionRow::Dir {
                                                                path,
                                                                depth,
                                                                count,
                                                                expanded: exp,
                                                            } => {
                                                                let mark =
                                                                    if *exp { "v " } else { "> " };
                                                                let label = path
                                                                    .file_name()
                                                                    .map(|s| {
                                                                        s.to_string_lossy()
                                                            .into_owned()
                                                                    })
                                                                    .unwrap_or_else(|| {
                                                                        path.display().to_string()
                                                                    });
                                                                let ind =
                                                                    "    ".repeat(*depth);
                                                                let resp = ui.selectable_label(
                                                                    *selected == Some(i),
                                                                    format!(
                                                                        "{ind}{mark}{label} ({count})"
                                                                    ),
                                                                );
                                                                if resp.hovered() {
                                                                    *selected = Some(i);
                                                                }
                                                                if resp.clicked() {
                                                                    acts.push(UiAction::ToggleDir(
                                                                        path.clone(),
                                                                    ));
                                                                }
                                                            }
                                                            menu::MissionRow::Scenario {
                                                                entry,
                                                                depth,
                                                            } => {
                                                                let e = &entries[*entry];
                                                                // Tree rows drop the folder
                                                                // prefix (already in the tree).
                                                                let name = if *depth > 0 {
                                                                    e.path.file_stem().map(|s| {
                                                                        s.to_string_lossy()
                                                                            .into_owned()
                                                                    }).unwrap_or_else(|| e.name.clone())
                                                                } else {
                                                                    e.name.clone()
                                                                };
                                                                let ind =
                                                                    "    ".repeat(*depth);
                                                                ui.horizontal(|ui| {
                                                                    let resp = ui.selectable_label(
                                                                        *selected == Some(i),
                                                                        format!("{ind}{name}"),
                                                                    );
                                                                    if resp.hovered() {
                                                                        *selected = Some(i);
                                                                    }
                                                                    if resp.clicked() {
                                                                        acts.push(UiAction::Load(
                                                                            e.path.clone(),
                                                                        ));
                                                                    }
                                                                    ui.weak(e.date.as_str());
                                                                });
                                                                if !e.description.is_empty() {
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            e.description
                                                                                .as_str(),
                                                                        )
                                                                        .weak()
                                                                        .small(),
                                                                    );
                                                                }
                                                            }
                                                        }
                                                    }
                                                });
                                            ui.separator();
                                            ui.horizontal(|ui| {
                                                let run = selected
                                                    .and_then(|i| rows.get(i))
                                                    .and_then(|r| {
                                                        match menu::activate_row(r, entries) {
                                                            Some(menu::LaunchAction::Load(p)) => {
                                                                Some(p)
                                                            }
                                                            _ => None,
                                                        }
                                                    });
                                                if ui
                                                    .add_enabled(
                                                        run.is_some(),
                                                        egui::Button::new(ui_text::RUN_BUTTON),
                                                    )
                                                    .clicked()
                                                {
                                                    if let Some(p) = run {
                                                        acts.push(UiAction::Load(p));
                                                    }
                                                }
                                                if ui.button(ui_text::QUIT_BUTTON).clicked() {
                                                    acts.push(UiAction::Quit);
                                                }
                                                ui.label(
                                                    egui::RichText::new(ui_text::MENU_KEY_HINTS)
                                                        .weak()
                                                        .small(),
                                                );
                                            });
                                        }
                                        menu::Tab::Settings => {
                                            egui::ScrollArea::vertical()
                                                .max_height(panel_fit(ui, 420.0))
                                                .show(ui, |ui| {
                                                    settings_tab(
                                                        ui,
                                                        config,
                                                        monitors,
                                                        &mut acts,
                                                        &pads_txt,
                                                    );
                                                });
                                        }
                                        menu::Tab::Modules => {
                                            if addons.modules().is_empty() {
                                                ui.label(ui_text::MODULES_EMPTY);
                                            }
                                            egui::ScrollArea::vertical()
                                                .max_height(panel_fit(ui, 300.0))
                                                .show(ui, |ui| {
                                                    for (i, m) in addons.modules().iter().enumerate()
                                                    {
                                                        let resp = ui.selectable_label(
                                                            *modules_sel == Some(i),
                                                            menu::module_row(m),
                                                        );
                                                        if resp.hovered() {
                                                            *modules_sel = Some(i);
                                                        }
                                                        if resp.clicked() {
                                                            acts.push(UiAction::ToggleModule(
                                                                m.file.clone(),
                                                            ));
                                                        }
                                                        ui.weak(
                                                            egui::RichText::new(
                                                                addon_dir
                                                                    .join(&m.file)
                                                                    .display()
                                                                    .to_string(),
                                                            )
                                                            .small(),
                                                        );
                                                    }
                                                });
                                            ui.separator();
                                            ui.label(
                                                egui::RichText::new(ui_text::MODULES_DISABLE_NOTE)
                                                    .weak()
                                                    .small(),
                                            );
                                            ui.label(
                                                egui::RichText::new(ui_text::MODULES_KEY_HINTS)
                                                    .weak()
                                                    .small(),
                                            );
                                        }
                                        menu::Tab::Diagnostics => diagnostics_tab(ui),
                                    }
                                });
                            });
                    }
                    UiState::SimEsc => {
                        egui::Area::new(egui::Id::new("orbiter-esc-menu"))
                            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                            .show(root, |ui| {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.heading(ui_text::ESC_MENU_HEADER);
                                    if ui.button(ui_text::RESUME_BUTTON).clicked() {
                                        acts.push(UiAction::Resume);
                                    }
                                    if ui.button(ui_text::SAVE_SCENARIO_BUTTON).clicked() {
                                        acts.push(UiAction::Save);
                                    }
                                    if ui.button(ui_text::SETTINGS_BUTTON).clicked() {
                                        acts.push(UiAction::OpenSettings);
                                    }
                                    // T64: addons are enable-able IN-GAME.
                                    if ui.button(ui_text::MODULES_BUTTON).clicked() {
                                        acts.push(UiAction::OpenModules);
                                    }
                                    // Diagnostics: the Esc-reachable error
                                    // log (Esc closes it back to here).
                                    if ui.button(ui_text::TAB_DIAGNOSTICS).clicked() {
                                        acts.push(UiAction::OpenDiagnostics);
                                    }
                                    if ui.button(ui_text::BACK_TO_MENU_BUTTON).clicked() {
                                        acts.push(UiAction::BackToMenu);
                                    }
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(ui_text::ESC_KEY_HINTS).weak().small(),
                                    );
                                });
                            });
                    }
                    UiState::MenuModules | UiState::SimModules => {
                        egui::Area::new(egui::Id::new("orbiter-modules"))
                            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                            .show(root, |ui| {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.heading(ui_text::MODULES_BUTTON);
                                    let mods = addons.modules();
                                    if mods.is_empty() {
                                        ui.label(ui_text::MODULES_EMPTY);
                                    }
                                    for (i, m) in mods.iter().enumerate() {
                                        let resp = ui.selectable_label(
                                            *modules_sel == Some(i),
                                            menu::module_row(m),
                                        );
                                        if resp.hovered() {
                                            *modules_sel = Some(i);
                                        }
                                        if resp.clicked() {
                                            acts.push(UiAction::ToggleModule(m.file.clone()));
                                        }
                                    }
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(ui_text::MODULES_DISABLE_NOTE)
                                            .weak()
                                            .small(),
                                    );
                                    if ui.button(ui_text::CLOSE_SETTINGS_BUTTON).clicked() {
                                        acts.push(UiAction::CloseModules);
                                    }
                                    ui.label(
                                        egui::RichText::new(ui_text::MODULES_KEY_HINTS)
                                            .weak()
                                            .small(),
                                    );
                                });
                            });
                    }
                    UiState::MenuSettings | UiState::SimSettings => {
                        egui::Area::new(egui::Id::new("orbiter-settings"))
                            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                            .show(root, |ui| {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.heading(ui_text::SETTINGS_HEADER);
                                    ui.checkbox(&mut config.show_hud, ui_text::SHOW_HUD_CHECK);
                                    ui.add(
                                        egui::DragValue::new(&mut config.camera_speed)
                                            .speed(0.05)
                                            .range(0.1..=10.0)
                                            .prefix(ui_text::CAMERA_SPEED_PREFIX)
                                            .suffix(ui_text::CAMERA_SPEED_SUFFIX),
                                    );
                                    let mut dir = config
                                        .save_dir
                                        .as_ref()
                                        .map(|d| d.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    ui.horizontal(|ui| {
                                        ui.label(ui_text::SAVE_DIR_LABEL);
                                        let resp = ui.add_sized(
                                            [320.0, 20.0],
                                            egui::TextEdit::singleline(&mut dir)
                                                .hint_text(ui_text::SAVE_DIR_HINT),
                                        );
                                        if resp.changed() {
                                            let t = dir.trim().to_string();
                                            config.save_dir = (!t.is_empty())
                                                .then(|| std::path::PathBuf::from(&t));
                                        }
                                    });
                                    if ui.button(ui_text::CLOSE_SETTINGS_BUTTON).clicked() {
                                        acts.push(UiAction::CloseSettings);
                                    }
                                    ui.separator();
                                    ui.strong(ui_text::GRAPHICS_HEADER);
                                    // Resolution: applies live (winit
                                    // request_inner_size) + persists.
                                    let old_res = config
                                        .resolution
                                        .map(|(w, h)| format!("{w}x{h}"))
                                        .unwrap_or_else(|| "1280x720".into());
                                    let mut sel_res = old_res.clone();
                                    egui::ComboBox::from_id_salt("orbiter-resolution")
                                        .selected_text(old_res.clone())
                                        .show_ui(ui, |ui| {
                                            for r in ["1280x720", "1600x900", "1920x1080"] {
                                                ui.selectable_value(&mut sel_res, r.to_string(), r);
                                            }
                                        });
                                    if sel_res != old_res {
                                        if let Some((w, h)) =
                                            sel_res.split_once('x').and_then(|(w, h)| {
                                                Some((w.parse().ok()?, h.parse().ok()?))
                                            })
                                        {
                                            config.resolution = Some((w, h));
                                            acts.push(UiAction::Resize(w, h));
                                        }
                                    }
                                    // Fullscreen: applies live + persists.
                                    let fs = ui.checkbox(
                                        &mut config.fullscreen,
                                        ui_text::FULLSCREEN_CHECK,
                                    );
                                    if fs.changed() {
                                        acts.push(UiAction::SetFullscreen(config.fullscreen));
                                    }
                                    // Present mode: chosen here, applied when
                                    // the swapchain is created -> honest label.
                                    let old_pm = match config.present {
                                        PresentChoice::Vsync => "vsync",
                                        PresentChoice::Immediate => "immediate",
                                        PresentChoice::Mailbox => "mailbox",
                                    }
                                    .to_string();
                                    let mut sel_pm = old_pm.clone();
                                    egui::ComboBox::from_id_salt("orbiter-present")
                                        .selected_text(old_pm.clone())
                                        .show_ui(ui, |ui| {
                                            for p in ["vsync", "immediate", "mailbox"] {
                                                ui.selectable_value(&mut sel_pm, p.to_string(), p);
                                            }
                                        });
                                    if sel_pm != old_pm {
                                        config.present = match sel_pm.as_str() {
                                            "immediate" => PresentChoice::Immediate,
                                            "mailbox" => PresentChoice::Mailbox,
                                            _ => PresentChoice::Vsync,
                                        };
                                    }
                                    ui.label(
                                        egui::RichText::new(ui_text::PRESENT_MODE_NOTE)
                                            .weak()
                                            .small(),
                                    );
                                    if let Some(p) = Config::path() {
                                        ui.label(
                                            egui::RichText::new(
                                                ui_text::SAVED_ON_CHANGE
                                                    .replace("{}", &p.display().to_string()),
                                            )
                                            .weak()
                                            .small(),
                                        );
                                    }
                                });
                            });
                    }
                    UiState::SimDiagnostics => {
                        egui::Area::new(egui::Id::new("orbiter-diagnostics"))
                            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                            .show(root, |ui| {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.heading(ui_text::TAB_DIAGNOSTICS);
                                    diagnostics_tab(ui);
                                    if ui.button(ui_text::CLOSE_SETTINGS_BUTTON).clicked() {
                                        acts.push(UiAction::CloseDiagnostics);
                                    }
                                });
                            });
                    }
                    UiState::Sim => {
                        // Slice 3: one-time "How to use" line — names the
                        // Menu and the key that opens it; retired for good
                        // the first time the Esc overlay opens.
                        if config.first_run_help {
                            egui::Area::new(egui::Id::new("orbiter-first-run-hint"))
                                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 60.0))
                                .show(root, |ui| {
                                    egui::Frame::group(ui.style()).show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(ui_text::FIRST_RUN_HINT)
                                                .color(ACCENT),
                                        );
                                    });
                                });
                        }
                    }
                }
            });
            // Issue #35 slice 2: Ctrl+wheel / pinch zoom (egui computes the
            // delta; apply_zoom_delta turns it into zoom_factor), mirrored
            // into the persisted config; the >1e-3 gate keeps us from
            // saving every frame.
            apply_zoom_delta(&egui_ctx);
            let z = egui_ctx.zoom_factor() as f64;
            if (z - config.ui_zoom).abs() > 1e-3 {
                config.ui_zoom = z;
            }
            // T36: settings edits persist immediately (file is tiny).
            if *config != config_before {
                if let Err(e) = config.save() {
                    eprintln!("error: settings: {e}");
                }
            }
            // Issue #35 atlas fix: egui keeps feeding font-atlas deltas
            // after the first frame (lazy glyph raster + zoom/DPI
            // re-raster, delivered as PARTIAL ImageDeltas) — both painters
            // must apply EVERY delta, not just whole-texture sets. The
            // capture painter copy MUST run before the map is cleared:
            // a cleared map paints white placeholder quads (T25 pixel
            // gate). Iterated by reference so both painters see every
            // delta; clear() satisfies the epaint 0.38 drop assert.
            if let Some(cp) = capture_painter.as_mut() {
                cp.set_textures_ref(renderer.device(), renderer.queue(), &out.textures_delta);
            }
            painter.set_textures(renderer.device(), renderer.queue(), &mut out.textures_delta);
            let primitives = egui_ctx.tessellate(out.shapes, out.pixels_per_point);
            if let Some(mut pass) = renderer::Renderer::surface_overlay_pass(&mut frame) {
                hud_stats = painter.draw(
                    &mut pass,
                    renderer.device(),
                    renderer.queue(),
                    &primitives,
                    [w, h],
                    out.pixels_per_point,
                );
                drop(pass);
            }
            egui_state.handle_platform_output(&window, out.platform_output);
            hud_frame = Some((primitives, out.pixels_per_point));
        }

        if let Err(e) = renderer.end_surface_frame(frame) {
            crate::applog::error(format!("present: {e}"));
            eprintln!("error: {e}");
            *exit = true;
        }
        drop(_pp);

        // T22: count frames + wall ms/frame; on frame N, write the HUD'd
        // capture, report, exit 0 (`--frames`/`--capture`, Xvfb smoke).
        if frame_ms.len() > 600 {
            frame_ms.drain(..frame_ms.len() - 600);
        }
        frame_ms.push(dt * 1.0e3);
        *frame_no += 1;
        if args.frames.is_some_and(|n| *frame_no >= n as u64) {
            physics::prof::dump("exit");
            if let (Some(path), Some(cp)) = (args.capture.clone(), capture_painter.as_mut()) {
                if let Some((prims, ppd)) = hud_frame.as_ref() {
                    let (cw, ch) = renderer.extent();
                    let px = renderer.capture_with_overlay(
                        &items,
                        [0.0, 0.0, 0.0, 1.0],
                        |pass, d, q| {
                            cp.draw(pass, d, q, prims, [cw, ch], *ppd);
                        },
                    );
                    match renderer::save_png(&path, cw, ch, &px) {
                        Ok(()) => println!(
                            "CAPTURE {} {}x{} (hud: {} draw calls, {} tris)",
                            path.display(),
                            cw,
                            ch,
                            hud_stats.0,
                            hud_stats.1
                        ),
                        Err(e) => eprintln!("error: capture: {e}"),
                    }
                }
            }
            let last30 = &frame_ms[frame_ms.len().saturating_sub(30)..];
            let avg = last30.iter().sum::<f64>() / last30.len().max(1) as f64;
            println!(
                "frames: {} | avg {:.2} ms/frame (last {})",
                frame_no,
                avg,
                last30.len()
            );
            println!(
                "hud: {} draw calls, {} triangles (frame {})",
                hud_stats.0, hud_stats.1, frame_no
            );
            *exit = true;
        }
        window.request_redraw();
        // T36: menu/overlay button requests run once all GPU + scene
        // borrows are released (Load/BackToMenu may rebuild or drop Scene).
        for action in acts {
            self.run_action(action);
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.renderer.is_some() {
            return; // repeated Resumed (android) — window already built
        }
        let result: Result<(), Box<dyn std::error::Error>> = (|| {
            // Slice 3: unique monitor video modes (largest first) feed the
            // Settings resolution combo; fallback when the probe is empty
            // (headless/odd drivers) mirrors the classic hardcoded list.
            // catch_unwind: winit 0.30.13 asserts dmFields bits that Wine's
            // EnumDisplaySettingsExW omits (monitor.rs:238) — must not kill
            // the game just because the settings combo can't list modes.
            let probe = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                event_loop
                    .available_monitors()
                    .flat_map(|m| m.video_modes())
                    .map(|v| {
                        let r = v.size();
                        (r.width, r.height)
                    })
                    .collect::<Vec<(u32, u32)>>()
            }));
            self.monitors = unique_modes(probe.unwrap_or_default());
            // Issue #36: primary monitor physical size for the 75%
            // default. size() is GetMonitorInfo-based (no video-mode
            // enumeration) so it dodges the Wine dmFields assert above,
            // but keep catch_unwind for odd drivers anyway.
            let primary = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                event_loop.primary_monitor().map(|m| {
                    let s = m.size();
                    (s.width, s.height)
                })
            }))
            .unwrap_or(None);
            // Issue #36 boot window size: --width/--height win, else the
            // persisted `resolution`, else ~75% of the primary monitor,
            // else 1280x720 (pure fn, pinned in tests/issue36_dpi_default_size.rs).
            let (win_w, win_h) = default_window_size(
                self.args
                    .resolution_explicit
                    .then(|| (self.args.width, self.args.height)),
                self.config.resolution,
                primary,
            );
            let window = Arc::new(
                event_loop.create_window(
                    winit::window::WindowAttributes::default()
                        .with_title(ui_text::WINDOW_TITLE)
                        .with_inner_size(winit::dpi::PhysicalSize::new(win_w, win_h)),
                )?,
            );
            if self.config.fullscreen {
                window.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
            }
            let renderer = renderer::Renderer::with_surface_present(
                window.clone(),
                win_w,
                win_h,
                match self.config.present {
                    PresentChoice::Vsync => wgpu::PresentMode::AutoVsync,
                    PresentChoice::Immediate => wgpu::PresentMode::Immediate,
                    PresentChoice::Mailbox => wgpu::PresentMode::Mailbox,
                },
            )?;
            let format = renderer.surface_format().ok_or("renderer has no surface")?;
            let egui_state = egui_winit::State::new(
                self.egui_ctx.clone(),
                egui::ViewportId::ROOT,
                &*window,
                Some(window.scale_factor() as f32),
                None,
                None,
            );
            let painter = EguiPainter::new(renderer.device(), renderer.queue(), format);
            // T22: capture re-paints the HUD onto the offscreen target, whose
            // format is Rgba8Unorm (lib.rs `make_texture("color", …)`) — an
            // egui pipeline must match the render target format exactly.
            let capture_painter = self.args.capture.as_ref().map(|_| {
                EguiPainter::new(
                    renderer.device(),
                    renderer.queue(),
                    wgpu::TextureFormat::Rgba8Unorm,
                )
            });
            self.window = Some(window);
            self.egui_state = Some(egui_state);
            self.painter = Some(painter);
            self.capture_painter = capture_painter;
            // T36: the renderer (window surface) is app-owned and survives
            // scenario load/unload; args scenario -> straight into the sim
            // (EXACT menu-load path), no scenario -> main menu.
            self.renderer = Some(renderer);
            match self.args.scenario.clone() {
                Some(path) => {
                    let renderer = self.renderer.as_ref().expect("just set");
                    self.scene = Some(build_scene(
                        renderer,
                        &path,
                        self.args.vessel.as_deref(),
                        &self.addons,
                    )?);
                    self.ui = UiState::Sim;
                    // Slice 3: CLI/default boot is a flight too — pin it.
                    self.config.last_scenario = Some(path.clone());
                    if let Err(e) = self.config.save() {
                        eprintln!("warning: settings: {e}");
                    }
                }
                None => {
                    self.entries = menu::scan_scenarios(&self.scenario_dirs());
                    self.selected = menu::move_selection(None, 0, self.entries.len());
                    self.filter.clear();
                    self.ui = UiState::Menu;
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            crate::applog::error(format!("window/renderer init: {e}"));
            eprintln!("error: {e}");
            event_loop.exit();
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        device_id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        self.on_device_event(device_id, &event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            // F1 (input audit): X11/Wayland do NOT deliver key-releases for
            // keys held when the window loses focus, and winit synthesizes
            // none — a held W + Alt-Tab left the RCS latch driving the
            // vessel forever. Zero the pad latches on blur.
            WindowEvent::Focused(false) => {
                self.pad_rcs = [0.0; 3];
                self.pad_throttle = 0.0;
                if let Some(scene) = self.scene.as_mut() {
                    scene.camera.level_yaw = 0.0;
                    scene.camera.level_pitch = 0.0;
                }
                self.on_window_event(&event);
            }
            WindowEvent::Resized(size) => {
                // draw_frame resizes the surface itself each frame.
                let _ = size;
                self.draw_frame();
            }
            WindowEvent::RedrawRequested => self.draw_frame(),
            _ => self.on_window_event(&event),
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if self.exit {
            _event_loop.exit();
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

/// Start the windowed app. NEVER call from tests; `main` guards this behind
/// the no-display probe so headless machines exit(2) first.
pub fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(args);
    event_loop.run_app(&mut app)?;
    Ok(())
}

/// Pilot-mode chase view for the focused scenario vessel. Targets and rolls
/// with the SAME live sim state (`live = Some(state)` from the stepped
/// `VesselSim`) that `renderer::scenario_items_live` draws the hull with, so
/// camera and hull can never diverge. With no live sim for the target it
/// falls back to the bridge pose (surface frame for landed hulls, see
/// `renderer::landed_attitude` — plain `vessel_attitude` lays the hull into
/// the ground and buries the chase camera).
/// Exponentially settles toward the desired pose with time constant
/// `camera::CHASE_TAU`. `None` when the camera targets something other than
/// a scenario vessel (orbit camera takes over).
fn pilot_view(
    scene: &mut Scene,
    dt: f64,
    target_pos: obcore::Vec3,
    live: Option<obcore::BodyState>,
) -> Option<renderer::RenderView> {
    let name = match &scene.camera.target {
        CameraTarget::Vessel(n) => n.clone(),
        _ => {
            scene.chase = None;
            return None;
        }
    };
    let v = scene.scenario.vessels.iter().find(|x| x.name == name)?;
    let fb = physics::bridge::focus_body(&scene.scenario);
    let base = physics::bridge::primary_body(v, fb.as_deref());
    let obliq = scene.eph.body(base).map(|b| b.obliquity).unwrap_or(0.0);
    let surface = match live.and_then(|ls| ls.quat) {
        Some(q) => q.to_mat3(),
        None if renderer::is_landed(v) => {
            renderer::landed_attitude(&scene.eph, &scene.mjd, v, base)
        }
        None => renderer::vessel_attitude(v),
    };
    let rot = obcore::Mat3::rotation_x(obliq) * surface;
    // Deep-space spawn framing: with no surface in chase range the nose-
    // chase films void, so aim the vessel-centred view at the dominant
    // body instead. Ground/LEO keep the exact chase path below.
    let want = if !renderer::is_landed(v) && camera::deep_space(&scene.eph, &scene.mjd, target_pos)
    {
        camera::deep_space_view(&scene.eph, &scene.mjd, target_pos)
            .unwrap_or_else(|| camera::chase_view(target_pos, &rot, scene.chase_dist))
    } else {
        camera::chase_view(target_pos, &rot, scene.chase_dist)
    };
    let k = camera::settle_k(dt, camera::CHASE_TAU);
    let (eye, target) = camera::chase_settle(&mut scene.chase, &name, &want, k);
    let d = (eye - target).norm().max(1.0);
    // want.near/far are RENDER UNITS of want's own distance (1 unit =
    // |want.eye - want.target| m). While the settle moves the eye to a
    // different distance d, the planes must rescale by that same ratio or
    // the planet transiently clips / hides behind the 0.8*far dome for a
    // second after every zoom or chase<->deep-space switch.
    let pk = d / (want.eye - want.target).norm().max(1e-9);
    Some(renderer::RenderView {
        eye,
        target,
        up: want.up,
        scale: 1.0 / d,
        near: want.near * pk as f32,
        far: want.far * pk as f32,
        fov_y: want.fov_y,
        sky: want.sky,
        min_dot_px: want.min_dot_px,
    })
}

/// `--shot OUT.png`: render ONE frame through the same `scenario_items`
/// path `headless()`/`run` use, at `args.width x args.height` (default
/// 1280x720), save the PNG, return. No window, no display — the CI-safe
/// artifact proving the app render path (tests/controls.rs runs the bin).
pub fn shot(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    let out = args
        .shot
        .as_ref()
        .ok_or("shot() requires args.shot to be set")?;
    let scenario_path = args
        .scenario
        .as_ref()
        .ok_or("shot() requires a scenario path")?;
    let scenario = scn::parse_file(scenario_path)?;
    let eph = ephem::Ephemeris::new();
    // shortcut: same no-Date epoch fallback as resumed()/the CLI.
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let mut renderer = renderer::Renderer::headless(args.width, args.height)?;
    let scene =
        renderer::SolarSystemScene::new(&renderer, &assets_dir().join("textures/planetary"))?;
    let models = renderer::VesselModels::new(&renderer, &meshes_dir(), &scenario.vessels);
    // T42: same KSC scenery pass as the windowed draw_frame path.
    let scenery = renderer::SceneryModels::new(&renderer);
    eprintln!(
        "adapter: {} | scenario: {}",
        renderer.adapter_name(),
        scenario_path.display()
    );
    let name = scenario_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "scenario".into());
    let summary = hud::summarize(&name, &scenario, &eph);
    let target = startup_target(&scenario, &summary, args.vessel.as_deref());
    let camera = startup_camera(&eph, &mjd, &scenario, &target);
    let target_pos =
        camera::resolve_target_pos(&eph, &mjd, &scenario, &target).unwrap_or(obcore::Vec3::ZERO);
    let view = camera.render_view(target_pos);
    let mut items = renderer::scenario_items(
        &scene,
        &models,
        &eph,
        &mjd,
        &scenario,
        &view,
        args.height,
        None,
    );
    if std::env::var("ORBITER_DEBUG_DRAW").is_ok() {
        eprintln!(
            "[shotview] eye={:?} target={:?} up={:?} scale={:.6e} near={} far={} fov={}",
            view.eye, view.target, view.up, view.scale, view.near, view.far, view.fov_y
        );
    }
    let placed = renderer::ksc_scenery(&eph, &mjd);
    items.extend(renderer::scenery_items(&scenery, &placed, &view));
    // Atmosphere v0 (see renderer::sky): same opt-in pass as draw_frame.
    let atmo = renderer::sky::Atmosphere::new(&renderer, &eph, &mjd, &view);
    if let Some(a) = atmo.as_ref() {
        items.extend(a.items(scene.gpu_sphere(), &view));
    }
    renderer::apply_view(&mut renderer, &view);
    let px = renderer.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    renderer::save_png(out, args.width, args.height, &px)?;
    println!(
        "SHOT {} -> {} {}x{}",
        scenario_path.display(),
        out.display(),
        args.width,
        args.height
    );
    Ok(())
}
