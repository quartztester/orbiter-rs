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
//! - `help`   — usage.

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
         \x20 bodies                                      list the Sol body registry\n\
         \x20 help                                        this text"
    );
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

fn cmd_info(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("error: info needs a .scn path");
        return 1;
    };
    let Ok(scenario) = load(path) else { return 1 };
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
        scenario.focus.as_ref().and_then(|f| f.ship.as_deref()).unwrap_or("none")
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
        if low.contains("meshes/") && low.ends_with(".msh") && !refs.iter().any(|r| r.eq_ignore_ascii_case(tok)) {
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
    println!("MESHES ({} referenced, resolved under {}):", refs.len(), root.display());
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
}

/// True for legacy `STATUS Landed <body>` grammar. shortcut: no surface
/// frame/ground contact until M3 — simulate() reports these surface-fixed
/// instead of free-falling them through the body centre.
fn is_landed(v: Option<&Vessel>) -> bool {
    v.and_then(|v| v.status.as_ref())
        .and_then(|s| s.text.as_deref())
        .map(|t| t.split_whitespace().next().unwrap_or("").eq_ignore_ascii_case("Landed"))
        .unwrap_or(false)
}

/// Hand-rolled arg parse: `<file> [--dt N] [--steps N]`.
fn parse_sim_opts(args: &[String]) -> Result<SimOpts, ()> {
    let Some(path) = args.first() else {
        eprintln!("error: simulate needs a .scn path");
        return Err(());
    };
    let mut opts = SimOpts { path: path.clone(), dt: 100.0, steps: 360 };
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
                _ => { eprintln!("error: --dt must be a positive number, got {v:?}"); return Err(()); }
            },
            "--steps" => match v.parse() {
                Ok(steps) => opts.steps = steps,
                Err(_) => { eprintln!("error: --steps must be an integer, got {v:?}"); return Err(()); }
            },
            other => { eprintln!("error: unknown option {other:?}"); return Err(()); }
        }
        i += 2;
    }
    Ok(opts)
}

fn cmd_simulate(args: &[String]) -> i32 {
    let Ok(opts) = parse_sim_opts(args) else { return 1 };
    let Ok(scenario) = load(&opts.path) else { return 1 };
    let system = sol();
    let start_mjd = scenario.environment.date.unwrap_or(obcore::Mjd::new(0.0));
    let clock = SimTime::new(start_mjd);
    let states = bridge::initial_states(&scenario, &system);
    // Frame body for BASE_STATE vessels = body of the focus ship (see primary_body).
    let focus_body_name: Option<String> = scenario
        .focus
        .as_ref()
        .and_then(|f| f.ship.as_deref())
        .and_then(|ship| scenario.vessels.iter().find(|v| v.name == ship))
        .and_then(|v| v.status.as_ref())
        .and_then(|s| {
            s.fields
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("BASE"))
                .map(|(_, val)| val.trim().to_string())
                .or_else(|| {
                    s.text
                        .as_deref()
                        .and_then(|t| t.split_whitespace().nth(1))
                        .map(str::to_string)
                })
        });
    let focus_body = focus_body_name.as_deref();
    println!(
        "SIMULATE {path} dt={dt}s steps={steps} (RK4, static-body gravity)",
        path = opts.path,
        dt = opts.dt,
        steps = opts.steps
    );
    println!("START MJD {:.7} ({})", start_mjd.0, start_mjd.to_iso8601());
    for (name, state) in &states {
        let vessel = scenario.vessels.iter().find(|v| v.name == *name);
        let primary = vessel.map(|v| primary_body(v, focus_body)).unwrap_or("Sun");
        let body = system.lookup(primary).unwrap_or(system.lookup("Sun").unwrap());
        println!("VESSEL {name} (frame: {primary})");
        print_state("  start", state);
        if is_landed(vessel) {
            println!("  end  : surface-fixed (no ground contact until M3 surface frames)");
            continue;
        }
        let sources = [newton::GravitySource::from_body(body, Vec3::ZERO)];
        let end = (0..opts.steps).fold(*state, |s, _| newton::step(s, opts.dt, &sources));
        print_state("  end  ", &end);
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
    0
}

/// Body whose centre-frame the bridge placed this vessel in. Legacy
/// `STATUS <kind> <body>` names it directly; BASE_STATE vessels are
/// base-relative upstream, so the scenario focus body is the frame —
/// shortcut: Sun frame only when the focus body is unresolvable; replace
/// with real base-attached frames + ephemerides.
fn primary_body(v: &Vessel, focus_body: Option<&str>) -> &'static str {
    if let Some(text) = v.status.as_ref().and_then(|s| s.text.as_deref()) {
        let mut words = text.split_whitespace();
        let _kind = words.next();
        if let Some(body) = words.next() {
            if let Some(b) = sol().lookup(body) {
                return b.name;
            }
        }
    }
    if let Some(name) = focus_body {
        if let Some(b) = sol().lookup(name) {
            return b.name;
        }
    }
    "Sun"
}

fn print_state(label: &str, s: &BodyState) {
    println!(
        "{label}: pos = ({:.1}, {:.1}, {:.1}) m   vel = ({:.3}, {:.3}, {:.3}) m/s",
        s.pos.x, s.pos.y, s.pos.z, s.vel.x, s.vel.y, s.vel.z
    );
}

fn cmd_bodies() -> i32 {
    println!("{:<10} {:<10} {:>14} {:>18}  parent", "NAME", "(alias)", "RADIUS [m]", "MU [m3/s2]");
    for b in sol().bodies {
        let Body { name, parent, radius, mu, .. } = b;
        // Legacy 2016 name for the Moon is Luna (see planetary::sol citation).
        let alias = if name.eq_ignore_ascii_case("Moon") { "Luna" } else { "" };
        println!("{name:<10} {alias:<10} {radius:>14.0} {mu:>18.6e}  {}", parent.unwrap_or("-"));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_token_scan_finds_paths_and_dedupes() {
        let raw = "MESH Meshes/Cyl.msh MESH Meshes/Cyl.MSH\nMESH Meshes/Other.gl\nTEXT Meshes/NoExt\n";
        assert_eq!(mesh_refs(raw), vec!["Meshes/Cyl.msh".to_string()]);
    }
}
