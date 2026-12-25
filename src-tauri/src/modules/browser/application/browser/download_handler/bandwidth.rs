use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::shared::sync::lock;

use super::security::sleep_while_active;

struct ThrottleWindow {
    window_start: Instant,
    bytes_in_window: u64,
}

/// Token-bucket-free fixed-window bandwidth limiter with zero-debt reset on resume or limit change.
pub(super) struct BandwidthLimiter {
    limit_bps: AtomicU64,
    window: Mutex<ThrottleWindow>,
}

impl BandwidthLimiter {
    pub(super) fn new() -> Self {
        Self {
            limit_bps: AtomicU64::new(0),
            window: Mutex::new(ThrottleWindow {
                window_start: Instant::now(),
                bytes_in_window: 0,
            }),
        }
    }

    pub(super) fn set_limit_bps(&self, limit_bps: u64) {
        self.limit_bps.store(limit_bps, Ordering::Relaxed);
        self.reset();
    }

    pub(super) fn reset(&self) {
        let mut window = lock(&self.window);
        window.window_start = Instant::now();
        window.bytes_in_window = 0;
    }

    pub(super) fn reserve_wait(&self, bytes: u64) -> Duration {
        let limit = self.limit_bps.load(Ordering::Relaxed);
        if limit == 0 || bytes == 0 {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let mut window = lock(&self.window);
        let elapsed = now.duration_since(window.window_start);
        if elapsed >= Duration::from_secs(1) {
            window.window_start = now;
            window.bytes_in_window = 0;
        }
        window.bytes_in_window = window.bytes_in_window.saturating_add(bytes);
        if window.bytes_in_window <= limit {
            return Duration::ZERO;
        }
        let excess = window.bytes_in_window.saturating_sub(limit);
        let wait_secs = (excess as f64) / (limit as f64);
        Duration::from_secs_f64(wait_secs.min(1.0))
    }

    pub(super) async fn acquire(
        &self,
        bytes: u64,
        cancel_flag: &AtomicBool,
        pause_flag: &AtomicBool,
    ) -> bool {
        let wait = self.reserve_wait(bytes);
        if wait.is_zero() {
            return !cancel_flag.load(Ordering::Relaxed) && !pause_flag.load(Ordering::Relaxed);
        }
        sleep_while_active(wait, cancel_flag, pause_flag).await
    }
}

pub(super) static BANDWIDTH_LIMITER: LazyLock<BandwidthLimiter> =
    LazyLock::new(BandwidthLimiter::new);

pub fn set_download_bandwidth_limit_bps(limit_bps: u64) {
    BANDWIDTH_LIMITER.set_limit_bps(limit_bps);
}
