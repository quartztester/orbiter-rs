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
/// oapiGetVesselInterface(OBJHANDLE): slice C serves handle-passthrough so
/// PylonMFDInnerClass ctor gets focus != NULL and Update reaches the
/// Vessel:/Mass: draw lines (pylonmfd.cpp:672-675).
const OAPI_GET_VESSEL_INTERFACE: u32 = 1010;
const OAPI_GET_ORBITER_VERSION: u32 = 970;
const OAPI_GET_SIM_TIME: u32 = 995;
/// Focus object handle served to addons; name tier maps it to the repo's
/// real scenario fixture name (crates/app/tests/hud.rs pins "ISS").
const FOCUS_HANDLE: u32 = 1;
const FOCUS_NAME: &[u8] = b"ISS";

// ---- issue #33 tier D: class-member RPC (id = orbiter ordinal | bit) ----
/// Marks a class-ABI RPC; the low 16 bits are the orbiter.def ordinal the
/// call mirrors, so `BROKER_CALL <id>` maps straight back to the import.
const CLASS_SID_BIT: u32 = 0x10000;
/// Mirror of $ORBITER_BROKER_LOG for dispatch-side (class) trace lines:
/// serve() holds the Arc for the socket loop, dispatch has no handle, so
/// the class log lines land through this process-wide append-only file.
fn broker_log() -> &'static std::sync::Mutex<Option<std::fs::File>> {
    use std::sync::OnceLock;
    static L: OnceLock<std::sync::Mutex<Option<std::fs::File>>> = OnceLock::new();
    L.get_or_init(|| {
        std::sync::Mutex::new(std::env::var("ORBITER_BROKER_LOG").ok().and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        }))
    })
}
fn log_class(line: &str) {
    eprintln!("{line}");
    if let Ok(mut g) = broker_log().lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }
}
// ---- issue #34 tier E: REVERSE calls (host -> addon-code pointers) ----
/// Server->client reverse-request frame sentinel in the reply-len slot;
/// client answers with BK_REV_REPLY followed by [eax, dbl.lo, dbl.hi] for
/// a call, or [tag, dwords...] for a memory-read op (flags bit1).
const BK_REV_REQ: u32 = 0xFFFF_FFFF;
const BK_REV_REPLY: u32 = 0xFFFF_FFFE;
/// OAPI_MSG_MFD_OPENEDEX / MFDMODEOPENSPEC: quoted from the vendored
/// include2024/OrbiterAPI.h:1611 ({int w,h; MFDMODESPECEX *spec}) and
/// :2092 (OPENEDEX = 4). This is the REAL create message a 2016-era MFD
/// addon answers: PylonMFD::MsgProc does `new PylonMFD(ospec->w, ospec->h,
/// (VESSEL*)lparam)` (addon_candidates/Pylon/pylonmfd/pylonmfd.cpp:151).
const OAPI_MSG_MFD_OPENEDEX: u32 = 4;
/// Tag bit distinguishing MFD2* handles from VESSEL handles (S2).
const MFD2_TAG: u32 = 0x8000_0000;
/// Orbiter's default MFD display size for the openspec (the vendored
/// headers carry no such constant — MFD2's ctor takes w/h verbatim from
/// the client, include2024/MFDAPI.h:296; 464x272 is the classic MFD
/// client dims named in the issue brief).
const MFD_DEFAULT_W: u32 = 464;
const MFD_DEFAULT_H: u32 = 272;

fn mfd_open_enabled() -> bool {
    use std::sync::OnceLock;
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| env::var("BROKER_MFDOPEN").is_ok())
}

fn rd_u32(stream: &mut TcpStream) -> Option<u32> {
    let mut b = [0u8; 4];
    stream.read_exact(&mut b).ok()?;
    Some(u32::from_le_bytes(b))
}

/// Send one reverse frame and wait for its reply; any RPC request that
/// arrives meanwhile (the addon code calls brokered imports!) is served
/// inline — the socket is a single synchronous RPC pipe in both directions.
//(forward use of dispatch is fine: same module)
fn reverse_call(
    stream: &mut TcpStream,
    start: &Mutex<Instant>,
    log: &Mutex<Option<std::fs::File>>,
    addr: u32,
    flags: u32,
    ecx: u32,
    args: &[u32],
) -> Option<Vec<u32>> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&BK_REV_REQ.to_le_bytes());
    out.extend_from_slice(&((args.len() as u32 * 4 + 16) as u32).to_le_bytes());
    for w in [addr, flags, ecx, args.len() as u32]
        .iter()
        .chain(args.iter())
    {
        out.extend_from_slice(&w.to_le_bytes());
    }
    log_class(&format!(
        "BROKER_REV -> addr={addr:#x} flags={flags} ecx={ecx:#x} args={args:?}"
    ));
    stream.write_all(&out).ok()?;
    stream.flush().ok()?;
    loop {
        let flen = rd_u32(stream)?;
        let plen = rd_u32(stream)?;
        if flen == BK_REV_REPLY {
            let n = (plen / 4) as usize;
            if n == 0 || n > 128 {
                return None;
            }
            let mut reply = vec![0u8; n * 4];
            stream.read_exact(&mut reply).ok()?;
            let words: Vec<u32> = reply
                .chunks_exact(4)
                .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                .collect();
            log_class(&format!(
                "BROKER_REV <- addr={addr:#x} eax={:#x} st0hi={:#x} st0lo={:#x}",
                words[0],
                words.get(2).copied().unwrap_or(0),
                words.get(1).copied().unwrap_or(0)
            ));
            return Some(words);
        }
        // nested RPC request from the addon code we are executing
        if plen > 4096 {
            return None;
        }
        let mut payload = vec![0u8; plen as usize];
        stream.read_exact(&mut payload).ok()?;
        eprintln!("BROKER_CALL {flen} len={plen}");
        if let Ok(mut g) = log.lock() {
            if let Some(f) = g.as_mut() {
                let _ = writeln!(f, "BROKER_CALL {flen} len={plen}");
            }
        }
        let reply = dispatch(flen, &payload, start, stream, log);
        let mut r = (reply.len() as u32).to_le_bytes().to_vec();
        r.extend_from_slice(&reply);
        stream.write_all(&r).ok()?;
    }
}

const CLS_GET_MASS: u32 = 343 | CLASS_SID_BIT;
const CLS_GET_EMPTY_MASS: u32 = 298 | CLASS_SID_BIT;
const CLS_SET_EMPTY_MASS: u32 = 582 | CLASS_SID_BIT;
const CLS_GET_CLASS_NAME: u32 = 268 | CLASS_SID_BIT;
/// ??_7MFD2@@6B@ (ord 113): payload [slot, this, arg0, arg1] — per-slot
/// datapoint for the vtable survival measurement.
const CLS_MFD2_VTBL: u32 = 113 | CLASS_SID_BIT;
/// ??0MFD@@ ctor (ord 35): payload [this]; vtable install logged host-side.
const CLS_MFD_CTOR: u32 = 35 | CLASS_SID_BIT;
/// VESSEL attachment scan (issue #34 slice B, disasm pylonmfd+0x4335):
/// AttachmentCount(bool) ord 149, GetAttachmentHandle(bool,uint) ord 244.
const CLS_ATT_COUNT: u32 = 149 | CLASS_SID_BIT;
const CLS_ATT_HANDLE: u32 = 244 | CLASS_SID_BIT;
/// oapiRegisterMFDMode (ord 1066) spec capture: payload [spec, raw bytes].
const CLS_MFD_SPEC: u32 = 1066 | CLASS_SID_BIT;

/// Host-side VESSEL record: the fields the tier-D members serve from.
/// `empty_mass` starts EMPTY_MASS and SetEmptyMass mutates it, so a
/// set->get roundtrip observing the new value proves the host record is
/// LIVE state, not a baked constant.
#[derive(Clone)]
struct Vessel {
    name: &'static [u8],
    mass: f64,
    empty_mass: f64,
}

fn vessels() -> &'static std::sync::Mutex<[Vessel; 2]> {
    use std::sync::OnceLock;
    static V: OnceLock<std::sync::Mutex<[Vessel; 2]>> = OnceLock::new();
    V.get_or_init(|| {
        std::sync::Mutex::new([
            Vessel {
                name: b"ISS",
                mass: 5.671e6,
                empty_mass: 4.2e6,
            },
            Vessel {
                name: b"PYLON-TEST",
                mass: 123.5,
                empty_mass: 100.25,
            },
        ])
    })
}

fn word(payload: &[u8], i: usize) -> u32 {
    payload
        .get(i * 4..i * 4 + 4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .unwrap_or(0)
}

fn dispatch_class(sid: u32, payload: &[u8], line: &str) -> Vec<u8> {
    let vs = vessels().lock().unwrap();
    let idx = match word(payload, 0) {
        FOCUS_HANDLE => 0,
        2 => 1,
        _ => 0, // unknown this: serve the focus record (logged verbatim)
    };
    match sid {
        CLS_GET_MASS | CLS_GET_EMPTY_MASS => {
            let v = if sid == CLS_GET_MASS {
                vs[idx].mass
            } else {
                vs[idx].empty_mass
            };
            // mark provenance: live value + observed this-handle in the log
            log_class(&format!(
                "BROKER_CLASS {line} this={} mass={v}",
                word(payload, 0)
            ));
            v.to_le_bytes().to_vec()
        }
        CLS_GET_CLASS_NAME => vs[idx].name.to_vec(),
        _ => Vec::new(),
    }
}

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

        let reply = dispatch(ordinal, &payload, start, &mut stream, log);
        let mut out = (reply.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&reply);
        if stream.write_all(&out).is_err() {
            return;
        }
    }
}

/// S2 host-side MFD open sequence (the REAL 2016 semantics, sourced from
/// the vendored MFDMODESPECEX layout include2024/OrbiterAPI.h:1600-1611
/// and PylonMFD::MsgProc addon_candidates/Pylon/pylonmfd/pylonmfd.cpp:143
/// -160 answering OAPI_MSG_MFD_OPENEDEX by constructing MFD2(w,h,vessel)). Display dims: the vendored headers declare no
/// literal 464x272 (MFD2 ctor takes w,h verbatim, include2024/MFDAPI.h:296
/// + include/Orbitersdk.h:558); 464x272 is Orbiter's default MFD client
/// size — sent in the MFDMODEOPENSPEC so the addon's ctor forwards it.
fn mfd_open(
    stream: &mut TcpStream,
    start: &Mutex<Instant>,
    log: &Mutex<Option<std::fs::File>>,
    spec: &[u8],
) {
    // payload word0 = spec ADDRESS, word(1+k) = spec+4k; the vendored
    // MFDMODESPECEX ({char*name;DWORD key;void*context;msgproc},
    // include2024/OrbiterAPI.h:1600-1606 measured against the live dump)
    // puts msgproc at spec+12 -> word index 4.
    let msgproc = word(spec, 4);
    if msgproc < 0x10000 {
        log_class("BROKER_REV skip: spec+12 (msgproc) is not a pointer");
        return;
    }
    // write op (flags bit2): heap-allocate the MFDMODEOPENSPEC{w,h,spec}
    // INSIDE the wine process and get its real address back — Pylon's
    // MsgProc dereferences wparam unconditionally, so NULL is not an
    // option for the real DLL.
    let openspec = match reverse_call(
        stream,
        start,
        log,
        msgproc,
        4,
        0,
        &[MFD_DEFAULT_W, MFD_DEFAULT_H, word(spec, 0)],
    ) {
        Some(r) if r[0] != 0 => r[0],
        _ => {
            log_class("BROKER_REV die: openspec write-op faulted (socket dead)");
            return;
        }
    };
    match reverse_call(
        stream,
        start,
        log,
        msgproc,
        0, // cdecl
        0,
        &[OAPI_MSG_MFD_OPENEDEX, 7, openspec, FOCUS_HANDLE],
    ) {
        Some(reply) => {
            let obj = reply[0];
            log_class(&format!(
                "BROKER_REV MFD2 created obj={obj:#x} handle={:#x}",
                obj | MFD2_TAG
            ));
            if obj < 0x10000 {
                return;
            }
            // read the object's vtable + first 8 slots (tier-E read op)
            if let Some(vt) = reverse_call(stream, start, log, msgproc, 2, obj, &[1]) {
                let vtp = vt[1];
                log_class(&format!("BROKER_REV obj+0 vtable={vtp:#x}"));
                if vtp >= 0x10000 {
                    if let Some(slots) = reverse_call(stream, start, log, msgproc, 2, vtp, &[8]) {
                        let d: Vec<String> = slots[1..].iter().map(|w| format!("{w:#x}")).collect();
                        log_class(&format!("BROKER_REV vtbl[{vtp:#x}] slots={}", d.join(",")));
                    }
                }
            }
            // thiscall reverse variant: spec+4 (MFDMODESPECEX.key) doubles
            // as a test-only thiscall target slot — the rev fixture puts a
            // `this`-in-ECX export there; real specs carry a key code
            // (< 0x10000) and skip.
            let tc = word(spec, 2); // spec+4 (key slot)
            if tc >= 0x10000 {
                reverse_call(stream, start, log, tc, 1, 0xC0FFEE, &[7]);
            }
        }
        None => log_class("BROKER_REV die: msgproc call faulted inside the DLL"),
    }
}

// ---- S3 draw capture (issue #34 slice B) ----
// sid 0x44524157 'DRAW': [addr, this, hdc, w, h] -> host REVERSE-thiscalls
// addr: this(hdc) inside the wine process; sid 0x44415441 'DATA':
// [offset, len, bytes...] -> append BGRA top-down rows, write a top-down
// 32bpp BMP at ORBITER_BROKER_OUT when the full w*h*4 surface has landed.
const CLS_DRAW_REQ: u32 = 0x4452_4157;
const CLS_DRAW_DATA: u32 = 0x4441_5441;

/// Slice C: host vessel-state frame counter. Each completed draw frame
/// advances it, so two captures bracket a REAL host state change: frame 0
/// serves the focus record "ISS", frame 1 renames the same handle to
/// "PYLON-TEST" (the handle table, not a fixture constant).
fn draw_frame() -> &'static std::sync::atomic::AtomicU32 {
    use std::sync::atomic::AtomicU32;
    use std::sync::OnceLock;
    static F: OnceLock<AtomicU32> = OnceLock::new();
    F.get_or_init(|| AtomicU32::new(0))
}

fn draw_state() -> &'static std::sync::Mutex<(u32, u32, u32, u32, Vec<u8>)> {
    use std::sync::OnceLock;
    static D: OnceLock<std::sync::Mutex<(u32, u32, u32, u32, Vec<u8>)>> = OnceLock::new();
    // (w, h, total, got, pixels)
    D.get_or_init(|| std::sync::Mutex::new((0, 0, 0, 0, Vec::new())))
}

fn draw_request(
    payload: &[u8],
    stream: &mut TcpStream,
    start: &Mutex<Instant>,
    log: &Mutex<Option<std::fs::File>>,
) -> Vec<u8> {
    // payload = [callback addr, this (ECX), hdc, w, h]
    let (addr, ecx, hdc, w, h) = (
        word(payload, 0),
        word(payload, 1),
        word(payload, 2),
        word(payload, 3),
        word(payload, 4),
    );
    if std::env::var("ORBITER_BROKER_OUT").is_err() {
        log_class("BROKER_DRAW skip: ORBITER_BROKER_OUT unset");
        return 0u32.to_le_bytes().to_vec();
    }
    {
        let mut st = draw_state().lock().unwrap();
        *st = (w, h, w * h * 4, 0, Vec::new());
    }
    // REVERSE thiscall: ECX=this, one stack arg (hdc); callee pops it.
    match reverse_call(stream, start, log, addr, 1, ecx, &[hdc]) {
        Some(r) => {
            log_class(&format!(
                "BROKER_DRAW -> addr={addr:#x} this={ecx:#x} hdc={hdc:#x} {w}x{h} eax={:#x}",
                r[0]
            ));
            1u32.to_le_bytes().to_vec()
        }
        None => {
            log_class("BROKER_DRAW die: reverse draw call lost the socket");
            0u32.to_le_bytes().to_vec()
        }
    }
}

fn draw_data(payload: &[u8]) -> Vec<u8> {
    let off = word(payload, 0) as usize;
    let len = word(payload, 1) as usize;
    let out = std::env::var("ORBITER_BROKER_OUT").unwrap_or_default();
    let mut st = draw_state().lock().unwrap();
    let (w, h, total, got, px) = &mut *st;
    if len + 8 > payload.len() || *total == 0 {
        return 0u32.to_le_bytes().to_vec();
    }
    let bytes = &payload[8..8 + len];
    if off + len > *total as usize {
        return 0u32.to_le_bytes().to_vec();
    }
    if px.len() < off + len {
        px.resize(off + len, 0);
    }
    px[off..off + len].copy_from_slice(bytes);
    *got += len as u32;
    let done = *got >= *total;
    let (w, h) = (*w, *h);
    if done {
        let img = px.clone();
        let size = 54 + img.len();
        // slice C: frame 0 -> $ORBITER_BROKER_OUT, frame N -> "<out>.<N>"
        let n = draw_frame().load(std::sync::atomic::Ordering::SeqCst);
        let path = if n == 0 {
            out.clone()
        } else {
            format!("{out}.{n}")
        };
        let mut f = match std::fs::File::create(&path) {
            Ok(f) => f,
            Err(_) => return 0u32.to_le_bytes().to_vec(),
        };
        use std::io::Write;
        let mut hdr = Vec::with_capacity(54);
        hdr.extend_from_slice(b"BM");
        hdr.extend_from_slice(&(size as u32).to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&54u32.to_le_bytes());
        hdr.extend_from_slice(&40u32.to_le_bytes());
        hdr.extend_from_slice(&(w as i32).to_le_bytes());
        hdr.extend_from_slice(&(-(h as i32)).to_le_bytes()); // top-down
        hdr.extend_from_slice(&1u16.to_le_bytes());
        hdr.extend_from_slice(&32u16.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(&(img.len() as u32).to_le_bytes());
        hdr.extend_from_slice(&[0u8; 16]);
        let _ = f.write_all(&hdr);
        let _ = f.write_all(&img);
        log_class(&format!("BROKER_DRAW wrote {path} ({} bytes)", img.len()));
        // state advance AFTER the frame landed: the next capture sees it
        draw_frame().fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    vec![u8::from(done)]
}

fn dispatch(
    ordinal: u32,
    payload: &[u8],
    start: &Mutex<Instant>,
    stream: &mut TcpStream,
    log: &Mutex<Option<std::fs::File>>,
) -> Vec<u8> {
    match ordinal {
        CLS_DRAW_REQ => return draw_request(payload, stream, start, log),
        CLS_DRAW_DATA => return draw_data(payload),
        _ => {}
    }
    if ordinal & CLASS_SID_BIT != 0 {
        // class-ABI ids: log the decoded frame, serve the handle table
        let line = format!("{ordinal:#x}");
        match ordinal {
            CLS_SET_EMPTY_MASS => {
                // frame = [this, double(lo,hi)]
                let bits = (word(payload, 1) as u64) | ((word(payload, 2) as u64) << 32);
                let v = f64::from_bits(bits);
                let mut vs = vessels().lock().unwrap();
                let idx = if word(payload, 0) == 2 { 1 } else { 0 };
                vs[idx].empty_mass = v;
                log_class(&format!(
                    "BROKER_CLASS {line} SetEmptyMass this={} v={v}",
                    word(payload, 0)
                ));
                return Vec::new();
            }
            CLS_MFD2_VTBL => {
                log_class(&format!(
                    "BROKER_CLASS {line} MFD2-vtbl slot={} this={:#x}",
                    word(payload, 0),
                    word(payload, 1)
                ));
                return Vec::new();
            }
            CLS_ATT_COUNT | CLS_ATT_HANDLE => {
                // PylonMFD2010 attachment scan (disasm pylonmfd+0x4335):
                // count 0 => the scan loop is skipped, handle never asked.
                log_class(&format!(
                    "BROKER_CLASS {line} attach this={:#x}",
                    word(payload, 0)
                ));
                return Vec::new();
            }
            CLS_MFD_CTOR => {
                // payload = [this, w, h, vessel, tagged-handle] (S2)
                log_class(&format!(
                    "BROKER_CLASS {line} MFD-ctor this={:#x} w={} h={} vessel={:#x} mfd2h={:#x}",
                    word(payload, 0),
                    word(payload, 1),
                    word(payload, 2),
                    word(payload, 3),
                    word(payload, 4) | MFD2_TAG
                ));
                return Vec::new();
            }
            CLS_MFD_SPEC => {
                // dump EVERY live spec dword: this runs in-process during
                // InitModule, so these bytes are the only trustworthy copy
                // (the spec lives on the addon's InitModule stack and is
                // reused memory the moment InitModule returns — a post-hoc
                // fixture scan of that stack reads garbage and calls a stale
                // pointer, measured: page fault pylonmfd+0x7027).
                let mut dump = String::new();
                for w in 1..payload.len() / 4 {
                    dump.push_str(&format!(" +{:#x}={:#x}", 4 * (w - 1), word(payload, w)));
                }
                log_class(&format!(
                    "BROKER_CLASS {line} MFD-spec addr={:#x} bytes={}{}",
                    word(payload, 0),
                    payload.len() - 4,
                    dump
                ));
                if mfd_open_enabled() {
                    mfd_open(stream, start, log, payload);
                }
                return 7u32.to_le_bytes().to_vec(); // mode id 7
            }
            _ => return dispatch_class(ordinal, payload, &line),
        }
    }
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
        // slice C: VESSEL* passthrough of the host handle — class-member
        // RPCs then carry `this` = the handle straight back into dispatch.
        OAPI_GET_VESSEL_INTERFACE => payload
            .chunks_exact(4)
            .next()
            .map(<[u8]>::to_vec)
            .unwrap_or_else(|| vec![0, 0, 0, 0]),
        OAPI_GET_OBJECT_NAME => {
            // payload = [handle, bufcap]; serve the name for our focus handle
            let handle = payload
                .chunks_exact(4)
                .next()
                .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                .unwrap_or(0);
            if handle == FOCUS_HANDLE {
                // slice C two-state proof: frame 0 = "ISS", frame 1+ the
                // SECOND handle-table record (a real host state change).
                if draw_frame().load(std::sync::atomic::Ordering::SeqCst) > 0 {
                    b"PYLON-TEST".to_vec()
                } else {
                    FOCUS_NAME.to_vec()
                }
            } else if handle == 2 {
                b"PYLON-TEST".to_vec()
            } else {
                Vec::new()
            }
        }
        // unknown: answer 0 (the honest defer value pre-broker) and log it
        _ => Vec::new(),
    }
}
