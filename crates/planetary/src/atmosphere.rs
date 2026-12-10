// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Piecewise-exponential "2006 Edition" static atmospheres for Earth, Venus,
//! Mars and Titan — the physical atmosphere used by the physics drag model.
//!
//! ## Upstream source (values copied verbatim, line-cited)
//!
//! The task brief cites `Src/Celebody/Atmosphere.cpp` (`Atmosphere::Density/
//! Pressure/PiecewiseExpo`). That single-file model does **not exist** in the
//! upstream reference tree: `orbiter-ref` is a shallow clone of
//! `orbitersim/orbiter` (single commit `10e3067`, verified via `git log
//! --all -- '**/Atmosphere.cpp'` → empty) and by that revision the legacy
//! model had been factored into per-body *atmosphere modules*. The modules
//! named "as used in Orbiter 2006" are exactly the same legacy
//! piecewise-exponential model, one if/else layer chain per body:
//! - `orbiter-ref/Src/Celbody/Atmosphere/EarthAtm2006/EarthAtm2006.cpp`
//! - `orbiter-ref/Src/Celbody/Atmosphere/VenusAtm2006/VenusAtm2006.cpp`
//! - `orbiter-ref/Src/Celbody/Atmosphere/MarsAtm2006/MarsAtm2006.cpp`
//! - Titan has **no piecewise module upstream**; only surface constants
//!   exist (`Src/Celbody/Satsat/Titan/Config/Titan.cfg:42-46`). See
//!   [`titan`] for the documented single-layer construction.
//!
//! The layer chains (upstream `clbkParams`) are the *constant-g
//! piecewise-exponential standard-atmosphere simplification*: within each
//! layer the barometric equation is integrated with constant g0 and either a
//! constant temperature (`exp`) or a constant lapse rate (`pow`). That is the
//! documented upstream simplification — one line: constant g0, piecewise
//! constant/lapsing T, geopotential altitude, no dynamics, no diurnal/wind
//! terms.
//!
//! ## Number handling
//! - `alt >= alt_limit` → `density`/`pressure`/`temperature` return **exact
//!   0.0** ("terminates at 200 km", EarthAtm2006.cpp:124; limits are
//!   `altlimit` per body, cited in each table below). Caps actually used:
//!   Earth 200 km, Venus 200 km, Mars 100 km, Titan 600 km — *not* the ~300 km
//!   the task brief guessed; the cited upstream values win.
//! - `alt < 0` (below the reference radius) clamps to the sea-level layer at
//!   h = 0: the base values themselves.
//! - Geometric → geopotential altitude conversion `h = a*r/(r+a)` exactly as
//!   upstream (each .cpp line 35-37).

/// One layer of a piecewise-exponential atmosphere. All altitudes are
/// **geopotential** metres (upstream converts first, then compares layers).
///
/// Upstream evaluation (`clbkParams` in the files cited per table):
/// `lapse != 0`: `T = tbase + lapse*(h−hb)`, `e = (T/tbase)^(−g0R/lapse)`,
/// `p = pbase*e`, `rho = rhobase*e/(T/tbase)`.
/// `lapse == 0`: `T = tbase`, `e = exp(−g0R/tbase*(h−hb))`, `p = pbase*e`,
/// `rho = rhobase*e`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmLayer {
    /// Layer base altitude h_b [m, geopotential].
    pub base_alt_m: f64,
    /// Pressure at the layer base [Pa].
    pub base_p_pa: f64,
    /// Mass density at the layer base [kg/m³].
    pub base_rho: f64,
    /// Base temperature [K].
    pub base_t_k: f64,
    /// Temperature lapse rate [K/m]; 0 = isothermal layer.
    pub lapse_k_per_m: f64,
}

/// A body's piecewise-exponential static atmosphere.
#[derive(Clone, Copy, Debug)]
pub struct BodyAtmosphere {
    pub body: &'static str,
    /// Reference radius for the geometric→geopotential conversion [m]
    /// (upstream `rad`, each .cpp:36).
    pub radius_geo_m: f64,
    /// g0/R_specific [1/K] (upstream `g0R`, each .cpp:31; Titan derived, see
    /// [`titan`]).
    pub g0_over_r: f64,
    /// Density/pressure cut-off altitude [m] (upstream `altlimit`,
    /// each .cpp:18) — at or above it every quantity is exactly 0.0.
    pub alt_limit_m: f64,
    pub layers: &'static [AtmLayer],
}

impl BodyAtmosphere {
    /// (pressure [Pa], density [kg/m³], temperature [K]) at geometric
    /// altitude `alt` [m] above the reference radius.
    pub fn profile(&self, alt: f64) -> (f64, f64, f64) {
        if alt >= self.alt_limit_m {
            return (0.0, 0.0, 0.0); // upstream model terminates at altlimit
        }
        let a = alt.max(0.0); // below surface: clamp to sea-level layer
        let h = a * self.radius_geo_m / (self.radius_geo_m + a);
        let mut l = self.layers[0];
        for &c in self.layers {
            if c.base_alt_m <= h {
                l = c;
            }
        }
        let dh = h - l.base_alt_m;
        if l.lapse_k_per_m != 0.0 {
            let t = l.base_t_k + l.lapse_k_per_m * dh;
            let tt = t / l.base_t_k;
            let e = tt.powf(-self.g0_over_r / l.lapse_k_per_m);
            (l.base_p_pa * e, l.base_rho * e / tt, t)
        } else {
            let e = (-self.g0_over_r / l.base_t_k * dh).exp();
            (l.base_p_pa * e, l.base_rho * e, l.base_t_k)
        }
    }

    /// Mass density [kg/m³]; exact 0.0 at/above [`BodyAtmosphere::alt_limit_m`].
    pub fn density(&self, alt: f64) -> f64 {
        self.profile(alt).1
    }

    /// Pressure [Pa].
    pub fn pressure(&self, alt: f64) -> f64 {
        self.profile(alt).0
    }

    /// Temperature [K]; 0.0 above the cut-off (no atmosphere).
    pub fn temperature(&self, alt: f64) -> f64 {
        self.profile(alt).2
    }
}

/// Earth — `EarthAtm2006.cpp` "2006 Edition model": constants :14-18
/// (p0 101325, rho0 1.2250, R 286.91, altlimit 200e3), `g0R` :31
/// (0.0341643), `rad` :36 (6.37101e6); layers from `clbkParams` :41-90.
pub fn earth() -> BodyAtmosphere {
    BodyAtmosphere {
        body: "Earth",
        radius_geo_m: 6.37101e6, // :36
        g0_over_r: 0.0341643,    // :31
        alt_limit_m: 200e3,      // :18
        layers: &[
            AtmLayer {
                base_alt_m: 0.0,
                base_p_pa: 1.01325e5,
                base_rho: 1.2250,
                base_t_k: 288.16,
                lapse_k_per_m: -6.5e-3,
            }, // :86-89
            AtmLayer {
                base_alt_m: 11e3,
                base_p_pa: 2.26323e4,
                base_rho: 0.36392,
                base_t_k: 216.66,
                lapse_k_per_m: 0.0,
            }, // :80-83
            AtmLayer {
                base_alt_m: 25e3,
                base_p_pa: 2488.726,
                base_rho: 0.0400179,
                base_t_k: 216.66,
                lapse_k_per_m: 3e-3,
            }, // :75-78
            AtmLayer {
                base_alt_m: 47e3,
                base_p_pa: 120.4524,
                base_rho: 0.00148459,
                base_t_k: 282.66,
                lapse_k_per_m: 0.0,
            }, // :66-69
            AtmLayer {
                base_alt_m: 53e3,
                base_p_pa: 58.32623,
                base_rho: 0.000718878,
                base_t_k: 282.66,
                lapse_k_per_m: -4.5e-3,
            }, // :61-64
            AtmLayer {
                base_alt_m: 79e3,
                base_p_pa: 1.009601,
                base_rho: 2.12319e-5,
                base_t_k: 165.66,
                lapse_k_per_m: 0.0,
            }, // :54-57
            AtmLayer {
                base_alt_m: 90e3,
                base_p_pa: 0.1044559,
                base_rho: 2.19671e-6,
                base_t_k: 165.66,
                lapse_k_per_m: 4e-3,
            }, // :49-52
            AtmLayer {
                base_alt_m: 105e3,
                base_p_pa: 0.007454273,
                base_rho: 1.15082e-7,
                base_t_k: 225.66,
                lapse_k_per_m: 0.0,
            }, // :42-45
        ],
    }
}

/// Venus — `VenusAtm2006.cpp`: constants :14-18 (p0 9200e3, rho0 65,
/// R 188.92, altlimit 200e3), `g0R` :31 (0.0469506), `rad` :36 (6.05184e6);
/// layers from `clbkParams` :41-66.
pub fn venus() -> BodyAtmosphere {
    BodyAtmosphere {
        body: "Venus",
        radius_geo_m: 6.05184e6, // :36
        g0_over_r: 0.0469506,    // :31
        alt_limit_m: 200e3,      // :18
        layers: &[
            AtmLayer {
                base_alt_m: 0.0,
                base_p_pa: 9.2e6,
                base_rho: 65.0,
                base_t_k: 750.0,
                lapse_k_per_m: -0.009,
            }, // :62-65
            AtmLayer {
                base_alt_m: 30e3,
                base_p_pa: 8.967687e5,
                base_rho: 9.89979,
                base_t_k: 480.0,
                lapse_k_per_m: -0.00833,
            }, // :57-60
            AtmLayer {
                base_alt_m: 60e3,
                base_p_pa: 1.421879e4,
                base_rho: 3.274408e-1,
                base_t_k: 230.0,
                lapse_k_per_m: 0.0,
            }, // :52-55
            AtmLayer {
                base_alt_m: 70e3,
                base_p_pa: 1.846393e3,
                base_rho: 4.252010e-2,
                base_t_k: 230.0,
                lapse_k_per_m: -0.0025,
            }, // :47-50
            AtmLayer {
                base_alt_m: 90e3,
                base_p_pa: 1.849556e1,
                base_rho: 5.442431e-4,
                base_t_k: 180.0,
                lapse_k_per_m: 0.0,
            }, // :42-45
        ],
    }
}

/// Mars — `MarsAtm2006.cpp`: constants :14-18 (p0 0.61e3, rho0 0.02,
/// R 188.92, altlimit 100e3), `g0R` :31 (0.0197275), `rad` :36 (3.38992e6);
/// layers from `clbkParams` :41-74.
pub fn mars() -> BodyAtmosphere {
    BodyAtmosphere {
        body: "Mars",
        radius_geo_m: 3.38992e6, // :36
        g0_over_r: 0.0197275,    // :31
        alt_limit_m: 100e3,      // :18
        layers: &[
            AtmLayer {
                base_alt_m: 0.0,
                base_p_pa: 610.0,
                base_rho: 0.02,
                base_t_k: 195.0,
                lapse_k_per_m: 2.5e-3,
            }, // :70-73
            AtmLayer {
                base_alt_m: 2e3,
                base_p_pa: 4.99534e2,
                base_rho: 1.59687e-2,
                base_t_k: 200.0,
                lapse_k_per_m: 0.0,
            }, // :65-68
            AtmLayer {
                base_alt_m: 4e3,
                base_p_pa: 4.101e2,
                base_rho: 1.31097e-2,
                base_t_k: 200.0,
                lapse_k_per_m: -2e-3,
            }, // :60-63
            AtmLayer {
                base_alt_m: 14e3,
                base_p_pa: 1.45061e2,
                base_rho: 5.1524e-3,
                base_t_k: 180.0,
                lapse_k_per_m: 0.0,
            }, // :53-56
            AtmLayer {
                base_alt_m: 20e3,
                base_p_pa: 7.51564e1,
                base_rho: 2.66947e-3,
                base_t_k: 180.0,
                lapse_k_per_m: -1.5e-3,
            }, // :48-51
            AtmLayer {
                base_alt_m: 30e3,
                base_p_pa: 2.39322e1,
                base_rho: 9.27323e-4,
                base_t_k: 165.0,
                lapse_k_per_m: 0.0,
            }, // :43-46
        ],
    }
}

/// Titan — **no piecewise atmosphere module exists in the upstream snapshot**
/// (the four module dirs cover Earthx3, Venus, Mars only). Base constants are
/// copied verbatim from `Src/Celbody/Satsat/Titan/Config/Titan.cfg`:
/// :42 `AtmPressure0 = 146e3` Pa, :43 `AtmDensity0 = 6.131` kg/m³,
/// :44 `AtmGasConstant = 285.92` J/(K*kg), :46 `AtmAltLimit = 600e3` m.
///
/// shortcut: single isothermal layer. Base temperature is the value the cfg
/// constants imply through the ideal gas law, T0 = p0/(rho0*R) = 83.29 K
/// (self-consistent with the cited numbers, no invented data);
/// `g0_over_r = g0/R = mu/(R*radius²)` with mu/radius from `sol.rs:216/:215`
/// (Titan registry: GM 8.978137874424849e12, r 2.575e6 m → g0 = 1.354 m/s²,
/// g0R = 0.0047357 1/K, scale height ~ 17.6 km). Upgrade path: port a real
/// Gal/Satsat Titan profile when one lands upstream.
pub fn titan() -> BodyAtmosphere {
    let (mu, radius) = (8978137874424.848_f64, 2.575e6_f64); // sol.rs:216/:215
    let g0r = mu / (radius * radius) / 285.92; // :44
    BodyAtmosphere {
        body: "Titan",
        radius_geo_m: radius,
        g0_over_r: g0r,
        alt_limit_m: 600e3, // Titan.cfg:46
        layers: &[AtmLayer {
            base_alt_m: 0.0,
            base_p_pa: 146e3,                   // :42
            base_rho: 6.131,                    // :43
            base_t_k: 146e3 / (6.131 * 285.92), // implied by :42/:43/:44
            lapse_k_per_m: 0.0,
        }],
    }
}

/// Atmosphere table for a body by registry name; `None` for bodies without a
/// piecewise model upstream (the physics drag model treats `None`/0 density
/// as vacuum).
pub fn for_body(name: &str) -> Option<BodyAtmosphere> {
    Some(if name.eq_ignore_ascii_case("earth") {
        earth()
    } else if name.eq_ignore_ascii_case("venus") {
        venus()
    } else if name.eq_ignore_ascii_case("mars") {
        mars()
    } else if name.eq_ignore_ascii_case("titan") {
        titan()
    } else {
        return None;
    })
}
