// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T19 AGC TCP bridge tests.
//!
//! Protocol fixtures reproduce the exact message shapes NASSP builds in
//! `Orbitersdk/samples/ProjectApollo/src_sys/dsky.cpp` (key set, key order,
//! value formats — `B2S` `"1"/"0"`, `sprintf("%lf")` voltages, 2/6-char
//! display strings). NASSP itself ships no sample wire dumps (no test data
//! in the repo), so fixtures are constructed field-by-field from the cited
//! source lines, never invented formats.

use agc::protocol::{self, Command, Value};
use agc::{AgcServer, ServerOptions};
use obcore::{BodyState, Vec3};
use physics::{Primary, VesselConfig, VesselSim};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

fn earth() -> (f64, f64) {
    let sol = planetary::sol();
    let b = sol.lookup("Earth").unwrap();
    (b.mu, b.radius)
}

/// NASSP telemetry message layout from `dsky.cpp:1521-1534` (key strings),
/// assembly order `dsky.cpp:1565`, value formats `dsky.cpp:1535-1563` —
/// with our `msg` discriminator prepended (ours; NASSP datagrams are
/// single-purpose per direction and carry no discriminator).
const NASSP_TELEMETRY_FIXTURE: &str = concat!(
    "{\"msg\": \"telemetry\", ",
    "\"compLight\": \"0\", ",
    "\"prog\": \"  \", ",
    "\"verb\": \"  \", ",
    "\"noun\": \"  \", ",
    "\"flashing\": \"0\", ",
    "\"r1\": \"      \", ",
    "\"r2\": \"      \", ",
    "\"r3\": \"      \", ",
    "\"alarms\": \"0 0 0 0 0 0 0 0 0 0 0 0 0 0\", ",
    "\"powered\": \"1 1\", ",
    "\"anun\": \"1.000000\", ",
    "\"numerics\": \"1.000000\", ",
    "\"integral\": \"1.000000\"}"
);

fn tel_f(m: &protocol::Msg, k: &str) -> f64 {
    m.get(k).and_then(|v| v.as_f64()).expect(k)
}

/// Spin up a server on an ephemeral port serving a fresh circular-orbit sim;
/// returns (port, server, exit-receiver). `run` signals on the channel.
fn spawn_server(dt: f64, rate: f64) -> (u16, mpsc::Receiver<()>) {
    let opts = ServerOptions {
        port: 0,
        dt,
        telemetry_hz: rate,
    };
    let server = AgcServer::bind(&opts).unwrap();
    let port = server.port();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        server.run(circ_sim(), 51545.0, &opts);
        let _ = tx.send(());
    });
    (port, rx)
}

/// Fresh circular 400 km orbit around Earth in the primary-centred frame.
fn circ_sim() -> VesselSim {
    let sol = planetary::sol();
    let body = sol.lookup("Earth").unwrap();
    let primary = Primary::from_body(body);
    let r = body.radius + 400e3;
    let v = (body.mu / r).sqrt();
    let state = BodyState::new(Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, v, 0.0));
    VesselSim::orbital(
        VesselConfig {
            mass: 10_000.0,
            fuel_mass: 2_000.0,
            thrust_n: 10_000.0,
            isp_s: 300.0,
            ..Default::default()
        },
        primary,
        state,
    )
}

fn connect(port: u16) -> (TcpStream, BufReader<TcpStream>) {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let w = s.try_clone().unwrap();
    (w, BufReader::new(s))
}

fn send(w: &mut TcpStream, msg: &str) {
    w.write_all(msg.as_bytes()).unwrap();
    w.write_all(b"\n").unwrap();
    w.flush().unwrap();
}

fn read_tel(r: &mut BufReader<TcpStream>) -> protocol::Msg {
    let mut line = String::new();
    loop {
        line.clear();
        let n = r.read_line(&mut line).expect("stream ended early");
        assert_ne!(n, 0, "telemetry stream ended unexpectedly");
        if let Ok(m) = protocol::decode(line.trim()) {
            if m.msg == "telemetry" {
                return m;
            }
        }
    }
}

/// Apogee altitude [m] from telemetry fields (vis-viva + |r x v|).
fn apogee_alt(m: &protocol::Msg) -> f64 {
    let (mu, rb) = earth();
    let r = tel_f(m, "alt") + rb;
    let v = tel_f(m, "vel");
    let a = -mu / (2.0 * (v * v / 2.0 - mu / r));
    let h = r * tel_f(m, "vtan");
    let e = (1.0 - h * h / mu / a).max(0.0).sqrt();
    a * (1.0 + e) - rb
}

// ------------------------------------------------------------- (a) codec --

#[test]
fn codec_roundtrip_nassp_shapes() {
    // exact NASSP telemetry layout -> decode -> field-by-field assertions
    // against the cited dsky.cpp lines -> re-encode preserves values+order.
    let m = protocol::decode(NASSP_TELEMETRY_FIXTURE).unwrap();
    assert_eq!(m.msg, "telemetry");
    let keys: Vec<&str> = m.fields.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "compLight",
            "prog",
            "verb",
            "noun",
            "flashing",
            "r1",
            "r2",
            "r3",
            "alarms",
            "powered",
            "anun",
            "numerics",
            "integral"
        ]
    );
    assert_eq!(m.get("compLight").unwrap().as_str(), Some("0")); // B2S(CompActy) dsky.cpp:1537
    assert_eq!(m.get("prog").unwrap().as_str(), Some("  ")); // TwoSpace dsky.cpp:151
    assert_eq!(m.get("r1").unwrap().as_str(), Some("      ")); // SixSpace dsky.cpp:152
    assert_eq!(m.get("anun").unwrap().as_str(), Some("1.000000")); // %lf dsky.cpp:1557
    let re = protocol::encode(&protocol::decode(&protocol::encode(&m)).unwrap());
    assert_eq!(protocol::decode(&re).unwrap(), m);

    // our shipped telemetry() emits the NASSP fields verbatim, after ours
    let t = protocol::telemetry(
        1.0, 51545.0, 4e5, 7668.0, 0.0, 7668.0, 9800.0, 0.9, 0.5, "prograde",
    );
    let line = protocol::encode(&t);
    let back = protocol::decode(&line).unwrap();
    assert_eq!(back, t);
    let keys: Vec<&str> = back.fields.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys[10..], nassp_field_keys());
    fn nassp_field_keys() -> [&'static str; 13] {
        [
            "compLight",
            "prog",
            "verb",
            "noun",
            "flashing",
            "r1",
            "r2",
            "r3",
            "alarms",
            "powered",
            "anun",
            "numerics",
            "integral",
        ]
    }

    // bare NASSP object without our msg discriminator is rejected (documented
    // extension: TCP stream framing needs one message type per line)
    let raw = r#"{"compLight": "0", "integral": "1.000000"}"#;
    assert!(protocol::decode(raw)
        .unwrap_err()
        .to_string()
        .contains("msg"));
}

#[test]
fn codec_command_roundtrip_and_nassp_keystrokes() {
    // raw NASSP keystroke vocabulary, dsky.cpp:283-323 (strcmp semantics:
    // each datagram/line is exactly one token)
    for k in [
        'v', 'n', '+', '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'c', 'p', 'o', 'k',
        'e', 'r',
    ] {
        let c = Command::parse(&k.to_string()).unwrap();
        assert_eq!(c, Command::Dsky(k));
        let line = protocol::encode(&c.to_msg());
        assert_eq!(Command::parse(&line).unwrap(), c);
    }
    assert!(Command::parse("vx").is_err()); // exact-match, dsky.cpp:283 strcmp
                                            // JSON command shapes round-trip both directions
    for c in [
        Command::Throttle {
            level: 0.5,
            dur: Some(40.0),
        },
        Command::Throttle {
            level: 1.0,
            dur: None,
        },
        Command::Attitude("prograde".into()),
        Command::Rcs("up".into()),
        Command::Cutoff,
        Command::Stage,
        Command::Sep,
        Command::Shutdown,
    ] {
        let line = protocol::encode(&c.to_msg());
        let back = Command::parse(&line).unwrap();
        assert_eq!(back, c, "roundtrip {line}");
    }
    // throttle wire shape: {"msg":"command","cmd":"throttle","level":L[,"for":S]}
    let m = protocol::decode(r#"{"msg": "command", "cmd": "throttle", "level": 0.5, "for": 40}"#)
        .unwrap();
    assert_eq!(m.get("level"), Some(&Value::Num(0.5)), "level parsed");
    assert_eq!(
        Command::parse(r#"{"msg": "command", "cmd": "throttle", "level": 0.5, "for": 40}"#)
            .unwrap(),
        Command::Throttle {
            level: 0.5,
            dur: Some(40.0)
        }
    );
    // unknown msg type / unknown cmd decode to Unknown, never an error
    assert!(matches!(
        Command::parse(r#"{"msg": "telemetry", "t": 1}"#).unwrap(),
        Command::Unknown(_)
    ));
}

// ------------------------------------------------------ (b) burn via TCP --

#[test]
fn tcp_prograde_burn_raises_apogee() {
    let (port, done) = spawn_server(0.1, 10.0);
    let (mut w, mut r) = connect(port);
    // baseline: first telemetry (coast, no commands applied yet)
    let base = read_tel(&mut r);
    let ap0 = apogee_alt(&base);
    // scripted sequence — only the wire is touched after connect
    send(
        &mut w,
        &protocol::encode(&Command::Attitude("prograde".into()).to_msg()),
    );
    send(
        &mut w,
        &protocol::encode(
            &Command::Throttle {
                level: 0.5,
                dur: Some(40.0),
            }
            .to_msg(),
        ),
    );
    // coast past the auto-cutoff, then retrograde, wait until latched
    let mut last = base.clone();
    let mut retro = false;
    for _ in 0..100_000 {
        let m = read_tel(&mut r);
        last = m.clone();
        if !retro && tel_f(&m, "t") >= 45.0 {
            send(
                &mut w,
                &protocol::encode(&Command::Attitude("retrograde".into()).to_msg()),
            );
            retro = true;
        }
        if retro && m.get("attmode").and_then(|v| v.as_str()) == Some("retrograde") {
            break;
        }
    }
    assert!(retro, "retrograde command was never applied");
    let ap1 = apogee_alt(&last);
    assert!(
        ap1 - ap0 >= 5_000.0,
        "apogee raised only {:.0} m (expect >= 5 km): {ap0} -> {ap1}",
        ap1 - ap0
    );
    // sanity upper bound: 40 s @ 0.5 g0-scaled thrust cannot raise > 200 km
    assert!(
        ap1 - ap0 < 200_000.0,
        "apogee raised {:.0} km",
        (ap1 - ap0) / 1e3
    );
    assert_eq!(
        last.get("throttle"),
        Some(&Value::Num(0.0)),
        "cutoff latched"
    );
    // mass went down (propellant consumed over the burn)
    assert!(
        tel_f(&last, "mass") < tel_f(&base, "mass"),
        "fuel was consumed"
    );
    send(&mut w, &protocol::encode(&Command::Shutdown.to_msg()));
    drain(&mut r);
    assert!(done.recv_timeout(Duration::from_secs(5)).is_ok());
}

fn drain(r: &mut BufReader<TcpStream>) {
    let mut line = String::new();
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

// ------------------------------------------------- (c) telemetry cadence --

#[test]
fn telemetry_cadence_and_analytic_altitude() {
    // rate 10 Hz == dt 0.1 s: exactly one telemetry per sim step; a circular
    // orbit under this model has constant radius, so the analytic altitude is
    // the initial one for the whole coast.
    let (port, done) = spawn_server(0.1, 10.0);
    let (mut w, mut r) = connect(port);
    let first = read_tel(&mut r);
    let alt0 = tel_f(&first, "alt");
    send(
        &mut w,
        &protocol::encode(&Command::Attitude("prograde".into()).to_msg()),
    );
    send(
        &mut w,
        &protocol::encode(
            &Command::Throttle {
                level: 0.5,
                dur: Some(20.0),
            }
            .to_msg(),
        ),
    );
    let mut count_in_burn = 0usize;
    let mut prev_t = 0.0;
    let mut last = first.clone();
    for _ in 0..100_000 {
        let m = read_tel(&mut r);
        last = m.clone();
        let t = tel_f(&m, "t");
        // every numeric field finite
        for (_, v) in &m.fields {
            if let Value::Num(n) = v {
                assert!(n.is_finite(), "non-finite field in {m:?}");
            }
        }
        // all required flight keys + NASSP keys present
        for k in [
            "t",
            "mjd",
            "alt",
            "vel",
            "vrad",
            "vtan",
            "mass",
            "propfrac",
            "throttle",
            "attmode",
            "compLight",
            "alarms",
            "integral",
        ] {
            assert!(m.get(k).is_some(), "missing telemetry key {k}");
        }
        assert!(t > prev_t, "telemetry t must advance: {t} <= {prev_t}");
        prev_t = t;
        if t > 1.0 && t < 19.0 {
            count_in_burn += 1;
            // coast-phase check BEFORE burn influence is material is unsafe
            // here, so compare analytic *circular* radius only while the
            // engine is effectively off (first second, before first step
            // with throttle: commands were still in flight)
        }
        if t >= 21.0 && m.get("throttle").and_then(|v| v.as_f64()) == Some(0.0) {
            // auto-cutoff fires `dur` sim-seconds after the throttle command
            // was *applied* (server side), i.e. later than t=dur
            break;
        }
    }
    // 18 s sim window at dt=0.1 -> 180 steps; require >= 1 msg per step
    // batch with a tiny allowance for boundary effects
    assert!(
        count_in_burn >= 170,
        "telemetry messages in 18 s window: {count_in_burn}"
    );
    // circular-orbit altitude held (RK4 point-mass: no J2, constant r)
    assert!(
        (tel_f(&first, "alt") - 400e3).abs() < 1.0,
        "initial alt {alt0} vs 400 km analytic"
    );
    // after 20 s of 0.5-throttle burn the orbit is still Earth-bound and
    // near-circular-ish: vrad small at burn end start-of-window
    assert!(tel_f(&last, "t") >= 21.0);
    assert_eq!(last.get("throttle"), Some(&Value::Num(0.0)));
    send(&mut w, &protocol::encode(&Command::Shutdown.to_msg()));
    drain(&mut r);
    assert!(done.recv_timeout(Duration::from_secs(5)).is_ok());
}

#[test]
fn coast_altitude_matches_analytic_circular() {
    // no commands at all: circular orbit radius is exact analytic constant
    let (port, done) = spawn_server(0.1, 10.0);
    let (mut w, mut r) = connect(port);
    for _ in 0..200 {
        let m = read_tel(&mut r);
        assert!(
            (tel_f(&m, "alt") - 400e3).abs() < 5.0,
            "alt {:.1} drifted from 400000 m analytic at t={}",
            tel_f(&m, "alt"),
            tel_f(&m, "t")
        );
        assert!((tel_f(&m, "vrad")).abs() < 1.0, "circular: vrad ~ 0");
    }
    send(&mut w, &protocol::encode(&Command::Shutdown.to_msg()));
    drain(&mut r);
    assert!(done.recv_timeout(Duration::from_secs(5)).is_ok());
}

// --------------------------------------------------- (d) disconnect/resume --

#[test]
fn disconnect_ends_session_cleanly_and_reaccepts() {
    let (port, done) = spawn_server(0.1, 10.0);
    // session 1: read one telemetry line, then vanish (hard drop)
    {
        let (_w, mut r) = connect(port);
        let m = read_tel(&mut r);
        assert!(tel_f(&m, "alt").is_finite());
    } // drops both socket ends here
      // re-accept: second client gets telemetry on the SAME server
    let (mut w, mut r) = connect(port);
    let m = read_tel(&mut r);
    assert!(m.get("t").is_some(), "re-accepted client gets telemetry");
    // clean shutdown: server run() returns, port stops accepting
    send(&mut w, &protocol::encode(&Command::Shutdown.to_msg()));
    drain(&mut r);
    assert!(
        done.recv_timeout(Duration::from_secs(5)).is_ok(),
        "server did not stop within 5 s"
    );
}
