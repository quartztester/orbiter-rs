// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Body-centric ephemeris facade: name -> heliocentric position and
//! sidereal rotation angle, wired to the `planetary::sol()` registry for
//! radii/mu/rotation periods.
//!
//! Positions come from the embedded truncated VSOP87B series
//! ([`crate::vsop87`]); the Sun sits at the origin of that frame, so
//! `heliocentric("Sun")` is the zero vector. The Moon (registry name `Moon`,
//! legacy alias `Luna`) is T17: geocentric ELP2000-82 ([`crate::luna`])
//! added to the VSOP Earth vector; every other moon stays `None` (no
//! series shipped, call sites keep their no-ephemeris handling).
//!
//! shortcut: the VSOP87 "Earth" series is really the Earth-Moon barycentre
//! (Vsop87B_ear.dat), and the geocentric lunar vector is added to it
//! verbatim — the EMB->Earth offset (<= 4671 km, 1.2 % of the lunar
//! distance) is intentionally not modelled (task T17 decision).
//!
//! Rotation angle convention (documented, matches the Celbody cfg data
//! model): `angle(mjd) = SidRotOffset + 2*pi*(mjd - 51544.5)*86400 /
//! SidRotPeriod (mod 2pi)`, i.e. `SidRotOffset` is the prime-meridian
//! phase at epoch MJD 51544.5 (J2000), negative periods meaning retrograde
//! spin. Offsets are transcribed from the Celbody configs (path:line below
//! in `ROT_OFFSET`); periods are taken from `planetary::sol()` (which
//! cites the same files). This reproduces Orbiter's phase model only up to
//! precession/nutation and equation-of-equinoxes terms — fine for rendering
//! and ground-frame math at the metre-to-km level over a few centuries.

use crate::vsop87;
use obcore::{Mjd, Vec3};
use planetary::{sol, Body, PlanetarySystem};

/// Sidereal rotation phase [rad] at MJD 51544.5 per body, from the Celbody
/// configs. Sun has no SidRotOffset line (`Sun.cfg`); 0.0 is used for it.
const ROT_OFFSET: &[(&str, f64)] = &[
    ("Sun", 0.0),
    ("Mercury", 0.268_707_846_9), // Vsop87/Mercury/Config/Mercury.cfg:27
    ("Venus", 3.884_253_53),      // Vsop87/Venus/Config/Venus.cfg:22
    ("Earth", 4.889_487_54),      // Vsop87/Earth/Config/Earth.cfg:26
    ("Mars", 5.469_523_488),      // Vsop87/Mars/Config/Mars.cfg:26
    ("Jupiter", 2.547_801_285),   // Vsop87/Jupiter/Config/Jupiter.cfg:23
    ("Saturn", 3.043_083_327),    // Vsop87/Saturn/Config/Saturn.cfg:21
    ("Uranus", 0.520_062_323_2),  // Vsop87/Uranus/Config/Uranus.cfg:17
    ("Neptune", 0.856_605_03),    // Vsop87/Neptune/Config/Neptune.cfg:15
];

/// Ephemeris over a body registry (typically `planetary::sol()`).
/// `vsop87e: Some(table)` swaps the planet position source from the
/// embedded VSOP87B series to user-supplied VSOP87E data (T34/T35; see
/// [`crate::vsop87e`] — the repo ships no E data, IMCCE terms). The E
/// table is barycentric; positions are returned heliocentric by
/// subtracting the Sun E series, in the same ecliptic J2000 frame as the
/// B path.
#[derive(Clone, Debug)]
pub struct Ephemeris {
    pub system: PlanetarySystem,
    pub vsop87e: Option<std::sync::Arc<crate::vsop87e::Vsop87Table>>,
    /// Opt-in DE440s kernel (issue #22, `--de440s`): when set, planet and
    /// Moon positions come from the kernel instead of VSOP/ELP (see
    /// [`crate::spk`] for the frame/time conventions).
    pub spk: Option<std::sync::Arc<crate::spk::SpkTable>>,
}

impl Default for Ephemeris {
    fn default() -> Self {
        Self::new()
    }
}

impl Ephemeris {
    /// Ephemeris over the built-in Sol registry (embedded VSOP87B data).
    pub fn new() -> Self {
        Ephemeris {
            system: sol(),
            vsop87e: None,
            spk: None,
        }
    }

    /// Attach a DE440s-class SPK kernel (issue #22). Positions then come
    /// from the kernel (dispatch SPK > VSOP87E > embedded B); the Moon is
    /// the kernel's geocentric 301@3 vector on the kernel's Earth.
    pub fn with_de440s(mut self, table: crate::spk::SpkTable) -> Self {
        self.spk = Some(std::sync::Arc::new(table));
        self
    }

    /// Swap the planet position source to a user-supplied VSOP87E table
    /// (T34/T35; build with [`crate::vsop87e::load_vsop87e_dir`]). The Moon
    /// keeps its ELP2000-82 geocentric series on top of the table's Earth.
    pub fn with_vsop87e(mut self, table: crate::vsop87e::Vsop87Table) -> Self {
        self.vsop87e = Some(std::sync::Arc::new(table));
        self
    }

    /// Planet heliocentric position [m]: user VSOP87E table (barycentric
    /// minus Sun) when attached, else the embedded VSOP87B arrays.
    fn planet_pos(&self, name: &str, mjd: f64) -> Option<Vec3> {
        if let Some(t) = &self.spk {
            if let Some(p) = t.heliocentric_m(name, mjd) {
                return Some(p);
            }
            // outside kernel coverage: fall through to the VSOP paths
        }
        if let Some(t) = &self.vsop87e {
            return t.heliocentric_m(name, mjd);
        }
        vsop87::solution(name).map(|s| s.heliocentric_m(mjd))
    }

    /// Registry entry (radius/mu/period/obliquity passthrough).
    pub fn body(&self, name: &str) -> Option<&Body> {
        self.system.lookup(name)
    }

    /// Heliocentric ecliptic J2000 position [m] at `mjd`.
    /// Sun -> zero; 8 planets -> VSOP87B; Moon (alias Luna) -> VSOP Earth
    /// + ELP2000-82 geocentric vector (T17); other moons -> `None`.
    pub fn heliocentric(&self, name: &str, mjd: &Mjd) -> Option<Vec3> {
        let body = self.body(name)?;
        let Some(parent) = body.parent else {
            return Some(Vec3::ZERO); // star sits at the frame origin
        };
        if parent.eq_ignore_ascii_case("Sun") {
            return self.planet_pos(body.name, mjd.0);
        }
        if body.name.eq_ignore_ascii_case("Moon") {
            // DE440s: kernel geocentric lunar vector on kernel Earth.
            if let Some(t) = &self.spk {
                if let Some(p) = t.heliocentric_m("Moon", mjd.0) {
                    return Some(p);
                }
            }
            // T17: real lunar ephemeris. See luna.rs module docs for the
            // frame and the barycentre shortcut (documented, intended).
            let earth = self.planet_pos("Earth", mjd.0)?;
            return Some(earth + crate::luna::geocentric_ecliptic(mjd.0));
        }
        None // moon with no series shipped
    }

    /// Heliocentric velocity [m/s] in the ecliptic J2000 frame at `mjd`.
    ///
    /// Computed by central finite difference of [`Self::heliocentric`] over
    /// ±1 s (documented choice: the truncated VSOP87B series is a smooth
    /// polynomial in T, so differencing beats carrying derivative series —
    /// round-off ~ eps·r/h ≈ 1e-5 m/s, truncation O(h²·|d³r/dt³|) « that).
    /// Returns `None` wherever [`Self::heliocentric`] does (moons, unknown).
    pub fn heliocentric_velocity(&self, name: &str, mjd: &Mjd) -> Option<Vec3> {
        let h = 1.0 / 86400.0; // 1 s in days
        let r0 = self.heliocentric(name, &Mjd(mjd.0 - h))?;
        let r1 = self.heliocentric(name, &Mjd(mjd.0 + h))?;
        Some((r1 - r0) * 0.5) // positions in m, interval 2 s -> m/s
    }

    /// Sidereal rotation angle [rad, 0..2pi) of the body's prime meridian
    /// at `mjd` (see module docs for the convention). `None` for unknown
    /// bodies or zero rotation period.
    pub fn rotation_angle(&self, name: &str, mjd: &Mjd) -> Option<f64> {
        let body = self.body(name)?;
        if body.rot_period == 0.0 {
            return None;
        }
        let offset = ROT_OFFSET
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(body.name))
            .map(|(_, o)| *o)
            .unwrap_or(0.0);
        let turns = (mjd.0 - vsop87::MJD_J2000) * 86400.0 / body.rot_period;
        Some((offset + std::f64::consts::TAU * turns).rem_euclid(std::f64::consts::TAU))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_wiring() {
        let eph = Ephemeris::new();
        assert_eq!(eph.body("Earth").unwrap().mu, 3.986004418e14);
        assert_eq!(eph.body("Saturn").unwrap().radius, 5.8232e7);
        assert_eq!(eph.heliocentric("Sun", &Mjd(57492.669)), Some(Vec3::ZERO));
        // T17: Moon/Luna resolve via ELP2000-82; registry alias holds.
        let moon = eph.heliocentric("Moon", &Mjd(57492.669)).unwrap();
        let luna = eph.heliocentric("Luna", &Mjd(57492.669)).unwrap();
        assert_eq!(moon, luna);
        let earth = eph.heliocentric("Earth", &Mjd(57492.669)).unwrap();
        let d = (moon - earth).norm();
        assert!(
            (3.56e8..4.07e8).contains(&d),
            "geocentric distance {d:.3e} m outside lunar range"
        );
        // no-ephemeris paths survive: unknown name + real moonless queries
        assert!(eph.heliocentric("Krypton", &Mjd(57492.669)).is_none());
    }
}
