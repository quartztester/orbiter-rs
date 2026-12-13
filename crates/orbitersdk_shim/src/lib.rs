// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T62 — Orbitersdk shim (issue #24): C++ addons work by SOURCE-LEVEL
//! RECOMPILATION against the vendored headers in `include/`, not DLL
//! emulation. Because addons recompile as native `.so`, there is no
//! MSVC-ABI constraint: the vtable layout is whatever our headers say; the
//! only contract is source compatibility + this crate's own C ABI
//! (`include/orbitersdk_shim_abi.h`, magic/version-gated like
//! [`plugin_api`] — magic `0x4F534850`, version 1).
//!
//! # Architecture
//! - `include/` — vendored/compat headers (provenance: `include/LICENSE-PROVENANCE.md`).
//! - `src/shim.cpp` — VESSEL4 base + 2010-era `oapi*` free functions as
//!   thunks over the [`ShimHostFunctions`] table (compiled by build.rs as a
//!   smoke test, linked into each addon `.so` by `scripts/build_addon.sh`).
//! - [`loader`] — the ONE unsafe island of this crate (same pattern as
//!   `crates/plugin/src/loader.rs`): dlopen/dlsym + typed shim-entry calls.
//!   `lib.rs` and every test are plain safe Rust.
//! - [`registry`] — safe host facade: scan `/Addon/*.so`, register vessel
//!   classes, drive instances; the lookup that misses the built-in class
//!   tables consults [`registry::AddonRegistry::classes`].
//! - [`physics_bridge`] — addon-reported caps → [`physics::VesselConfig`].
//!
//! # Shim coverage table (v0) — implemented vs warn-once stub
//! Every stub warns once through the host log channel and returns a
//! documented default — it never silently lies. Symbols NOT listed are not
//! declared at all: 2010-era SSV code using them fails at COMPILE time here,
//! which is the honest "unimplemented" signal (the SSV symbol-coverage
//! inventory in the T62 roadmap quantifies the gap).
//!
//! | symbol                          | status      | semantics |
//! |---------------------------------|-------------|-----------|
//! | `oapiDebugString`               | implemented | host log line |
//! | `oapiUserStatusline`            | implemented | host log line (`status[N]:`) |
//! | `oapiGetSimTime`                | implemented | host sim clock [s] |
//! | `oapiGetSimMJD`                 | implemented | host sim date (MJD) |
//! | `oapiFgrav`                     | partial     | \|g\| at vessel, along -Z body axis only (no arbitrary-r field resolution) |
//! | `oapiLoadMeshGlobal`            | T66 real    | vendored addon mesh table (HR1/Luna3 keys) -> stable DeclMESH* handle; unknown name warn-once -> NULL |
//! | `oapiCreateVesselEx`            | warn-stub   | -> NULL; v0 spawns are host-side (registry-driven) |
//! | `VESSEL4::clbkSetClassCaps`     | implemented | driven by host after create |
//! | `VESSEL4::clbkPreStep`          | implemented | driven every host step |
//! | `VESSEL4::clbkPostStep`         | declared    | default no-op (host does not drive it yet) |
//! | `VESSEL4::clbkMsg`              | implemented | `MESG_DOCKSTATECHANGE` delivered |
//! | `VESSEL4::clbkTACChange`        | declared    | default no-op |
//! | `VESSEL4::SetEmptyMass`         | implemented | recorded in caps |
//! | `VESSEL4::SetSize` (1+3 arg)    | implemented | 3-arg records max |
//! | `VESSEL4::AddThruster`          | partial     | records pos/dir/maxthrust (one main group); group semantics ignored |
//! | `VESSEL4::SetThrusterDir`       | implemented | recorded |
//! | `VESSEL4::SetMesh`              | T66 real    | records the mesh key on the vessel (rot/pos ignored); read back via optional `orbitersdk_addon_mesh_count/_name` |
//! | `VESSEL4::Set/GetThrusterLevel` | implemented | host throttle outbox/inbox |
//! | `VESSEL4::Get/SetNavMode`       | partial     | host-owned navmode int (0 KILLROT 1 HOLD 2 PROGRADE 3 RETROGRADE); Set logs only |
//!
//! ## T63 additions (SSVlib surface, issue #24 milestone 2)
//!
//! | symbol                          | status      | semantics |
//! |---------------------------------|-------------|-----------|
//! | `oapiWriteLog` / `oapiWriteLogV`| implemented | host log line (V = vsnprintf first) |
//! | `oapiDebugString()` (no-arg)    | implemented | writable 512-byte debug buffer (classic overload) |
//! | `oapiGetVesselInterface`        | implemented | alias cast (v0 OBJHANDLE == VESSEL4*) |
//! | `oapiGetVesselCount/ByIndex`    | warn-stub   | -> 0 / NULL (no host vessel list) |
//! | `oapiGetSize/SurfaceElevation`  | warn-stub   | -> 0.0 (no body/terrain model) |
//! | `oapiGetRotationMatrix` /`...ObliquityMatrix` | warn-stub | -> identity |
//! | `oapiGetPlanetPeriod`           | warn-stub   | -> 0.0 |
//! | `oapiGlobalToLocal/LocalToGlobal`| warn-stub  | -> copy (frame rotation needs body state) |
//! | `oapiEquToLocal`                | warn-stub   | -> zero |
//! | `oapiReadScenario_nextline` | grounded (T78) | shim line queue fed by `orbitersdk_addon_load_state` (classic char*& contract, EOF=0) |
//! | `oapiWriteLine`, `oapiWriteScenario_*`, `oapiVCTriggerRedrawArea` | warn-stub | no scenario stream / VC canvas in v0 |
//! | `VESSEL4::GetHandle/GetMass`    | implemented | self / recorded empty mass |
//! | `VESSEL4::GetThrusterCount/HandleByIndex/Dir/Ref/Level/Max` | implemented | recorded thrusters |
//! | `VESSEL4::GetThrusterIsp`       | warn-stub   | -> 0.0 (no ISP model) |
//! | `VESSEL4::GetRelativePos/Vel, GetGlobalPos, GetRotationMatrix, GetSurfaceRef, GetStatusEx, DefSetStateEx, Attachment*, Local2Global/Global2Local/LocalRot/GlobalRot` | warn-stub | neutral defaults (zero/identity/self/NULL) — needs host body & docking state |
//! | `VESSEL4::CreateAnimation/AddAnimationComponent/SetAnimation` | warn-stub | -1/NULL (no animation rig) |
//! | `clbkSetStateExt/clbkGetStateExt` | declared  | default no-op/0 |
//!
//! ## T65 additions (third-party addons HR1/Luna3/Pylon, issue #24 milestone 3)
//!
//! | symbol                          | status      | semantics |
//! |---------------------------------|-------------|-----------|
//! | classic `DLLCLBK ovcInit/ovcExit/InitModule` addons | built | HR1.so + Luna3.so link unmodified via `scripts/build_addons_ext.sh` + `src/classic_glue.cpp` bridge |
//! | `VESSEL4(OBJHANDLE,int)` ctor   | implemented | stores handle (classic form) |
//! | `VESSEL4::CreateThruster`       | partial     | records like AddThruster (int handle) |
//! | `VESSEL4::CreatePropellantResource/CreateThrusterGroup/AddExhaust/AddMesh/InsertMesh/AddParticleStream/AddForce/SetTouchdownPoints/SetDockParams/ClearMeshes/Camera*/Attitude/Navmode/AttachChild/DetachChild/Get/SetPropellantMass/Get-SetThrusterGroupLevel/GetClassName/SendBufferedKey/SetAttachmentParams` | warn-stub | accepted, no rig behind them yet (anim/mesh/dock/force/atmosphere) |
//! | `oapiGetInducedDrag/oapiGetWaveDrag/oapiGetSimStep/oapiTime2MJD/oapiGet*ByName/oapiGetGbody*/oapiSetFocusObject/oapiDeleteVessel/oapiCamera*` | warn-stub | 0/NULL/1 (no bodies/graphics in host yet) |
//! | OrbiterSound 4.0 (`PlaySound`, `*VesselWave`, `IsPlaying`, `ConnectToOrbiterSoundDLL`, ...) | warn-stub | no audio host (`include/OrbiterSoundSDK40.h`) |
//! | compat typedefs `VESSEL2/SURFHANDLE/MESHHANDLE/PROPELLANT_HANDLE/THGROUP_HANDLE(int)/AIRFOILHANDLE/CTRLSURFHANDLE/VISHANDLE`, `THGROUP_*`, `AIRCTRL_*`, `LIFT_*`, `RCS_*`, `OAPI_KEY_*`, `KEYDOWN(k,sc)`, `KEYMOD_*`, `TOUCHDOWNVTX`, `PARTICLESTREAMSPEC`, `MGROUP_SCALE`, `veccpy/...`, `INT/SHORT`, `_snprintf_s/strncpy_s` | declared | classic vocabulary so real addons compile unchanged |
//! | Pylon `.so`                     | WALL        | MSVC inline `__asm{}` stack probes (cpylonrt.cpp x2) + `return false` from `char*` (own bug) — not header-fixable, sources are read-only |
//! | XR1 (XRVessels-2.x) `.so`       | WALL        | 2024-era API + partial checkout (XRGlobals.h absent); T63 modern-handle measurement (OV=2101) still stands — syntax-sweep report only |
//! | SSV module sweep (313 TUs)      | T68         | native ssvmeshc builds + replays vcxproj prebuild → `build/meshres/*.h` (`scripts/ssv_gen_meshres.sh`, GPL source unmodified); `DrawAPI.h`/GDI re-declared; backslash includes aliased; gate `crates/orbitersdk_shim/tests/ssv_module_sweep.rs` pins SRB/OTS/IUS_SRM1/OBSS at ZERO |
//!
//! | T70 gcCoreAPI + 2016 VC/HUD surface | `include/gcCoreAPI.h` re-declared from SSV usage (classic D3D9Client header unobtainable; only gcGetCoreInterface/gcCore 3 methods/CUSTOMCAM_DEFAULTS — cameras warn-stub no-op). Minimal MFDAPI re-declaration (`MFD2`/`MFDMODESPECEX`/`MFDBUTTONMENU` opaque; framework NOT reimplemented), HUDPAINTSPEC/VCHUDSPEC/NoteHandle/annotation/keys/GDI + 2016 vessel surface (AddExhaustStream handles, ShiftCG, GetManualControlLevel, RegisterMFDMode...) as warn-stubs. SSVlib Subsystem.h EmptySubsystem mem-init is an MSVC-ism gcc rejects — not header-fixable |
//! | T71 ssvmeshc CRLF + Atlantis ground run | compat driver trims CR reading `.msh` (MSVC text-mode parity) → generated `meshres_*` names match upstream (`GRP_X_VC`); Atlantis.cpp 101→1 error (sole survivor = SSVlib Subsystem.h:442 wall). VESSEL2 reified as VESSEL4 base (SSV `new VCAI(this)` needs the implicit upcast; key-function definition lives in shim.cpp or typeinfo dlopens fail). Groundpad/CT vocabulary round (VC hotspots `_R`, `MESHGROUPEX`/`oapiMeshGroupEx`, spot/beacon lights, attachment ids, global pos/heading helpers, `CALLBACK`, `strcpy_s`, MSVC `max`/`min` macros behind a stdlib pre-include shield) zeroes (root)/ET/MLP/Xenon_Lights; sweep tree 3945+→1262 OV, 2 CT. Module .so link proofs `build/so_t71/` |
//!
//! | T72 Surface/Sketchpad + GDI round | `DrawAPI.h` joins the `Orbitersdk.h` chain (complete `oapi::Sketchpad`: `SetWorldTransform2D`/`GetTextWidth`/`GetCharSize`; unqualified `FONT_*` spellings) — OV/HUD.cpp incomplete-Sketchpad 122→0. Typed `GROUPEDITSPEC::Vtx` (`NTVERTEX` gains 2016 `nx/ny/nz`) + `GRPEDIT_VTXCRD/VTXNML/VTXTUVA` + `oapiGetMeshGroup` — CISS `void* not pointer-to-object` 240→0. GDI batch in `windows.h` (`SetTextColor/Arc/Chord/Pie/XFORM/MWT_*/Set·ModifyWorldTransform/ExtTextOut/...`), 2016 free functions (`oapiCreateSurfaceEx`+`OAPISURFACE_*`, `oapiCreateFontEx`, `oapiReleaseFont` returning `oapi::Font*`, `HUD_SURFACE`/`oapiSetHUDMode/Intensity`), trivial `VESSEL4` getters (GetPitch/GetBank/GetAOA/GetSlipAngle/GetAngularVel/Get·ThrustVector/GetCameraOffset/RegisterAnimation), global `G`, `normalise`, `strcat_s` 2/3-arg, `MFDAPI.h` alias header, mps fwd-decls (MSVC-PCH include order) → OV 1262→361, tree 1273→403. LCC/IUS_SRM2/Centaur ROSE honestly: their MFDAPI.h fatal-include aborts counted 1 and hid true walls. `EmptySubsystem` Subsystem.h:442 CTAD wall = 169 files' sole-or-leading error (126 files' ONLY error): P0961 needs gcc≥14 (host has 12.2; clang-14 also verified to reject) — compiler swap cannot help; documented hard wall. Sweep error-classifier `scripts/ssv_dump_errors.sh` + standalone header probes (gcc+clang, both include orders) `scripts/header_standalone_probes.sh` |
//!
//! | T73 fixable-tail round | GDI batch #2 in `windows.h` (`LOWORD`/`HIWORD`, CreateFont charset/pitch/quality constants, `GetDC`/`SetGraphicsMode`/`GM_*`/`SRCPAINT`/`SRCAND`/`LOGBRUSH`/`HOLLOW_BRUSH`, `ExtCreatePen`, dialog `WM_*`/`IDC*`/`GetDlgItem`/`EnableWindow`/`GetLastError`); MFD completion (`MFDBUTTONMENU` record → SSV `mnu[][]` tables, `OAPI_MSG_MFD_*`, `MFD2::W/H/pV/Title/Clear/InvalidateDisplay`, Register/Open/GetMode/SendKey/ProcessButton free fns); Sketchpad release/clear fns + nested `MeshFlags`/`BgMode`; global `enum FontStyle` (the T72 FONT_* macros macro-expanded inside `FontStyle::FONT_NORMAL` → `oapi::FontStyle::oapi::…`); 2024 `oapiCreateFontEx` form; `REFFRAME` + vector getters (`Get{Weight,Lift,Drag,Thrust,Airspeed,Groundspeed}Vector`, `GetEquPos`, `GetPMI`, `HorizonRot`, `Local2Rel`, `GetAnimation`, wheelbrake/`NonsphericalGravityEnabled` fork fns, `GetAttachmentIndex`, `DelLightEmitter`, `CreateVariableDragElement`); `VESSELSTATUS2` 2005 counters; classic docking rig (ODS: CreateDock/Dock/Undock/`ALLDOCKS`/GetDockParams/MoveDock/GetProxyDock/GetTargetDockAlignment/`oapiGetDockOwner`); pad dialogs (`DlgCtrl.h` alias + `oapiOpenDialogEx`…, `SLC6_DlgProc` friend-lookup pre-decl); `lua\` shim headers for VAB (5.1-API re-decl, no liblua); `dot()` alias; `strcpy_s`/`strncpy_s` overload sets + `fopen_s` (MSVC secure CRT); `OAPI_KEY_F1..F12/ESCAPE/SPACE`; gen-meshres meshres subdir dirs + case-variant alias (MSVC case-insensitive FS parity for `PanelA11_104_EDO.cpp`). Tree 403→178; LC39/SLC6/VAB/LCC/IUS_SRM2/Centaur → ZERO (`.so` proofs `build/so_t73/`); OV 361→176 = 171 CTAD + 5 MSVC-legacy *rvalue-to-non-const-reference* binds (SSV-internal `WriteCOMPOOL_VD(unsigned, VECTOR3&)` member called with temporaries — member lookup admits no overload, gcc-12/clang-14 reject under `-fpermissive -fms-extensions`: second documented compiler-wall class beside CTAD). Sweep clean-file count 125→140; CTAD-only files 144→170 (list: `tests/fixtures/ctad_pure_t73.txt`) |
//!
//! Gates: `tests/ext_addons.rs` (capability-gated on `ADDON_SRC`).
//!
//! Math/typedef compat lives in `include/` (classic lowercase math,
//! `PI/PI2/PI05/DEG/RAD`, `VESSEL`/`OBJHANDLE` collapse, `VESSELSTATUS2`,
//! MGROUP_*); MSVC-isms (`sscanf_s`, `sprintf_s`, `_strnicmp`, `uint`,
//! `UINT`, `DWORD`, global `max/min`, `std::exception("...")`,
//! `<windows.h>` LARGE_INTEGER/QPC) live in `include/orbitersdk_compat.h`,
//! force-included for TUs that include no Orbiter header (SSVlib
//! FlipFlopD.cpp precedent). Gates: `tests/ssvlib_compat_sweep.rs`.
//!
//! # v0 limits (documented shortcuts)
//! - ONE host process state slot per shim `.so` load ([`loader::HostState`]
//!   is a process global): upgrade to per-ctx state when multiple live
//!   addon vessels exist.
//! - Navmode is the host [`physics::NavMode`]-adjacent int, not upstream's
//!   full NAVMODE enum.
//! - No panels/MFDs/particles/ sound: not declared (compile-fails, never
//!   lies).

#![deny(unsafe_code)]

pub mod loader;
pub mod physics_bridge;
pub mod registry;

pub use loader::{ShimHostFunctions, ShimVesselCaps, OSDK_SHIM_ABI_MAGIC, OSDK_SHIM_ABI_VERSION};
pub use registry::{AddonCaps, AddonRegistry, ModuleInfo};
