# Vendored Orbiter 2024 SDK headers

Verbatim copies of `Orbitersdk/include/*.h` from the upstream Orbiter 2024
source tree (`/root/workspace/orbiter-ref`, upstream commit
`10e30674a3999eea2a6862954f7df0d75349fdc1`). Upstream licence: MIT
(Martin Schweiger). Files: `Orbitersdk.h`, `OrbiterAPI.h`, `VesselAPI.h`,
`MFDAPI.h`, `ModuleAPI.h`, `DrawAPI.h`, `CelBodyAPI.h`, `CelSphereAPI.h`,
`CamAPI.h`, `GraphicsAPI.h`, `DlgCtrl.h`.

Deliberate omissions / fallbacks (2024 builds compile with
`-I include2024 -I ../include`, so these resolve to the classic vendored
surface — which is header-only and untouched by this directory):

* `<windows.h>` → classic `include/windows.h` stand-in (Win32 typedef
  subset). Gaps are patched in `../include/orbitersdk2024_compat.h`, never
  by editing the classic file.
* `<lua/lua.h>` → classic `include/lua/`.
* imgui/IconsFontAwesome6 headers are NOT vendored (no imgui-based addon
  is built here).

`orbitersdk2024_compat.h` (force-included with `-include`) provides the
`__declspec` neutralisation and the small Win32 typedef gaps the 2024
headers need. The CLASSIC surface in `../include/` is byte-identical to
its pre-#28 state — this directory and the compat header are purely
additive.
