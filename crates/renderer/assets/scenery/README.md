# Vendored upstream KSC scenery meshes

Byte-identical copies (`cmp` verified against a full Orbiter 2024 install
tree) from the Orbiter Space Flight Simulator reference tree
(https://github.com/orbitersim/orbiter), Copyright (c) Orbiter team, MIT
License. All files live at `Meshes/<name>.msh` upstream (the top-level
scenery mesh dir shipped with the 2024 pack). They are embedded into the
renderer via `include_bytes!` (see `crates/renderer/src/scenery.rs`) because
CI has no copy of the reference tree and the 2024 `Config/Base.cfg` is a stub
with zero `BEGIN_BASE` entries — no upstream placement data exists, so
placements are authored from published NASA KSC coordinates (citations in
`scenery.rs`).

| file | depicts | confidence |
|------|---------|------------|
| KLC39B.msh | LC-39B pad structure (22 groups, 122 m tall pad tower/pedestal) | medium |
| KLC39Bground.msh | LC-39B pad ground apron | medium |
| KSC_1.msh | tall ~127 m structure complex 2.2–4.3 km out in the shared local frame (crawlerway-side terrain/structures; identity not documented upstream) | low |
| KSC_2.msh | flat apron strip at ~5.5 m elevation, same local frame as KSC_1 | low |
| KSC_3.msh | origin-centred 97 m tower (FSS-like service structure for the 39A pad) | medium |
| KSC_4.msh | origin-centred low pad deck/apron (top at 14.8 m — MLP-pedestal-like) | medium |
| KSC_5.msh | flat apron strip at ~5.6 m elevation, same local frame | low |
| KSC_7.msh | slender 59 x 38 m tower, 114 m tall, ~2.3 km out in the shared frame | low |
| KSC_8.msh | 0.4 m quad at (1611, 127, 3792) — tip marker coincident with KSC_1's top corner | low |
| KSC_9.msh | 100 m wide, 5500 m long strip — matches the ~5.2 km VAB↔39A crawlerway distance | medium |
| KSC_10.msh | 2 km x 2 km perimeter outline, line-only (no triangles) — base boundary marker | low |
| Vab.msh | Vehicle Assembly Building silhouette (171.8 m tall vs. real 160 m; 142 groups) | high |
| Tarmac2.msh | 425 x 165 m flat tarmac apron at y=0 | medium |
| Cyl.msh | generic unit cylinder (origin `Meshes/Cyl.msh`); reused here as a scaled flame-duct stand-in — the scaling/role is ours, not upstream's | n/a (generic) |
| docking.msh | generic ring structure offset 10 m along +z from origin (upstream docking-target mesh); placed as a pad service-structure stand-in — identity upstream is a docking mesh, the pad role is ours | low |
| Carina_cradle.msh | launch cradle from the upstream Carina example vessel (`Meshes/Carina_cradle.msh`); placed on the 39A pad as pad cradle geometry | medium |

`Taxiway1.msh` is deliberately NOT vendored: line 2 of the upstream file is
`GROUPS1` (missing space), which the MSHX1 grammar and this repo's `msh`
parser both reject — a byte-identical copy could never load.

The AGPL applies to this repository's own source; these assets retain their
upstream MIT terms.
