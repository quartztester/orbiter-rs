# Vendored / shim header provenance (T62, issue #24)

## License finding (verified 2026-12-12, task T62)

The upstream Orbiter 2024 reference tree (`/root/workspace/orbiter-ref`,
GitHub `orbiter/orbiter` 2024 edition) is **MIT-licensed**. Verbatim from
its `LICENSE` file:

> MIT License
>
> Copyright (c) 2000-2026 Martin Schweiger
>
> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

Individual upstream SDK headers carry the matching two-line notice, verbatim
from `Orbitersdk/include/Orbitersdk.h`:

> // Copyright (c) Martin Schweiger
> // Licensed under the MIT License

## What is in `include/` and where it came from

The 2024 headers target the modern C++17 `OrbiterAPI` struct-of-function-
pointers API and **do not compile 2010-era addon sources verbatim** (2010-era
code — SSV included — calls free `oapiXxx` functions). They are also huge
(`OrbiterAPI.h` 7 723 lines, `VesselAPI.h` 6 537 lines) and reference
Windows/D3D types on parts of the surface. The shim therefore re-declares a
minimal, name-compatible subset — **no upstream file is copied verbatim**;
each shim header models itself on the named upstream file, and MIT permits
this derivative use. Method NAMES and parameter shapes follow upstream so
2010-era addon sources compile unchanged.

| shim file            | modelled on (upstream)                                  | relationship |
|----------------------|---------------------------------------------------------|--------------|
| `Vector.h`           | classic SDK `Vector.h` (`VECTOR3`/`MATRIX3` POD unions, `_V/_ADD/_DOTP` inline helpers) | subset re-declaration |
| `Mesh.h`             | `Mesh.h` `DeclMESH`                                      | opaque stub (v0) |
| `Vessel.h`           | `VesselAPI.h` class `VESSEL4` (line 6403)                | subset re-declaration; vtable layout is OURS (source-recompilation model, no MSVC-ABI constraint) |
| `Orbitersdk.h`       | `Orbitersdk.h` aggregator                                | compat aggregator (2010 free-function OAPI layer) |
| `DrawAPI.h`          | `DrawAPI.h` 2024 edition (`oapi::Sketchpad/Pen/Brush/Font`, `IVECTOR2`)  | subset re-declaration (T68); no-op members — shim has no 2-D renderer; upstream file NOT copied (its 2024 body drags full `Orbitersdk.h` + D3D9) |
| `XRSound.h`          | `Sound/XRSound/src/XRSound.h` in the MIT reference tree (XRSound 2.0 public API, Copyright (c) 2018-2026 Douglas Beachy, MIT) | vendored verbatim EXCEPT the `class VESSEL;` fwd decl replaced by `#include "Vessel.h"` (classic shim typedefs `VESSEL`; a fwd decl collides in either include order) (T69); SSV `SSVSound.h` includes `<XRSound.h>` — real header, not re-declared, API matches SSV usage (`PlaybackType`, `CreateInstance`, `LoadWav/PlayWav/StopWav`) |
| `orbitersdk_shim_abi.h` | — (ours) — host handshake / host function table       | original, AGPL-3.0-or-later |

The SSV addon tree (`/root/workspace/SSV`, GPL-2.0) vendors no SDK headers;
it compiles against these. Addon sources under `/Addon` are original to this
repo (AGPL-3.0-or-later).

## License of this shim

The shim headers and `src/shim.cpp` in this crate are
**AGPL-3.0-or-later** (repo license), as MIT-derived interface
declarations; the MIT notice above is reproduced per its terms. Addons
compiled against the shim remain under their own licenses (the shim emits no
code into the addon binary; it is a shared-source interface + a separately
linked translation unit).
