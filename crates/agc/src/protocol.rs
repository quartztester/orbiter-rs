// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Wire protocol: NASSP DSKYOut link, extended to TCP/JSON-lines.
//!
//! # Provenance (real NASSP source, github.com/orbiternassp/NASSP @ Orbiter2016)
//!
//! The only external AGC/DSKY network link in NASSP is the "DSKYOut"
//! interface in `Orbitersdk/samples/ProjectApollo/src_sys/dsky.cpp`:
//!
//! - Transport: UDP datagram socket (`socket(PF_INET, SOCK_DGRAM, 0)`,
//!   `dsky.cpp:265`), non-blocking (`dsky.cpp:268-269`), default destination
//!   `127.0.0.1:3002` (`dsky.cpp:203-204`), configured from
//!   `ProjectApollo\DSKYOut.cfg` keys `ENABLED` / `IP` / `DSKYPORT`
//!   (`dsky.cpp:254-258`). No handshake, no versioning, no framing beyond
//!   one datagram per message.
//! - In (NASSP receives, `dsky.cpp:278-323`): one datagram = one exact
//!   ASCII keystroke token, `strcmp`-matched: `"v"` VERB, `"n"` NOUN, `"+"`,
//!   `"-"`, `"0"`..`"9"`, `"c"` CLEAR, `"p"` PROCEED press, `"o"` PROCEED
//!   release, `"k"` key release, `"e"` ENTER, `"r"` RESET
//!   (`dsky.cpp:283-323`).
//! - Out (NASSP sends, `DSKY::SendNetworkPacketDSKY`,
//!   `dsky.cpp:1518-1567`, called once per frame while the vessel has focus,
//!   `src_csm/saturn.cpp:1643-1645`, `src_lm/LEM.cpp:1523`): a single
//!   brace-delimited message whose keys and order are, verbatim from
//!   `dsky.cpp:1521-1534` and the assembly at `dsky.cpp:1565`:
//!   `compLight, prog, verb, noun, flashing, r1, r2, r3, alarms, powered,`
//!   `anun, numerics, integral` — every value a quoted string. Booleans are
//!   `"1"`/`"0"` (`B2S`, `dsky.h:336-339`); `prog/verb/noun` are 2-char
//!   display strings, `r1/r2/r3` 6-char (`dsky.cpp:151-152,191-196`);
//!   `alarms`/`powered` are space-joined `"1"`/`"0"` flags
//!   (`dsky.cpp:1544-1548`); voltages are `sprintf("%lf")` fractions of
//!   nominal (`dsky.cpp:1557-1563`).
//!
//! NASSP has **no** flight-control commands (throttle/attitude/staging) and
//! **no** orbital telemetry on any socket — those live in the Vessel HUD /
//! MFD code, not on the wire. Per the task, this bridge therefore:
//!
//! 1. keeps the real NASSP vocabulary and exact field names/formats for the
//!    DSKY display telemetry and keystroke commands (documented subset), and
//! 2. adds `throttle`/`attitude`/`cutoff`/`stage`/`sep` commands and a
//!    `telemetry` flight-state message (extra keys after the NASSP ones,
//!    never shadowing them) — these extension names are ours, not NASSP's.
//!
//! # Native UDP wire-compat mode (T21)
//!
//! [`encode_nassp`] / [`decode_nassp`] implement the *byte-exact* upstream
//! UDP datagram layout of `SendNetworkPacketDSKY` (`dsky.cpp:1521-1533`
//! key prefixes, `:1535-1563` value assembly, `:1565` concatenation): each
//! field is `"key": "value"` — quoted key, colon, **one space**, quoted
//! value — followed by a comma glued to the value's closing quote, except
//! the final `integral` field which carries no comma (`:1563`), all wrapped
//! in `{`/`}` (`:1565`). No space follows the commas. One datagram per
//! frame; no other framing. Keystroke datagrams in: the same raw
//! single-token vocabulary as [`Command::parse`] (`dsky.cpp:283-323`).
//!
//! Omitted from the real protocol (documented; TCP/JSON mode only): TCP
//! transport (native UDP mode above is the byte-exact one; the TCP JSON
//! lines mode remains because TCP is a stream and needed a delimiter),
//! per-vessel
//! electrical model values (constant "powered" defaults shipped instead),
//! keystroke action dispatch (no AGC emulator exists in this repo, so
//! keystrokes are accepted and logged as no-ops).
//!
//! # Codec scope (hand-rolled, std-only, deliberate)
//!
//! Flat JSON objects only: `{"key": <string|number|bool>, ...}` — no
//! nesting, no arrays, no null. Key order is preserved on encode. Enough for
//! the message shapes above and nothing more (no serde dependency added).

use std::fmt;

/// A decoded JSON value restricted to the protocol's shapes.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
    Bool(bool),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
}

/// One protocol message: flat object with the `"msg"` discriminator first
/// (ours; NASSP's datagrams carry no discriminator — one implied type per
/// direction).
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub msg: String,
    pub fields: Vec<(String, Value)>,
}

impl Msg {
    pub fn new(msg: &str) -> Self {
        Msg {
            msg: msg.to_string(),
            fields: Vec::new(),
        }
    }
    pub fn str(mut self, key: &str, v: &str) -> Self {
        self.fields.push((key.into(), Value::Str(v.into())));
        self
    }
    pub fn num(mut self, key: &str, v: f64) -> Self {
        self.fields.push((key.into(), Value::Num(v)));
        self
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProtoError(pub String);

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "protocol error: {}", self.0)
    }
}
impl std::error::Error for ProtoError {}

/// Encode a message to one JSON line (no trailing newline).
pub fn encode(m: &Msg) -> String {
    let mut s = String::from("{\"msg\":");
    push_str(&mut s, &m.msg);
    for (k, v) in &m.fields {
        s.push_str(", ");
        push_str(&mut s, k);
        s.push(':');
        match v {
            Value::Str(t) => push_str(&mut s, t),
            Value::Num(n) => s.push_str(&n.to_string()),
            Value::Bool(b) => s.push_str(if *b { "true" } else { "false" }),
        }
    }
    s.push('}');
    s
}

fn push_str(s: &mut String, t: &str) {
    s.push('"');
    for c in t.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\t' => s.push_str("\\t"),
            _ => s.push(c),
        }
    }
    s.push('"');
}

/// Decode one flat JSON object line (TCP/JSON mode; `msg` discriminator
/// required).
pub fn decode(line: &str) -> Result<Msg, ProtoError> {
    decode_inner(line, true)
}

/// Decode one native NASSP DSKYOut datagram (`dsky.cpp:1565`): same flat
/// object, but **no** `msg` discriminator (NASSP datagrams are single-
/// purpose per direction) — `Msg.msg` comes back empty.
pub fn decode_nassp(line: &str) -> Result<Msg, ProtoError> {
    decode_inner(line, false)
}

fn decode_inner(line: &str, require_msg: bool) -> Result<Msg, ProtoError> {
    let b: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    skip_ws(&b, &mut i);
    if b.get(i) != Some(&'{') {
        return Err(err_at("expected '{'", i));
    }
    i += 1;
    let mut msg = String::new();
    let mut fields: Vec<(String, Value)> = Vec::new();
    loop {
        skip_ws(&b, &mut i);
        match b.get(i) {
            None => return Err(err_at("unexpected end of input", i)),
            Some('}') => {
                i += 1;
                skip_ws(&b, &mut i);
                if i != b.len() {
                    return Err(err_at("trailing data after '}'", i));
                }
                if msg.is_empty() && require_msg {
                    return Err(ProtoError("missing \"msg\" key".into()));
                }
                return Ok(Msg { msg, fields });
            }
            Some('"') => {}
            Some(_) => return Err(err_at("expected key string", i)),
        }
        let key = parse_str(&b, &mut i)?;
        skip_ws(&b, &mut i);
        if b.get(i) != Some(&':') {
            return Err(err_at("expected ':'", i));
        }
        i += 1;
        skip_ws(&b, &mut i);
        let val = match b.get(i) {
            Some('"') => Value::Str(parse_str(&b, &mut i)?),
            Some('t') => {
                take_lit(&b, &mut i, "true")?;
                Value::Bool(true)
            }
            Some('f') => {
                take_lit(&b, &mut i, "false")?;
                Value::Bool(false)
            }
            Some(c) if *c == '-' || c.is_ascii_digit() => parse_num(&b, &mut i)?,
            Some(_) => {
                return Err(err_at(
                    "unsupported value (nesting/arrays/null not in protocol scope)",
                    i,
                ))
            }
            None => return Err(err_at("unexpected end of input in value", i)),
        };
        if key == "msg" {
            match &val {
                Value::Str(s) => msg = s.clone(),
                _ => return Err(ProtoError("\"msg\" must be a string".into())),
            }
        } else {
            fields.push((key, val));
        }
        skip_ws(&b, &mut i);
        match b.get(i) {
            Some(',') => i += 1,
            Some('}') => {}
            _ => return Err(err_at("expected ',' or '}'", i)),
        }
    }
}

fn err_at(m: &str, i: usize) -> ProtoError {
    ProtoError(format!("{m} at offset {i}"))
}

fn skip_ws(b: &[char], i: &mut usize) {
    while matches!(b.get(*i), Some(c) if c.is_whitespace()) {
        *i += 1;
    }
}

fn parse_str(b: &[char], i: &mut usize) -> Result<String, ProtoError> {
    let start = *i;
    if b.get(*i) != Some(&'"') {
        return Err(ProtoError(format!("expected string at offset {start}")));
    }
    *i += 1;
    let mut out = String::new();
    loop {
        match b.get(*i) {
            None => return Err(ProtoError(format!("unterminated string at offset {start}"))),
            Some('"') => {
                *i += 1;
                return Ok(out);
            }
            Some('\\') => {
                *i += 1;
                match b.get(*i) {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    _ => return Err(ProtoError(format!("unsupported escape at offset {}", *i))),
                }
                *i += 1;
            }
            Some(c) => {
                out.push(*c);
                *i += 1;
            }
        }
    }
}

fn take_lit(b: &[char], i: &mut usize, lit: &str) -> Result<(), ProtoError> {
    for c in lit.chars() {
        if b.get(*i) != Some(&c) {
            return Err(ProtoError(format!("expected literal {lit} at offset {i}")));
        }
        *i += 1;
    }
    Ok(())
}

fn parse_num(b: &[char], i: &mut usize) -> Result<Value, ProtoError> {
    let start = *i;
    if b.get(*i) == Some(&'-') {
        *i += 1;
    }
    while matches!(b.get(*i), Some(c) if c.is_ascii_digit()) {
        *i += 1;
    }
    if b.get(*i) == Some(&'.') {
        *i += 1;
        while matches!(b.get(*i), Some(c) if c.is_ascii_digit()) {
            *i += 1;
        }
    }
    if matches!(b.get(*i), Some('e') | Some('E')) {
        *i += 1;
        if matches!(b.get(*i), Some('+') | Some('-')) {
            *i += 1;
        }
        while matches!(b.get(*i), Some(c) if c.is_ascii_digit()) {
            *i += 1;
        }
    }
    let txt: String = b[start..*i].iter().collect();
    txt.parse::<f64>()
        .map(Value::Num)
        .map_err(|_| ProtoError(format!("bad number '{txt}' at offset {start}")))
}

/// Encode one native NASSP DSKYOut datagram, byte-exact per
/// `SendNetworkPacketDSKY`: per-field prefix `"key": ` (quoted key, colon,
/// one space — `dsky.cpp:1521-1533`), then `"` + value + `"` + `,`
/// (`:1535-1562`; the final `integral` field has **no** comma, `:1563`),
/// everything concatenated inside `{`…`}` (`:1565`). Every DSKYOut value is
/// a quoted string (`B2S` / display buffers / `sprintf("%lf")`), so
/// non-string values are rejected.
pub fn encode_nassp(m: &Msg) -> Result<String, ProtoError> {
    let mut s = String::from("{");
    let n = m.fields.len();
    for (i, (k, v)) in m.fields.iter().enumerate() {
        let Value::Str(t) = v else {
            return Err(ProtoError(format!(
                "field {k:?} is not a string; DSKYOut values are all quoted strings (dsky.cpp:1535-1563)"
            )));
        };
        s.push('"');
        s.push_str(k);
        s.push_str("\": \"");
        // shortcut: NASSP concatenates values raw with no escaping; every
        // value here is a display buffer or sprintf output that never
        // contains '"' or '\\'. Upgrade to escaping if a value source can.
        s.push_str(t);
        s.push('"');
        if i + 1 < n {
            s.push(',');
        }
    }
    s.push('}');
    Ok(s)
}

/// Command messages (server -> applied to `VesselSim`).
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Real NASSP DSKY keystroke vocabulary, `dsky.cpp:283-323`. No AGC
    /// emulator exists in this repo, so the server accepts + logs + no-ops.
    Dsky(char),
    /// Main-engine throttle level 0..1 (extension; no NASSP wire equivalent).
    /// Optional `dur` [sim s]: the server auto-cutoffs after that much
    /// *simulated* time (sim-paced; a client-side cutoff would land whenever
    /// the un-paced server happens to be).
    Throttle { level: f64, dur: Option<f64> },
    /// Attitude mode selection: `"prograde" | "retrograde" | "hold" |
    /// "radial" | "manual"` (extension).
    Attitude(String),
    /// Manual RCS attitude key: `"none" | "forward" | "back" | "right" |
    /// "left" | "up" | "down"` -> `RcsInput` bit (extension; upstream these
    /// are keyboard-held thruster groups, `Vessel.cpp:2068-2096`).
    Rcs(String),
    /// Stop main-engine burn + throttle 0 (extension).
    Cutoff,
    /// Stage event — no-op logged: the physics point-mass vessel has no
    /// staging model (extension, N/A downstream).
    Stage,
    /// Separation event — no-op logged (extension, N/A downstream).
    Sep,
    /// Ask the server to shut down after this message.
    Shutdown,
    /// Anything unrecognised: accepted, logged, ignored.
    Unknown(String),
}

impl Command {
    /// Parse one wire line. Non-JSON lines are matched against NASSP's raw
    /// keystroke vocabulary first (`strcmp` semantics, `dsky.cpp:283-323`).
    pub fn parse(line: &str) -> Result<Command, ProtoError> {
        let t = line.trim();
        if !t.starts_with('{') {
            return dsky_key(t).map(Command::Dsky).ok_or_else(|| {
                ProtoError(format!("not JSON and not a NASSP keystroke token: {t:?}"))
            });
        }
        let m = decode(t)?;
        match m.msg.as_str() {
            "command" => {
                let cmd = m.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
                Ok(match cmd {
                    "dsky" => match m.get("key").and_then(|v| v.as_str()) {
                        Some(k) if k.chars().count() == 1 => {
                            Command::Dsky(k.chars().next().unwrap())
                        }
                        _ => Command::Unknown(format!("dsky missing/invalid key")),
                    },
                    "throttle" => match m.get("level").and_then(|v| v.as_f64()) {
                        Some(l) => Command::Throttle {
                            level: l,
                            dur: m.get("for").and_then(|v| v.as_f64()),
                        },
                        None => Command::Unknown("throttle missing level".into()),
                    },
                    "attitude" => match m.get("mode").and_then(|v| v.as_str()) {
                        Some(s) => Command::Attitude(s.to_string()),
                        None => Command::Unknown("attitude missing mode".into()),
                    },
                    "rcs" => Command::Rcs(
                        m.get("keys")
                            .and_then(|v| v.as_str())
                            .unwrap_or("none")
                            .to_string(),
                    ),
                    "cutoff" => Command::Cutoff,
                    "stage" => Command::Stage,
                    "sep" => Command::Sep,
                    "shutdown" => Command::Shutdown,
                    other => Command::Unknown(format!("unknown cmd {other:?}")),
                })
            }
            other => Ok(Command::Unknown(format!("unknown msg type {other:?}"))),
        }
    }

    /// Wire form of the command (used by clients and round-trip tests).
    pub fn to_msg(&self) -> Msg {
        let mut m = Msg::new("command");
        match self {
            Command::Dsky(k) => m = m.str("cmd", "dsky").str("key", &k.to_string()),
            Command::Throttle { level, dur } => {
                m = m.str("cmd", "throttle").num("level", *level);
                if let Some(d) = dur {
                    m = m.num("for", *d);
                }
            }
            Command::Attitude(s) => m = m.str("cmd", "attitude").str("mode", s),
            Command::Rcs(k) => m = m.str("cmd", "rcs").str("keys", k),
            Command::Cutoff => m = m.str("cmd", "cutoff"),
            Command::Stage => m = m.str("cmd", "stage"),
            Command::Sep => m = m.str("cmd", "sep"),
            Command::Shutdown => m = m.str("cmd", "shutdown"),
            Command::Unknown(s) => m = m.str("cmd", "unknown").str("detail", s),
        }
        m
    }
}

/// The full NASSP keystroke vocabulary (`dsky.cpp:283-323`).
fn dsky_key(tok: &str) -> Option<char> {
    const KEYS: &[char] = &[
        'v', 'n', '+', '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'c', 'p', 'o', 'k',
        'e', 'r',
    ];
    let mut it = tok.chars();
    match (it.next(), it.next()) {
        (Some(c), None) if KEYS.contains(&c) => Some(c),
        _ => None,
    }
}

/// NASSP DSKY display snapshot shipped with every telemetry message.
/// Defaults reproduce `DSKY::Reset()` (`dsky.cpp:169-205`) with power on:
/// status lights at nominal (`IsStatusPowered`, `dsky.cpp:235-239`) and
/// EL/numerics/integral at nominal → `"%lf"` of ratio 1.0
/// (`dsky.cpp:1557-1563`).
pub fn dsky_display() -> Msg {
    Msg::new("dsky")
        .str("compLight", "0") // CompActy=false, dsky.cpp:172
        .str("prog", "  ") // TwoSpace, dsky.cpp:151,191
        .str("verb", "  ") // dsky.cpp:192
        .str("noun", "  ") // dsky.cpp:193
        .str("flashing", "0") // VerbFlashing=false, dsky.cpp:198
        .str("r1", "      ") // SixSpace, dsky.cpp:152,194
        .str("r2", "      ") // dsky.cpp:195
        .str("r3", "      ") // dsky.cpp:196
        // alarms: 14 lights, SendNetworkPacketDSKY order Uplink, NoAtt,
        // Stby, KbRel, OprErr, Temp, GimbalLock, Prog, Restart, Tracker,
        // Vel, Alt, PrioDisp, NoDAP (dsky.cpp:1544-1548)
        .str("alarms", "0 0 0 0 0 0 0 0 0 0 0 0 0 0")
        // powered: status | EL ("1 1" = both powered), dsky.cpp:1551
        .str("powered", "1 1")
        .str("anun", "1.000000") // StatusPower/5.0 %lf, dsky.cpp:1557
        .str("numerics", "1.000000") // 250VAC/250 %lf, dsky.cpp:1558
        .str("integral", "1.000000") // integral/115 %lf, dsky.cpp:1559
}

/// Build one `telemetry` message: extension flight keys first (ours), then
/// the NASSP DSKYOut fields verbatim in NASSP's order (`dsky.cpp:1521-1534`).
#[allow(clippy::too_many_arguments)]
pub fn telemetry(
    t: f64,
    mjd: f64,
    alt: f64,
    vel: f64,
    vrad: f64,
    vtan: f64,
    mass: f64,
    propfrac: f64,
    throttle: f64,
    attmode: &str,
) -> Msg {
    let mut m = Msg::new("telemetry")
        .num("t", t)
        .num("mjd", mjd)
        .num("alt", alt)
        .num("vel", vel)
        .num("vrad", vrad)
        .num("vtan", vtan)
        .num("mass", mass)
        .num("propfrac", propfrac)
        .num("throttle", throttle)
        .str("attmode", attmode);
    m.fields.extend_from_slice(&dsky_display().fields);
    m
}
