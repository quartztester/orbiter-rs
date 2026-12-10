// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Newtonian point-mass propagation: fixed-step RK4 over a static
//! celestial-body gravity field.
//!
//! Orbiter equivalent: vessels integrated numerically under
//! `oapi->gc` gravity, summed over celestial bodies as
//! `mu_i * r_hat_i / d_i^2` toward each body
//! (`Src/Orbiter/Orbiter.cpp` `TimeStep` → vessel timestep chain).

use obcore::{BodyState, Vec3};
use planetary::Body;

/// One gravity source: point mass `mu` [m^3/s^2] held at `pos` [m, ECI].
///
/// shortcut: bodies are static; real ephemeris positions (VSOP87) replace
/// the caller-provided `pos` when an ephemeris module lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GravitySource {
    pub pos: Vec3,
    pub mu: f64,
}

impl GravitySource {
    /// Registry body parked at `pos` (typically the origin of its own frame).
    pub const fn from_body(body: &Body, pos: Vec3) -> Self {
        GravitySource { pos, mu: body.mu }
    }
}

/// Total gravity acceleration at `p`: `sum_i mu_i * (p_i - p) / |p_i - p|^3`
/// (attractive, i.e. toward each source).
pub fn acceleration(p: Vec3, sources: &[GravitySource]) -> Vec3 {
    sources.iter().fold(Vec3::ZERO, |acc, s| {
        let d = s.pos - p;
        let r = d.length_sqr().sqrt();
        acc + d * (s.mu / (r * r * r))
    })
}

/// One fixed-step RK4 step of `y' = (v, a(p))`, state = (pos, vel) [m, m/s].
/// Pure: returns the new state, does not mutate the input.
pub fn step(state: BodyState, dt: f64, sources: &[GravitySource]) -> BodyState {
    let h = dt * 0.5;
    let k1p = state.vel;
    let k1v = acceleration(state.pos, sources);
    let k2p = state.vel + k1v * h;
    let k2v = acceleration(state.pos + k1p * h, sources);
    let k3p = state.vel + k2v * h;
    let k3v = acceleration(state.pos + k2p * h, sources);
    let k4p = state.vel + k3v * dt;
    let k4v = acceleration(state.pos + k3p * dt, sources);
    let s6 = dt / 6.0;
    BodyState::new(
        state.pos + (k1p + (k2p + k3p) * 2.0 + k4p) * s6,
        state.vel + (k1v + (k2v + k3v) * 2.0 + k4v) * s6,
    )
}

/// Integrate `state` over `duration` s using `ceil(duration/step_dt)`
/// uniform RK4 steps of at most `step_dt`.
pub fn advance(
    state: BodyState,
    duration: f64,
    step_dt: f64,
    sources: &[GravitySource],
) -> BodyState {
    let n = (duration / step_dt).ceil() as u64;
    let dt = duration / n as f64;
    let mut s = state;
    for _ in 0..n {
        s = step(s, dt, sources);
    }
    s
}
