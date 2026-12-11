// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T33 — yaAGC-compat DSKY link (the yaAGC "baud/com" TCP protocol).
//!
//! Direction truth: the AGC emulator (yaAGC, and our verified partner ragc)
//! is the TCP **server**; the DSKY/console is the **client** that connects.
//! ragc binds the listener at `ragc-periph/src/vagc/dsky.rs:116`
//! (`TcpListener::bind("127.0.0.1:19697")`), yaAGC likewise
//! (`SocketAPI.c` `ChannelRoutine` serving `Clients[]`, output pushed by
//! `ChannelOutput`, `SocketAPI.c:105-146`). So this module is a client.
//!
//! Wire format: 4-byte IO packets, byte-for-byte yaAGC `FormIoPacket`
//! (yaAGC `agc_utilities.c:96-110`): byte0 top bits `00` + channel[8:3],
//! byte1 `01` + channel[2:0] + value[14:12], byte2 `10` + value[11:6],
//! byte3 `11` + value[5:0]. Identical pack/parse in the partner repo at
//! `yaagc-protocol/src/agc.rs:29-68`.
//!
//! Uplink (client -> AGC): keystroke = one packet on channel 0o15 with the
//! yaDSKY key code (`yaDSKY/src/callbacks.c:695-718` `OutputKeycode`),
//! PROCEED = channel 0o32, low-polarity bit 14 (`callbacks.c:924` press
//! sends `OutputPro(0)`, release `OutputPro(1)`; ragc tags ch 0o32 packets
//! with the 0o40000 proceed marker, `dsky.rs:39-42`).
//!
//! Downlink (AGC -> client, same socket): CHANNEL_DSKY writes are
//! re-broadcast as channel 0o10 packets (`dsky.rs:303`; yaAGC stores per-row
//! words in `WriteIO`, `agc_engine.c:581-585`), alarm writes as channel 0o11
//! (`dsky.rs:257`), and the annunciator-lamp word as channel 0o163, incl.
//! the 750 ms flash duty cycling (`dsky.rs:91-105`). The 0o34/0o35 digital
//! downlink stream on port 19637 (`downrupt.rs:14-71`) is a *separate*
//! telemetry socket we deliberately do not need: DSKY state arrives on this
//! socket already decoded per row.
//!
//! Row/nibble decoding reuses the partner repo's verified CHANNEL10
//! semantics: row = bits 15-11, sign = bit 11 of value class, digit nibbles
//! = bits 10-6 (upper) and 5-1 (lower) — `dsky.rs:194-204,296-353` — and
//! the 5-bit segment codes decode to digits through the inverse of ragc's
//! `get_7seg` table (`ragc-periph/src/utils.rs:1-38`, itself pinned against
//! yaAGC's CHANNEL10 decode). Lamp bits are the CHANNEL163 map from yaAGC
//! `agc_engine.h:283-290`.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// yaAGC/ragc default DSKY port (ragc `dsky.rs:116`, yaAGC default 19697).
pub const DEFAULT_DSKY_ADDR: &str = "127.0.0.1:19697";

/// One yaAGC 4-byte IO packet. Cited layout above; matches
/// `FormIoPacket` (`agc_utilities.c:96-110`) byte-for-byte for channels
/// 0o00..0o37 (the u-bit of `0x1FF`-wide channels is unused here).
pub fn form_io_packet(channel: u16, value: u16) -> [u8; 4] {
    [
        ((channel >> 3) & 0x1F) as u8,
        (0x40 | ((channel << 3) & 0x38) | ((value >> 12) & 0x07)) as u8,
        (0x80 | ((value >> 6) & 0x3F)) as u8,
        (0xC0 | (value & 0x3F)) as u8,
    ]
}

/// Inverse of [`form_io_packet`]; `None` on framing error, same checks as
/// `ParseIoPacket` (`agc_utilities.c:128-150`).
pub fn parse_io_packet(b: [u8; 4]) -> Option<(u16, u16)> {
    if b[0] & 0xC0 != 0x00 || b[1] & 0xC0 != 0x40 || b[2] & 0xC0 != 0x80 || b[3] & 0xC0 != 0xC0 {
        return None;
    }
    let channel = ((b[0] as u16 & 0x1F) << 3) | ((b[1] as u16 >> 3) & 0x7);
    let value = ((b[1] as u16 & 0x07) << 12) | ((b[2] as u16 & 0x3F) << 6) | (b[3] as u16 & 0x3F);
    Some((channel, value))
}

/// DSKY key codes as sent on channel 0o15. Values are the `OutputKeycode`
/// constants of yaDSKY (C decimal there, octal here): digits 1-9 = 0o1..0o11
/// (`callbacks.c:1076..1124`), `0` = 0o20 (`:1052`), VERB = 0o21 (`:1162`),
/// NOUN = 0o37 (`:787`), PLUS = 0o32 (`:1140`), MINUS = 0o33 (`:1028`),
/// ERASE (Entr) = 0o34 (`:757`), CLRE = 0o36 (`:859`), KEY REL = 0o22
/// (`:940`). KEY REL = 0o22 is corroborated in the partner repo: ragc
/// clears the KEY REL lamp on exactly that code (`dsky.rs:401-404`) and
/// yaAGC clears the RESTART light on it (`agc_engine.c:586-591`).
pub mod keys {
    pub const KEY_0: u16 = 0o20;
    pub const VERB: u16 = 0o21;
    pub const NOUN: u16 = 0o37;
    pub const PLUS: u16 = 0o32;
    pub const MINUS: u16 = 0o33;
    pub const ERASE: u16 = 0o34;
    pub const KEY_REL: u16 = 0o22;

    /// Digit key `d` (0..=9) -> channel-0o15 key code.
    pub const fn digit(d: u16) -> u16 {
        if d == 0 {
            KEY_0
        } else {
            d
        }
    }
}

/// DSKY display + lamp state decoded from downlink packets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DskyDisplay {
    /// VERB field (row 10), `None` while blank/flashing-out.
    pub verb: Option<u8>,
    /// NOUN field (row 9).
    pub noun: Option<u8>,
    /// PROG field (row 11).
    pub prog: Option<u8>,
    /// Raw CHANNEL163 annunciator word (lamps, row 12 + flash thread).
    pub lamps: u16,
    /// Raw CHANNEL11 (DSALMOUT) alarm word.
    pub alarms: u16,
}

// CHANNEL163 lamp bits, yaAGC `agc_engine.h:283-290`.
const LAMP_AGC_WARN: u16 = 0o0001;
const LAMP_TEMP: u16 = 0o0010;
const LAMP_KEY_REL: u16 = 0o0020;
const LAMP_VN_FLASH: u16 = 0o0040;
const LAMP_OPER_ERR: u16 = 0o0100;
const LAMP_RESTART: u16 = 0o0200;
const LAMP_STBY: u16 = 0o0400;
const LAMP_EL_OFF: u16 = 0o1000;

impl DskyDisplay {
    /// Names of the CHANNEL163 lamps currently lit (bit map cited above).
    pub fn lamp_names(&self) -> Vec<&'static str> {
        const NAMES: [(u16, &str); 8] = [
            (LAMP_AGC_WARN, "AGC WARN"),
            (LAMP_TEMP, "TEMP"),
            (LAMP_KEY_REL, "KEY REL"),
            (LAMP_VN_FLASH, "VERB&NOUN"),
            (LAMP_OPER_ERR, "OPER ERR"),
            (LAMP_RESTART, "RESTART"),
            (LAMP_STBY, "STBY"),
            (LAMP_EL_OFF, "ELE OFF"),
        ];
        NAMES
            .iter()
            .filter(|(bit, _)| self.lamps & bit != 0)
            .map(|(_, n)| *n)
            .collect()
    }
}

/// One AGC CHANNEL10 5-bit digit code -> character. Inverse of ragc's
/// `get_7seg` (`ragc-periph/src/utils.rs:21-38`: 21='0', 3='1', 25='2',
/// 27='3', 15='4', 30='5', 28='6', 19='7', 29='8', 31='9', 0/other=blank).
fn seg_char(code: u8) -> char {
    match code {
        21 => '0',
        3 => '1',
        25 => '2',
        27 => '3',
        15 => '4',
        30 => '5',
        28 => '6',
        19 => '7',
        29 => '8',
        31 => '9',
        _ => ' ',
    }
}

/// Client for an AGC emulator's yaAGC-compat DSKY TCP endpoint.
pub struct AgcYaagcLink {
    stream: TcpStream,
    /// Partial-packet accumulator (packets can split across reads).
    pending: [u8; 4],
    pending_len: usize,
    display: DskyDisplay,
}

impl AgcYaagcLink {
    /// Connect to a running AGC's DSKY socket (we are the client; see the
    /// module header for the direction proof). Default endpoint arg is
    /// ragc's/yaAGC's `127.0.0.1:19697`.
    pub fn connect<A: ToSocketAddrs>(addr: A) -> std::io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        // Non-blocking: the partner's flash thread streams ch-0163 packets
        // every 10 ms (`dsky.rs:107`), so a blocking read would never see an
        // idle gap. `tick` drains whatever is buffered and returns.
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            pending: [0; 4],
            pending_len: 0,
            display: DskyDisplay::default(),
        })
    }

    fn send_packet(&mut self, channel: u16, value: u16) -> std::io::Result<()> {
        self.stream.write_all(&form_io_packet(channel, value))?;
        self.stream.flush()
    }

    /// Press a DSKY key: one ch-0o15 keystroke packet (press-only is the
    /// yaDSKY convention; its release callbacks are empty,
    /// `callbacks.c:816-821` etc.). Use codes from [`keys`].
    pub fn press_key(&mut self, keycode: u16) -> std::io::Result<()> {
        self.send_packet(0o15, keycode)
    }

    /// PRO key, low-polarity semantics (`callbacks.c:924`): "pressed" is
    /// bit 14 clear on channel 0o32.
    pub fn press_pro(&mut self) -> std::io::Result<()> {
        self.send_packet(0o32, 0)
    }

    /// PRO key released: bit 14 set (idle level, matches ragc's
    /// `proceed: 0o20000` default, `dsky.rs:169`).
    pub fn release_pro(&mut self) -> std::io::Result<()> {
        self.send_packet(0o32, 0o20000)
    }

    /// Drain all currently-buffered downlink packets, updating [`Self::display`].
    /// Returns the number of well-formed packets consumed; never blocks
    /// (non-blocking socket, see [`Self::connect`]).
    pub fn tick(&mut self) -> std::io::Result<usize> {
        let mut buf = [0u8; 512];
        let mut n_packets = 0;
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => return Ok(n_packets),
                Ok(n) => {
                    for byte in &buf[..n] {
                        self.pending[self.pending_len] = *byte;
                        self.pending_len += 1;
                        if self.pending_len == 4 {
                            if let Some((ch, value)) = parse_io_packet(self.pending) {
                                self.apply_packet(ch, value);
                                n_packets += 1;
                            }
                            self.pending_len = 0;
                        }
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(n_packets)
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Poll until the VERB and NOUN fields show the wanted values, or timeout.
    pub fn wait_display(&mut self, verb: u8, noun: u8, timeout: Duration) -> std::io::Result<bool> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let n = self.tick()?;
            if self.display.verb == Some(verb) && self.display.noun == Some(noun) {
                return Ok(true);
            }
            if n == 0 {
                // Quiet socket: poll gently instead of spinning.
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        Ok(false)
    }

    /// Latest decoded display (updated by [`Self::tick`]).
    pub fn display(&self) -> &DskyDisplay {
        &self.display
    }

    /// Apply one downlink IO packet to the display model.
    fn apply_packet(&mut self, channel: u16, value: u16) {
        apply_packet(&mut self.display, channel, value);
    }
}

/// Apply one downlink IO packet to a [`DskyDisplay`] model.
fn apply_packet(display: &mut DskyDisplay, channel: u16, value: u16) {
    match channel {
        // CHANNEL_DSKY row broadcast (ragc `dsky.rs:303`). Row/nibble
        // bit layout per `dsky.rs:194-204`; row dispatch per
        // `dsky.rs:306-351` (9=NOUN, 10=VERB, 11=PROG; rows 1-8 are the
        // R1-R3 digits we do not model; row 12 adv-flags is a no-op in
        // the partner too, `dsky.rs:280-283`).
        0o10 => {
            let row = ((value >> 11) & 0xF) as u8;
            let hi = seg_char(((value >> 5) & 0x1F) as u8);
            let lo = seg_char((value & 0x1F) as u8);
            if let Some(field) = match row {
                9 => Some(&mut display.noun),
                10 => Some(&mut display.verb),
                11 => Some(&mut display.prog),
                _ => None,
            } {
                *field = pair_value(hi, lo);
            }
        }
        // DSALMOUT alarm word (`dsky.rs:245-266`).
        0o11 => display.alarms = value,
        // CHANNEL163 lamp word, incl. flash-thread duty updates
        // (`dsky.rs:91-105`).
        0o163 => display.lamps = value,
        _ => {}
    }
}

/// Two decoded digits -> displayed decimal (e.g. '1','6' -> 16); `None`
/// when either position is blank (V&N flashing blanks digits on the off
/// phase, `dsky.rs:97-104`).
fn pair_value(hi: char, lo: char) -> Option<u8> {
    let t = hi.to_digit(10)?;
    let o = lo.to_digit(10)?;
    Some((t * 10 + o) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_round_trip_matches_formiopacket_layout() {
        // Spot vectors against the byte math of agc_utilities.c:96-110.
        let p = form_io_packet(0o15, 0o21); // VERB key
        assert_eq!(p, [0x01, 0x68, 0x80, 0xD1]);
        assert_eq!(parse_io_packet(p), Some((0o15, 0o21)));
        for (ch, val) in [
            (0o10u16, 0o77777u16),
            (0o32, 0o20000),
            (0o163, 0o1771),
            (0o0, 0o0),
            (0o37, 0o40000),
        ] {
            assert_eq!(parse_io_packet(form_io_packet(ch, val)), Some((ch, val)));
        }
        // Bad framing is rejected like ParseIoPacket does.
        assert_eq!(parse_io_packet([0x41, 0x41, 0x81, 0xC1]), None);
    }

    #[test]
    fn channel10_rows_decode_verb_noun_lamps() {
        // Values built like the partner's own unit vectors (dsky.rs:440-441):
        // (row << 11) | (hi << 5) | lo with seg codes 3='1', 28='6', 30='5',
        // 27='3'.
        let mut d = DskyDisplay::default();
        apply_packet(&mut d, 0o10, (10 << 11) | (3 << 5) | 28); // VERB 16
        apply_packet(&mut d, 0o10, (9 << 11) | (30 << 5) | 27); // NOUN 53
        apply_packet(&mut d, 0o10, (11 << 11) | (3 << 5) | 21); // PROG 10
        apply_packet(&mut d, 0o11, 0o123);
        apply_packet(&mut d, 0o163, LAMP_VN_FLASH | LAMP_OPER_ERR);
        assert_eq!(d.verb, Some(16));
        assert_eq!(d.noun, Some(53));
        assert_eq!(d.prog, Some(10));
        assert_eq!(d.alarms, 0o123);
        assert_eq!(d.lamp_names(), vec!["VERB&NOUN", "OPER ERR"]);
        // Flash off-phase blanking (' ' nibble) reads as blank, not 06.
        assert_eq!(pair_value(' ', '6'), None);
    }
}
