// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Classical orbital elements from a state vector (T25 HUD readout).
//!
//! Formula source: Bate, Mueller & White, *Fundamentals of Astrodynamics*
//! (1971) §2.4, identical to Vallado, *Fundamentals of Astrodynamics and
//! Applications* 4th ed., Algorithm 7 (state-vector → classical elements):
//!
//! ```text
//! r  = |pos|,  v2 = vel·vel,  h = pos × vel
//! ε  = v2/2 − mu/r            (specific energy)     a  = −mu/(2ε)
//! e⃗  = ((v2 − mu/r)·pos − (pos·vel)·vel)/mu        e  = |e⃗|
//! i  = acos(h_z/|h|)
//! n⃗  = ẑ × h   (node vector)  Ω = atan2(n_y, n_x)
//! ω  = atan2((n⃗ × e⃗)·ĥ, n⃗·e⃗)      ν = atan2((ê × pos)·ĥ, ê·pos)
//! T  = 2π·sqrt(a³/mu)          r_apo/peri = a(1 ± e) − radius
//! ```
//!
//! Degenerate cases follow the same resolution rule as
//! [`crate::kepler::state_to_kepler`]: equatorial orbits take Ω = 0,
//! circular orbits take ω = 0 and the **true anomaly from the argument of
//! latitude** (inclined) or true longitude from +X (circular equatorial,
//! sense taken from ĥ so retrograde reads correctly).
//!
//! Deviation from the T25 brief signature `kepler_elements(pos, vel, mu)`:
//! `apoapsis_alt`/`periapsis_alt` are ALTITUDES, which need the central
//! body's radius — it cannot be derived from (pos, vel, mu), so it is an
//! explicit fourth argument.
//!
//! Unbound states return `None`: `a`/`T` are undefined for ε ≥ 0, and a
//! near-parabolic guard rejects e ≥ 1.5 even when rounding left ε < 0
//! (the HUD then keeps the last valid line rather than showing `inf`).

use obcore::Vec3;

const TAU: f64 = std::f64::consts::TAU;

/// Classical elements + derived scalars for the HUD/MFD readout. Angles in
/// radians wrapped to `[0, 2π)` (inclination to `[0, π]`); lengths metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitalElements {
    /// Semi-major axis a = −mu/(2ε) [m].
    pub semi_major_axis: f64,
    /// Eccentricity |e⃗| [-].
    pub eccentricity: f64,
    /// Inclination i = acos(ĥ·ẑ) [rad].
    pub inclination: f64,
    /// Right ascension of the ascending node Ω [rad] (0 when equatorial).
    pub raan: f64,
    /// Argument of periapsis ω [rad] (0 when circular).
    pub arg_periapsis: f64,
    /// True anomaly ν [rad] (argument of latitude when circular).
    pub true_anomaly: f64,
    /// Sidereal period T = 2π·sqrt(a³/mu) [s].
    pub period: f64,
    /// Apoapsis altitude a(1+e) − radius [m] (may be negative = impact).
    pub apoapsis_alt: f64,
    /// Periapsis altitude a(1−e) − radius [m] (may be negative = impact).
    pub periapsis_alt: f64,
    /// Specific orbital energy ε = v²/2 − mu/r [J/kg].
    pub specific_energy: f64,
}

/// State vector (pos [m], vel [m/s]) around a body with parameter `mu`
/// [m³/s²] and surface `radius` [m] → classical elements, or `None` for
/// unbound (ε ≥ 0), near-parabolic (e ≥ 1.5) or degenerate radial (h = 0)
/// states — see module docs for the formulas and degeneracy rules.
pub fn kepler_elements(pos: Vec3, vel: Vec3, mu: f64, radius: f64) -> Option<OrbitalElements> {
    let r = pos.norm();
    let v2 = vel.length_sqr();
    if !(r > 0.0) || !(mu > 0.0) || !v2.is_finite() {
        return None;
    }
    let h = pos.cross(vel);
    let h_n = h.norm();
    if !(h_n > 0.0) {
        return None; // radial trajectory: plane undefined
    }
    let h_hat = h * (1.0 / h_n);
    let energy = 0.5 * v2 - mu / r;
    // e⃗ from the standard eccentricity vector
    let e_vec = (pos * (v2 - mu / r) - vel * pos.dot(vel)) * (1.0 / mu);
    let e = e_vec.norm();
    if energy >= 0.0 || e >= 1.5 {
        return None; // unbound or near-parabolic guard (module docs)
    }
    let a = -mu / (2.0 * energy);

    let i = (h.z / h_n).clamp(-1.0, 1.0).acos();
    let node = Vec3::Z.cross(h);
    let node_n = node.norm();
    let equatorial = node_n < 1e-12 * h_n;
    let raan = if equatorial {
        0.0
    } else {
        node.y.atan2(node.x).rem_euclid(TAU)
    };

    // In-plane angle of `p` about ĥ measured from in-plane reference `t`.
    let from = |t: Vec3| (t.cross(pos).dot(h_hat)).atan2(t.dot(pos)).rem_euclid(TAU);
    let circular = e < 1e-12;
    let (arg_periapsis, true_anomaly) = if !circular && !equatorial {
        (
            (node.cross(e_vec).dot(h_hat))
                .atan2(node.dot(e_vec))
                .rem_euclid(TAU),
            from(e_vec * (1.0 / e)),
        )
    } else if !circular {
        // eccentric equatorial: periapsis in the equatorial plane, ν from e⃗
        (0.0, from(e_vec * (1.0 / e)))
    } else if !equatorial {
        // circular inclined: ν = argument of latitude u from the node
        (0.0, from(node * (1.0 / node_n)))
    } else {
        // circular equatorial: true longitude from +X, sense from ĥ
        (0.0, from(Vec3::X))
    };

    Some(OrbitalElements {
        semi_major_axis: a,
        eccentricity: e,
        inclination: i,
        raan,
        arg_periapsis,
        true_anomaly,
        period: TAU * (a * a * a / mu).sqrt(),
        apoapsis_alt: a * (1.0 + e) - radius,
        periapsis_alt: a * (1.0 - e) - radius,
        specific_energy: energy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kepler::{perifocal_to_eci, state_to_kepler};
    use crate::newton::{advance, GravitySource};
    use obcore::{KeplerElements, Vec3};

    const MU: f64 = 3.986004418e14;
    const RE: f64 = 6.37101e6;

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b.abs()
    }

    /// Wrapped angular distance (nu = ~2π is nu = 0 wrapped into [0, 2π)).
    fn ang(a: f64, b: f64) -> f64 {
        let d = (a - b).abs() % TAU;
        d.min(TAU - d)
    }

    /// Equatorial circular state at 700 km, prograde (+Y velocity at +X).
    fn circular700() -> (Vec3, Vec3) {
        let r = RE + 7.0e5;
        (Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, (MU / r).sqrt(), 0.0))
    }

    #[test]
    fn circular_700km_elements_exact() {
        let (pos, vel) = circular700();
        let o = kepler_elements(pos, vel, MU, RE).expect("bound");
        assert!(o.eccentricity < 1e-9, "e = {}", o.eccentricity);
        // constructed with v = vcirc from the SAME mu: a == r to rounding
        assert!(
            rel(o.semi_major_axis, RE + 7.0e5) < 1e-9,
            "a = {}",
            o.semi_major_axis
        );
        assert!(
            (o.apoapsis_alt - 7.0e5).abs() < 7.0e5 * 1e-9,
            "apo alt {}",
            o.apoapsis_alt
        );
        assert!(
            (o.periapsis_alt - 7.0e5).abs() < 7.0e5 * 1e-9,
            "peri alt {}",
            o.periapsis_alt
        );
        let t_ref = TAU * ((RE + 7.0e5).powi(3) / MU).sqrt();
        assert!(rel(o.period, t_ref) < 1e-9, "period {}", o.period);
        assert!(o.inclination < 1e-9);
        assert!(
            o.raan < 1e-12 && o.arg_periapsis < 1e-12,
            "degenerate angles 0"
        );
        assert!(o.true_anomaly < 1e-9, "nu at +X {}", o.true_anomaly);
        assert!(rel(o.specific_energy, -MU / (2.0 * (RE + 7.0e5))) < 1e-9);
    }

    #[test]
    fn elliptical_e03_perigee700km_reference_roundtrip() {
        // Constructed orbit: perigee 700 km, e = 0.3, i = 40°, Ω = 30°,
        // ω = 20° — state placed AT periapsis (ν = 0) via the existing
        // perifocal rotation, so every angle is directly checkable.
        let e0 = 0.3;
        let a0 = (RE + 7.0e5) / (1.0 - e0);
        let (i0, om0, w0) = (40f64.to_radians(), 30f64.to_radians(), 20f64.to_radians());
        let rot = perifocal_to_eci(&KeplerElements::new(a0, e0, i0, om0, w0, 0.0));
        let rp = a0 * (1.0 - e0);
        let pos = rot * Vec3::new(rp, 0.0, 0.0);
        let vel = rot * Vec3::new(0.0, (MU * (1.0 + e0) / rp).sqrt(), 0.0);
        let o = kepler_elements(pos, vel, MU, RE).expect("bound");
        assert!(
            rel(o.semi_major_axis, a0) < 1e-9,
            "a {} vs {a0}",
            o.semi_major_axis
        );
        assert!((o.eccentricity - e0).abs() < 1e-9, "e {}", o.eccentricity);
        assert!((o.inclination - i0).abs() < 1e-9);
        assert!((o.raan - om0).abs() < 1e-9, "raan {}", o.raan);
        assert!(
            (o.arg_periapsis - w0).abs() < 1e-9,
            "argp {}",
            o.arg_periapsis
        );
        assert!(
            ang(o.true_anomaly, 0.0) < 1e-9,
            "nu at periapsis {}",
            o.true_anomaly
        );
        assert!((o.periapsis_alt - 7.0e5).abs() < 1e-3 * 7.0e5 * 1e-6);
        assert!(
            rel(o.apoapsis_alt, a0 * (1.0 + e0) - RE) < 1e-9,
            "apo {}",
            o.apoapsis_alt
        );
        // cross-check vs the existing state_to_kepler (a, e agree to 1e-9)
        let k = state_to_kepler(pos, vel, MU);
        assert!(rel(k.a, o.semi_major_axis) < 1e-9 && (k.e - o.eccentricity).abs() < 1e-12);
    }

    #[test]
    fn polar_inclination_exactly_90deg() {
        let r = RE + 7.0e5;
        let (pos, vel) = (Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, 0.0, (MU / r).sqrt()));
        let o = kepler_elements(pos, vel, MU, RE).expect("bound");
        assert!(
            (o.inclination - std::f64::consts::FRAC_PI_2).abs() < 1e-6,
            "i = {} deg",
            o.inclination.to_degrees()
        );
    }

    #[test]
    fn retrograde_inclination_exceeds_90deg() {
        let r = RE + 7.0e5;
        let vc = (MU / r).sqrt();
        // equatorial retrograde: i = 180°; tilted 5° back: i = 175°
        let o = kepler_elements(Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, -vc, 0.0), MU, RE)
            .expect("bound");
        assert!(o.inclination > std::f64::consts::FRAC_PI_2);
        assert!((o.inclination - std::f64::consts::PI).abs() < 1e-9);
        assert!(o.true_anomaly.is_finite());
        let o2 = kepler_elements(
            Vec3::new(r, 0.0, 0.0),
            Vec3::new(
                0.0,
                -vc * 5f64.to_radians().cos(),
                vc * 5f64.to_radians().sin(),
            ),
            MU,
            RE,
        )
        .expect("bound retrograde tilted");
        assert!(
            (o2.inclination - 175f64.to_radians()).abs() < 1e-9,
            "i2 = {}",
            o2.inclination
        );
    }

    #[test]
    fn unbound_and_radial_return_none() {
        let r = RE + 7.0e5;
        let v_esc = (2.0 * MU / r).sqrt();
        let pos = Vec3::new(r, 0.0, 0.0);
        // parabolic: energy = 0 exactly -> None
        assert!(kepler_elements(pos, Vec3::new(0.0, v_esc, 0.0), MU, RE).is_none());
        // hyperbolic 1.1x escape (e = 1.21 -> also inside the e < 1.5 band,
        // caught by the energy gate): None
        assert!(kepler_elements(pos, Vec3::new(0.0, 1.1 * v_esc, 0.0), MU, RE).is_none());
        // radial fall: h = 0 -> None
        assert!(kepler_elements(pos, Vec3::new(-1000.0, 0.0, 0.0), MU, RE).is_none());
        // guard is finite-input: e >= 1.5 alone also returns None
        assert!(kepler_elements(Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0), MU, RE).is_none());
    }

    /// T15 launch-orbit smoke: the insertion orbit the T15 program targets
    /// (periapsis burn stops at peri = 170 km on an equatorial east-bound
    /// ascent from the equator, atmosphere.rs gate asserts peri > 150 km and
    /// apo > 200 km). Constructed at periapsis with a mild e = 0.01.
    #[test]
    fn t15_launch_orbit_smoke() {
        let e0 = 0.01;
        let rp = (RE + 170.0e3) / (1.0 - e0);
        let (pos, vel) = (
            Vec3::new(rp, 0.0, 0.0),
            Vec3::new(0.0, (MU * (1.0 + e0) / rp).sqrt(), 0.0),
        );
        let o = kepler_elements(pos, vel, MU, RE).expect("bound");
        // every element finite
        for f in [
            o.semi_major_axis,
            o.eccentricity,
            o.inclination,
            o.raan,
            o.arg_periapsis,
            o.true_anomaly,
            o.period,
            o.apoapsis_alt,
            o.periapsis_alt,
            o.specific_energy,
        ] {
            assert!(f.is_finite(), "non-finite element");
        }
        // consistent with the existing atmosphere.rs gate values
        assert!(o.periapsis_alt > 150.0e3, "peri {}", o.periapsis_alt);
        assert!(o.apoapsis_alt > 200.0e3, "apo {}", o.apoapsis_alt);
        assert!(o.inclination < 1e-9, "equatorial insertion");
        assert!(
            o.period > 5.0e3 && o.period < 6.5e3,
            "LEO period {}",
            o.period
        );
    }

    #[test]
    fn period_invariance_under_rk4_half_period() {
        // e = 0.3, perigee 700 km, i = 40°; propagate HALF a period with the
        // existing fixed-step RK4 (newton), elements must be stable to 1e-6
        // rel — true_anomaly excluded (it advances by design).
        let e0 = 0.3;
        let a0 = (RE + 7.0e5) / (1.0 - e0);
        let rot = perifocal_to_eci(&KeplerElements::new(
            a0,
            e0,
            40f64.to_radians(),
            30f64.to_radians(),
            20f64.to_radians(),
            0.0,
        ));
        let rp = a0 * (1.0 - e0);
        let s0 = obcore::BodyState::new(
            rot * Vec3::new(rp, 0.0, 0.0),
            rot * Vec3::new(0.0, (MU * (1.0 + e0) / rp).sqrt(), 0.0),
        );
        let o0 = kepler_elements(s0.pos, s0.vel, MU, RE).expect("bound");
        let sources = [GravitySource {
            pos: Vec3::ZERO,
            mu: MU,
        }];
        let s1 = advance(s0, o0.period / 2.0, 10.0, &sources);
        let o1 = kepler_elements(s1.pos, s1.vel, MU, RE).expect("still bound");
        assert!(
            rel(o1.semi_major_axis, o0.semi_major_axis) < 1e-6,
            "a drift"
        );
        assert!(rel(o1.eccentricity, o0.eccentricity) < 1e-6, "e drift");
        assert!((o1.inclination - o0.inclination).abs() < 1e-6, "i drift");
        assert!(rel(o1.raan, o0.raan) < 1e-6, "raan drift");
        assert!(rel(o1.arg_periapsis, o0.arg_periapsis) < 1e-6, "argp drift");
        assert!(rel(o1.period, o0.period) < 1e-6, "period drift");
        assert!(rel(o1.apoapsis_alt, o0.apoapsis_alt) < 1e-6, "apo drift");
        assert!(rel(o1.periapsis_alt, o0.periapsis_alt) < 1e-6, "peri drift");
        // after half a period the spacecraft sits near apoapsis (nu ~ pi)
        let dnu = (o1.true_anomaly - std::f64::consts::PI)
            .abs()
            .min(TAU - (o1.true_anomaly - std::f64::consts::PI).abs());
        assert!(dnu < 0.05, "nu after T/2 = {}", o1.true_anomaly);
    }
}
