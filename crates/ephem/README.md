# ephem

Self-contained ephemeris crate: embedded VSOP87B planetary series
(`src/vsop87_data.rs`, ~35k terms from the Orbiter reference tree),
ELP2000-82 lunar series (`src/luna_data.rs`), the `Ephemeris` facade
(`src/bodies.rs`) and the sphere geodetic frame helper (`src/ground.rs`).

## VSOP87E planet data (user-supplied — T34/T35)

The embedded VSOP87B tables put the Uranus/Neptune residuals against JPL
DE441 at ~2.0e4 / 3.8e4 km (parity gates: Uranus 2.4e4 km, Neptune
4.6e4 km — see `tests/parity.rs`). The IMCCE VSOP87**E** files (E5
revision) can be loaded at runtime as an alternative planet source.

**Measured (2026-12-11, real IMCCE E5 files vs DE441, same 25-epoch grid
as `tests/parity.rs`, max position residual per body):**

| body    | B path [km] | E path [km] | gate [km] |
|---------|-------------|-------------|-----------|
| Mercury | 4036.4      | 4036.5      | 4800      |
| Venus   | 2378.7      | 2378.5      | 2900      |
| Earth   | 2041.7      | 2040.6      | 2500      |
| Mars    | 1462.2      | 1462.4      | 1800      |
| Jupiter | 495.6       | 500.0       | 600       |
| Saturn  | 2199.8      | 2198.6      | 2700      |
| Uranus  | 20303.6     | 20363.4     | 24000     |
| Neptune | 38172.3     | 38244.2     | 46000     |

The two paths agree with each other to well under 1 % and share the same
DE441 residual: the E5 revision changes the truncation/term set, not the
underlying fit — VSOP87's integration constants were determined against
the 1977 DE200 integration (archive README), whose outer-planet
positions sit ~0.5–1″ from DE441, which is exactly this floor. So the E
loader is a data-depth option, **not** a measured accuracy upgrade over
the full VSOP87B table. Re-measure with `tests/vsop87e.rs` (below) after
any change.

### License / provenance — read before downloading

The VSOP87E coefficient files are distributed by IMCCE/Paris Observatory
under CEA/IMCCE terms that restrict commercial exploitation
(`ftp.imcce.fr/pub/ephem/planets/vsop87/`, see the `readme.ps/pdf` in the
archive). **This repository ships no VSOP87E data and never will** — the
AGPL code here only *reads* files you download yourself. Downloading the
archive means **you** accept the IMCCE terms; keep the data outside the
repo tree.

### Download (one file per body, E5 revision)

```sh
mkdir -p ~/vsop87e && cd ~/vsop87e
for b in mer ven ear mar jup sat ura nep sun; do
  curl -O https://ftp.imcce.fr/pub/ephem/planets/vsop87/VSOP87E.$b
done
```

### Point the app at it (runtime; nothing is vendored, nothing compiled)

```sh
orbiter-cli render-scene 2016-04-14T16:00Z --all --out out.png --vsop87e ~/vsop87e
orbiter-cli render  <file.scn> --out out.png --vsop87e ~/vsop87e
orbiter-cli simulate <file.scn>          --vsop87e ~/vsop87e
```

`--vsop87e DIR` is opt-in on all three commands; the default stays the
embedded VSOP87B tables. From Rust:

```rust
let table = ephem::vsop87e::load_vsop87e_dir(dir)?;   // std fs only
let eph = ephem::Ephemeris::new().with_vsop87e(table);
```

The loader (format rules in `src/vsop87e.rs` docs): reads the real IMCCE
files `VSOP87E.mer|ven|ear|mar|jup|sat|ura|nep|sun` (one file per body,
18 header+term series blocks each: X/Y/Z × T**0..5). Term records carry
THIRTEEN frequency integers in the E5 revision (the original 1996 files
have twelve); the loader accepts both and rejects anything else with a
precise `file:line` error — note the fixed-width frequency columns can
touch (`7-15` = two integers), so column counting is by digit runs. Each
term is `T^alpha * A * cos(B + C*T)`, `T` = thousands of Julian years
from J2000 (numerically the repo's `tau`); only `A, B, C` are read.
Theory tags `E`/`E5` are accepted; **`VSOP87D` is rejected** (spherical
variables of date: wrong variables AND wrong frame), as are all other
tags. VSOP87**E is barycentric**, while every other position source in
this repo is heliocentric in the same dynamical equinox + ecliptic J2000
frame, so the loader REQUIRES `VSOP87E.sun` and returns
planet − Sun per body (frame sanity: |r_sun| ≤ 0.0092 AU on the parity
grid, asserted in tests).

### Re-measure against DE441 with your download

```sh
VSOP87E_DIR=~/vsop87e cargo test -p ephem --test vsop87e -- --nocapture
```

Without `VSOP87E_DIR` the real-data test skips cleanly (the format tests
run on synthetic E5 files).
