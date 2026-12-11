# `plugin` — T23 M4 native plugin ABI (in-process)

Two crates make up the native plugin system:

- **`plugin_api`** — the dependency-free ABI: `#[repr(C)]` structs, the
  `orbiter_plugin_init` handshake, and the documented SAFETY/versioning
  contracts. Both sides compile against it.
- **`plugin`** (this crate) — the host: `loader.rs` (dlopen + the *one*
  unsafe island) and `host.rs` (safe `HostApi` → `physics::VesselSim`
  binding; plugin commands apply at step boundaries, mirroring
  `agc::server`).
- **`crates/plugin_examples/prograde_hop`** — example `cdylib`: retrograde
  throttle 0.5 above 350 km altitude, prograde throttle 0.5 during the
  first 45 s of sim time, cutoff otherwise.

## The handshake

```
host                                          plugin
 |  dlopen / LoadLibraryA                      |
 |  GetSymbol "orbiter_plugin_init"            |
 |  init(ABI_MAGIC, ABI_VERSION) ------------> | null  => mismatch, host Err
 |  <------------ *const PluginVtable ---------| static vtable
 |  tick(&HostApi, dt)  (once per step) -----> | reads + commands
 |  deinit()  (once, before unload) ---------> | frees instance state
```

`HostApi` per tick: `set_throttle(f32)`, `set_attitude(Prograde /
Retrograde / Hold / Manual)`, `altitude()`, `velocity()`, `mass()`,
`sim_time_mjd()`. Commands land in `Cell`s and are applied to the sim
*after* the tick returns, before `sim.step(dt)` — never mid-step.

## When to use this vs the AGC TCP/UDP bridge

| | native plugin ABI (here) | `agc` TCP/UDP bridge |
|---|---|---|
| Trust model | plugin author is **trusted first-party** (or vetted Rust code) | anything untrusted, e.g. C++ like NASSP |
| Memory-safety boundary | none — see below | the process boundary itself |
| Latency/copying | zero-copy, same-address control loop | serialize + socket + parse per step |
| Crash scope | corrupts (or kills) the engine | plugin dies, engine survives |

**State it plainly: a buggy native plugin CAN corrupt the engine.** Same
address space, raw pointers, `extern "C"` calls; the loader's
`unsafe`/SAFETY discipline only protects against *accidental* misuse from
the host side, and the magic/version gate only catches ABI drift. A plugin
that writes out of bounds, panics across the FFI frame, or retains a
`HostApi` past its tick corrupts the host's memory. The trust boundary is
the plugin **author**, not the loader.

**Why ship it anyway:** in-process integrators (hardware-in-the-loop
autopilots, control loops that must run every physics step) need
zero-copy, zero-syscall control-loop speed — a socket round-trip per tick
is exactly what those loops cannot pay. For everything else, especially
untrusted C++ (NASSP-class code), use the `agc` TCP/UDP bridge: the memory
safety boundary there is the process.

## Versioning rule (from `plugin_api` docs)

Any layout/signature change bumps `ABI_VERSION` exactly 1; optional
capability fns only as trailing `Option<extern "C" fn>` fields plus a bump.
Incompatible ABI family redesign gets a new `ABI_MAGIC`, never a new
version.

## Running the tests

`cargo test -p plugin` builds the `prograde_hop` cdylib with a nested
`cargo build` into its own `target/t23-plugin-abi/` dir (avoids fighting
the outer cargo lock) and loads it — Linux/Windows/macOS paths all derived
from `std::env::consts::{DLL_PREFIX, DLL_EXTENSION}`.
