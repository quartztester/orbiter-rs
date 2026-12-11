# ephem

Self-contained ephemeris crate: embedded VSOP87B planetary series
(`src/vsop87_data.rs`, ~35k terms from the Orbiter reference tree),
ELP2000-82 lunar series (`src/luna_data.rs`), the `Ephemeris` facade
(`src/bodies.rs`) and the sphere geodetic frame helper (`src/ground.rs`).

## VSOP87E planet data (user-supplied — T34)

The embedded VSOP87B tables put the Uranus/Neptune residuals against JPL
DE441 at the VSOP87**B** theory floor (parity gates: Uranus 2.4e4 km,
Neptune 4.6e4 km — see `tests/parity.rs`). The deeper IMCCE VSOP87**E**
tables (satellite-aware, ~1e-8 amplitude truncation) are expected to
improve the U/N residual toward ~1e2–1e3 km per IMCCE theory class —
**UNVERIFIED-PENDING-DATA**: no VSOP87E files were available on the
machine where this feature was written, so the improvement claim above
is a theory-class expectation, not a measured number. Run
`tests/parity.rs`-style comparisons against your own download to verify.

### License / provenance — read before downloading

The VSOP87E coefficient files are distributed by IMCCE/Paris Observatory
under CEA/IMCCE terms that restrict commercial exploitation
(`ftp.imcce.fr/pub/ephem/planets/vsop87/`, see the `readme.ps/pdf` in the
archive). **This repository ships no VSOP87E data and never will** — the
AGPL code here only *reads* files you download yourself. Downloading the
archive means **you** accept the IMCCE terms; keep the data outside the
repo tree.

### Download

```sh
curl -O https://ftp.imcce.fr/pub/ephem/planets/vsop87/vsop87e_big.tgz
tar xzf vsop87e_big.tgz -C ~/vsop87e   # pick your own directory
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

The loader (format rules in `src/vsop87e.rs` docs): reads `<body>_<l|b|r>`
series files (`m3`, `v4`, `e2`, `mar`, `jup`, `sat`, `ura`, `nep` or full
names), accepts 4- or 7-column records (7-column `LAMBDA/P/Q` must be
zero — satellite series are rejected), requires a `VSOP87x` theory tag in
the `#` header, and **rejects `VSOP87D`** (different equinox frame, the
D-rotation polynomials are not implemented). All eight planets with all
three variables must be present, so a table can never silently mix E and
B frames.

### Optional: embed instead of runtime-load

`python3 crates/ephem/scripts/gen_vsop87e_data.py ~/vsop87e --out ../vsop87e_data.rs`
writes a standalone Rust data module (same layout as `src/vsop87_data.rs`)
**outside** the repo — the script refuses to write inside `crates/`. Wire
it into a private fork yourself if you want compiled-in E tables; never
commit generated data here.
