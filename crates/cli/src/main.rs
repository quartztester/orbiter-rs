// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! orbiter-cli — headless front door for the orbiter-rs core crates.
//!
//! Subcommands:
//! - `info <file.scn>`  — dump description/system/date/focus/vessels and any
//!   `Meshes/*.msh` references that resolve under the reference tree.
//! - `simulate <file.scn> [--dt N] [--steps N]` — bridge initial states,
//!   RK4-step them, print start/end state per vessel + final MJD.
//! - `bodies` — list the built-in Sol registry.
//! - `render-msh <file.msh> --out out.png [--texture f.dds] [--width N --height N]`
//!   — offscreen lit+textured PNG of one mesh (T8).
//! - `help`   — usage.

mod tle;

use obcore::{BodyState, Vec3};
use physics::{bridge, clock::SimTime, newton};
use planetary::{sol, Body};
use scn::{Scenario, Vessel};
use std::path::PathBuf;
use std::process::exit;

/// Where `Meshes/...` paths in scenario data are resolved. Override with
/// `ORBITER_REF` when the reference tree lives elsewhere.
fn ref_root() -> PathBuf {
    std::env::var("ORBITER_REF")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/root/workspace/orbiter-ref"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rc = match args.first().map(String::as_str) {
        Some("info") => cmd_info(&args[1..]),
        Some("simulate") => cmd_simulate(&args[1..]),
        Some("bodies") => cmd_bodies(),
        Some("render-msh") => cmd_render_msh(&args[1..]),
        Some("render-scene") => cmd_render_scene(&args[1..]),
        Some("render") => cmd_render(&args[1..]),
        Some("agc-sim") => cmd_agc_sim(&args[1..]),
        Some("agc-yaagc") => cmd_agc_yaagc(&args[1..]),
        Some("lua-run") => cmd_lua_run(&args[1..]),
        Some("tle-to-scn") => cmd_tle_to_scn(&args[1..]),
        Some("help") | Some("-h") | Some("--help") => {
            usage();
            0
        }
        _ => {
            eprintln!("error: unknown or missing subcommand");
            usage();
            1
        }
    };
    if rc != 0 {
        exit(rc);
    }
}

fn usage() {
    println!(
        "usage: orbiter-cli <command> [args]\n\
         \x20 info     <file.scn> [--dt/--steps ignored]  describe a scenario\n\
         \x20 simulate <file.scn> [--dt N] [--steps N]   RK4-propagate vessels (default dt=100 steps=360)\n\
         \x20              [--vessel-at lat,lon]             surface-place first Landed vessel (deg)\n\
         \x20              [--burn t0,t1,prograde|retrograde|radial]  main-engine burn on first Orbit vessel\n\
         \x20              [--attitude prograde|retrograde|hold]  RCS attitude autopilot on first Orbit vessel\n\
         \x20              [--undock VESSEL]             break that vessel's dock link at t=0\n\
         \x20              [--save-out FILE.scn]                  write final states as scenario file\n\
         \x20              [--vsop87e DIR]                   planets from user-downloaded VSOP87E data (T34)
\
         \x20              [--de440s FILE]                   planets/Moon from a user-supplied DE440s SPK kernel (issue #22)\n\
         \x20              [--mass kg] [--thrust N] [--isp s]        vessel params for --burn\n\
         \x20 bodies                                      list the Sol body registry\n\
         \x20 render-msh <file.msh> --out out.png [--texture <dds/png>] [--width N] [--height N]\n\
         \x20                                              offscreen lit+textured render (default 128x128)\n\
         \x20 render-scene <ISO8601> [--focus Body] [--distance km] --out out.png [--width N] [--height N] [--all] [--vsop87e DIR] [--de440s FILE]\n\
         \x20                                             solar-system PNG (default Earth, 20000 km up, 512x512;\n\
         \x20                                             --all: ecliptic top-down of all planets from 3 AU)\n\
         \x20 render <file.scn> --out out.png [--cam earth|system] [--width N] [--height N] [--vsop87e DIR] [--de440s FILE]\n\
         \x20                                             scenario PNG: planets at MJD + vessels by CLASSNAME mesh\n\
         \x20                                             (earth: 800 km over the limb, focus vessel centered-left;\n\
         \x20                                             system: ecliptic top-down; default 1280x720)\n\
         \x20 agc-sim <file.scn> [--port N] [--headless-demo] [--udp] [--dt S] [--rate HZ]\n\
         \x20              [--mass kg] [--thrust N] [--isp s] [--burn-time S]\n\
         \x20                                             T19 AGC TCP bridge (NASSP DSKYOut-derived JSON-lines;\n\
         \x20                                             --udp = T21 native byte-exact DSKYOut UDP datagrams;\n\
         \x20                                             headless-demo runs an in-process scripted client)\n\
         \x20 agc-yaagc <file.scn> [--agc-host addr:port] [--demo]\n\
         \x20                                             T33 yaAGC-compat DSKY client: connect to a\n\
         \x20                                             running AGC emulator's DSKY socket (19697),\n\
         \x20                                             print display each second (--demo scripts\n\
         \x20                                             V16 N65 PRO then KEY REL)\n\
         \x20 lua-run  <file.lua> [--ticks N] [--dt S]\n\
         \x20                                             T26 scenario Lua host: run setup, step sim\n\
         \x20                                             N frames of dt s, print obiter.log lines\n\
         \x20 tle-to-scn <file.tle> [--name NAME] [--out FILE.scn] [--verify-checksum]\n\
         \x20                                             T60 (issue #17): TLE -> scn ELEMENTS vessel block\n\
         \x20                                             (mean elements, no SGP4 — see src/tle.rs docs;\n\
         \x20                                             --verify-checksum: validate + report only)\n\
         \x20 help                                        this text"
    );
}

/// T63 (issue #24): the startup `/Addon/*.so` registry (ORBITER_ADDON_DIR
/// or ./Addon), loaded once per process. Built-in class resolution is
/// untouched — the registry is consulted on registry-MISS only, so an
/// empty /Addon keeps every existing warn path byte-identical.
static ADDONS: std::sync::OnceLock<orbitersdk_shim::registry::AddonRegistry> =
    std::sync::OnceLock::new();

fn addons() -> &'static orbitersdk_shim::registry::AddonRegistry {
    ADDONS.get_or_init(orbitersdk_shim::registry::startup_scan)
}

/// Print `CLASS <name> resolved via addon <module>` for every scenario
/// vessel whose class is registered by a loaded addon .so.
fn report_addon_classes(scenario: &Scenario) {
    for v in &scenario.vessels {
        if let Some(c) = v.class_name.as_deref() {
            if let Some(module) = addons().class(c) {
                println!("CLASS {c} resolved via addon {module}");
            }
        }
    }
}

fn load(path: &str) -> Result<Scenario, ()> {
    match scn::parse_file(path) {
        Ok(s) => Ok(s),
        Err(e) => {
            eprintln!("error: {e}");
            Err(())
        }
    }
}

/// T60 (issue #17): TLE file → scn `ELEMENTS` vessel block (mean-elements
/// stand-in, no SGP4 — accuracy limits documented in `tle` module docs).
/// Prints the block on stdout; `--out` also writes a full minimal scenario
/// (ENVIRONMENT at the element epoch + FOCUS + vessel). Checksums are
/// always verified; `--verify-checksum` stops after validation with a
/// report. Flags match the hand-rolled style of the other subcommands.
fn cmd_tle_to_scn(args: &[String]) -> i32 {
    let mut path = None;
    let mut name = None;
    let mut out = None;
    let mut verify_only = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--name" | "--out" if i + 1 < args.len() => {
                let slot = if args[i] == "--name" {
                    &mut name
                } else {
                    &mut out
                };
                *slot = Some(args[i + 1].clone());
                i += 2;
            }
            "--verify-checksum" => {
                verify_only = true;
                i += 1;
            }
            a if a.starts_with("--") => {
                eprintln!("error: unknown flag '{a}'");
                return 1;
            }
            a => {
                if path.is_some() {
                    eprintln!("error: unexpected argument '{a}'");
                    return 1;
                }
                path = Some(a.to_string());
                i += 1;
            }
        }
    }
    let Some(path) = path else {
        eprintln!("error: tle-to-scn needs a TLE file path");
        return 1;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: cannot read {path}: {e}");
            return 1;
        }
    };
    let t = match tle::parse_tle(&text) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    if verify_only {
        println!(
            "OK: catalog {} ({}) epoch {} DOY {:.8} — all line checksums valid (MOD-10)",
            t.catalog_number, t.classification, t.epoch_year, t.epoch_day
        );
        return 0;
    }
    let name = name.unwrap_or_else(|| t.default_name());
    let block = t.to_scn_block(&name);
    if let Some(out) = &out {
        let scn_text = format!(
            "BEGIN_DESC\nTLE import (issue #17): {}\nEND_DESC\nBEGIN_ENVIRONMENT\n  System Sol\n  Date MJD {:.12}\nEND_ENVIRONMENT\nBEGIN_FOCUS\n  Ship {name}\nEND_FOCUS\n{}",
            t.title.as_deref().unwrap_or(&name),
            t.epoch_mjd().0,
            block,
        );
        if let Err(e) = std::fs::write(out, &scn_text) {
            eprintln!("error: cannot write {out}: {e}");
            return 1;
        }
        eprintln!("wrote {out}");
    }
    print!("{block}");
    0
}

fn cmd_info(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("error: info needs a .scn path");
        return 1;
    };
    let Ok(scenario) = load(path) else { return 1 };
    report_addon_classes(&scenario);
    println!("FILE: {path}");
    match &scenario.description {
        Some(d) => {
            let kind = match d.kind {
                scn::DescKind::Plain => "text",
                scn::DescKind::HyperText => "html",
                scn::DescKind::UrlIndex => "url-index",
            };
            println!("DESCRIPTION ({kind}):");
            for line in d.text.lines() {
                println!("  {line}");
            }
        }
        None => println!("DESCRIPTION: none"),
    }
    println!(
        "SYSTEM: {}",
        scenario.environment.system.as_deref().unwrap_or("none")
    );
    match scenario.environment.date {
        Some(mjd) => println!("DATE: MJD {:.7} ({})", mjd.0, mjd.to_iso8601()),
        None => println!("DATE: none"),
    }
    println!(
        "FOCUS: {}",
        scenario
            .focus
            .as_ref()
            .and_then(|f| f.ship.as_deref())
            .unwrap_or("none")
    );
    println!("VESSELS ({}):", scenario.vessels.len());
    for v in &scenario.vessels {
        let class = v.class_name.as_deref().unwrap_or("-");
        let status = v
            .status
            .as_ref()
            .and_then(|s| s.text.clone())
            .unwrap_or_else(|| match v.status.as_ref().and_then(|s| s.base_state) {
                Some(_) => "BASE_STATE".to_string(),
                None => "-".to_string(),
            });
        println!("  {:<16} class={:<10} status={status}", v.name, class);
    }
    print_meshes(path);
    0
}

/// Scan raw scenario text for `Meshes/...*.msh` path tokens, case-insensitive,
/// deduped (first spelling wins). Orbiter stores mesh paths in vessel config
/// and unknown keys, not in modelled scn fields.
fn mesh_refs(raw: &str) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    for tok in raw.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '.'))) {
        let low = tok.to_ascii_lowercase();
        if low.contains("meshes/")
            && low.ends_with(".msh")
            && !refs.iter().any(|r| r.eq_ignore_ascii_case(tok))
        {
            refs.push(tok.to_string());
        }
    }
    refs
}

fn print_meshes(path: &str) {
    let Ok(raw) = std::fs::read_to_string(path) else {
        println!("MESHES: (could not re-read file for mesh scan)");
        return;
    };
    let refs = mesh_refs(&raw);
    if refs.is_empty() {
        println!("MESHES: none referenced");
        return;
    }
    let root = ref_root();
    println!(
        "MESHES ({} referenced, resolved under {}):",
        refs.len(),
        root.display()
    );
    for m in refs {
        let p = root.join(&m);
        match msh::parse_file(&p) {
            Ok(mesh) => {
                let verts: usize = mesh.groups.iter().map(|g| g.vertices.len()).sum();
                println!(
                    "  {m}: groups={} vertices={verts} materials={} textures={} attachments={}",
                    mesh.groups.len(),
                    mesh.materials.len(),
                    mesh.textures.iter().filter(|t| t.is_some()).count(),
                    mesh.attachments.len()
                );
            }
            Err(e) => println!("  {m}: FAILED — {e}"),
        }
    }
}

struct SimOpts {
    path: String,
    dt: f64,
    steps: usize,
    /// `--vessel-at <lat,lon>` [deg]: place the first `Landed` vessel there
    /// and surface-track it across the run (T11 surface-frame demo).
    vessel_at: Option<(f64, f64)>,
    /// `--burn <t0,t1,prograde|retrograde|radial>` [s, s, dir]: main-engine
    /// burn applied to the first `Orbit` vessel (T11 flight-model demo).
    burn: Option<(f64, f64, physics::BurnDir)>,
    /// Vessel parameters for `--burn` (defaults from VesselConfig).
    mass: f64,
    thrust: f64,
    isp: f64,
    /// `--attitude prograde|retrograde|hold`: closed-loop RCS attitude
    /// autopilot on the first `Orbit` vessel (T14).
    attitude: Option<physics::AttitudeMode>,
    /// `--save-out FILE.scn`: write the post-run states as a scenario file
    /// parseable by this CLI (T14 persistence).
    save_out: Option<String>,
    /// `--undock VESSEL`: break that vessel's T30 dock link at t=0.
    undock: Option<String>,
    /// `--vsop87e DIR` (T34): planet positions from user-downloaded
    /// VSOP87E series files in DIR instead of the embedded VSOP87B.
    vsop87e: Option<String>,
    /// `--de440s FILE` (issue #22): planet/Moon positions from a
    /// user-supplied DE440s SPK kernel instead of the embedded VSOP87B.
    de440s: Option<String>,
}

/// True for legacy `STATUS Landed <body>` grammar. Landed vessels are
/// surface-fixed to the rotating planet (T11 surface frame), never
/// free-fallen by the point-mass integrator.
fn is_landed(v: Option<&Vessel>) -> bool {
    v.and_then(|v| v.status.as_ref())
        .and_then(|s| s.text.as_deref())
        .map(|t| {
            t.split_whitespace()
                .next()
                .unwrap_or("")
                .eq_ignore_ascii_case("Landed")
        })
        .unwrap_or(false)
}

/// Status keyword of a vessel ("Landed"/"Orbit"/… lowercased).
fn status_kind(v: &Vessel) -> Option<String> {
    v.status
        .as_ref()
        .and_then(|s| s.text.as_deref())
        .and_then(|t| t.split_whitespace().next())
        .map(str::to_ascii_lowercase)
}

/// `--burn t0,t1,mode` value parse.
fn parse_burn(v: &str) -> Option<(f64, f64, physics::BurnDir)> {
    let mut it = v.split(',');
    let t0 = it.next()?.trim().parse().ok()?;
    let t1 = it.next()?.trim().parse().ok()?;
    let dir = match it.next()?.trim().to_ascii_lowercase().as_str() {
        "prograde" => physics::BurnDir::Prograde,
        "retrograde" => physics::BurnDir::Retrograde,
        "radial" => physics::BurnDir::Radial,
        _ => return None,
    };
    Some((t0, t1, dir))
}

/// Hand-rolled arg parse: `<file> [--dt N] [--steps N] [--vessel-at lat,lon]
/// [--burn t0,t1,dir] [--mass kg] [--thrust N] [--isp s]`.
fn parse_sim_opts(args: &[String]) -> Result<SimOpts, ()> {
    let Some(path) = args.first() else {
        eprintln!("error: simulate needs a .scn path");
        return Err(());
    };
    let defaults = physics::VesselConfig::default();
    let mut opts = SimOpts {
        path: path.clone(),
        dt: 100.0,
        steps: 360,
        vessel_at: None,
        burn: None,
        mass: defaults.mass,
        thrust: defaults.thrust_n,
        isp: defaults.isp_s,
        attitude: None,
        save_out: None,
        undock: None,
        vsop87e: None,
        de440s: None,
    };
    let mut i = 1;
    while i < args.len() {
        let (flag, val) = (args[i].as_str(), args.get(i + 1).cloned());
        let Some(v) = val else {
            eprintln!("error: {flag} needs a value");
            return Err(());
        };
        match flag {
            "--dt" => match v.parse() {
                Ok(dt) if dt > 0.0 => opts.dt = dt,
                _ => {
                    eprintln!("error: --dt must be a positive number, got {v:?}");
                    return Err(());
                }
            },
            "--steps" => match v.parse() {
                Ok(steps) => opts.steps = steps,
                Err(_) => {
                    eprintln!("error: --steps must be an integer, got {v:?}");
                    return Err(());
                }
            },
            "--vessel-at" => {
                let mut it = v.split(',');
                match (
                    it.next().and_then(|s| s.trim().parse().ok()),
                    it.next().and_then(|s| s.trim().parse().ok()),
                ) {
                    (Some(lat), Some(lon)) => opts.vessel_at = Some((lat, lon)),
                    _ => {
                        eprintln!("error: --vessel-at wants \"lat,lon\" degrees, got {v:?}");
                        return Err(());
                    }
                }
            }
            "--burn" => match parse_burn(&v) {
                Some(b) => opts.burn = Some(b),
                None => {
                    eprintln!(
                        "error: --burn wants \"t0,t1,prograde|retrograde|radial\", got {v:?}"
                    );
                    return Err(());
                }
            },
            "--attitude" => match v.to_ascii_lowercase().as_str() {
                "prograde" => opts.attitude = Some(physics::AttitudeMode::Prograde),
                "retrograde" => opts.attitude = Some(physics::AttitudeMode::Retrograde),
                "hold" => opts.attitude = Some(physics::AttitudeMode::Hold(obcore::Quat::IDENTITY)),
                _ => {
                    eprintln!("error: --attitude wants \"prograde|retrograde|hold\", got {v:?}");
                    return Err(());
                }
            },
            "--save-out" => opts.save_out = Some(v),
            "--undock" => opts.undock = Some(v),
            "--vsop87e" => opts.vsop87e = Some(v),
            "--de440s" => opts.de440s = Some(v),
            "--mass" | "--thrust" | "--isp" => match v.parse::<f64>() {
                Ok(x) if x > 0.0 => match flag {
                    "--mass" => opts.mass = x,
                    "--thrust" => opts.thrust = x,
                    _ => opts.isp = x,
                },
                _ => {
                    eprintln!("error: {flag} must be a positive number, got {v:?}");
                    return Err(());
                }
            },
            other => {
                eprintln!("error: unknown option {other:?}");
                return Err(());
            }
        }
        i += 2;
    }
    Ok(opts)
}

/// T34: build an [`ephem::Ephemeris`], optionally swapping the embedded
/// VSOP87B planet series for user-downloaded VSOP87E files in DIR
/// (`--vsop87e DIR`; the repo ships no E data — IMCCE terms, see
/// crates/ephem/README.md).
fn build_eph(vsop87e: Option<&str>, de440s: Option<&str>) -> Option<ephem::Ephemeris> {
    let mut eph = ephem::Ephemeris::new();
    if let Some(file) = de440s {
        match ephem::spk::SpkTable::load(file) {
            Ok(t) => eph = eph.with_de440s(t),
            Err(e) => {
                eprintln!("error: --de440s: {e}");
                return None;
            }
        }
    }
    if let Some(dir) = vsop87e {
        match ephem::vsop87e::load_vsop87e_dir(dir) {
            Ok(table) => eph = eph.with_vsop87e(table),
            Err(e) => {
                eprintln!("error: --vsop87e: {e}");
                return None;
            }
        }
    }
    Some(eph)
}

fn cmd_simulate(args: &[String]) -> i32 {
    let Ok(opts) = parse_sim_opts(args) else {
        return 1;
    };
    let Ok(scenario) = load(&opts.path) else {
        return 1;
    };
    report_addon_classes(&scenario);
    let system = sol();
    let Some(base_eph) = build_eph(opts.vsop87e.as_deref(), opts.de440s.as_deref()) else {
        return 1;
    };
    let start_mjd = scenario.environment.date.unwrap_or(obcore::Mjd::new(0.0));
    let clock = SimTime::new(start_mjd);
    let states = bridge::initial_states_with(&scenario, &base_eph, &start_mjd);
    // Frame body for BASE_STATE vessels = body of the focus ship (bridge::primary_body).
    let focus_body = physics::bridge::focus_body(&scenario);
    let focus_body = focus_body.as_deref();
    println!(
        "SIMULATE {path} dt={dt}s steps={steps} (RK4, primary-body gravity, T11 surface frames)",
        path = opts.path,
        dt = opts.dt,
        steps = opts.steps
    );
    println!("START MJD {:.7} ({})", start_mjd.0, start_mjd.to_iso8601());
    // --burn/--attitude target: first legacy `STATUS Orbit <body> <alt>` or
    // upstream `STATUS Orbiting <body>` vessel (one sim instance so both
    // features share the vessel).
    let want_orbit_sim = opts.burn.is_some() || opts.attitude.is_some();
    let burn_target: Option<String> = if want_orbit_sim {
        scenario
            .vessels
            .iter()
            .find(|v| matches!(status_kind(v).as_deref(), Some("orbit") | Some("orbiting")))
            .map(|v| v.name.clone())
    } else {
        None
    };
    // (name, frame-body, post-run sim) collected for --save-out
    let mut save_list: Vec<(String, String, physics::VesselSim)> = Vec::new();
    if want_orbit_sim {
        let Some(name) = &burn_target else {
            eprintln!("error: --burn/--attitude needs a vessel with STATUS Orbit <body> <alt>");
            return 1;
        };
        let vessel = scenario.vessels.iter().find(|v| v.name == *name).unwrap();
        let body_name = primary_body(vessel, focus_body);
        let Some(body) = system.lookup(body_name) else {
            eprintln!("error: burn frame body {body_name} not in registry");
            return 1;
        };
        let Some((_, state)) = states.iter().find(|(n, _)| n == name) else {
            eprintln!("error: {name} has no initial state");
            return 1;
        };
        let fuel = (opts.mass * 0.2).min(opts.mass); // shortcut: 20 % mass fraction propellant
        let config = physics::VesselConfig {
            mass: opts.mass,
            fuel_mass: fuel,
            thrust_n: opts.thrust,
            isp_s: opts.isp,
            ..Default::default()
        };
        let mut sim =
            physics::VesselSim::orbital(config, physics::Primary::from_body(body), *state);
        // T61 (issue #15): honour gear declared in the scenario for the
        // stepped --burn sim (empty record list = unchanged clamp path).
        sim.touchdown_points = physics::bridge::touchdown_points(vessel);
        println!("VESSEL {name} (frame: {body_name})");
        if let Some((t0, t1, dir)) = &opts.burn {
            sim.set_burn(*t0, *t1, *dir);
            let dir_name = match dir {
                physics::BurnDir::Prograde => "prograde",
                physics::BurnDir::Retrograde => "retrograde",
                // parse_burn only ever produces these three
                _ => "radial",
            };
            println!(
                "  BURN : {dir_name} t=[{t0},{t1}]s thrust={:.0}N mass={:.0}kg isp={:.0}s (Isp g0 mass flow)",
                opts.thrust, opts.mass, opts.isp
            );
        }
        if let Some(mode) = opts.attitude {
            sim.attitude = Some(match mode {
                // --attitude hold: latch the entry attitude
                physics::AttitudeMode::Hold(_) => physics::AttitudeMode::Hold(sim.att()),
                m => m,
            });
            let mode_name = match sim.attitude {
                Some(physics::AttitudeMode::Prograde) => "prograde",
                Some(physics::AttitudeMode::Retrograde) => "retrograde",
                _ => "hold",
            };
            println!("  ATTITUDE : {mode_name} (PD autopilot, RCS)");
        }
        print_state("  start", state);
        for _ in 0..opts.steps {
            sim.step(opts.dt);
        }
        print_state("  end  ", &sim.state);
        println!(
            "  dv   : {:.2} m/s spent   mass: {:.1} kg (fuel left {:.1} kg)",
            sim.delta_v_used(),
            sim.mass(),
            sim.fuel
        );
        if opts.attitude.is_some() {
            let nose = sim.att().to_mat3() * obcore::Vec3::Z;
            let ang = (nose.normalized().dot(sim.state.vel.normalized()))
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            println!(
                "  rcs  : nose-vel {ang:.3} deg  |omega| {:.4} rad/s  rcs_fuel {:.1} kg{}",
                sim.omega.norm(),
                sim.rcs_fuel,
                if sim.rcs_empty { " (EMPTY)" } else { "" }
            );
        }
        save_list.push((name.clone(), body_name.to_string(), sim));
    }
    // --vessel-at target: first legacy `STATUS Landed <body>` vessel.
    let surface_target: Option<String> = opts
        .vessel_at
        .as_ref()
        .map(|_| {
            scenario
                .vessels
                .iter()
                .find(|v| is_landed(Some(v)))
                .map(|v| v.name.clone())
        })
        .flatten();
    if let Some((lat, lon)) = opts.vessel_at {
        let Some(name) = &surface_target else {
            eprintln!("error: --vessel-at needs a vessel with STATUS Landed <body>");
            return 1;
        };
        let vessel = scenario.vessels.iter().find(|v| v.name == *name).unwrap();
        let body_name = primary_body(vessel, focus_body);
        let eph = ephem::Ephemeris {
            system: system.clone(),
            vsop87e: base_eph.vsop87e.clone(),
            spk: base_eph.spk.clone(),
        };
        let end_mjd = clock.advanced(opts.dt * opts.steps as f64).mjd;
        let start = bridge::landed_surface_state(&eph, body_name, lat, lon, 0.0, &start_mjd);
        let end = bridge::landed_surface_state(&eph, body_name, lat, lon, 0.0, &end_mjd);
        let (Some(start), Some(end)) = (start, end) else {
            eprintln!("error: no surface frame for body {body_name}");
            return 1;
        };
        println!("VESSEL {name} (frame: {body_name}, surface demo at lat={lat} lon={lon})");
        print_state("  start", &start);
        print_state("  end  ", &end);
        println!(
            "  speed: {:.1} -> {:.1} m/s (planet-centred, rides rotation, radius {:.0} m)",
            start.speed(),
            end.speed(),
            end.distance()
        );
        if let Some(pb) = system.lookup(body_name) {
            let rot0 = eph.rotation_angle(body_name, &end_mjd).unwrap_or(0.0);
            save_list.push((
                name.clone(),
                body_name.to_string(),
                physics::VesselSim::landed(
                    physics::VesselConfig::default(),
                    physics::Primary::from_body(pb),
                    lat.to_radians(),
                    lon.to_radians(),
                    0.0,
                    rot0,
                ),
            ));
        }
    }
    // T30: vessels joined by scenario DOCKINFO are simulated as one rigid
    // pair (child state partner-derived each step; physics::DockLink).
    let mut docked_done: Vec<String> = Vec::new();
    let mut undock_applied = false;
    for pair in physics::bridge::dock_links(&scenario) {
        let (child, parent) = (pair.vessel.clone(), pair.partner.clone());
        let taken =
            |n: &str| Some(n) == burn_target.as_deref() || Some(n) == surface_target.as_deref();
        let (Some((_, cs)), Some((_, ps))) = (
            states.iter().find(|(n, _)| *n == child),
            states.iter().find(|(n, _)| *n == parent),
        ) else {
            continue; // no simulatable state on one side — free-fall fallback
        };
        if taken(&child) || taken(&parent) {
            continue; // --burn/--attitude/--vessel-at own those sims
        }
        let pvessel = scenario.vessels.iter().find(|v| v.name == parent);
        let body_name = pvessel
            .map(|v| primary_body(v, focus_body))
            .unwrap_or("Sun");
        let Some(body) = system.lookup(body_name) else {
            continue;
        };
        let primary = physics::Primary::from_body(body);
        let mut psim = physics::VesselSim::orbital(physics::VesselConfig::default(), primary, *ps);
        let mut csim = physics::VesselSim::orbital(physics::VesselConfig::default(), primary, *cs);
        csim.dock_to(&psim, &parent, &pair.own_port, &pair.partner_port);
        println!("VESSEL {parent} (frame: {body_name})");
        print_state("  start", ps);
        println!("VESSEL {child} (frame: {body_name})");
        print_state("  start", cs);
        if opts.undock.as_deref() == Some(child.as_str()) {
            csim.undock();
            undock_applied = true;
            println!("  UNDOCK : {child} undocked at t=0 (free flight from here)");
        } else {
            println!("  DOCK   : {child} rigidly attached to {parent} (T30 v0)");
        }
        for _ in 0..opts.steps {
            psim.step(opts.dt);
            csim.step(opts.dt); // no-op while docked (kinematic)
            csim.apply_dock(&psim);
        }
        print_state("  end  ", &psim.state);
        print_state("  end  ", &csim.state);
        save_list.push((parent.clone(), body_name.to_string(), psim));
        save_list.push((child.clone(), body_name.to_string(), csim));
        docked_done.push(parent);
        docked_done.push(child);
    }
    if let Some(name) = &opts.undock {
        if !undock_applied {
            eprintln!(
                "error: --undock {name}: no docked vessel {name:?} simulated (check DOCKINFO)"
            );
            return 1;
        }
    }
    // shared frame helpers for --save-out (final-time surface states)
    let eph_save = ephem::Ephemeris {
        system: system.clone(),
        vsop87e: base_eph.vsop87e.clone(),
        spk: base_eph.spk.clone(),
    };
    let end_mjd = clock.advanced(opts.dt * opts.steps as f64).mjd;
    for (name, state) in &states {
        if docked_done.contains(name) {
            continue; // simulated as a rigid dock pair above (T30)
        }
        if Some(name) == burn_target.as_ref() || Some(name) == surface_target.as_ref() {
            continue; // handled above with the T11 flight/surface model
        }
        let vessel = scenario.vessels.iter().find(|v| v.name == *name);
        let primary = vessel.map(|v| primary_body(v, focus_body)).unwrap_or("Sun");
        let body = system
            .lookup(primary)
            .unwrap_or(system.lookup("Sun").unwrap());
        println!("VESSEL {name} (frame: {primary})");
        print_state("  start", state);
        if is_landed(vessel) {
            println!("  end  : surface-fixed (rides planetary rotation, surface frame)");
            if let Some(vv) = vessel {
                let (lat_d, lon_d, alt) = physics::bridge::landed_surface_params(vv);
                let rot0 = eph_save.rotation_angle(primary, &end_mjd).unwrap_or(0.0);
                let mut lsim = physics::VesselSim::landed(
                    physics::VesselConfig::default(),
                    physics::Primary::from_body(body),
                    lat_d.to_radians(),
                    lon_d.to_radians(),
                    alt,
                    rot0,
                );
                // T61: carry declared gear so --save-out keeps TOUCHDOWN
                // records (the writer serialises from the sim).
                lsim.touchdown_points = physics::bridge::touchdown_points(vv);
                save_list.push((name.clone(), primary.to_string(), lsim));
            }
            continue;
        }
        let sources = [newton::GravitySource::from_body(body, Vec3::ZERO)];
        let end = (0..opts.steps).fold(*state, |s, _| newton::step(s, opts.dt, &sources));
        print_state("  end  ", &end);
        let mut osim = physics::VesselSim::orbital(
            physics::VesselConfig::default(),
            physics::Primary::from_body(body),
            end,
        );
        if let Some(vv) = vessel {
            // T61: gear passthrough for the save round-trip (see landed arm).
            osim.touchdown_points = physics::bridge::touchdown_points(vv);
        }
        save_list.push((name.clone(), primary.to_string(), osim));
        // Free-fall under a point mass never escapes to nonsense; a blow-up
        // here means the propagator or input frame is wrong.
        if !end.pos.x.is_finite()
            || !end.vel.x.is_finite()
            || end.pos.norm() > 10.0 * state.pos.norm().max(body.radius * 2.0)
        {
            eprintln!("error: {name} state diverged — propagator or frame bug");
            return 1;
        }
    }
    let mut end_clock = clock;
    end_clock.advance(opts.dt * opts.steps as f64);
    println!(
        "FINAL MJD {:.7} ({})",
        end_clock.mjd.0,
        end_clock.mjd.to_iso8601()
    );
    if states.len() < scenario.vessels.len() {
        println!(
            "NOTE: {} of {} vessels had no simulatable state",
            scenario.vessels.len() - states.len(),
            scenario.vessels.len()
        );
    }
    if let Some(out) = &opts.save_out {
        let focus_name = scenario.focus.as_ref().and_then(|f| f.ship.clone());
        let refs: Vec<(&str, &str, &physics::VesselSim)> = save_list
            .iter()
            .map(|(n, b, s)| (n.as_str(), b.as_str(), s))
            .collect();
        let text = physics::to_scn_text(&refs, end_clock.mjd, focus_name.as_deref());
        if let Err(e) = std::fs::write(out, &text) {
            eprintln!("error: --save-out {out}: {e}");
            return 1;
        }
        println!("SAVED {} vessels -> {out}", save_list.len());
    }
    0
}

/// `agc-sim <scn> [--port N] [--headless-demo] [--udp] [--dt S] [--rate HZ]
/// [--mass kg] [--thrust N] [--isp s] [--burn-time S]` — T19 AGC TCP bridge:
/// serve the first Orbit/Orbiting vessel's [`physics::VesselSim`] to one
/// external client over the NASSP-derived JSON-lines protocol (agc crate).
/// `--udp` switches to T21 native byte-exact NASSP DSKYOut UDP datagrams.
/// `--headless-demo` binds an ephemeral port and runs an in-process scripted
/// client (connect -> prograde -> throttle 0.5 -> burn -> cutoff ->
/// retrograde -> shutdown), printing the final orbit line; under `--udp` it
/// instead sends one keystroke datagram and prints the first DSKYOut
/// display datagram back.
fn cmd_agc_sim(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("error: agc-sim needs a .scn path");
        return 1;
    };
    let mut opts = agc::ServerOptions::default();
    let mut demo = false;
    let mut mass = 10_000.0_f64;
    let mut thrust = 10_000.0_f64;
    let mut isp = 300.0_f64;
    let mut burn_time = 45.0_f64;
    let mut i = 1;
    while i < args.len() {
        let (flag, val) = (args[i].as_str(), args.get(i + 1).cloned());
        if flag == "--headless-demo" {
            demo = true;
            i += 1;
            continue;
        }
        if flag == "--udp" {
            opts.udp = true;
            i += 1;
            continue;
        }
        let Some(v) = val else {
            eprintln!("error: {flag} needs a value");
            return 1;
        };
        match flag {
            "--port" => match v.parse() {
                Ok(p) => opts.port = p,
                Err(_) => {
                    eprintln!("error: --port needs a number");
                    return 1;
                }
            },
            "--dt" => match v.parse() {
                Ok(x) if x > 0.0 => opts.dt = x,
                _ => {
                    eprintln!("error: --dt needs a positive number");
                    return 1;
                }
            },
            "--rate" => match v.parse() {
                Ok(x) if x > 0.0 => opts.telemetry_hz = x,
                _ => {
                    eprintln!("error: --rate needs a positive Hz");
                    return 1;
                }
            },
            "--burn-time" => match v.parse() {
                Ok(x) if x > 0.0 => burn_time = x,
                _ => {
                    eprintln!("error: --burn-time needs positive seconds");
                    return 1;
                }
            },
            "--mass" | "--thrust" | "--isp" => match v.parse::<f64>() {
                Ok(x) if x > 0.0 => match flag {
                    "--mass" => mass = x,
                    "--thrust" => thrust = x,
                    _ => isp = x,
                },
                _ => {
                    eprintln!("error: {flag} needs a positive number");
                    return 1;
                }
            },
            _ => {
                eprintln!("error: unknown flag {flag}");
                return 1;
            }
        }
        i += 2;
    }
    let Ok(scenario) = load(path) else {
        return 1;
    };
    let system = sol();
    let start_mjd = scenario.environment.date.unwrap_or(obcore::Mjd::new(0.0));
    let focus_body = physics::bridge::focus_body(&scenario);
    let focus_body = focus_body.as_deref();
    let Some(vessel) = scenario
        .vessels
        .iter()
        .find(|v| matches!(status_kind(v).as_deref(), Some("orbit") | Some("orbiting")))
    else {
        eprintln!("error: agc-sim needs a vessel with STATUS Orbit/Orbiting");
        return 1;
    };
    let body_name = primary_body(vessel, focus_body);
    let Some(body) = system.lookup(body_name) else {
        eprintln!("error: frame body {body_name} not in registry");
        return 1;
    };
    let states = physics::bridge::initial_states(&scenario, &system, &start_mjd);
    let Some((_, state)) = states.iter().find(|(n, _)| *n == vessel.name) else {
        eprintln!("error: {} has no initial state", vessel.name);
        return 1;
    };
    let config = physics::VesselConfig {
        mass,
        fuel_mass: (mass * 0.2).min(mass),
        thrust_n: thrust,
        isp_s: isp,
        ..Default::default()
    };
    let sim = physics::VesselSim::orbital(config, physics::Primary::from_body(body), *state);
    if demo {
        opts.port = 0; // ephemeral: race-free for tests
    }
    let Ok(server) = agc::AgcServer::bind(&opts) else {
        eprintln!("error: could not bind port {}", opts.port);
        return 1;
    };
    println!(
        "AGC-SIM {path} vessel={} (frame: {body_name}) port={} dt={}s rate={}Hz{}",
        vessel.name,
        server.port(),
        opts.dt,
        opts.telemetry_hz,
        if demo { " [headless-demo]" } else { "" }
    );
    let mjd0 = start_mjd.0;
    let port = server.port();
    let server_opts = opts.clone();
    let server_sim = sim.clone();
    let stop_h = server.stop_handle();
    let handle = std::thread::spawn(move || server.run(server_sim, mjd0, &server_opts));
    let rc = if demo {
        let rc = if opts.udp {
            let rc = agc_udp_demo_client(port);
            // UDP has no disconnect: stop the server after the demo exchange
            stop_h.store(true, std::sync::atomic::Ordering::SeqCst);
            rc
        } else {
            agc_demo_client(port, &sim, burn_time)
        };
        let _ = handle.join();
        rc
    } else {
        // blocking serve mode: runs until a `shutdown` command or kill
        let _ = handle.join();
        0
    };
    rc
}

/// In-process scripted "NASSP client" for `--headless-demo`: connects to the
/// freshly bound bridge, sends the scripted command sequence over the wire
/// only, waits on telemetry pacing, and prints one final orbit line derived
/// from the last telemetry message.
fn agc_demo_client(port: u16, sim: &physics::VesselSim, burn_time: f64) -> i32 {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    let Ok(sock) = TcpStream::connect(("127.0.0.1", port)) else {
        eprintln!("error: demo client could not connect to port {port}");
        return 1;
    };
    let mut write = match sock.try_clone() {
        Ok(s) => s,
        Err(_) => return 1,
    };
    let mut reader = BufReader::new(sock);
    let send = |msg: &agc::Msg, w: &mut TcpStream| -> std::io::Result<()> {
        w.write_all(agc::encode(msg).as_bytes())?;
        w.write_all(b"\n")?;
        w.flush()
    };
    // scripted sequence — commands travel the wire, nothing touches the sim
    let script_open = [
        agc::Command::Attitude("prograde".into()),
        agc::Command::Rcs("none".into()),
        // 0.5 throttle for `burn_time` *sim* seconds: server auto-cutoffs
        agc::Command::Throttle {
            level: 0.5,
            dur: Some(burn_time),
        },
    ];
    for c in script_open {
        if send(&c.to_msg(), &mut write).is_err() {
            eprintln!("error: demo client write failed");
            return 1;
        }
    }
    let mut line = String::new();
    let mut first: Option<agc::Msg> = None;
    let mut last: Option<agc::Msg> = None;
    let mut burned = false;
    for _ in 0..200_000 {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            eprintln!("error: telemetry stream ended early");
            return 1;
        }
        let Ok(msg) = agc::decode(line.trim()) else {
            continue;
        };
        if msg.msg != "telemetry" {
            continue;
        }
        let g = |k: &str| msg.get(k).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
        if first.is_none() {
            first = Some(msg.clone());
        }
        last = Some(msg.clone());
        if !burned && g("t") >= burn_time + 5.0 {
            burned = true;
            for c in [
                agc::Command::Cutoff,
                agc::Command::Attitude("retrograde".into()),
            ] {
                if send(&c.to_msg(), &mut write).is_err() {
                    return 1;
                }
            }
        } else if last
            .as_ref()
            .map(|m| m.get("attmode").and_then(|v| v.as_str()) == Some("retrograde"))
            .unwrap_or(false)
        {
            // one coast message after retrograde latched, then done
            break;
        }
    }
    if !burned {
        eprintln!("error: burn never reached t={burn_time}s");
        return 1;
    }
    let (Some(first), Some(last)) = (first, last) else {
        eprintln!("error: no telemetry received");
        return 1;
    };
    let _ = send(&agc::Command::Shutdown.to_msg(), &mut write);
    // drain until the server closes: closing early would RST away the
    // shutdown line still queued on the server socket
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
    let (mu, rb) = (sim.primary.mu, sim.primary.radius);
    let (ap0, _) = apsis_from_telemetry(&first, mu, rb);
    let (ap, pe) = apsis_from_telemetry(&last, mu, rb);
    let g = |m: &agc::Msg, k: &str| m.get(k).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
    println!(
        "TELEMETRY last: t={:.1}s mjd={:.7} alt={:.0}m vel={:.1}m/s attmode={} throttle={:.2}",
        g(&last, "t"),
        g(&last, "mjd"),
        g(&last, "alt"),
        g(&last, "vel"),
        last.get("attmode").and_then(|v| v.as_str()).unwrap_or("?"),
        g(&last, "throttle")
    );
    println!(
        "FINAL ORBIT apogee_alt={:.1} km perigee_alt={:.1} km (apogee raised {:+.1} km over {:.0}s prograde burn @ 0.5 throttle, via TCP commands only)",
        ap / 1e3,
        pe / 1e3,
        (ap - ap0) / 1e3,
        burn_time
    );
    0
}

/// In-process fake UDP client for `--headless-demo --udp` (T21): sends one
/// raw NASSP keystroke datagram (`"v"` = VERB, `dsky.cpp:283-284`), reads
/// the first native DSKYOut display datagram back (`dsky.cpp:1535-1567`),
/// prints the parsed block field-by-field, then requests shutdown.
fn agc_udp_demo_client(port: u16) -> i32 {
    use std::net::UdpSocket;
    use std::time::Duration;
    let sock = match UdpSocket::bind(("127.0.0.1", 0)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: UDP demo client bind: {e}");
            return 1;
        }
    };
    if sock
        .set_read_timeout(Some(Duration::from_secs(10)))
        .is_err()
    {
        eprintln!("error: UDP demo client set_read_timeout");
        return 1;
    }
    if sock.send_to(b"v", ("127.0.0.1", port)).is_err() {
        eprintln!("error: UDP demo client sendto port {port} failed");
        return 1;
    }
    let mut buf = [0u8; 1024];
    let (n, from) = match sock.recv_from(&mut buf) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("error: UDP demo client: no DSKYOut datagram within 10 s: {e}");
            return 1;
        }
    };
    let text = String::from_utf8_lossy(&buf[..n]);
    let msg = match agc::decode_nassp(&text) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: undecodable DSKYOut datagram: {e}");
            println!("{text}");
            return 1;
        }
    };
    println!("DSKYOUT {from} {} bytes, {} fields:", n, msg.fields.len());
    println!("{text}");
    for (k, v) in &msg.fields {
        println!("  {k} = \"{}\"", v.as_str().unwrap_or("?"));
    }
    let _ = sock.send_to(
        agc::encode(&agc::Command::Shutdown.to_msg()).as_bytes(),
        ("127.0.0.1", port),
    );
    0
}

/// Apogee/perigee altitude [m] from telemetry fields (vis-viva + angular
/// momentum; same relations as physics::kepler::state_to_kepler).
fn apsis_from_telemetry(m: &agc::Msg, mu: f64, body_radius: f64) -> (f64, f64) {
    let g = |k: &str| m.get(k).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
    let r = g("alt") + body_radius;
    let v = g("vel");
    let eps = v * v / 2.0 - mu / r;
    let a = -mu / (2.0 * eps);
    let h = r * g("vtan");
    let p = h * h / mu;
    let e = (1.0 - p / a).max(0.0).sqrt();
    (a * (1.0 + e) - body_radius, a * (1.0 - e) - body_radius)
}

/// Body whose centre-frame the bridge placed this vessel in — see
/// [`physics::bridge::primary_body`] (moved there in T16 so the scenario
/// renderer shares the one rule).
fn primary_body(v: &Vessel, focus_body: Option<&str>) -> &'static str {
    physics::bridge::primary_body(v, focus_body)
}

fn print_state(label: &str, s: &BodyState) {
    println!(
        "{label}: pos = ({:.1}, {:.1}, {:.1}) m   vel = ({:.3}, {:.3}, {:.3}) m/s",
        s.pos.x, s.pos.y, s.pos.z, s.vel.x, s.vel.y, s.vel.z
    );
}

/// Hand-rolled parse for `render-msh`: `<file> --out X [--texture T]
/// [--width N] [--height N]`.
struct RenderOpts {
    path: String,
    out: String,
    texture: Option<String>,
    width: u32,
    height: u32,
}

fn parse_render_opts(args: &[String]) -> Result<RenderOpts, ()> {
    let Some(path) = args.first() else {
        eprintln!("error: render-msh needs a .msh path");
        return Err(());
    };
    let mut opts = RenderOpts {
        path: path.clone(),
        out: String::new(),
        texture: None,
        width: 128,
        height: 128,
    };
    let mut i = 1;
    while i < args.len() {
        let (flag, val) = (args[i].as_str(), args.get(i + 1).cloned());
        let Some(v) = val else {
            eprintln!("error: {flag} needs a value");
            return Err(());
        };
        match flag {
            "--out" => opts.out = v,
            "--texture" => opts.texture = Some(v),
            "--width" | "--height" => match v.parse::<u32>() {
                Ok(n) if n > 0 && n <= 4096 => {
                    if flag == "--width" {
                        opts.width = n
                    } else {
                        opts.height = n
                    }
                }
                _ => {
                    eprintln!("error: {flag} must be 1..=4096, got {v:?}");
                    return Err(());
                }
            },
            other => {
                eprintln!("error: unknown option {other:?}");
                return Err(());
            }
        }
        i += 2;
    }
    if opts.out.is_empty() {
        eprintln!("error: render-msh needs --out out.png");
        return Err(());
    }
    Ok(opts)
}

fn cmd_render_msh(args: &[String]) -> i32 {
    let Ok(opts) = parse_render_opts(args) else {
        return 1;
    };
    let mesh = match msh::parse_file(&opts.path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let mut r = match renderer::Renderer::headless(opts.width, opts.height) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    println!("ADAPTER: {}", r.adapter_name());
    let gpu = r.upload_mesh(&mesh);
    // --texture overrides every group; otherwise the mesh's own TEXTURES
    // table is resolved under <ORBITER_REF>/Textures (missing -> white).
    let textures = match &opts.texture {
        Some(t) => match renderer::load_rgba(t) {
            Ok(img) => {
                let mut set = renderer::TextureSet {
                    textures: Vec::new(),
                    group_texture: vec![None; mesh.groups.len()],
                    group_night: Vec::new(),
                };
                set.textures.push(r.upload_image(&img));
                for g in &mut set.group_texture {
                    *g = Some(0);
                }
                set
            }
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        },
        None => r.load_mesh_textured(&mesh, ref_root().join("Textures")),
    };
    let item = renderer::DrawItem {
        mesh: &gpu,
        transform: renderer::ModelTransform::IDENTITY,
        albedo: renderer::MESH_COLOR,
        textures: Some(&textures),
        light_dir: [0.0; 3],
        lit: true,
        light_override: false,
        transparent: false,
    };
    let img = r.render_items(&[item], [0.01, 0.01, 0.02, 1.0]);
    if let Err(e) = renderer::save_png(&opts.out, opts.width, opts.height, &img) {
        eprintln!("error: {e}");
        return 1;
    }
    println!(
        "RENDERED {} ({} groups, {} textures) -> {} {}x{}",
        opts.path,
        mesh.groups.len(),
        textures.textures.len(),
        opts.out,
        opts.width,
        opts.height
    );
    0
}

/// T13: solar-system scene render. `render-scene <ISO8601> [--focus Body]
/// [--distance km] --out out.png [--width N --height N] [--all]`.
/// `--distance` is altitude above the focus body surface [km] (camera to
/// centre = radius + distance); `--all` ignores focus/distance and draws
/// the ecliptic top-down locator view from 3 AU.
fn cmd_render_scene(args: &[String]) -> i32 {
    let Some(iso) = args.first() else {
        eprintln!("error: render-scene needs an ISO8601 date, e.g. 2016-04-14T16:00Z");
        return 1;
    };
    let Ok(mjd) = obcore::Mjd::parse_iso8601(iso) else {
        eprintln!("error: bad ISO8601 {iso:?}");
        return 1;
    };
    let mut focus = "Earth".to_string();
    let mut dist_km = 20_000.0f64;
    let mut out = String::new();
    let (mut width, mut height) = (512u32, 512u32);
    let mut all = false;
    let mut vsop87e: Option<String> = None;
    let mut de440s: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--all" => {
                all = true;
                i += 1;
            }
            flag => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("error: {flag} needs a value");
                    return 1;
                };
                match flag {
                    "--focus" => focus = v.clone(),
                    "--out" => out = v.clone(),
                    "--vsop87e" => vsop87e = Some(v.clone()),
                    "--de440s" => de440s = Some(v.clone()),
                    "--distance" => match v.parse() {
                        Ok(d) if d > 0.0 => dist_km = d,
                        _ => {
                            eprintln!("error: --distance must be > 0 km, got {v:?}");
                            return 1;
                        }
                    },
                    "--width" | "--height" => match v.parse::<u32>() {
                        Ok(n) if n > 0 && n <= 4096 => {
                            if flag == "--width" {
                                width = n
                            } else {
                                height = n
                            }
                        }
                        _ => {
                            eprintln!("error: {flag} must be 1..=4096, got {v:?}");
                            return 1;
                        }
                    },
                    other => {
                        eprintln!("error: unknown option {other:?}");
                        return 1;
                    }
                }
                i += 2;
            }
        }
    }
    if out.is_empty() {
        eprintln!("error: render-scene needs --out out.png");
        return 1;
    }
    let Some(eph) = build_eph(vsop87e.as_deref(), de440s.as_deref()) else {
        return 1;
    };
    if !all && !renderer::focus_ok(&eph, &focus) {
        eprintln!("error: --focus {focus:?} has no ephemeris position + texture map");
        return 1;
    }
    let mut r = match renderer::Renderer::headless(width, height) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    println!("ADAPTER: {}", r.adapter_name());
    let dir = std::env::var("ORBITER_ASSETS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"));
    let scene = match renderer::SolarSystemScene::new(&r, &dir.join("textures/planetary")) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e} (set ORBITER_ASSETS if the asset tree lives elsewhere)");
            return 1;
        }
    };
    let view = if all {
        renderer::overview_view(&eph, &mjd, 3.0 * renderer::AU, width, height)
    } else {
        let radius = eph.body(&focus).map(|b| b.radius).unwrap_or(0.0);
        renderer::closeup_view(&eph, &mjd, &focus, radius + dist_km * 1000.0)
    };
    let px = scene.render(&mut r, &eph, &mjd, &view);
    if let Err(e) = renderer::save_png(&out, width, height, &px) {
        eprintln!("error: {e}");
        return 1;
    }
    println!(
        "RENDERED scene {} focus {} -> {} {}x{}",
        mjd.to_iso8601(),
        if all { "ALL(top-down 3 AU)" } else { &focus },
        out,
        width,
        height
    );
    0
}

/// T16: render a real upstream scenario end-to-end:
/// `render <file.scn> --out X.png [--cam earth|system] [--width N] [--height N]`
/// (default 1280x720). `--cam earth` (default): camera 800 km above the focus
/// vessel's base-body limb, focus vessel centered-left
/// ([`renderer::earth_view`]); `--cam system`: T13 `--all`-style ecliptic
/// top-down from 3 AU. Scenarios without `Date` render at the J2000 epoch
/// MJD 51545.0 (noted on stdout). Vessel meshes resolve by CLASSNAME from
/// `<ORBITER_REF>/Meshes` (unresolved classes warn to stderr and draw a
/// fallback sphere).
fn cmd_render(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("error: render needs a .scn path");
        return 1;
    };
    let Ok(scenario) = load(path) else { return 1 };
    let mut out = String::new();
    let mut cam = "earth".to_string();
    let mut vsop87e: Option<String> = None;
    let mut de440s: Option<String> = None;
    let (mut width, mut height) = (1280u32, 720u32);
    let mut i = 1;
    while i < args.len() {
        let (flag, val) = (args[i].as_str(), args.get(i + 1).cloned());
        let Some(v) = val else {
            eprintln!("error: {flag} needs a value");
            return 1;
        };
        match flag {
            "--out" => out = v,
            "--vsop87e" => vsop87e = Some(v),
            "--de440s" => de440s = Some(v),
            "--cam" => {
                if v != "earth" && v != "system" {
                    eprintln!("error: --cam must be earth|system, got {v:?}");
                    return 1;
                }
                cam = v;
            }
            "--width" | "--height" => match v.parse::<u32>() {
                Ok(n) if n > 0 && n <= 4096 => {
                    if flag == "--width" {
                        width = n
                    } else {
                        height = n
                    }
                }
                _ => {
                    eprintln!("error: {flag} must be 1..=4096, got {v:?}");
                    return 1;
                }
            },
            other => {
                eprintln!("error: unknown option {other:?}");
                return 1;
            }
        }
        i += 2;
    }
    if out.is_empty() {
        eprintln!("error: render needs --out out.png");
        return 1;
    }
    // shortcut: scenarios without a Date (upstream "The Solar System" ones)
    // render at the VSOP87 data epoch; upgrade when scenario defaults land.
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    if scenario.environment.date.is_none() {
        println!("NOTE: scenario has no Date — rendering at J2000 MJD 51545.0");
    }
    let Some(eph) = build_eph(vsop87e.as_deref(), de440s.as_deref()) else {
        return 1;
    };
    let mut r = match renderer::Renderer::headless(width, height) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    println!("ADAPTER: {}", r.adapter_name());
    let dir = std::env::var("ORBITER_ASSETS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"));
    let scene = match renderer::SolarSystemScene::new(&r, &dir.join("textures/planetary")) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e} (set ORBITER_ASSETS if the asset tree lives elsewhere)");
            return 1;
        }
    };
    let models = renderer::VesselModels::new(&r, &[ref_root()], &scenario.vessels);
    let view = if cam == "system" {
        renderer::overview_view(&eph, &mjd, 3.0 * renderer::AU, width, height)
    } else {
        let focus_name = scenario
            .focus
            .as_ref()
            .and_then(|f| f.ship.clone())
            .or_else(|| scenario.vessels.first().map(|v| v.name.clone()));
        let states = physics::bridge::initial_states(&scenario, &eph.system, &mjd);
        let Some((name, state)) = focus_name
            .as_ref()
            .and_then(|f| states.iter().find(|(n, _)| n == f))
            .or_else(|| states.first())
        else {
            eprintln!("error: no vessel in {path} has a simulatable state for --cam earth");
            return 1;
        };
        let vessel = scenario.vessels.iter().find(|v| v.name == *name).unwrap();
        let focus_body = physics::bridge::focus_body(&scenario);
        let base = physics::bridge::primary_body(vessel, focus_body.as_deref());
        let Some(pos) = renderer::vessel_ecliptic_pos(&eph, &mjd, base, &state.pos) else {
            eprintln!("error: focus vessel {name} base {base} has no ephemeris position");
            return 1;
        };
        match renderer::earth_view(&eph, &mjd, base, &pos) {
            Some(v) => v,
            None => {
                eprintln!("error: earth camera needs base {base} with an ephemeris position");
                return 1;
            }
        }
    };
    // earth = locator render (vessels need pixels); system = true scale.
    let vessel_min_px = if cam == "earth" { Some(30.0) } else { None };
    let items = renderer::scenario_items(
        &scene,
        &models,
        &eph,
        &mjd,
        &scenario,
        &view,
        height,
        vessel_min_px,
    );
    renderer::apply_view(&mut r, &view);
    let px = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    if let Err(e) = renderer::save_png(&out, width, height, &px) {
        eprintln!("error: {e}");
        return 1;
    }
    println!(
        "RENDERED scenario {path} {} cam={cam} vessels={} unresolved_classes={} -> {out} {width}x{height}",
        mjd.to_iso8601(),
        scenario.vessels.len(),
        models.unresolved.len()
    );
    0
}

fn cmd_bodies() -> i32 {
    println!(
        "{:<10} {:<10} {:>14} {:>18}  parent",
        "NAME", "(alias)", "RADIUS [m]", "MU [m3/s2]"
    );
    for b in sol().bodies {
        let Body {
            name,
            parent,
            radius,
            mu,
            ..
        } = b;
        // Legacy 2016 name for the Moon is Luna (see planetary::sol citation).
        let alias = if name.eq_ignore_ascii_case("Moon") {
            "Luna"
        } else {
            ""
        };
        println!(
            "{name:<10} {alias:<10} {radius:>14.0} {mu:>18.6e}  {}",
            parent.unwrap_or("-")
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_token_scan_finds_paths_and_dedupes() {
        let raw =
            "MESH Meshes/Cyl.msh MESH Meshes/Cyl.MSH\nMESH Meshes/Other.gl\nTEXT Meshes/NoExt\n";
        assert_eq!(mesh_refs(raw), vec!["Meshes/Cyl.msh".to_string()]);
    }
}

/// `lua-run <file.lua> [--ticks N] [--dt S]` — T26 scenario Lua host:
/// run the script's setup chunk, step the sim `ticks` frames of `dt` s
/// (calling `tick(dt)` each frame), then print the captured `obiter.log`
/// lines verbatim. Nonzero exit + `error:` line on any script failure.
fn cmd_lua_run(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("error: lua-run needs a .lua path");
        return 1;
    };
    let (mut ticks, mut dt) = (1usize, 1.0f64);
    let mut i = 1;
    while i < args.len() {
        let (flag, val) = (args[i].as_str(), args.get(i + 1).cloned());
        let Some(v) = val else {
            eprintln!("error: {flag} needs a value");
            return 1;
        };
        match flag {
            "--ticks" => match v.parse() {
                Ok(n) => ticks = n,
                Err(_) => {
                    eprintln!("error: --ticks must be an integer, got {v:?}");
                    return 1;
                }
            },
            "--dt" => match v.parse() {
                Ok(x) if x > 0.0 => dt = x,
                _ => {
                    eprintln!("error: --dt must be a positive number, got {v:?}");
                    return 1;
                }
            },
            _ => {
                eprintln!("error: unknown lua-run flag {flag}");
                return 1;
            }
        }
        i += 2;
    }
    let Ok(src) = std::fs::read_to_string(path) else {
        eprintln!("error: cannot read {path}");
        return 1;
    };
    let host = script::ScriptHost::new();
    if let Err(e) = host
        .load_script(path, &src)
        .and_then(|()| host.run(ticks, dt))
    {
        eprintln!("error: {e}");
        return 1;
    }
    for line in host.log_lines() {
        println!("{line}");
    }
    0
}

/// T33 — `agc-yaagc <file.scn> [--agc-host addr:port] [--demo]`: connect to
/// a RUNNING AGC emulator's yaAGC-compat DSKY socket (we are the TCP client;
/// ragc/yaAGC are the servers on 127.0.0.1:19697 — see `agc::yaagc` module
/// docs) and print the decoded VERB/NOUN/PROG + lamps once per second.
/// Deliberately never spawns an emulator: the CLI stays pure. `--demo`
/// scripts the keystrokes V 1 6 N 6 5 PRO (yaDSKY key codes,
/// `agc::yaagc::keys`), waits for VERB 16 / NOUN 65 on the display, sends
/// KEY REL, then keeps printing the resulting display. The `<scn>` names
/// the console's vessel context, shown for identification only.
fn cmd_agc_yaagc(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("error: agc-yaagc needs a .scn path");
        return 1;
    };
    let mut host = agc::DEFAULT_DSKY_ADDR.to_string();
    let mut demo = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--demo" => {
                demo = true;
                i += 1;
            }
            "--agc-host" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("error: --agc-host needs a value");
                    return 1;
                };
                host = v.clone();
                i += 2;
            }
            f => {
                eprintln!("error: unknown flag {f}");
                return 1;
            }
        }
    }
    let scenario = load(path);
    let vessel = scenario
        .as_ref()
        .ok()
        .and_then(|s| s.vessels.first())
        .map(|v| v.name.clone())
        .unwrap_or_else(|| "-".into());
    let Ok(mut link) = agc::AgcYaagcLink::connect(host.as_str()) else {
        eprintln!("error: cannot connect to AGC DSKY at {host} (is the emulator running?)");
        return 1;
    };
    println!("AGC-YAAGC {path} console-vessel={vessel} -> DSKY {host}");

    if demo {
        // Scripted V16 N65 PRO + KEY REL. Keys are sent one at a time with
        // ticks between, so the V/N entry phase is observable BEFORE the
        // PRO packet is processed (after execution the pinball game clears
        // the VERB/NOUN fields, so polling only post-PRO would race).
        use agc::yaagc::keys;
        for k in [
            keys::VERB,
            keys::digit(1),
            keys::digit(6),
            keys::NOUN,
            keys::digit(6),
            keys::digit(5),
        ] {
            if link.press_key(k).is_err() {
                eprintln!("error: AGC dropped the connection");
                return 1;
            }
            let _ = link.tick();
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let seen = link
            .wait_display(16, 65, std::time::Duration::from_secs(60))
            .unwrap_or(false);
        let d = link.display().clone();
        print_dsky("entry", &d);
        if !seen {
            eprintln!("error: VERB 16 / NOUN 65 not displayed within 60 s");
            return 1;
        }
        let _ = link.press_pro();
        let _ = link.press_key(keys::KEY_REL);
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            let _ = link.tick();
            print_dsky("post-PRO", link.display());
        }
        println!(
            "AGC-YAAGC demo OK: verb={} noun={}",
            fmt_opt(d.verb),
            fmt_opt(d.noun)
        );
        return 0;
    }

    loop {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        let _ = link.tick();
        print_dsky("display", link.display());
    }
}

fn fmt_opt(v: Option<u8>) -> String {
    v.map(|x| format!("{x:02}")).unwrap_or_else(|| "--".into())
}

fn print_dsky(tag: &str, d: &agc::DskyDisplay) {
    println!(
        "{tag}: verb={} noun={} prog={} lamps=[{}]",
        fmt_opt(d.verb),
        fmt_opt(d.noun),
        fmt_opt(d.prog),
        d.lamp_names().join(", ")
    );
}
