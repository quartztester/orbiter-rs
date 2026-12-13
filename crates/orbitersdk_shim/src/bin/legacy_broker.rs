// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #32 broker v0 host: a LIVE TCP RPC server answering the calls that
//! the generated `Orbiter.exe` broker thunks (`scripts/wine_probe/
//! genbroker.py` + `broker_client.c`) forward from addons running under
//! wine. std-only by design — the shim crate must not gain heavy deps.
//!
//! Wire protocol (little-endian, one persistent connection per addon):
//!   request: u32 ordinal | u32 payload_len | payload bytes
//!   reply:   u32 reply_len  | reply bytes (0/4/8 scalar or raw name bytes)
//!
//! Serve `--port 0` to bind an ephemeral port: the actually-bound port goes
//! to stdout as `BROKER_LISTEN <port>` so tests never race a fixed port.
//! Binds 127.0.0.1 plus the docker bridge gw (default-route source from
//! /proc/net/route) so containers can reach it; unix-only in practice, on
//! anything else the second bind silently fails.
//!
//! Every request is logged as `BROKER_CALL <ordinal> len=<n>` to stderr and
//! (when `$ORBITER_BROKER_LOG` names a file) appended there, so the probe
//! can print exactly which ordinals the addon's InitModule hit.

use std::env;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Instant;

/// oapiGetOrbiterVersion answer: Orbiter 2016 P1 build .8 — the live value
/// the classic SDK reports for that release (issue #32 proof constant).
const ORBITER_VERSION: u32 = 20168;
const OAPI_GET_FOCUS_OBJECT: u32 = 925;
const OAPI_GET_OBJECT_NAME: u32 = 966;
const OAPI_GET_ORBITER_VERSION: u32 = 970;
const OAPI_GET_SIM_TIME: u32 = 995;
/// Focus object handle served to addons; name tier maps it to the repo's
/// real scenario fixture name (crates/app/tests/hud.rs pins "ISS").
const FOCUS_HANDLE: u32 = 1;
const FOCUS_NAME: &[u8] = b"ISS";

fn main() {
    let want = env::args()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(49712);
    let mut ips: Vec<Ipv4Addr> = vec![Ipv4Addr::LOCALHOST];
    ips.extend(bridge_ips());

    // first bind picks the port (want, fallback ephemeral); every extra
    // bridge address must then serve the SAME port (containers dial it).
    let mut listeners = 'bind: {
        for port in [want, 0u16] {
            let mut bound: Vec<TcpListener> = Vec::new();
            let mut chosen = port;
            for ip in &ips {
                let sa = SocketAddr::from((*ip, chosen));
                match TcpListener::bind(sa) {
                    Ok(l) => {
                        if bound.is_empty() {
                            chosen = l.local_addr().map(|a| a.port()).unwrap_or(port);
                        }
                        bound.push(l);
                    }
                    Err(e) => eprintln!("broker: bind {sa} skipped: {e}"),
                }
            }
            if !bound.is_empty() {
                println!("BROKER_LISTEN {chosen}");
                let _ = std::io::stdout().flush();
                break 'bind bound;
            }
        }
        eprintln!("broker: no bindable address");
        std::process::exit(2);
    };
    let start = std::sync::Arc::new(Mutex::new(Instant::now()));
    let log = std::sync::Arc::new(Mutex::new(
        env::var("ORBITER_BROKER_LOG")
            .ok()
            .and_then(|p| OpenOptions::new().create(true).append(true).open(p).ok()),
    ));
    for l in listeners.drain(1..) {
        // extra bridge addresses on their own thread (std-only accept loop)
        let (start, log) = (std::sync::Arc::clone(&start), std::sync::Arc::clone(&log));
        std::thread::spawn(move || {
            for conn in l.incoming() {
                if let Ok(stream) = conn {
                    serve(stream, &start, &log);
                }
            }
        });
    }
    for conn in listeners[0].incoming() {
        let Ok(stream) = conn else { continue };
        let Ok(peer) = stream.peer_addr() else {
            continue;
        };
        eprintln!("BROKER_CONN {peer}");
        serve(stream, &start, &log);
    }
}

/// Host-side addresses of private LAN bridges (docker0 = 172.17.0.1):
/// every /32 host entry in a 10/8, 172.16/12 or 192.168/16 subnet of
/// /proc/net/fib_trie. std-only interface enumeration; bind failures on
/// non-locals are logged and skipped by the caller.
fn bridge_ips() -> Vec<Ipv4Addr> {
    let text = match std::fs::read_to_string("/proc/net/fib_trie") {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    for w in lines.windows(2) {
        if !w[1].trim().starts_with("/32 host") {
            continue;
        }
        let addr = w[0].trim().strip_prefix("|-- ").unwrap_or("");
        if let Ok(ip) = addr.parse::<Ipv4Addr>() {
            let o = ip.octets();
            if o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
            {
                out.push(ip);
            }
        }
    }
    out
}

fn serve(mut stream: TcpStream, start: &Mutex<Instant>, log: &Mutex<Option<std::fs::File>>) {
    loop {
        let mut h = [0u8; 8];
        if stream.read_exact(&mut h).is_err() {
            return; // addon process exited
        }
        let ordinal = u32::from_le_bytes(h[0..4].try_into().unwrap());
        let len = u32::from_le_bytes(h[4..8].try_into().unwrap()) as usize;
        if len > 4096 {
            return;
        }
        let mut payload = vec![0u8; len];
        if stream.read_exact(&mut payload).is_err() {
            return;
        }
        eprintln!("BROKER_CALL {ordinal} len={len}");
        if let Ok(mut guard) = log.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = writeln!(f, "BROKER_CALL {ordinal} len={len}");
            }
        }

        let reply = dispatch(ordinal, &payload, start);
        let mut out = (reply.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&reply);
        if stream.write_all(&out).is_err() {
            return;
        }
    }
}

fn dispatch(ordinal: u32, payload: &[u8], start: &Mutex<Instant>) -> Vec<u8> {
    match ordinal {
        OAPI_GET_ORBITER_VERSION => ORBITER_VERSION.to_le_bytes().to_vec(),
        OAPI_GET_SIM_TIME => {
            // live host clock: days since broker start, added to the sim
            // epoch — successive calls always differ (u32 ulp ~34 ns).
            let secs = start
                .lock()
                .map(|t| t.elapsed().as_nanos() as f64 / 1e9)
                .unwrap_or(0.0);
            (20000.0 + secs / 86400.0).to_le_bytes().to_vec()
        }
        OAPI_GET_FOCUS_OBJECT => FOCUS_HANDLE.to_le_bytes().to_vec(),
        OAPI_GET_OBJECT_NAME => {
            // payload = [handle, bufcap]; serve the name for our focus handle
            let handle = payload
                .chunks_exact(4)
                .next()
                .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                .unwrap_or(0);
            if handle == FOCUS_HANDLE {
                FOCUS_NAME.to_vec()
            } else {
                Vec::new()
            }
        }
        // unknown: answer 0 (the honest defer value pre-broker) and log it
        _ => Vec::new(),
    }
}
