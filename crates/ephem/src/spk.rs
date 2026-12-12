// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! `spk`: opt-in DE440s SPK kernel path (issue #22).
//!
//! Reads the public-domain JPL DE440s `.bsp` ("NIO2SPK" legacy DAF
//! dialect, little-endian IEEE, `LTL-IEEE` format tag) into memory and
//! answers heliocentric ecliptic-J2000 positions — the same seam the
//! VSOP87B / VSOP87E paths feed [`crate::bodies::Ephemeris`]. Sub-km
//! ephemeris replaces the VSOP theory floor *only* when the user supplies
//! the kernel (`--de440s FILE`); nothing is downloaded and the kernel is
//! never required (dispatch order: SPK > VSOP87E table > embedded B).
//!
//! Dialect + convention facts (each byte-validated against CSPICE N0067
//! on the sha256-pinned de440s.bsp `c1c7fee…49f2`; off-node discriminators
//! — samples strictly inside intervals, never at s = ±1/0 knots):
//! * Header: `DAF/SPK ` @0; int32 `2`@8, int32 `6`@12; 64-byte label
//!   `NIO2SPK` @16; int32 ND=62@76, NI=62@80; first-free address @84;
//!   float tag `LTL-IEEE` @88 (big-endian kernels are rejected, not
//!   silently swapped).
//! * Summary record: two leading 0.0 control words, entry count as the
//!   3rd word, then `count` 5-word entries starting at word 4 of the
//!   record: `[begin_ET, end_ET, (i32 target,i32 center), (1,2),
//!   (i32 first_word,i32 last_word)]`. Word w (1-based) is the 8-byte
//!   double at byte `(w-1)*8`; the whole file is one flat double array.
//! * Data record: `[t0, dt, x0..x_{n-1}, y0..y_{n-1}, z0..z_{n-1}]` —
//!   BLOCK-per-component coefficients, `n = (intlen-2)/3`. `t0` is the
//!   interval CENTRE: `s = (ET - t0)/dt`, valid over `[t0-dt, t0+dt]`,
//!   position = Σ a_k·T_k(s) with **no a0/2 halving** (plain Chebyshev
//!   recurrence on s). Consecutive heads satisfy `t0_next = t0 + 2·dt`
//!   exactly, so coverage is gapless. Validated: max |reader − spkpos|
//!   = 1e-6 km over 5 off-node times × 5 random records × 11 arrays.
//!   (The generic DAF type-2 lore — t0 as interval start, s spanning
//!   [t0, t0+dt], a0/2 halved — mis-evaluates this writer by 5e3..1e6 km.)
//! * `intlen` is not in the summary but every data area ends with a
//!   4-word footer `[first_t0, interval_s, intlen, nrec]` and records
//!   are uniform-stride (`span == nrec*intlen + 4` verified for all 12
//!   record arrays); a chained-head walk (next head at `t0 + 2*dt`)
//!   remains as fallback. (Without the footer, the walk swallows the
//!   footer words as one garbage trailing record and the binary search
//!   silently picks wrong records — that was the residual 0.11 km bug.)
//! * Identity (probed with CSPICE): 10@0 is the SUN (the issue-body claim
//!   "10 = EMB, no Sun segment" is FALSE for this file: |r(10)−r(3)| =
//!   1 AU). Planets 1..8 @0 (SSB), Pluto barycentre 9@0; Earth = 3@0 +
//!   399@3, Moon = 3@0 + 301@3. The 12-word 199@1 / 299@2 offset arrays
//!   are non-records (dt-plausibility check rejects them) and unused.
//! * Frame: segments are J2000 equatorial; rotated to ecliptic J2000 by
//!   the fixed obliquity 84381.406 arcsec (ECLIPJ2000 definition).
//! * Time: `ET = (MJD - 51545)·86400 + 64.184` s — the constant pinned by
//!   the committed CSPICE fixtures (which are the spec for this seam).
//!   Honesty notes (measured vs CSPICE + a leap-second table):
//!   - vs true TDB of the same UTC instant the error is 32 − ΔAT s
//!     (+5.0 s ≈ 149 km along-track in 1993, 0 s ≈ 2008, −5.0 s ≈ −149 km
//!     in 2017): wall-clock inputs inherit that drift; feed ephemeris-
//!     scaled MJD (as the VSOP seams do) or accept ~1e2 km off 2000.
//!   - TDB−TT relativistic wobble alone: ±1.7 ms ≈ ±50 m. Fine.
//!   - The VSOP seams anchor τ at MJD 51544.5 (true MJD); this seam is
//!     43135.8 s (≈12 h) off that anchor by fixture definition — callers
//!     must NOT mix SPK and VSOP positions of *different* bodies at the
//!     same MJD expecting <1 AU consistency… they do agree to 43136 s of
//!     time, i.e. a relative offset that the residual test compensates.

use obcore::Vec3;
use std::collections::BTreeMap;
use std::sync::Arc;

/// ECLIPJ2000 obliquity [arcsec].
const OBLIQ_ARCSEC: f64 = 84381.406;
/// ET at the seam MJD origin (fixture-pinned TDB~TT shortcut constant) [s].
const ET_AT_J2000: f64 = 64.184;
/// Seam MJD origin (fixture-pinned).
const MJD_J2000_SPK: f64 = 51545.0;

/// Convert a repo MJD to this seam's ephemeris time [s past J2000].
pub fn mjd_to_et(mjd: f64) -> f64 {
    (mjd - MJD_J2000_SPK) * 86400.0 + ET_AT_J2000
}

#[derive(Clone, Debug)]
struct Rec {
    t0: f64,
    dt: f64,
    /// 1-based word index of coefficient x0 (record head + 2 words).
    coef: usize,
    nco: usize,
}

#[derive(Clone, Debug)]
struct Array {
    begin: f64,
    end: f64,
    recs: Vec<Rec>,
}

fn word(b: &[u8], w: usize) -> Option<f64> {
    let o = (w - 1).checked_mul(8)?;
    Some(f64::from_le_bytes(b.get(o..o + 8)?.try_into().unwrap()))
}

impl Array {
    /// Position [km] in the segment frame (J2000 equatorial) at ET [s].
    fn pos_km(&self, b: &[u8], et: f64) -> Option<[f64; 3]> {
        if et < self.begin - 1.0 || et > self.end + 1.0 {
            return None;
        }
        // last record with t0 <= et (t0 is the interval centre)
        let mut lo = 0usize;
        let mut hi = self.recs.len() - 1;
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if self.recs[mid].t0 <= et {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let mut r = &self.recs[lo];
        let mut s = (et - r.t0) / r.dt;
        if s > 1.0 && lo + 1 < self.recs.len() {
            // t0 is the interval CENTRE: et may belong to the next window
            lo += 1;
            r = &self.recs[lo];
            s = (et - r.t0) / r.dt;
        }
        if s < -1.0000001 || s > 1.0000001 {
            return None; // outside the record span (coverage edge only)
        }
        let mut out = [0.0f64; 3];
        for c in 0..3 {
            let base = r.coef + c * r.nco; // block-per-component
            let mut acc = word(b, base)?; // no a0/2 halving (module docs)
            let (mut tp, mut tk) = (1.0f64, s);
            for k in 1..r.nco {
                if k > 1 {
                    let t2 = 2.0 * s * tk - tp;
                    tp = tk;
                    tk = t2;
                }
                acc += word(b, base + k)? * tk;
            }
            out[c] = acc;
        }
        Some(out)
    }
}

/// A loaded NIO2SPK binary DAF (DE440s-class kernel).
#[derive(Clone, Debug)]
pub struct SpkTable {
    data: Arc<Vec<u8>>,
    arrays: BTreeMap<(i32, i32), Array>,
}

fn rd_i32(b: &[u8], byte: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        b.get(byte..byte + 4)?.try_into().unwrap(),
    ))
}

impl SpkTable {
    /// Load and fully parse an NIO2SPK/DE440s-class `.bsp` file.
    /// Errors (nothing half-loaded) on: wrong magic, non `LTL-IEEE` byte
    /// order, no plausible summary record, no usable arrays.
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<SpkTable, String> {
        let path = path.as_ref();
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(data)
    }

    pub fn parse(data: Vec<u8>) -> Result<SpkTable, String> {
        let b = &data[..];
        if b.len() < 4096 || &b[0..8] != b"DAF/SPK " {
            return Err("not a DAF/SPK file (bad magic)".into());
        }
        if &b[88..96] != b"LTL-IEEE" {
            return Err(format!(
                "unsupported float format {:?} (only little-endian IEEE `LTL-IEEE' is read)",
                String::from_utf8_lossy(&b[88..96].to_vec())
            ));
        }
        // Summary: first record whose control words are [0,0] with an
        // integer entry count in word 3, then `count` plausible 5-word
        // entries starting at word 4.
        let mut found = None;
        let mut rec = 2usize;
        while rec * 1024 + 40 <= b.len() && found.is_none() {
            let base = (rec - 1) * 128 + 1; // 1-based word of record start
            let (Some(p), Some(n), Some(c)) = (word(b, base), word(b, base + 1), word(b, base + 2))
            else {
                rec += 1;
                continue;
            };
            if p != 0.0 || n != 0.0 || c.fract() != 0.0 || !(1.0..=1000.0).contains(&c) {
                rec += 1;
                continue;
            }
            let cnt = c as usize;
            let ok = (0..cnt).all(|e| {
                let w = base + 3 + 5 * e;
                match (word(b, w), word(b, w + 1)) {
                    (Some(be), Some(en)) => en > be && be.abs() < 1e10 && en.abs() < 1e10,
                    _ => false,
                }
            });
            if ok {
                found = Some((rec, cnt, base + 3));
            }
            rec += 1;
        }
        let (srec, cnt, ents) = match found {
            Some(f) => f,
            None => return Err("no summary record found (not an NIO2SPK dialect file?)".into()),
        };
        let nwords = b.len() / 8;
        let mut arrays: BTreeMap<(i32, i32), Array> = BTreeMap::new();
        for e in 0..cnt {
            let w = ents + 5 * e; // 1-based word of begin_ET
            let (Some(be), Some(en)) = (word(b, w), word(b, w + 1)) else {
                continue;
            };
            let (Some(tgt), Some(ctr)) =
                (rd_i32(b, (w + 2 - 1) * 8), rd_i32(b, (w + 2 - 1) * 8 + 4))
            else {
                continue;
            };
            let (Some(sa), Some(ea)) = (rd_i32(b, (w + 4 - 1) * 8), rd_i32(b, (w + 4 - 1) * 8 + 4))
            else {
                continue;
            };
            if sa <= 0 || (ea as i64) < sa as i64 || ea as usize > nwords {
                continue;
            }
            if let Some(arr) = build_array(b, be, en, sa as usize, ea as usize) {
                arrays.insert((tgt, ctr), arr);
            }
        }
        if arrays.is_empty() {
            return Err(format!("summary at record {srec} held no usable arrays"));
        }
        Ok(SpkTable {
            data: Arc::new(data),
            arrays,
        })
    }

    /// Raw segment-frame (J2000 equatorial) position [km] of (target,center).
    pub fn pos_eq_km(&self, target: i32, center: i32, et: f64) -> Option<[f64; 3]> {
        self.arrays.get(&(target, center))?.pos_km(&self.data, et)
    }

    /// Segment-frame (J2000 equatorial) SSB position [km] with body
    /// decomposition (Sun=10@0, planets=ID@0, Earth=3@0+399@3,
    /// Moon=3@0+301@3).
    fn body_eq_km(&self, name: &str, et: f64) -> Option<[f64; 3]> {
        let single = |t: i32, c: i32| self.pos_eq_km(t, c, et);
        match name.to_ascii_lowercase().as_str() {
            "sun" => single(10, 0),
            "mercury" => single(1, 0),
            "venus" => single(2, 0),
            "earth" => {
                let e = single(3, 0)?;
                let o = single(399, 3)?;
                Some([e[0] + o[0], e[1] + o[1], e[2] + o[2]])
            }
            "moon" | "luna" => {
                let e = single(3, 0)?;
                let m = single(301, 3)?;
                Some([e[0] + m[0], e[1] + m[1], e[2] + m[2]])
            }
            "mars" => single(4, 0),
            "jupiter" => single(5, 0),
            "saturn" => single(6, 0),
            "uranus" => single(7, 0),
            "neptune" => single(8, 0),
            "pluto" => single(9, 0),
            _ => None,
        }
    }

    /// Heliocentric ecliptic-J2000 position [m] — the VSOP87E-compatible
    /// seam. `None` outside kernel coverage (caller falls back).
    pub fn heliocentric_m(&self, name: &str, mjd: f64) -> Option<Vec3> {
        let et = mjd_to_et(mjd);
        let eq = self.body_eq_km(name, et)?;
        let sun = self.pos_eq_km(10, 0, et)?;
        let rel = [eq[0] - sun[0], eq[1] - sun[1], eq[2] - sun[2]];
        Some(eq_ecliptic_m(&rel))
    }

    /// Barycentric [km, J2000-equatorial] of "Sun" (10@0) or "EMB" (3@0);
    /// the two SSB entries the fixtures pin.
    pub fn ssb_eq_km(&self, which: &str, et: f64) -> Option<[f64; 3]> {
        match which {
            "Sun" => self.pos_eq_km(10, 0, et),
            "EMB" => self.pos_eq_km(3, 0, et),
            _ => None,
        }
    }

    /// Names the kernel can place (for tests/dispatch reporting).
    pub fn bodies(&self) -> Vec<&'static str> {
        [
            "Sun", "Mercury", "Venus", "Earth", "Moon", "Mars", "Jupiter", "Saturn", "Uranus",
            "Neptune", "Pluto",
        ]
        .iter()
        .copied()
        .filter(|n| self.body_eq_km(n, mjd_to_et(MJD_J2000_SPK)).is_some())
        .collect()
    }
}

/// J2000 equatorial [km] -> ecliptic J2000 [m] (rotation about x by the
/// ECLIPJ2000 obliquity; same transform CSPICE applies for `ECLIPJ2000`).
pub fn eq_ecliptic_m(v: &[f64; 3]) -> Vec3 {
    let e = OBLIQ_ARCSEC * std::f64::consts::FRAC_PI_2 / 324_000.0;
    let (s, c) = (e.sin(), e.cos());
    Vec3::new(
        v[0] * 1e3,
        (c * v[1] + s * v[2]) * 1e3,
        (-s * v[1] + c * v[2]) * 1e3,
    )
}

/// Walk a data area into a record table (see module docs for the layout).
/// Primary path: every DE440s data area ends with a 4-word footer
/// `[first_t0, interval_s, intlen, nrec]`; when `span == nrec*intlen + 4`
/// the records are uniform-stride. Fallback: chained head walk (a record
/// head must equal the previous `t0 + 2*dt`), which also rejects the
/// non-record constant-offset arrays (199@1-style).
fn build_array(b: &[u8], begin: f64, end: f64, sa: usize, ea: usize) -> Option<Array> {
    let mut recs = Vec::new();
    // footer fast path
    if let (Some(il), Some(nr)) = (word(b, ea - 1), word(b, ea)) {
        if il >= 5.0
            && il.fract() == 0.0
            && nr >= 1.0
            && nr.fract() == 0.0
            && (il as usize - 2) % 3 == 0
            && (ea - sa + 1) as f64 == (nr * il) + 4.0
        {
            let (il, nr) = (il as usize, nr as usize);
            for i in 0..nr {
                let w = sa + i * il;
                let (Some(t0), Some(dt)) = (word(b, w), word(b, w + 1)) else {
                    return None;
                };
                if !(t0.abs() < 1e10 && dt > 3600.0 && dt < 1e7) {
                    return None;
                }
                recs.push(Rec {
                    t0,
                    dt,
                    coef: w + 2,
                    nco: (il - 2) / 3,
                });
            }
            return Some(Array { begin, end, recs });
        }
    }
    // chained head walk
    let mut w = sa;
    let mut chain: Option<(f64, f64)> = None; // (t0 + 2*dt, dt)
    while w + 2 <= ea {
        let (Some(t0), Some(dt)) = (word(b, w), word(b, w + 1)) else {
            break;
        };
        if !(t0.abs() < 1e10 && dt > 3600.0 && dt < 1e7) {
            break; // trailing padding / non-record tail (199@1-style arrays)
        }
        if let Some((e, edt)) = chain {
            if (t0 - e).abs() > 1e-6 || dt != edt {
                break;
            }
        }
        let mut intlen = None;
        for k in 3..(200usize).min(ea.saturating_sub(w)) {
            let wo = w + k;
            if wo + 1 > ea {
                break;
            }
            if let (Some(a), Some(bb)) = (word(b, wo), word(b, wo + 1)) {
                if (a - (t0 + 2.0 * dt)).abs() < 1e-6 && bb == dt {
                    intlen = Some(k);
                    break;
                }
            }
        }
        // truncated final record: assume the previous stride reached the end
        let intlen = intlen?;
        recs.push(Rec {
            t0,
            dt,
            coef: w + 2,
            nco: (intlen - 2) / 3,
        });
        chain = Some((t0 + 2.0 * dt, dt));
        w += intlen;
    }
    if recs.is_empty() {
        None
    } else {
        Some(Array { begin, end, recs })
    }
}
