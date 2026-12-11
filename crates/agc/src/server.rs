// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! TCP bridge server: one external "NASSP client" at a time drives one
//! [`VesselSim`] over newline-delimited JSON (see [`crate::protocol`] for the
//! wire format and its NASSP provenance).
//!
//! Behaviour mirrors the NASSP DSKYOut link's semantics where they exist:
//! - sim steps run only while a client is attached (analogue of the focus
//!   gate around `SendNetworkPacketDSKY`, `src_csm/saturn.cpp:1643-1645`);
//! - one telemetry message per interval, sim-paced, after each step whose
//!   sim time crossed the interval boundary (default 10 Hz);
//! - client disconnect ends the session cleanly; the accept loop re-accepts.
//!
//! std-only (TcpListener + one reader thread per session), single client.

use crate::protocol::{self, Command, Msg};
use physics::{AttitudeMode, VesselSim};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Seconds per day (same constant as `physics::clock::SECONDS_PER_DAY`).
const SECONDS_PER_DAY: f64 = 86400.0;

/// Server tuning.
#[derive(Clone, Debug)]
pub struct ServerOptions {
    /// TCP port; 0 = ephemeral (read back via [`AgcServer::port`]).
    pub port: u16,
    /// Physics step [s] per sim batch.
    pub dt: f64,
    /// Telemetry rate [Hz], sim-paced (default 10).
    pub telemetry_hz: f64,
}

impl Default for ServerOptions {
    fn default() -> Self {
        ServerOptions {
            port: 3002, // NASSP DSKYOut default port, dsky.cpp:204
            dt: 0.1,
            telemetry_hz: 10.0,
        }
    }
}

/// Why a client session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEnd {
    Disconnected,
    Shutdown,
}

/// Bound bridge server. `run` consumes sim steps until [`stop`](Self::stop)
/// or a `shutdown` command; intended to live on one thread.
pub struct AgcServer {
    listener: TcpListener,
    stop: Arc<AtomicBool>,
}

impl AgcServer {
    pub fn bind(opts: &ServerOptions) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", opts.port))?;
        listener.set_nonblocking(true)?;
        Ok(AgcServer {
            listener,
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Actual bound port (use with `port: 0`).
    pub fn port(&self) -> u16 {
        self.listener.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// Request the accept loop to exit (safe from any thread; a pending
    /// `accept` is polled, so this lands within ~10 ms).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Accept loop. The simulation advances only while a client is attached;
    /// time is frozen between sessions (shortcut: mirrors NASSP sending only
    /// while focused; upgrade when multi-client/replay needs wall-time pacing).
    pub fn run(&self, mut sim: VesselSim, start_mjd: f64, opts: &ServerOptions) {
        let nominal_thrust = sim.config.thrust_n;
        let initial_fuel = sim.config.fuel_mass.max(f64::MIN_POSITIVE);
        while !self.stop.load(Ordering::SeqCst) {
            match self.listener.accept() {
                Ok((stream, addr)) => {
                    eprintln!("[agc] client connected {}", addr);
                    // Windows hands accepted sockets the listener's
                    // non-blocking mode (POSIX does not); sessions must be
                    // blocking or every read_line returns WouldBlock.
                    if stream.set_nonblocking(false).is_err() {
                        continue;
                    }
                    let end = session(
                        &mut sim,
                        stream,
                        start_mjd,
                        opts,
                        nominal_thrust,
                        initial_fuel,
                        &self.stop,
                    );
                    eprintln!("[agc] session ended: {end:?}");
                    if end == SessionEnd::Shutdown {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) => {
                    eprintln!("[agc] accept error: {e}");
                    break;
                }
            }
        }
        eprintln!("[agc] server stopped");
    }
}

/// One client session: reader thread + sim step / telemetry loop on this
/// thread. Returns when the client vanishes or asks for shutdown.
fn session(
    sim: &mut VesselSim,
    stream: TcpStream,
    start_mjd: f64,
    opts: &ServerOptions,
    nominal_thrust: f64,
    initial_fuel: f64,
    stop: &AtomicBool,
) -> SessionEnd {
    let (tx, rx) = mpsc::channel::<Command>();
    let reader = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return SessionEnd::Disconnected,
    };
    let (alive_tx, alive_rx) = mpsc::channel::<()>();
    thread::spawn(move || {
        let br = BufReader::new(reader);
        for line in br.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let cmd = match Command::parse(&line) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("[agc] bad command line ignored: {e}");
                    continue;
                }
            };
            if tx.send(cmd).is_err() {
                break;
            }
        }
        // EOF or read error: sender drops -> loop sees Disconnected.
        let _ = alive_tx.send(());
    });

    let mut out = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return SessionEnd::Disconnected,
    };
    let interval = 1.0 / opts.telemetry_hz.max(1e-6);
    let mut auto_cutoff: Option<f64> = None;
    let mut next_report = sim.t + interval;
    let mut end = SessionEnd::Disconnected;
    loop {
        // drain + apply every pending command before stepping (commands only
        // take effect at step boundaries)
        let mut gone = false;
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    if apply(sim, cmd, nominal_thrust, &mut auto_cutoff) == SessionEnd::Shutdown {
                        end = SessionEnd::Shutdown;
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    gone = true;
                    break;
                }
            }
        }
        if end == SessionEnd::Shutdown || (gone && stop.load(Ordering::SeqCst)) {
            end = SessionEnd::Shutdown;
            break;
        }
        if gone {
            end = SessionEnd::Disconnected;
            break;
        }
        sim.step(opts.dt);
        // The step loop is an intentional fast-forward spin; yield so the
        // reader thread (and CI runners with few cores) get scheduled.
        thread::yield_now();
        if let Some(tc) = auto_cutoff {
            if sim.t + 1e-9 >= tc {
                sim.burn = None;
                sim.config.thrust_n = 0.0;
                auto_cutoff = None;
                eprintln!("[agc] auto-cutoff (throttle-for) at t={:.1}", sim.t);
            }
        }
        if sim.t + 1e-9 >= next_report {
            let msg = telemetry_of(sim, start_mjd, nominal_thrust, initial_fuel);
            let line = protocol::encode(&msg);
            if out
                .write_all(line.as_bytes())
                .and_then(|()| {
                    out.write_all(b"\n")?;
                    out.flush()
                })
                .is_err()
            {
                end = SessionEnd::Disconnected;
                break;
            }
            // catch-up: skip missed slots instead of bursting
            while next_report + interval <= sim.t + 1e-9 {
                next_report += interval;
            }
            next_report += interval;
        }
    }
    let _ = out.shutdown(std::net::Shutdown::Both);
    // Grace, never hard-join: on Windows a duplicated socket handle may not
    // abort the reader's blocked read on shutdown (Linux dup() does), which
    // deadlocked session teardown in CI windows-latest. The socket is shut
    // down either way, so an orphaned reader exits on its next read and no
    // handle leaks; run() must return promptly.
    let _ = alive_rx.recv_timeout(Duration::from_millis(500));
    end
}

/// Apply one command to the sim. `Throttle` scales `config.thrust_n` from
/// the session's nominal (the physics model consumes
/// `mdot = thrust_n/(Isp*g0)`, vessel.rs burn bookkeeping, so scaling thrust
/// scales mass flow identically — the only std-visible throttle hook without
/// touching the physics crate).
fn apply(
    sim: &mut VesselSim,
    cmd: Command,
    nominal_thrust: f64,
    auto_cutoff: &mut Option<f64>,
) -> SessionEnd {
    match cmd {
        Command::Throttle { level, dur } => {
            let l = level.clamp(0.0, 1.0);
            *auto_cutoff = dur.filter(|d| *d > 0.0).map(|d| sim.t + d);
            sim.config.thrust_n = l * nominal_thrust;
            if l == 0.0 {
                sim.burn = None; // zero throttle = no burn window
            } else if sim.burn.is_none() {
                // open an effectively-open burn window in the current
                // attitude direction (attitude for thrust comes from
                // VesselSim::burn's BurnDir snap, vessel.rs thrust_accel)
                sim.burn = Some((sim.t, f64::INFINITY, BurnDirOf::dir(sim)));
            }
        }
        Command::Attitude(mode) => match mode.as_str() {
            "prograde" => sim.attitude = Some(AttitudeMode::Prograde),
            "retrograde" => sim.attitude = Some(AttitudeMode::Retrograde),
            "hold" => sim.attitude = Some(AttitudeMode::Hold(sim.att())),
            "radial" => sim.attitude = Some(AttitudeMode::Radial),
            "manual" => sim.attitude = None,
            other => eprintln!("[agc] unknown attitude mode {other:?} ignored"),
        },
        Command::Cutoff => {
            sim.burn = None;
            sim.config.thrust_n = 0.0;
            *auto_cutoff = None;
            eprintln!("[agc] cutoff: engine off at t={:.1}", sim.t);
        }
        Command::Dsky(k) => {
            // NASSP keystroke vocabulary (dsky.cpp:283-323); no AGC emulator
            // in this repo -> accepted, logged, no-op.
            eprintln!("[agc] DSKY key '{k}' (no AGC attached; no-op)");
        }
        Command::Rcs(k) => {
            // RcsInput bit layout, physics::RcsInput::{FORWARD..DOWN}
            let bit: u8 = match k.as_str() {
                "forward" => 1 << 0,
                "back" => 1 << 1,
                "right" => 1 << 2,
                "left" => 1 << 3,
                "up" => 1 << 4,
                "down" => 1 << 5,
                "none" => 0,
                other => {
                    eprintln!("[agc] unknown rcs key {other:?} ignored");
                    return SessionEnd::Disconnected;
                }
            };
            sim.rcs_input = physics::RcsInput(bit);
        }
        Command::Stage => eprintln!("[agc] stage command: no staging model; no-op"),
        Command::Sep => eprintln!("[agc] sep command: no separation model; no-op"),
        Command::Shutdown => return SessionEnd::Shutdown,
        Command::Unknown(d) => eprintln!("[agc] unknown command ignored: {d}"),
    }
    SessionEnd::Disconnected
}

/// Burn direction to open a throttle-driven burn with: follow the current
/// autopilot target where one maps to a BurnDir, else Prograde.
struct BurnDirOf;
impl BurnDirOf {
    fn dir(sim: &VesselSim) -> physics::BurnDir {
        match sim.attitude {
            Some(AttitudeMode::Retrograde) => physics::BurnDir::Retrograde,
            Some(AttitudeMode::Radial) => physics::BurnDir::Radial,
            _ => physics::BurnDir::Prograde,
        }
    }
}

/// Map `VesselSim` + clock into a telemetry message.
pub fn telemetry_of(
    sim: &VesselSim,
    start_mjd: f64,
    nominal_thrust: f64,
    initial_fuel: f64,
) -> Msg {
    let r = sim.state.pos.length();
    let v = sim.state.vel.length();
    let vrad = if r > 0.0 {
        sim.state.vel.dot(sim.state.pos) / r
    } else {
        0.0
    };
    // transverse component from |r x v| = r * v_tan
    let vtan = sim.state.pos.cross(sim.state.vel).length() / r.max(f64::MIN_POSITIVE);
    let attmode = match sim.attitude {
        None => "manual",
        Some(AttitudeMode::Hold(_)) => "hold",
        Some(AttitudeMode::Prograde) => "prograde",
        Some(AttitudeMode::Retrograde) => "retrograde",
        Some(AttitudeMode::Radial) => "radial",
        Some(AttitudeMode::Surface { .. }) => "surface",
    };
    protocol::telemetry(
        sim.t,
        start_mjd + sim.t / SECONDS_PER_DAY,
        r - sim.primary.radius,
        v,
        vrad,
        vtan,
        sim.mass(),
        (sim.fuel / initial_fuel).clamp(0.0, 1.0),
        if nominal_thrust > 0.0 {
            sim.config.thrust_n / nominal_thrust
        } else {
            0.0
        },
        attmode,
    )
}

/// Apogee radius [m] from the sim state (telemetry consumers redo this from
/// alt/vel themselves; exposed for the CLI/demo one-liner).
pub fn apogee_radius(sim: &VesselSim) -> f64 {
    let mu = sim.primary.mu;
    let kepler = physics::kepler::state_to_kepler(sim.state.pos, sim.state.vel, mu);
    kepler.a * (1.0 + kepler.e)
}

/// Perigee radius [m] (same source as [`apogee_radius`]).
pub fn perigee_radius(sim: &VesselSim) -> f64 {
    let mu = sim.primary.mu;
    let kepler = physics::kepler::state_to_kepler(sim.state.pos, sim.state.vel, mu);
    kepler.a * (1.0 - kepler.e)
}
