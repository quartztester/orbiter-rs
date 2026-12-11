// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T33 interop: our yaAGC-compat DSKY client (`agc::yaagc`) against a real
//! ragc emulator running Luminary 131.
//!
//! Env-gated: SKIPS cleanly when `RAGC_BIN` is unset (CI has no ragc), same
//! pattern as the cli tests' `ORBITER_REF` gate.
//!
//! Port reality: ragc's DSKY listener is hardcoded `127.0.0.1:19697`
//! (`ragc-periph/src/vagc/dsky.rs:116`) — we are the client and cannot
//! PID-suffix the server's port. So: probe-bind 19697 first and SKIP if it
//! is occupied (another emulator), and give the downlink listener an
//! ephemeral port via `--downlink-port` (`ragc/src/main.rs:24-27`) taken
//! from an OS-allocated bind, so parallel suite legs never clash.

use agc::yaagc::{self, AgcYaagcLink};
use std::io::ErrorKind;
use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn ragc_dsky_v16n65_interop() {
    let Ok(bin) = std::env::var("RAGC_BIN") else {
        eprintln!("SKIP: RAGC_BIN not set (CI has no ragc)");
        return;
    };
    let Ok(probe) = TcpListener::bind("127.0.0.1:19697") else {
        eprintln!("SKIP: 127.0.0.1:19697 busy (another AGC emulator running)");
        return;
    };
    drop(probe); // ragc must own its fixed DSKY port
    let dl = TcpListener::bind("127.0.0.1:0")
        .expect("ephemeral port")
        .local_addr()
        .expect("dl addr")
        .port();

    let mut ragc = Command::new(&bin)
        .arg("luminary131")
        .arg("--downlink-port")
        .arg(dl.to_string())
        .env("RAGC_TURBO", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn ragc");

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_script(&mut ragc)));

    // Never leave the child behind, even on assertion paths below.
    let _ = ragc.kill();
    let _ = ragc.wait();
    let outcome = outcome.expect("ragc interop script panicked (see output above)");
    outcome();
}

fn run_script(ragc: &mut Child) -> impl FnOnce() {
    // Wait for ragc's DSKY listener to accept us (boot takes a moment).
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut link = loop {
        match AgcYaagcLink::connect("127.0.0.1:19697") {
            Ok(l) => break l,
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused) => {
                assert!(
                    ragc.try_wait().ok().flatten().is_none(),
                    "ragc exited early"
                );
                assert!(Instant::now() < deadline, "ragc DSKY never came up");
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => panic!("connect: {e}"),
        }
    };

    // Wait for the first CHANNEL10 downlink packet: Luminary 131 displays
    // its restart/boot state without any keypress.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if link.tick().expect("tick") > 0 {
            break;
        }
        assert!(Instant::now() < deadline, "no DSKY downlink in 60 s");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Script: V 1 6 N 6 5 (one key per ch-015 packet, yaDSKY press-only
    // convention). Then poll until the entry phase shows VERB 16 / NOUN 65.
    // PRO follows after the poll: pressing it first would race the field
    // clear the pinball game does on execution, so "V16N65PRO" is emitted
    // with PRO last and the display caught in its entry state.
    for k in [
        yaagc::keys::VERB,
        yaagc::keys::digit(1),
        yaagc::keys::digit(6),
        yaagc::keys::NOUN,
        yaagc::keys::digit(6),
        yaagc::keys::digit(5),
    ] {
        link.press_key(k).expect("press_key");
        let _ = link.tick();
        std::thread::sleep(Duration::from_millis(150));
    }
    let seen = link
        .wait_display(16, 65, Duration::from_secs(60))
        .expect("wait_display");
    let display = link.display().clone();
    // Finish the scripted sequence: PRO, then KEY REL.
    let _ = link.press_pro();
    let _ = link.press_key(yaagc::keys::KEY_REL);
    std::thread::sleep(Duration::from_millis(250));
    let _ = link.tick();

    move || {
        assert!(
            seen,
            "VERB 16 / NOUN 65 never displayed; last decoded state: {display:?}"
        );
        assert_eq!(display.verb, Some(16), "decoded VERB field");
        assert_eq!(display.noun, Some(65), "decoded NOUN field");
        eprintln!("ragc interop: decoded verb=16 noun=65 lamps={display:?}",);
    }
}
