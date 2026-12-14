# orbiter-rs — Windows + SSV bundle

Double-click `run-orbiter.bat`. It starts the engine in the
"STS-61G / Atlantis in orbit" scenario with the bundled SSV addon.

- Any other scenario: `run-orbiter.bat "Scenarios\...\something.scn"`
  (paths under `Scenarios\Space Shuttle Vessel\...`).
- Window size: append `--width 1920 --height 1080`.
- SSV needs the DLL at `Addon\ext\SSV_Atlantis.dll` and the meshes at
  `SSV\Meshes` — the .bat wires those up via `ORBITER_MESH_ROOT` /
  `ORBITER_ADDON_DIR`; if you launch `orbiter-app.exe` directly from
  another directory, set them yourself.
- Needs a Vulkan 1.2+ or DirectX-12 GPU (wgpu picks the backend). No
  Visual C++ redistributable required.

Licensing is in `THIRD_PARTY.md` / `licenses/`. SSV is GPL-2.0 upstream
software (GLS-SSV/SSV); the engine is AGPL-3.0.
