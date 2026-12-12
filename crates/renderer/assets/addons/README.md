# Vendored addon meshes (T66, issue #24 milestone 4)

Byte-identical copies of mesh (and the mesh-referenced texture) files from
MIT-licensed third-party addons, vendored under the same discipline as
`../vessels/` (T25/T40): the running addon `.so` calls
`AddMesh("HR1")` / `AddMesh("Luna3")`; the host resolves that mesh key to
the file here (see `src/addon_meshes.rs`). Provenance (sha256, source repo
+ commit):

## HR1 (MIT, Matías Saibene)
Source: https://github.com/MatiasSaibene/HR1_orbiter_addon @ 547682acae28b11d6687cd067a3320c6fdaae223 (`LICENSE` copied to `HR1/LICENSE`)

| file | sha256 |
|------|--------|
| `HR1/HR1.msh` | `6c48223b6230563de09a4bc12684904f3f84397077267e69df25d1fb14546ff6` (source `Mesh/HR1.msh`) |
| `HR1/Textures/Lower_fuselage.dds` | `4991dd555be79f752382e3170b0f90d5b6a9547e036408193dfc3fa14d5d7c57` (source `Textures/Lower_fuselage.dds`) |
| `HR1/Textures/Upper_fuselage.dds` | `d933325e424a912ec98b0723a628ebe899937b6867185feba6b715edcb8277b2` (source `Textures/Upper_fuselage.dds`) |
| `HR1/Textures/Wheels.dds` | `c7cdf859651ab6686f6ca90638fcc1c5d4778102e5106b24bf4647aafb4cb505` (source `Textures/Wheels.dds`) |

Only the three `.dds` named in `HR1.msh`'s TEXTURES table are vendored; the
rest of the addon texture tree (cockpit/MFD/panel textures for the VC and
the 2D panel, plus `_norm` normal maps the parser does not consume) is
interior/panel geometry the exterior render path never draws. `HR1_VC.msh`
is likewise not vendored (interior VC mesh; upstream loads it only as the
virtual cockpit).

## Luna3 (MIT, Matías Saibene)
Source: https://github.com/MatiasSaibene/Luna3_orbiter_addon @ 7fd71ce9b3d7c6be26ac19d9dec6a40cfe6de1b7 (`LICENSE` copied to `Luna3/LICENSE`)

| file | sha256 |
|------|--------|
| `Luna3/Luna3.msh` | `ee442856b74b7c8c881666aedc32312dbdb7f594ba2180788e48adc7ba222017` (source `Luna3.msh`) |

`Luna3.msh`'s TEXTURES table names `Luna3\Chrome_texture.dds`,
`Luna3\PanelesSolares{,2,3}.dds` — those `.dds` files DO NOT EXIST in the
addon repo (upstream ships only the SVG sources in `Textures/`), so no
texture bytes can be vendored for Luna3; its groups render with the
in-mesh material tints (the established no-texture-path behaviour, same as
DG without an asset root). Gap reported upstream-side here rather than
inventing stand-in textures.
