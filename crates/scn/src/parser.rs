// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Line-oriented tokenizer + tolerant recursive parser for Orbiter .scn files.

use crate::{
    Attitude, BaseState, DescKind, Description, DockInfo, Environment, ExtraBlock, Focus, Fuel,
    Scenario, ScnElements, ScnError, Status, TDPoint, Thrust, Vessel,
};
use obcore::{Mjd, Vec3};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Parse a scenario file from disk. Non-UTF-8 bytes are decoded lossily:
/// upstream 2024 saves carry Windows-1252 punctuation (e.g. 0xB0 '°') in
/// free text, and losing one glyph beats failing the whole file.
pub fn parse_file(path: impl AsRef<Path>) -> Result<Scenario, ScnError> {
    let path = path.as_ref();
    let bytes = fs::read(path).map_err(|e| ScnError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    let text = String::from_utf8_lossy(&bytes);
    parse_str(&text)
}

/// Parse a scenario from text. Only structural errors are reported;
/// unknown blocks/keys are preserved verbatim in the returned scenario.
pub fn parse_str(text: &str) -> Result<Scenario, ScnError> {
    let mut p = P {
        t: tokenize(text),
        i: 0,
    };
    let mut sc = Scenario::default();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    while let Some(tk) = p.next() {
        match tk.kind {
            Kind::End(_) => return Err(ScnError::StrayEnd { line: tk.no }),
            Kind::Begin { name, arg } => {
                let key = (name.to_lowercase(), arg.to_lowercase());
                if !seen.insert(key) {
                    return Err(ScnError::Duplicate {
                        block: format!("BEGIN_{name}"),
                        line: tk.no,
                    });
                }
                match name.to_lowercase().as_str() {
                    "desc" => {
                        sc.description = Some(read_desc(&mut p, DescKind::Plain, name, tk.no)?)
                    }
                    "hyperdesc" => {
                        sc.description = Some(read_desc(&mut p, DescKind::HyperText, name, tk.no)?)
                    }
                    "urldesc" => {
                        sc.description = Some(read_desc(&mut p, DescKind::UrlIndex, name, tk.no)?)
                    }
                    "environment" => sc.environment = parse_env(&mut p, tk.no)?,
                    "focus" => sc.focus = Some(parse_focus(&mut p, tk.no)?),
                    "ships" | "vessels" => sc.vessels.extend(parse_ships(&mut p, name, tk.no)?),
                    "vessel" => sc.vessels.push(parse_vessel_stream(&mut p, arg, tk.no)?),
                    _ => sc.extra_blocks.push(read_raw(&mut p, name, arg, tk.no)?),
                }
            }
            _ => {} // stray lines at top level: tolerated
        }
    }
    Ok(sc)
}

// --- tokenizer -------------------------------------------------------------

#[derive(Clone, Copy)]
enum Kind<'a> {
    Begin { name: &'a str, arg: &'a str },
    End(Option<&'a str>),
    Open,
    Close,
    Key { key: &'a str, rest: &'a str },
    Blank,
}

#[derive(Clone, Copy)]
struct Tok<'a> {
    no: usize,
    raw: &'a str,
    kind: Kind<'a>,
}

fn ci(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn tokenize(text: &str) -> Vec<Tok<'_>> {
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            let no = i + 1;
            let raw = line.trim();
            let kind = if raw.is_empty() {
                Kind::Blank
            } else if raw == "{" {
                Kind::Open
            } else if raw == "}" {
                Kind::Close
            } else {
                let mut w = raw.splitn(2, char::is_whitespace);
                let head = w.next().unwrap_or("");
                let rest = w.next().unwrap_or("").trim();
                if !head.is_ascii() {
                    Kind::Key { key: head, rest }
                } else if head.len() >= 6 && head[..6].eq_ignore_ascii_case("BEGIN_") {
                    Kind::Begin {
                        name: &head[6..],
                        arg: rest,
                    }
                } else if head.len() >= 4 && head[..4].eq_ignore_ascii_case("END_") {
                    Kind::End(Some(&head[4..]))
                } else if ci(head, "END") {
                    Kind::End(None)
                } else {
                    Kind::Key { key: head, rest }
                }
            };
            Tok { no, raw, kind }
        })
        .collect()
}

struct P<'a> {
    t: Vec<Tok<'a>>,
    i: usize,
}

impl<'a> P<'a> {
    fn skip_blank(&mut self) {
        while self
            .t
            .get(self.i)
            .map(|t| matches!(t.kind, Kind::Blank))
            .unwrap_or(false)
        {
            self.i += 1;
        }
    }
    /// Next non-blank token.
    fn next(&mut self) -> Option<Tok<'a>> {
        self.skip_blank();
        let t = self.t.get(self.i).copied();
        if t.is_some() {
            self.i += 1;
        }
        t
    }
    /// Next token, blanks included (for verbatim capture: descriptions/blocks).
    fn next_raw(&mut self) -> Option<Tok<'a>> {
        let t = self.t.get(self.i).copied();
        if t.is_some() {
            self.i += 1;
        }
        t
    }
    fn peek(&mut self) -> Option<Tok<'a>> {
        self.skip_blank();
        self.t.get(self.i).copied()
    }
    fn peek_open(&mut self) -> bool {
        matches!(self.peek(), Some(t) if matches!(t.kind, Kind::Open))
    }
}

// --- item collection (vessel bodies, brace/BEGIN_ sub-blocks) --------------

enum Item<'a> {
    Val(&'a str, &'a str),
    Sub(&'a str, Vec<Item<'a>>),
}

/// Parse one Key line: `KEY { ... }` inline-brace becomes a Sub, else Val.
fn key_item<'a>(p: &mut P<'a>, key: &'a str, rest: &'a str) -> Result<Item<'a>, ScnError> {
    if rest.is_empty() && p.peek_open() {
        let open = p.next().expect("peeked Open");
        Ok(Item::Sub(key, brace_items(p, open.no)?))
    } else {
        Ok(Item::Val(key, rest))
    }
}

/// Collect items until the matching `}`.
fn brace_items<'p, 'a>(p: &'p mut P<'a>, open_line: usize) -> Result<Vec<Item<'a>>, ScnError> {
    let mut out = Vec::new();
    loop {
        let Some(tk) = p.next() else {
            return Err(ScnError::Unclosed {
                block: "brace block".into(),
                line: open_line,
            });
        };
        match tk.kind {
            Kind::Close => return Ok(out),
            Kind::Begin { name, .. } => out.push(Item::Sub(name, until_end(p, name, tk.no)?)),
            Kind::Key { key, rest } => out.push(key_item(p, key, rest)?),
            Kind::Open => out.extend(brace_items(p, tk.no)?),
            _ => {}
        }
    }
}

/// Collect items until `END_<name>` or bare `END`.
fn until_end<'p, 'a>(
    p: &'p mut P<'a>,
    name: &str,
    begin_line: usize,
) -> Result<Vec<Item<'a>>, ScnError> {
    let mut out = Vec::new();
    loop {
        let Some(tk) = p.next() else {
            return Err(ScnError::Unclosed {
                block: format!("BEGIN_{name}"),
                line: begin_line,
            });
        };
        match tk.kind {
            Kind::End(Some(x)) if ci(x, name) => return Ok(out),
            Kind::End(None) => return Ok(out),
            Kind::Begin { name: n2, .. } => out.push(Item::Sub(n2, until_end(p, n2, tk.no)?)),
            Kind::Key { key, rest } => out.push(key_item(p, key, rest)?),
            Kind::Open => out.extend(brace_items(p, tk.no)?),
            _ => {}
        }
    }
}

// --- top-level section parsers ----------------------------------------------

fn unclosed(block: &str, line: usize) -> ScnError {
    ScnError::Unclosed {
        block: block.into(),
        line,
    }
}

/// Free-text description: keeps blank lines, stops at END_<name> or bare END.
fn read_desc(
    p: &mut P<'_>,
    kind: DescKind,
    begin_name: &str,
    line: usize,
) -> Result<Description, ScnError> {
    let mut lines: Vec<&str> = Vec::new();
    loop {
        let Some(tk) = p.next_raw() else {
            return Err(unclosed(&format!("BEGIN_{begin_name}"), line));
        };
        match tk.kind {
            Kind::End(Some(x)) if ci(x, begin_name) => break,
            Kind::End(None) => break,
            _ => lines.push(tk.raw),
        }
    }
    Ok(Description {
        kind,
        text: lines.join("\n"),
    })
}

/// Unknown block: keep name, arg and raw body lines verbatim.
fn read_raw(
    p: &mut P<'_>,
    begin_name: &str,
    arg: &str,
    line: usize,
) -> Result<ExtraBlock, ScnError> {
    let mut lines: Vec<String> = Vec::new();
    let mut depth = 0usize;
    loop {
        let Some(tk) = p.next_raw() else {
            return Err(unclosed(&format!("BEGIN_{begin_name}"), line));
        };
        match tk.kind {
            Kind::Begin { .. } => {
                depth += 1;
                lines.push(tk.raw.to_string());
            }
            Kind::End(x) => {
                if depth > 0 {
                    depth -= 1;
                    lines.push(tk.raw.to_string());
                } else {
                    match x {
                        Some(n) if ci(n, begin_name) => break,
                        // bare END also closes; mismatched END kept as content
                        None => break,
                        Some(_) => lines.push(tk.raw.to_string()),
                    }
                }
            }
            _ => lines.push(tk.raw.to_string()),
        }
    }
    Ok(ExtraBlock {
        name: begin_name.to_string(),
        arg: (!arg.is_empty()).then(|| arg.to_string()),
        lines,
        line,
    })
}

fn parse_env(p: &mut P<'_>, line: usize) -> Result<Environment, ScnError> {
    let mut env = Environment::default();
    loop {
        let Some(tk) = p.next() else {
            return Err(unclosed("BEGIN_ENVIRONMENT", line));
        };
        match tk.kind {
            Kind::End(Some(x)) if ci(x, "ENVIRONMENT") => return Ok(env),
            Kind::End(None) => return Ok(env),
            Kind::Key { key, rest } => {
                if ci(key, "System") {
                    env.system = Some(rest.to_string());
                } else if ci(key, "Date") {
                    match parse_date(rest) {
                        Some(m) => env.date = Some(m),
                        None => env.extras.push((key.to_string(), rest.to_string())),
                    }
                } else if ci(key, "Script") {
                    env.script = Some(rest.to_string());
                } else if ci(key, "Help") {
                    env.help = Some(rest.to_string());
                } else {
                    env.extras.push((key.to_string(), rest.to_string()));
                }
            }
            _ => {}
        }
    }
}

fn parse_focus(p: &mut P<'_>, line: usize) -> Result<Focus, ScnError> {
    let mut f = Focus::default();
    loop {
        let Some(tk) = p.next() else {
            return Err(unclosed("BEGIN_FOCUS", line));
        };
        match tk.kind {
            Kind::End(Some(x)) if ci(x, "FOCUS") => return Ok(f),
            Kind::End(None) => return Ok(f),
            Kind::Key { key, rest } if ci(key, "Ship") => f.ship = Some(rest.to_string()),
            _ => {}
        }
    }
}

/// `Date MJD 57492.7`, `Date JD 2457492.2`, or `Date 08 feb 2016 12:00:00`.
fn parse_date(rest: &str) -> Option<Mjd> {
    let w: Vec<&str> = rest.split_whitespace().collect();
    if w.is_empty() {
        return None;
    }
    if ci(w[0], "MJD") && w.len() >= 2 {
        return w[1].parse::<f64>().ok().map(Mjd::new);
    }
    if ci(w[0], "JD") && w.len() >= 2 {
        return w[1].parse::<f64>().ok().map(Mjd::from_jd);
    }
    if w.len() >= 3 {
        let d: u32 = w[0].parse().ok()?;
        let m = month_num(w[1])?;
        let y: i32 = w[2].parse().ok()?;
        let mut frac = 0.0;
        if let Some(t) = w.get(3) {
            let mut c = t.split(':');
            let h: f64 = c.next()?.parse().ok()?;
            let mi: f64 = c.next().unwrap_or("0").parse().ok()?;
            let s: f64 = c.next().unwrap_or("0").parse().ok()?;
            frac = (h * 3600.0 + mi * 60.0 + s) / 86400.0;
        }
        return Some(Mjd::from_calendar_time(y, m, d, frac));
    }
    None
}

fn month_num(m: &str) -> Option<u32> {
    const M: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let l = m.to_lowercase();
    M.iter()
        .position(|x| l.starts_with(x))
        .map(|i| i as u32 + 1)
}

// --- vessels ----------------------------------------------------------------

/// Legacy `BEGIN_SHIPS` block: `NAME:CLASS` headers, bare `END` terminators,
/// modern `BEGIN_VESSEL` sub-blocks tolerated in between.
fn parse_ships(
    p: &mut P<'_>,
    block_name: &str,
    begin_line: usize,
) -> Result<Vec<Vessel>, ScnError> {
    let mut vessels = Vec::new();
    loop {
        let hdr = loop {
            let Some(tk) = p.next() else {
                return Err(unclosed(&format!("BEGIN_{block_name}"), begin_line));
            };
            match tk.kind {
                Kind::End(Some(x)) if ci(x, block_name) => return Ok(vessels),
                Kind::Begin { name, arg } if ci(name, "VESSEL") => {
                    vessels.push(parse_vessel_stream(p, arg, tk.no)?);
                }
                Kind::Key { key, rest } if rest.is_empty() => {
                    // Vessel header line: `NAME:CLASS` or bare `NAME`.
                    // Upstream `PlanetarySystem::Read` (Psys.cpp:72-82)
                    // splits the line at ':' and passes pd = 0 as classname
                    // when there is none; `Vessel::Vessel` (Vessel.cpp:89)
                    // then defaults classname to the vessel NAME.
                    break (tk.no, key.to_string());
                }
                _ => {}
            }
        };
        let (vname, class) = match hdr.1.split_once(':') {
            Some((n, c)) => (n, Some(c)),
            // bare-name header: class defaults to the name (upstream
            // `Vessel::Vessel`, Vessel.cpp:89) — class_name stays None.
            None => (hdr.1.as_str(), None),
        };
        let mut buf: Vec<Tok<'_>> = Vec::new();
        loop {
            match p.peek() {
                None => return Err(unclosed(&format!("vessel {vname}"), hdr.0)),
                Some(tk) => match tk.kind {
                    Kind::End(None) => {
                        p.next();
                        break;
                    }
                    Kind::End(Some(x)) if ci(x, block_name) => break,
                    _ => {
                        buf.push(p.next().expect("peeked token"));
                    }
                },
            }
        }
        let mut sp = P { t: buf, i: 0 };
        let mut items = Vec::new();
        while let Some(tk) = sp.next() {
            match tk.kind {
                Kind::Begin { name, .. } => {
                    items.push(Item::Sub(name, until_end(&mut sp, name, tk.no)?))
                }
                Kind::Key { key, rest } => items.push(key_item(&mut sp, key, rest)?),
                _ => {}
            }
        }
        vessels.push(build_vessel(vname, class, items));
    }
}

/// Modern `BEGIN_VESSEL <name> ... END_VESSEL` (or bare END) block.
fn parse_vessel_stream(p: &mut P<'_>, arg: &str, begin_line: usize) -> Result<Vessel, ScnError> {
    let mut items = Vec::new();
    loop {
        let Some(tk) = p.next() else {
            return Err(unclosed(&format!("BEGIN_VESSEL {arg}"), begin_line));
        };
        match tk.kind {
            Kind::End(Some(x)) if ci(x, "VESSEL") => break,
            Kind::End(None) => break,
            Kind::Begin { name, .. } => items.push(Item::Sub(name, until_end(p, name, tk.no)?)),
            Kind::Key { key, rest } => items.push(key_item(p, key, rest)?),
            _ => {}
        }
    }
    Ok(build_vessel(arg.trim(), None, items))
}

fn build_vessel<'a>(name: &str, class: Option<&str>, items: Vec<Item<'a>>) -> Vessel {
    let mut v = Vessel {
        name: name.to_string(),
        class_name: class.map(str::to_string),
        ..Default::default()
    };
    for it in items {
        match it {
            Item::Val(key, rest) => set_val(&mut v, key, rest),
            Item::Sub(key, subs) => set_sub(&mut v, key, subs),
        }
    }
    v
}

fn set_val(v: &mut Vessel, key: &str, rest: &str) {
    match key.to_lowercase().as_str() {
        "classname" => v.class_name = Some(rest.to_string()),
        "config" => v.config = Some(rest.to_string()),
        "fleet" => v.fleet = Some(rest.to_string()),
        "module" => v.module = Some(rest.to_string()),
        "mainsail" => v.mainsail = Some(rest.to_string()),
        "document" => v.document = Some(rest.to_string()),
        "star" => v.star = truthy(rest),
        "surface" => v.surface = truthy(rest),
        "navmode" => match rest.trim().parse::<i64>() {
            Ok(n) => v.navmode = Some(n),
            Err(_) => v.unknown.push((key.to_string(), rest.to_string())),
        },
        "status" => {
            let st = v.status.get_or_insert_with(Status::default);
            if !rest.is_empty() {
                st.text = Some(rest.to_string());
            }
        }
        "dockinfo" | "attached" => {
            // First record of upstream grammar `own:partner,name ...`
            // (Vesselstatus.cpp:295-310); `ATTACHED` is the legacy alias
            // SSV saves use for the same attachment (upstream reads it with
            // the identical token grammar). Malformed input leaves the key
            // in `unknown` only. The raw line stays in `unknown` either way.
            if v.dock_info.is_none() {
                if let Some(tok) = rest.split_whitespace().next() {
                    if let Some((own, rem)) = tok.split_once(':') {
                        if let Some((port, name)) = rem.split_once(',') {
                            if !name.is_empty() {
                                v.dock_info = Some(DockInfo {
                                    own_port: own.to_string(),
                                    partner_port: port.to_string(),
                                    partner_name: name.to_string(),
                                });
                            }
                        }
                    }
                }
            }
            v.unknown.push((key.to_string(), rest.to_string()));
        }
        "arot" | "vrot" => {
            // Upstream `sscanf (line+4, "%lf%lf%lf")` of degrees
            // (Vesselstatus.cpp:92-97). Like DOCKINFO above, the raw line
            // stays in `unknown` either way; malformed input only ever
            // lands there.
            let nums: Vec<f64> = rest
                .split_whitespace()
                .take(3)
                .filter_map(|t| t.parse().ok())
                .collect();
            match (nums.len(), key.to_lowercase().as_str()) {
                (3, "arot") => v.arot = Some([nums[0], nums[1], nums[2]]),
                (3, _) => v.vrot = Some([nums[0], nums[1], nums[2]]),
                _ => {}
            }
            v.unknown.push((key.to_string(), rest.to_string()));
        }
        "touchdown" => {
            // OUR record (T61, issue #15): `TOUCHDOWN x y z stiffness
            // damping`, vessel frame — see [`TDPoint`] for why upstream has
            // no scn equivalent (class-config grammar `TouchdownPoints`,
            // Vessel.cpp:530-542). Like AROT/DOCKINFO the raw line always
            // stays in `unknown` too; malformed input lands there only.
            let n: Vec<f64> = rest
                .split_whitespace()
                .take(5)
                .filter_map(|t| t.parse().ok())
                .collect();
            if n.len() == 5 {
                v.touchdown.push(TDPoint {
                    pos: [n[0], n[1], n[2]],
                    stiffness: n[3],
                    damping: n[4],
                });
            }
            v.unknown.push((key.to_string(), rest.to_string()));
        }
        "elements" => {
            // Upstream scans exactly 7 `%lf` (Vesselstatus.cpp:82-85); a
            // malformed line leaves the key in `unknown` only, but the raw
            // line always stays there too, like DOCKINFO/AROT above.
            let w: Vec<&str> = rest.split_whitespace().collect();
            if w.len() >= 7 {
                let nums: Option<Vec<f64>> =
                    w.iter().take(6).map(|t| t.parse::<f64>().ok()).collect();
                if let (Some(n), Ok(epoch)) = (nums, w[6].parse::<f64>()) {
                    v.elements = Some(ScnElements {
                        a: n[0],
                        e: n[1],
                        inc: n[2].to_radians(),
                        node: n[3].to_radians(),
                        lon_peri: n[4].to_radians(),
                        mean_lon: n[5].to_radians(),
                        epoch: Mjd::new(epoch),
                    });
                }
            }
            v.unknown.push((key.to_string(), rest.to_string()));
        }
        "fuel" => v
            .fuel
            .get_or_insert_with(Fuel::default)
            .fields
            .push((key.to_string(), rest.to_string())),
        k if k.starts_with("array") => v.arrays.push(ExtraBlock {
            name: key.to_string(),
            arg: (!rest.is_empty()).then(|| rest.to_string()),
            lines: vec![],
            line: 0,
        }),
        _ => v.unknown.push((key.to_string(), rest.to_string())),
    }
}

fn set_sub(v: &mut Vessel, key: &str, subs: Vec<Item<'_>>) {
    match key.to_lowercase().as_str() {
        "status" => {
            let st = v.status.get_or_insert_with(Status::default);
            for s in subs {
                match s {
                    Item::Sub(k2, inner) if k2.to_lowercase() == "base_state" => {
                        let bs = st.base_state.get_or_insert_with(BaseState::default);
                        for i2 in inner {
                            match i2 {
                                Item::Val(k3, r3) => match k3.to_lowercase().as_str() {
                                    "pos" => bs.pos = v3(r3),
                                    "vel" => bs.vel = v3(r3),
                                    _ => st.fields.push((k3.to_string(), r3.to_string())),
                                },
                                Item::Sub(k3, i3) => {
                                    st.fields.push((k3.to_string(), render_items(&i3)))
                                }
                            }
                        }
                    }
                    Item::Val(k2, r) => st.fields.push((k2.to_string(), r.to_string())),
                    Item::Sub(k2, inner) => st.fields.push((k2.to_string(), render_items(&inner))),
                }
            }
        }
        "attitude" => {
            let a = v.attitude.get_or_insert_with(Attitude::default);
            for s in subs {
                match s {
                    Item::Val(k2, r) => {
                        let t = r.trim();
                        match k2.to_lowercase().as_str() {
                            "panel" => set_f64(&mut a.panel, t, k2, r, &mut a.fields),
                            "pbr" => set_f64(&mut a.pbr, t, k2, r, &mut a.fields),
                            "aim" => set_f64(&mut a.aim, t, k2, r, &mut a.fields),
                            "direction" => a.direction = v3(r),
                            _ => a.fields.push((k2.to_string(), r.to_string())),
                        }
                    }
                    Item::Sub(k2, inner) => a.fields.push((k2.to_string(), render_items(&inner))),
                }
            }
        }
        "fuel" => {
            let f = v.fuel.get_or_insert_with(Fuel::default);
            for s in subs {
                if let Item::Val(k2, r) = s {
                    let kl = k2.to_lowercase();
                    let target = if kl == "prop" || kl == "propellant" {
                        Some(&mut f.propellant)
                    } else if kl == "tank" {
                        Some(&mut f.tanks)
                    } else {
                        None
                    };
                    match target {
                        Some(t) if pair(r).is_some() => t.push(pair(r).expect("checked")),
                        _ => f.fields.push((k2.to_string(), r.to_string())),
                    }
                }
            }
        }
        "thrust" => {
            let t = v.thrust.get_or_insert_with(Thrust::default);
            for s in subs {
                if let Item::Val(k2, r) = s {
                    match k2.to_lowercase().as_str() {
                        "level" => set_f64(&mut t.level, r.trim(), k2, r, &mut t.fields),
                        "lim" => set_f64(&mut t.lim, r.trim(), k2, r, &mut t.fields),
                        _ => t.fields.push((k2.to_string(), r.to_string())),
                    }
                }
            }
        }
        k if k.starts_with("array") => {
            let lines = subs.iter().map(render_line).collect();
            v.arrays.push(ExtraBlock {
                name: key.to_string(),
                arg: None,
                lines,
                line: 0,
            });
        }
        _ => v.unknown.push((key.to_string(), render_items(&subs))),
    }
}

fn set_f64(
    slot: &mut Option<f64>,
    t: &str,
    key: &str,
    raw: &str,
    fields: &mut Vec<(String, String)>,
) {
    match t.parse::<f64>() {
        Ok(x) => *slot = Some(x),
        Err(_) => fields.push((key.to_string(), raw.to_string())),
    }
}

fn truthy(r: &str) -> bool {
    matches!(r.trim().to_lowercase().as_str(), "true" | "1" | "yes")
}

fn v3(r: &str) -> Option<Vec3> {
    let mut w = r.split_whitespace();
    let x = w.next()?.parse().ok()?;
    let y = w.next()?.parse().ok()?;
    let z = w.next()?.parse().ok()?;
    Some(Vec3::new(x, y, z))
}

fn pair(r: &str) -> Option<(u32, f64)> {
    let mut w = r.split_whitespace();
    let i = w.next()?.parse().ok()?;
    let v = w.next()?.parse().ok()?;
    Some((i, v))
}

fn render_line(it: &Item<'_>) -> String {
    match it {
        Item::Val(k, r) if r.is_empty() => k.to_string(),
        Item::Val(k, r) => format!("{k} {r}"),
        Item::Sub(k, inner) => format!(
            "{k} {{ {} }}",
            inner.iter().map(render_line).collect::<Vec<_>>().join(" ")
        ),
    }
}

fn render_items(items: &[Item<'_>]) -> String {
    items.iter().map(render_line).collect::<Vec<_>>().join("\n")
}
