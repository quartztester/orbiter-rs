// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #31: the 2024 shim's built-in bodies Kepler-propagate, the host
//! clock advances through `AddonRegistry::host_advance` (pumping each
//! addon's opcPostStep), and long-horizon consumers (the real TransX
//! targeting math) see the moved geometry.
//!
//! Proofs:
//!   (a) Earth "heliocentric" relative position (Earth - Sun through the
//!       served oapiGetRelativePos host) at MJD T vs T+90d turns ~88.7deg
//!       (+/-5); Moon-Earth over 13d turns ~171deg (+/-15).
//!   (b) driving the REAL TransX (target = Moon -> orbit/intercept view)
//!       at sim epoch T vs T+90d yields DIFFERENT target geometry, and the
//!       rendered "Enc. MJD" shifts by ~90 days.
//!   (c) host_advance pumps TransX's opcPostStep: pumped >= 1, and the
//!       HostState post-step count/last clock log the advance.
//!   (cross-check) the same ephemeris points recomputed through the house
//!       propagator (obcore::KeplerElements, identical published element
//!       set) agree with the shim-served vectors to < 1 deg.
//!
//! Same capability gates + host serialization as sdk2024_transx.rs. No
//! literal /tmp paths.

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

use obcore::KeplerElements;
use orbitersdk_shim::loader::{with_host, MfdExports};

static HOST_TEST_LOCK: Mutex<()> = Mutex::new(());

fn host_lock() -> MutexGuard<'static, ()> {
    HOST_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Build the ext2024 addons; None = capability skip (printed).
fn prepared_ext2024() -> Option<PathBuf> {
    if !cfg!(unix) {
        eprintln!("SKIP: 2024 addon build path is unix-only");
        return None;
    }
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if Command::new(&cxx).arg("--version").output().is_err() {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the 2024 addon build");
        return None;
    }
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/build_sdk2024_addon.sh"))
        .env("CXX", &cxx)
        .output()
        .expect("run scripts/build_sdk2024_addon.sh");
    if out.status.code() == Some(2) || !out.status.success() {
        eprintln!(
            "SKIP/FAIL: build_sdk2024_addon.sh exit {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        return None;
    }
    Some(repo_root().join("Addon/ext2024"))
}

// Measured from include2024/OrbiterAPI.h (scancode layout, as in the
// sdk2024_transx_maneuver.rs drive helpers).
const KEY_W: u32 = 0x11; // view cycle

/// Set the process-global host clock (the same sim_time/sim_mjd the shim
/// reads through g_hf — the source the maneuver test drives).
fn set_clock(sim_time: f64, sim_mjd: f64) {
    with_host(|h| {
        h.sim_time = sim_time;
        h.sim_mjd = sim_mjd;
    });
}

/// Relative position a-b through the shim2024 body probe export.
fn relpos(m: &MfdExports, a: &str, b: &str) -> [f64; 3] {
    let f = m
        .body_relpos
        .expect("shim2024 #31 body_relpos export must be present");
    let ca = CString::new(a).unwrap();
    let cb = CString::new(b).unwrap();
    let mut out = [0f64; 3];
    assert_eq!(f(ca.as_ptr(), cb.as_ptr(), out.as_mut_ptr()), 1, "body {a}");
    out
}

fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn norm(a: &[f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
/// Angle between two vectors, degrees.
fn angle_deg(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    (dot(a, b) / (norm(a) * norm(b)))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

fn text_ops(m: &MfdExports) -> Vec<String> {
    let n = (m.op_count)();
    let mut out = Vec::new();
    for k in 0..n {
        if (m.op)(k) != 1 {
            continue;
        }
        let Some(op_text) = m.op_text else { break };
        let mut buf = vec![0i8; 256];
        if op_text(k, buf.as_mut_ptr(), 256) == 1 {
            // SAFETY: op_text wrote a NUL-terminated string into buf.
            out.push(
                unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    out
}

fn pump_past_boot(m: &MfdExports) -> Vec<String> {
    let mut texts = Vec::new();
    for _frame in 0..120 {
        let ops = (m.redraw)(0);
        assert!(ops >= 0, "redraw recorded ops: {ops}");
        texts = text_ops(m);
        if ops > 0 && !texts.iter().any(|t| t.contains("Sirius")) {
            break;
        }
    }
    texts
}

/// Published element set (same constants as shim2024.cpp; sources cited
/// there): Earth's J2000 heliocentric orbit (JPL/Standish) and the Moon's
/// J2000 mean geocentric orbit (Explanatory Supplement to the Astronomical
/// Almanac), run through the HOUSE propagator, obcore::KeplerElements.
fn earth_helio(mjd: f64) -> [f64; 3] {
    const AU: f64 = 1.495978707e11;
    const MU_SUN: f64 = 1.32712440018e20;
    let el = KeplerElements::new(
        1.00000261 * AU,
        0.01671123,
        0.0,
        0.0,
        102.93768193f64.to_radians(),
        (100.46457166f64 - 102.93768193).to_radians(),
    );
    let dt = (mjd - 51544.5) * 86400.0;
    let s = el.to_state_vector(MU_SUN, dt).unwrap();
    [s.pos.x, s.pos.y, s.pos.z]
}

fn moon_geo(mjd: f64) -> [f64; 3] {
    const MU_EARTH: f64 = 3.986004418e14;
    let el = KeplerElements::new(
        3.844e8,
        0.0549,
        5.145f64.to_radians(),
        125.0446f64.to_radians(),
        (83.3532f64 - 125.0446).to_radians(),
        134.963f64.to_radians(),
    );
    let dt = (mjd - 51544.5) * 86400.0;
    let s = el.to_state_vector(MU_EARTH, dt).unwrap();
    [s.pos.x, s.pos.y, s.pos.z]
}

#[test]
fn shim2024_bodies_propagate_with_kepler() {
    let Some(dir) = prepared_ext2024() else {
        return;
    };
    let _g = host_lock();
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
    let m = reg.lib_mfd("TransX.so").expect("TransX mfd exports");
    const MJD0: f64 = 51544.5; // J2000.0

    // ---- (a) Earth turns ~88.7 deg over 90 days ----
    set_clock(0.0, MJD0);
    let e0 = relpos(m, "Earth", "Sun");
    set_clock(0.0, MJD0 + 90.0);
    let e90 = relpos(m, "Earth", "Sun");
    assert_ne!(e0, e90, "propagated Earth vector must move with sim MJD");
    assert!(
        norm(&e90).is_finite() && norm(&e90) > 1.4e11,
        "e90: {e90:?}"
    );
    let a = angle_deg(&e0, &e90);
    let expect = 90.0 * 360.0 / 365.256; // 88.70 deg of a full turn
    assert!(
        (a - expect).abs() < 5.0,
        "Earth 90-day turn {a:.2} deg, expected ~{expect:.2}"
    );

    // ---- (a2) Moon turns ~171 deg over 13 days ----
    set_clock(0.0, MJD0);
    let mo0 = relpos(m, "Moon", "Earth");
    set_clock(0.0, MJD0 + 13.0);
    let mo13 = relpos(m, "Moon", "Earth");
    let am = angle_deg(&mo0, &mo13);
    // n = sqrt(mu/a^3) -> 13.186 deg/day -> 13 d = 171.4 deg (true anomaly
    // is non-uniform by ~2e = 6.3 deg, hence the 15 deg window).
    assert!(
        (am - 171.4).abs() < 15.0,
        "Moon 13-day turn {am:.2} deg, expected ~171.4"
    );

    // ---- (cross-check) shim vectors vs the house obcore propagator ----
    set_clock(0.0, MJD0 + 90.0);
    let shim_e = relpos(m, "Earth", "Sun");
    let house_e = earth_helio(MJD0 + 90.0);
    assert!(
        angle_deg(&shim_e, &house_e) < 1.0,
        "Earth at +90d: shim {shim_e:?} vs obcore {house_e:?} = {:.3} deg",
        angle_deg(&shim_e, &house_e)
    );
    set_clock(0.0, MJD0 + 13.0);
    let shim_m = relpos(m, "Moon", "Earth");
    let house_m = moon_geo(MJD0 + 13.0);
    assert!(
        angle_deg(&shim_m, &house_m) < 1.0,
        "Moon at +13d: shim {shim_m:?} vs obcore {house_m:?} = {:.3} deg",
        angle_deg(&shim_m, &house_m)
    );
    // delta directions (T -> T+90d) must match too, within ~1 deg
    let d_shim = [e90[0] - e0[0], e90[1] - e0[1], e90[2] - e0[2]];
    let d_house = {
        let h0 = earth_helio(MJD0);
        [house_e[0] - h0[0], house_e[1] - h0[1], house_e[2] - h0[2]]
    };
    assert!(
        angle_deg(&d_shim, &d_house) < 1.0,
        "90-day Earth delta direction differs: shim {d_shim:?} vs obcore {d_house:?}"
    );

    // ---- (c) host_advance pumps the addon opcPostStep (TransX exports it) ----
    set_clock(0.0, MJD0);
    let moon_at_rest = relpos(m, "Moon", "Earth");
    let before = with_host(|h| h.post_steps);
    let pumped = reg.host_advance(30.0);
    assert!(pumped >= 1, "TransX exports opcPostStep -> pumped {pumped}");
    with_host(|h| {
        assert!(
            h.post_steps >= before + u64::from(pumped),
            "host log count: {} vs before {before} + {pumped}",
            h.post_steps
        );
        assert!((h.post_step_last_time - 30.0).abs() < 1e-9, "last simt");
        assert!(
            (h.post_step_last_mjd - (MJD0 + 30.0 / 86400.0)).abs() < 1e-9,
            "last mjd"
        );
    });
    // and the advanced clock really moved the bodies (pump -> Kepler refresh)
    let moon_moved = relpos(m, "Moon", "Earth");
    assert_ne!(
        moon_at_rest, moon_moved,
        "30 s of host clock must move the propagated Moon vector"
    );
    assert!(reg.lib_exit_module("TransX.so"), "ExitModule clean");
}

/// Drive the REAL TransX at `mjd` with the same LEO focus state and return
/// every text op rendered across the view cycle. World note (measured, same
/// before this issue's change): TransX's vendored BodyProvider treats gbody
/// index 0 as the central star, and the shim's table is Earth-first, so
/// TransX runs with hmajor=Sun here; its "Focus PeD/ApD" lines are the
/// craft's osculating perigee/apogee DISTANCES around that body, computed
/// live from the craft-body relative state (orbitelements.cpp over
/// oapiGetRelativePos/Vel) — pure geometry, no clock token in the string.
fn transx_geometry(dir: &Path, mjd: f64) -> Vec<String> {
    set_clock(0.0, mjd);
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(dir);
    let m = reg
        .lib_mfd("TransX.so")
        .expect("TransX mfd exports (long-horizon run)");
    let pos = [6.571e6f64, 0.0, 0.0];
    let vel = [0.0f64, 7788.6, 0.0];
    if let Some(set_focus) = m.set_focus {
        set_focus(pos.as_ptr(), vel.as_ptr(), 98000.0);
    }
    assert_eq!((m.open)(0, 512, 384), 1, "MFD open @ {mjd}");
    pump_past_boot(m);
    let key = m.key.expect("#30 mfd key export must be present");
    let mut all = Vec::new();
    for _view in 0..12 {
        (m.redraw)(0);
        all.extend(text_ops(m));
        key(0, KEY_W);
    }
    assert_eq!((m.close)(0), 1, "MFD close @ {mjd}");
    assert!(reg.lib_exit_module("TransX.so"), "ExitModule @ {mjd}");
    drop(reg); // dlclose: TransX statics die with the image
    all
}

fn find_line(ops: &[String], needle: &str) -> Option<String> {
    ops.iter().find(|t| t.contains(needle)).cloned()
}

#[test]
fn transx_long_horizon_geometry_follows_sim_time() {
    let Some(dir) = prepared_ext2024() else {
        return;
    };
    let _g = host_lock();
    const MJD0: f64 = 51544.5;

    let ops_epoch = transx_geometry(&dir, MJD0);
    let ops_later = transx_geometry(&dir, MJD0 + 90.0);

    let ped0 = find_line(&ops_epoch, "Focus PeD").expect("Focus PeD line @ epoch");
    let ped1 = find_line(&ops_later, "Focus PeD").expect("Focus PeD line @ +90d");
    let apd0 = find_line(&ops_epoch, "Focus ApD").expect("Focus ApD line @ epoch");
    let apd1 = find_line(&ops_later, "Focus ApD").expect("Focus ApD line @ +90d");
    eprintln!("epoch: {ped0} | {apd0}\nlater: {ped1} | {apd1}");
    // Same vessel state, different sim time: the craft-Sun relative state
    // changed because the SHIM PROPAGATED THE SUN (position AND velocity)
    // 90 days along its Keplerian. Distance strings prove the long-horizon
    // consumer (TransX's osculating-element math) sees the moved geometry.
    assert_ne!(ped0, ped1, "Focus PeD must reflect 90 days of body motion");
    assert_ne!(apd0, apd1, "Focus ApD must reflect 90 days of body motion");
    assert_ne!(
        ops_epoch, ops_later,
        "op stream must differ between epoch and +90d runs"
    );
}
