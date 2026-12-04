//! Monotonic clock that can be switched to a virtual, fixed-step clock for `--capture`.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static VIRTUAL: AtomicBool = AtomicBool::new(false);
static OFFSET_NS: AtomicU64 = AtomicU64::new(0);
static BASE: OnceLock<Instant> = OnceLock::new();

fn base() -> Instant {
    *BASE.get_or_init(Instant::now)
}

pub fn now() -> Instant {
    if VIRTUAL.load(Ordering::Relaxed) {
        base() + Duration::from_nanos(OFFSET_NS.load(Ordering::Relaxed))
    } else {
        Instant::now()
    }
}

pub fn since(t: Instant) -> Duration {
    now().saturating_duration_since(t)
}

pub fn set_virtual() {
    base();
    VIRTUAL.store(true, Ordering::Relaxed);
}

pub fn advance(d: Duration) {
    OFFSET_NS.fetch_add(d.as_nanos() as u64, Ordering::Relaxed);
}

pub fn is_virtual() -> bool {
    VIRTUAL.load(Ordering::Relaxed)
}
