// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Built-in Sol system registry.
//!
//! The upstream master snapshot (`orbiter-ref/`, commit 10e3067) has **no**
//! `Src/Orbiter/SolarSystem.cpp` and no `Config/PlanetaryData/` — body
//! parameters live in per-body Celbody module configs. Constants below are
//! transcribed from those files (path:line cited per body):
//!
//! - `Size`  -> radius [m] (mean radius)
//! - `Mass`  -> mass [kg]; `mu = Mass * G`, G = 6.67430e-11 m^3 kg^-1 s^-2
//!   (CODATA 2018). Where the upstream cfg line comment carries a precise GM
//!   (SPICE moons), that value is used instead (km^3/s^2 * 1e9). Earth uses
//!   the canonical GM 3.986004418e14 (its cfg Mass:9 gives G*Mass only to
//!   ~2.6e-4 relative; the canonical value matches to <1e-9).
//! - `SidRotPeriod` -> rotation period [s] (negative = retrograde)
//! - `Obliquity`    -> axial tilt [rad]
//! - parent/child relations -> `Src/Celbody/Sol/Config/Sol.cfg:4-36`
//!
//! shortcut: registry keeps Sun + 8 planets + Luna + 6 major moons; the full
//! Sol.cfg roster (Vesta, Phobos/Deimos, Mimas..Iapetus, Miranda..Oberon,
//! Proteus, Nereid) is added when a Celbody cfg loader replaces this table.

use obcore::KeplerElements;

/// A gravitationally relevant celestial body in the registry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub name: &'static str,
    /// Parent body name (`None` for the star).
    pub parent: Option<&'static str>,
    /// Mean radius [m].
    pub radius: f64,
    /// Gravitational parameter GM [m^3/s^2].
    pub mu: f64,
    /// Sidereal rotation period [s] (negative = retrograde).
    pub rot_period: f64,
    /// Axial obliquity [rad].
    pub obliquity: f64,
}

/// Immutable set of bodies with parent/child links (Sol by default).
#[derive(Clone, Debug)]
pub struct PlanetarySystem {
    pub bodies: Vec<Body>,
}

impl PlanetarySystem {
    /// Case-insensitive body lookup (accepts legacy alias `Luna` -> `Moon`).
    pub fn lookup(&self, name: &str) -> Option<&Body> {
        let want = if name.eq_ignore_ascii_case("Luna") {
            "Moon"
        } else {
            name
        };
        self.bodies
            .iter()
            .find(|b| b.name.eq_ignore_ascii_case(want))
    }

    /// Direct children of `name` (moons of a planet, planets of the star).
    pub fn children(&self, name: &str) -> Vec<&Body> {
        let parent = self.lookup(name).map(|b| b.name);
        self.bodies.iter().filter(|b| b.parent == parent).collect()
    }
}

/// Circular orbit period [s] at `altitude` [m] above `body`'s surface,
/// via `obcore::KeplerElements::period` with e = 0.
pub fn circular_orbit_period(body: &Body, altitude: f64) -> f64 {
    KeplerElements::new(body.radius + altitude, 0.0, 0.0, 0.0, 0.0, 0.0).period(body.mu)
}

/// The built-in Sol system.
pub fn sol() -> PlanetarySystem {
    PlanetarySystem {
        bodies: vec![
            // orbiter-ref Src/Celbody/Vsop87/Sun/Config/Sun.cfg:8 Size, :7 Mass
            Body {
                name: "Sun",
                parent: None,
                radius: 6.96e8,
                mu: 132746450477589180000.0,
                rot_period: 609.12e3,
                obliquity: 0.0,
            },
            // Vsop87/Mercury/Config/Mercury.cfg:10 Size, :9 Mass, :28 SidRotPeriod, :26 Obliquity
            Body {
                name: "Mercury",
                parent: Some("Sun"),
                radius: 2.4394e6,
                mu: 22037737684000.0,
                rot_period: 5067034.512,
                obliquity: 0.0005931973805,
            },
            // Vsop87/Venus/Config/Venus.cfg:9 Size, :8 Mass, :23 SidRotPeriod, :24 Obliquity
            Body {
                name: "Venus",
                parent: Some("Sun"),
                radius: 6.05184e6,
                mu: 324941882268820.0,
                rot_period: -20996797.02,
                obliquity: 0.021624781,
            },
            // Vsop87/Earth/Config/Earth.cfg:11 Size, :27 SidRotPeriod, :28 Obliquity;
            // mu = canonical Earth GM 3.986004418e14 (Mass:9 * G agrees to ~2.6e-4).
            Body {
                name: "Earth",
                parent: Some("Sun"),
                radius: 6.37101e6,
                mu: 3.986004418e14,
                rot_period: 86164.10132,
                obliquity: 0.4090928023,
            },
            // Vsop87/Mars/Config/Mars.cfg:10 Size, :9 Mass, :27 SidRotPeriod, :25 Obliquity
            Body {
                name: "Mars",
                parent: Some("Sun"),
                radius: 3.39e6,
                mu: 42839274870599.99,
                rot_period: 88642.66435,
                obliquity: 0.4397415938,
            },
            // Vsop87/Jupiter/Config/Jupiter.cfg:10 Size, :9 Mass, :22 SidRotPeriod, :21 Obliquity
            Body {
                name: "Jupiter",
                parent: Some("Sun"),
                radius: 6.9911e7,
                mu: 126719000647300000.0,
                rot_period: 13500.3,
                obliquity: 0.05443758224,
            },
            // Vsop87/Saturn/Config/Saturn.cfg:9 Size, :8 Mass, :22 SidRotPeriod, :20 Obliquity
            Body {
                name: "Saturn",
                parent: Some("Sun"),
                radius: 5.8232e7,
                mu: 37940907320960000.0,
                rot_period: 38362.40004,
                obliquity: 0.4665349048,
            },
            // Vsop87/Uranus/Config/Uranus.cfg:9 Size, :8 Mass, :18 SidRotPeriod, :16 Obliquity
            Body {
                name: "Uranus",
                parent: Some("Sun"),
                radius: 2.5362e7,
                mu: 5795431780122000.0,
                rot_period: -62064.0,
                obliquity: 1.436025521,
            },
            // Vsop87/Neptune/Config/Neptune.cfg:9 Size, :8 Mass, :14 SidRotPeriod, :16 Obliquity
            Body {
                name: "Neptune",
                parent: Some("Sun"),
                radius: 2.4624e7,
                mu: 6838280876700000.0,
                rot_period: 57996.0,
                obliquity: 0.49712071,
            },
            // Moon/Config/Moon.cfg:8 Size, :7 Mass, :24 SidRotPeriod, :22 Obliquity;
            // parent: Sol/Config/Sol.cfg:8 (Earth:Moon1 = Moon). Legacy 2016 name: Luna.
            Body {
                name: "Moon",
                parent: Some("Earth"),
                radius: 1.738e6,
                mu: 4904057508113.161,
                rot_period: 2360588.15,
                obliquity: 0.02692416821,
            },
            // SPICE/Config/Io.cfg:13 Size, :12 Mass (GM=5.959915466180539E+03 km^3/s^2),
            // :17 SidRotPeriod, :19 Obliquity; parent: Sol.cfg:14
            Body {
                name: "Io",
                parent: Some("Jupiter"),
                radius: 1.821e6,
                mu: 5959915466180.539,
                rot_period: 152853.5060459247,
                obliquity: 0.0007041217242489666,
            },
            // SPICE/Config/Europa.cfg:13 Size, :12 Mass (GM=3.202739815114734E+03),
            // :17 SidRotPeriod, :19 Obliquity; parent: Sol.cfg:15
            Body {
                name: "Europa",
                parent: Some("Jupiter"),
                radius: 1.565e6,
                mu: 3202739815114.734,
                rot_period: 306822.0426065463,
                obliquity: -0.00817046172790913,
            },
            // SPICE/Config/Ganymede.cfg:13 Size, :12 Mass (GM=9.887819980080976E+03),
            // :17 SidRotPeriod, :19 Obliquity; parent: Sol.cfg:16
            Body {
                name: "Ganymede",
                parent: Some("Jupiter"),
                radius: 2.634e6,
                mu: 9887819980080.977,
                rot_period: 618153.3919888235,
                obliquity: 0.0032010994897803333,
            },
            // SPICE/Config/Callisto.cfg:13 Size, :12 Mass (GM=7.179304867611079E+03),
            // :17 SidRotPeriod, :19 Obliquity; parent: Sol.cfg:17
            Body {
                name: "Callisto",
                parent: Some("Jupiter"),
                radius: 2.403e6,
                mu: 7179304867611.079,
                rot_period: 1441931.164699689,
                obliquity: 0.003664185793567811,
            },
            // SPICE/Config/Titan.cfg:13 Size, :12 Mass (GM=8.978137874424849E+03),
            // :24 SidRotPeriod, :22 Obliquity; parent: Sol.cfg:24
            Body {
                name: "Titan",
                parent: Some("Saturn"),
                radius: 2.575e6,
                mu: 8978137874424.848,
                rot_period: 1377686.736,
                obliquity: 0.005036124126,
            },
            // SPICE/Config/Triton.cfg:13 Size, :12 Mass (GM=1.427598140725034e+03),
            // :21 SidRotPeriod (retrograde), :20 Obliquity; parent: Sol.cfg:34
            Body {
                name: "Triton",
                parent: Some("Neptune"),
                radius: 1.3525e6,
                mu: 1427598140725.034,
                rot_period: -507760.19,
                obliquity: 0.02692416821,
            },
        ],
    }
}
