# Vendored upstream vessel meshes

Byte-identical copies (md5 verified) from the Orbiter Space Flight Simulator
reference tree (https://github.com/orbitersim/orbiter), Copyright (c) Orbiter
team, MIT License. They are embedded into the renderer via `include_bytes!`
(see `crates/renderer/src/procedural.rs`) because these vessel classes load
their meshes from *code* (`AddMesh(oapiLoadMeshGlobal(...))`) with no
`Meshname` in their class `.cfg`, and CI has no copy of the reference tree.

| file               | upstream source                                   | cited at |
|--------------------|---------------------------------------------------|----------|
| deltaglider_ns.msh | Src/Vessel/DeltaGlider/Meshes/deltaglider_ns.msh  | DeltaGlider.cpp:1219 |
| deltaglider.msh    | Src/Vessel/DeltaGlider/Meshes/deltaglider.msh     | DeltaGlider.cpp:1219 (scramjet branch) |
| ShuttleA.msh       | Src/Vessel/ShuttleA/Meshes/ShuttleA.msh           | ShuttleA.cpp:1231 |
| ShuttleA_pl.msh    | Src/Vessel/ShuttleA/ShuttleA_PL/Meshes/ShuttleA_pl.msh | ShuttleA_pl.cpp:221 |
| Atlantis_tank.msh  | Src/Vessel/Atlantis/Atlantis_Tank/Meshes/Atlantis_tank.msh | Atlantis_Tank.cpp:48 |
| Atlantis_SRB.msh   | Src/Vessel/Atlantis/Atlantis_SRB/Meshes/Atlantis_SRB.msh | Atlantis_SRB.cpp:48 |
| SolarSail.msh      | Src/Vessel/Solarsail/Meshes/SolarSail.msh         | Solarsail.cpp:66 |

The AGPL applies to this repository's own source; these assets retain their
upstream MIT terms.
