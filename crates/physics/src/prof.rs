//! R2-B1 debug accumulator profiler: `ORBITER_PROF=1` gates fixed-slot
//! ns/count accumulators; `dump(tag)` prints and resets them. Off by
//! default and never touches sim state — measurement is observation only.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::Instant;

pub const NAMES: [&str; 12] = [
    "app.draw_frame",
    "app.step_addon",
    "app.scene_block",
    "app.render_present",
    "phys.step_total",
    "phys.surface_advect",
    "phys.step_rotation",
    "phys.gear_torque",
    "phys.rk4_accel",
    "phys.ground_contact",
    "phys.brake_hold",
    "app.anim",
];

static NS: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
static N: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("ORBITER_PROF").is_ok_and(|v| v == "1"))
}

pub struct Guard(usize, Instant);

impl Drop for Guard {
    fn drop(&mut self) {
        NS[self.0].fetch_add(self.1.elapsed().as_nanos() as u64, Relaxed);
        N[self.0].fetch_add(1, Relaxed);
    }
}

#[inline]
pub fn begin(slot: usize) -> Option<Guard> {
    on().then(|| Guard(slot, Instant::now()))
}

pub fn dump(tag: &str) {
    if !on() {
        return;
    }
    for (i, name) in NAMES.iter().enumerate() {
        let ns = NS[i].swap(0, Relaxed);
        let n = N[i].swap(0, Relaxed);
        eprintln!("prof[{tag}] {name} n={n} total_ms={:.1}", ns as f64 / 1e6);
    }
}
