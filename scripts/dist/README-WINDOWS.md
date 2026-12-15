# orbiter-rs — Windows + SSV bundle

Double-click `orbiter-app.exe`. That's it: the game starts in the
"STS-61G / Atlantis in orbit" scenario with the bundled SSV addon.
Windows will ask for permission once per launch (the app requests
admin so it can write next to itself); say Yes.

In game, press **Esc** for the Menu: pick any mission, change
settings (UI scale, resolution, fullscreen), see installed modules.
Ctrl + mouse wheel resizes the UI and the setting is remembered.
Press **O** for the time panel: warp presets (0.1x to 10000x), pause,
and reverse, with MJD and mission elapsed time readouts.

- Other scenarios: `orbiter-app.exe "Scenarios\...\something.scn"` or
  just pick them in the Menu -> Missions tab. Drop new `.scn` files
  anywhere under `Scenarios\` and they show up there.
- Window size: append `--width 1920 --height 1080`.
- Needs a Vulkan 1.2+ or DirectX-12 GPU (wgpu picks the backend). No
  Visual C++ redistributable required.

Licensing is in `THIRD_PARTY.md` / `licenses/`. SSV is GPL-2.0 upstream
software (GLS-SSV/SSV); the engine is AGPL-3.0.
