// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T57 (issue #13): native group-animation descriptor v0 — deterministic
//! blink, dock-state-blind by construction.
//!
//! # Premise verdict (verified against the tree at 9001c4d)
//!
//! Upstream bug (Orbiter 227): `clbkAnimate` is not called while a vessel is
//! docked/attached, so docked components freeze their animations. That bug
//! CANNOT exist here as written: our Lua host (crates/script) is a
//! host-GLOBAL `tick(dt)` mapped from `clbkPostStep` (LuaInline.cpp:116)
//! with no per-vessel script instance, and nothing in the tick path
//! (`crates/app` draw_frame, physics step/dock re-derive) gates any
//! animation work on dock state — because no per-vessel animation existed
//! to gate. The issue's fallback clause ("a native animation descriptor,
//! whichever lands first") is therefore the real deliverable, and this
//! module is that seam.
//!
//! # Contract
//!
//! [`AnimHost::step`] takes wall-of-sim `dt` ONLY — no dock-state parameter
//! exists, so a future implementation cannot reintroduce the 227 class of
//! bug without deleting the invariant at its source. The applied visibility
//! is a pure function of accumulated sim time, so an animation attached to a
//! DOCKED vessel advances identically to an undocked one (pinned by the
//! app-level test `crates/app/tests/t57_docked_animation.rs`).
//!
//! v0 scope is deliberately tiny:
//! - One oscillator kind, blink (square wave, 50 % duty). `Rotate`-style
//!   oscillators are deferred on purpose: they need a per-group transform
//!   seam that does not exist (parts carry the class transform, see
//!   `VesselModels::split_parts`); shipping an unconsumed variant would be
//!   dead code.
//! - Hardcoded [`ANIMATIONS`] table (2 entries). Data-driven loading
//!   (per-class `.cfg` tokens — upstream ships none, see emitters.rs docs
//!   on issue #433) is the upgrade path.
//! - Applied through the T46 runtime visibility seam
//!   (`VesselModels::set_group_visible`, the documented issue #6/#13 hook):
//!   blink == group-visible cadence. Re-upload happens only on state flips,
//!   not every frame.
//!
//! # Golden-frame determinism
//!
//! Every shipped descriptor has `phase = 0.0`, and [`blink_on`] is ON for
//! the first half of each period, so `t = 0` (and the `--shot` path, which
//! renders a single frame and never steps) yields visible == the mesh
//! default == bit-identical goldens. The host is driven ONLY from the
//! windowed `draw_frame` step section; no golden harness (`--shot`, the
//! renderer byte-identity tests) calls it at all. Blink cadence therefore
//! cannot perturb CI frames; in a live window it is a deterministic function
//! of accumulated `dt_sim` given the frame-time sequence.

use crate::scenario::VesselModels;
use crate::Renderer;

/// One animated mesh group of one vessel class: a 50 %-duty square-wave
/// blink of the group's visibility. `group` indexes the class mesh's parsed
/// `groups` (same semantics as `VesselModels::set_group_visible`).
pub struct AnimDesc {
    /// Vessel class, case-insensitive (matches renderer class lookup).
    pub class: &'static str,
    /// Group index into the class mesh's parsed groups.
    pub group: usize,
    /// Blink period [s]; on for the first half, off for the second.
    pub period_s: f64,
    /// Phase offset in periods at `t = 0` (0.0 = on at t=0; keep 0.0 for
    /// every shipped entry so golden frames see the default-visible state).
    pub phase: f64,
    pub note: &'static str,
}

/// Shipped animations v0. Both DG-S entries are the two 9-vertex nose-tip
/// lens facets at z ≈ 9.85 m of the vendored `deltaglider.msh` (122 groups;
/// indices/positions pinned by `t57_animation.rs` against the real parser,
/// so the table cannot silently point at a wrong group). Formation-beacon
/// blink cadence (1 s period) is AUTHORED — upstream drives DG lights from
/// VC panel logic (LightSubsys.cpp), not mesh-group blink, and no `.cfg`
/// animation token exists (issue #433 precedent, emitters.rs docs).
pub const ANIMATIONS: &[AnimDesc] = &[
    AnimDesc {
        class: "DG-S",
        group: 11,
        period_s: 1.0,
        phase: 0.0,
        note: "DG-S nose beacon lens A (authored blink, issue #13 demo)",
    },
    AnimDesc {
        class: "DG-S",
        group: 41,
        period_s: 1.0,
        phase: 0.0,
        note: "DG-S nose beacon lens B, mirrored facet (authored blink)",
    },
];

/// Pure oscillator v0: is descriptor `d`'s group visible at sim time `t`?
/// Square wave, first half of each period ON. `phase` shifts in periods;
/// negative `t` wraps into the same cycle (floored modulo).
pub fn blink_on(d: &AnimDesc, t_s: f64) -> bool {
    let mut x = (t_s / d.period_s + d.phase) % 1.0;
    if x < 0.0 {
        x += 1.0;
    }
    x < 0.5
}

/// Host clock + last-applied state for a descriptor table. `step` takes
/// ONLY the sim dt — there is deliberately no dock-state input anywhere on
/// this type (module docs: the issue #13 invariant).
pub struct AnimHost {
    descs: &'static [AnimDesc],
    t_s: f64,
    /// Last visibility pushed per descriptor (None = never applied).
    applied: Vec<Option<bool>>,
}

impl Default for AnimHost {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimHost {
    /// Host over the shipped [`ANIMATIONS`] table.
    pub fn new() -> Self {
        Self::with_descs(ANIMATIONS)
    }

    /// Host over a caller-supplied table (tests use synthetic descriptors;
    /// `'static` keeps the table const — a leaked Box would be the only
    /// alternative and is not needed anywhere yet).
    pub fn with_descs(descs: &'static [AnimDesc]) -> Self {
        Self {
            descs,
            t_s: 0.0,
            applied: vec![None; descs.len()],
        }
    }

    pub fn descs(&self) -> &'static [AnimDesc] {
        self.descs
    }

    /// Accumulated sim time [s] (pure clock; drives every oscillator).
    pub fn sim_time(&self) -> f64 {
        self.t_s
    }

    /// Advance the animation clock. Docked, undocked, attached, detached —
    /// same call, always. See module docs for why this signature is the
    /// regression gate for the upstream #227 bug class.
    pub fn step(&mut self, dt_s: f64) {
        self.t_s += dt_s;
    }

    /// Desired visibility of descriptor `i` at the current time.
    pub fn desired(&self, i: usize) -> bool {
        blink_on(&self.descs[i], self.t_s)
    }

    /// Push the current cadence through the T46 visibility seam. Only
    /// descriptors whose state FLIPPED since the last call touch the GPU,
    /// and a frame's flips of one class go through ONE batched
    /// `set_groups_visible` (R2-B1: per-group calls built an intermediate
    /// GPU state per beacon, doubling the warp-scaled re-upload cost the
    /// parts cache now elides anyway).
    /// Unknown classes simply stay unanimated (the seam returns false; we
    /// still record intent so the flip detection stays coherent).
    pub fn apply(&mut self, renderer: &Renderer, models: &mut VesselModels) {
        let mut dirty: Vec<(&'static str, Vec<(usize, bool)>)> = Vec::new();
        for i in 0..self.descs.len() {
            let on = self.desired(i);
            if self.applied[i] == Some(on) {
                continue;
            }
            self.applied[i] = Some(on);
            let d = &self.descs[i];
            match dirty
                .iter_mut()
                .find(|(c, _)| c.eq_ignore_ascii_case(d.class))
            {
                Some((_, tg)) => tg.push((d.group, on)),
                None => dirty.push((d.class, vec![(d.group, on)])),
            }
        }
        for (class, tg) in dirty {
            models.set_groups_visible(renderer, class, &tg);
        }
    }

    /// R2-B1: build the two blink part-sets at boot (all animated groups
    /// off, then on) so the first mid-session flip — and every flip after —
    /// is a cache-hit buffer swap. Without this the first upload lands
    /// wherever the first half-period falls in wall time (~1 s hitch).
    pub fn warm(&mut self, renderer: &Renderer, models: &mut VesselModels) {
        let mut classes: Vec<&'static str> = Vec::new();
        for d in self.descs {
            if !classes.iter().any(|c| c.eq_ignore_ascii_case(d.class)) {
                classes.push(d.class);
            }
        }
        for on in [false, true] {
            for &class in &classes {
                let tg: Vec<(usize, bool)> = self
                    .descs
                    .iter()
                    .filter(|d| d.class.eq_ignore_ascii_case(class))
                    .map(|d| (d.group, on))
                    .collect();
                models.set_groups_visible(renderer, class, &tg);
            }
        }
        // Leave the mesh on the real cadence state (the passes above end
        // all-visible; shipped descs are visible at t=0, but honor any
        // non-zero phase by re-running the normal flip path).
        self.applied.iter_mut().for_each(|a| *a = None);
        self.apply(renderer, models);
    }
}
