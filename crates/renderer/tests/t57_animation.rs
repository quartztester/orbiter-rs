// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T57 (issue #13): native animation descriptor — pure oscillator math and
//! the shipped-table pins. No GPU needed (the app-level docked-parity test
//! is `crates/app/tests/t57_docked_animation.rs`).

use renderer::animation::{blink_on, AnimDesc, AnimHost, ANIMATIONS};

const D: &AnimDesc = &AnimDesc {
    class: "Test",
    group: 0,
    period_s: 1.0,
    phase: 0.0,
    note: "unit",
};

#[test]
fn blink_is_square_wave_first_half_on() {
    assert!(blink_on(D, 0.0)); // t = 0 default-visible (golden invariant)
    assert!(blink_on(D, 0.4999));
    assert!(!blink_on(D, 0.5)); // exact half flips deterministically
    assert!(!blink_on(D, 0.75));
    assert!(blink_on(D, 1.0)); // periodic
    assert!(blink_on(D, 2.4)); // 0.4 mod 1 -> on
    assert!(!blink_on(D, 2.6));
}

#[test]
fn phase_shifts_in_periods_and_negative_time_wraps() {
    let p = AnimDesc {
        class: "Test",
        group: 0,
        period_s: 1.0,
        phase: 0.5,
        note: "unit",
    };
    assert!(!blink_on(&p, 0.0)); // phase 0.5 inverts the wave
    assert!(blink_on(&p, 0.5));
    // floored modulo: t = -0.25 sits in the OFF half of the previous
    // cycle [-0.5, 0); -0.75 sits in the ON half [-1.0, -0.5).
    assert!(!blink_on(D, -0.25));
    assert!(blink_on(D, -0.75));
}

#[test]
fn shipped_descriptors_are_visible_at_t0() {
    // Golden safety: every shipped entry must be ON at t = 0 so the
    // first-applied state equals the mesh default (visible) — `--shot`
    // never steps, so goldens stay bit-identical (animation.rs docs).
    for d in ANIMATIONS {
        assert!(
            blink_on(d, 0.0),
            "{} hidden at t=0 would shift goldens",
            d.note
        );
        assert_eq!(d.phase, 0.0);
    }
}

#[test]
fn host_state_is_a_function_of_accumulated_time_only() {
    // host_state_is_a_function_of_accumulated_time_only:
    // Two hosts stepped with different frame subdivisions (what a docked
    // child vs an independent vessel would experience) agree at every
    // shared time — a future gate that ticks only undocked vessels would
    // desync the pair by construction. Period 1.3 s keeps the 0.1/0.05
    // sample grids off the flip discontinuities, where float accumulation
    // noise (0.1*5 = 0.5000000000000001) could flip a boundary sample —
    // away from discontinuities the comparison is exact.
    const PARITY: &[AnimDesc] = &[AnimDesc {
        class: "Parity",
        group: 0,
        period_s: 1.3,
        phase: 0.0,
        note: "subdivision parity",
    }];
    let mut a = AnimHost::with_descs(PARITY);
    let mut b = AnimHost::with_descs(PARITY);
    let mut seq_a = Vec::new();
    let mut seq_b = Vec::new();
    for _ in 0..20 {
        a.step(0.1);
        seq_a.push((
            a.sim_time(),
            (0..a.descs().len())
                .map(|i| a.desired(i))
                .collect::<Vec<_>>(),
        ));
    }
    for k in 0..40 {
        b.step(0.05);
        if k % 2 == 1 {
            seq_b.push((
                b.sim_time(),
                (0..b.descs().len())
                    .map(|i| b.desired(i))
                    .collect::<Vec<_>>(),
            ));
        }
    }
    assert_eq!(seq_a.len(), seq_b.len());
    for ((ta, sa), (tb, sb)) in seq_a.iter().zip(&seq_b) {
        assert!((ta - tb).abs() < 1e-12);
        assert_eq!(sa, sb, "cadence diverged at t={ta} across dt subdivisions");
    }
}

#[test]
fn dg_s_table_entries_point_at_nose_lens_facets() {
    // The hardcoded group indices must keep addressing the small nose-tip
    // lens facets of the vendored scramjet mesh (z ~ 9.85 m, 9 verts,
    // |x| <= 0.41). If a re-vendored mesh reorders groups this fails loudly
    // instead of blinking an arbitrary fuselage panel.
    let m = renderer::procedural::mesh_for_class("DG-S").expect("DG-S registered");
    assert_eq!(m.groups.len(), 122, "vendored deltaglider.msh group count");
    let entries: Vec<_> = ANIMATIONS.iter().filter(|d| d.class == "DG-S").collect();
    assert_eq!(entries.len(), 2);
    for d in entries {
        let g = &m.groups[d.group];
        assert!(!g.vertices.is_empty(), "{}: empty group", d.note);
        assert!(g.vertices.len() <= 16, "{}: not a small facet", d.note);
        let zc = g.vertices.iter().map(|v| v.pos.z).sum::<f64>() / g.vertices.len() as f64;
        let xc = g.vertices.iter().map(|v| v.pos.x).sum::<f64>() / g.vertices.len() as f64;
        assert!(zc > 9.0, "{}: centroid z {zc} is not nose-tip", d.note);
        assert!(
            xc.abs() <= 0.5,
            "{}: centroid x {xc} is not near centerline",
            d.note
        );
    }
}
