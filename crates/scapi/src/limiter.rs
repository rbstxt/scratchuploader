//! Process-wide request pacing for every call to Scratch.
//!
//! Scratch answers steadily up to about 200 requests a second before it starts sending 429s, so
//! every request takes a slot from one shared clock: slots are spaced `1 / rate` apart, with a
//! small burst allowance so a quiet client can start a batch at once. A cap on requests in
//! flight keeps the socket count sane when responses are slow. When a 429 does come back, the
//! whole process backs off together instead of each task hammering on its own.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tokio::sync::{Semaphore, SemaphorePermit};
use tokio::time::Instant;

/// Requests per second the shared limiter allows by default.
pub const DEFAULT_RATE: u32 = 200;
/// How many requests may be waiting on a response at once.
pub const MAX_IN_FLIGHT: usize = 96;
/// How many slots a client that has been idle may use straight away.
const BURST: u32 = 20;

/// Spaces requests evenly at a fixed rate and caps how many are in flight.
#[derive(Debug)]
pub struct RateLimiter {
    interval: Duration,
    burst: Duration,
    next: Mutex<Option<Instant>>,
    in_flight: Semaphore,
}

/// Held for the life of one request; dropping it frees the in-flight place.
pub struct Slot<'a> {
    _permit: SemaphorePermit<'a>,
}

impl RateLimiter {
    /// A limiter allowing `rate` requests per second with at most `in_flight` outstanding.
    pub fn new(rate: u32, in_flight: usize) -> Self {
        let rate = rate.max(1);
        let interval = Duration::from_secs_f64(1.0 / f64::from(rate));
        Self {
            interval,
            burst: interval * BURST.min(rate),
            next: Mutex::new(None),
            in_flight: Semaphore::new(in_flight.max(1)),
        }
    }

    /// The limiter every [`crate::ScratchClient`] shares.
    pub fn global() -> &'static RateLimiter {
        static GLOBAL: OnceLock<RateLimiter> = OnceLock::new();
        GLOBAL.get_or_init(|| RateLimiter::new(DEFAULT_RATE, MAX_IN_FLIGHT))
    }

    /// Waits for an in-flight place and the next free time slot.
    pub async fn acquire(&self) -> Slot<'_> {
        let permit = self
            .in_flight
            .acquire()
            .await
            .expect("limiter semaphore is never closed");
        let at = self.reserve();
        tokio::time::sleep_until(at).await;
        Slot { _permit: permit }
    }

    /// Books the next slot and returns when it starts.
    fn reserve(&self) -> Instant {
        let now = Instant::now();
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        // An idle limiter lets a short burst through instead of starting from "now".
        let floor = now.checked_sub(self.burst).unwrap_or(now);
        let slot = match *next {
            Some(n) if n > floor => n,
            _ => floor,
        };
        *next = Some(slot + self.interval);
        slot.max(now)
    }

    /// Holds every request back for `pause`, after Scratch said to slow down.
    pub fn back_off(&self, pause: Duration) {
        let until = Instant::now() + pause;
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        if next.is_none_or(|n| n < until) {
            *next = Some(until);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn spaces_requests_after_the_burst() {
        let limiter = RateLimiter::new(100, 1000);
        let start = Instant::now();
        for _ in 0..(BURST + 50) {
            let _slot = limiter.acquire().await;
        }
        // The burst goes out at once; the other 50 need 10 ms each at 100 per second.
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(490), "{took:?}");
        assert!(took <= Duration::from_millis(520), "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn back_off_holds_everyone() {
        let limiter = RateLimiter::new(1000, 10);
        limiter.back_off(Duration::from_secs(2));
        let start = Instant::now();
        let _slot = limiter.acquire().await;
        assert!(start.elapsed() >= Duration::from_secs(2));
    }

    #[tokio::test(start_paused = true)]
    async fn caps_requests_in_flight() {
        let limiter = RateLimiter::new(1_000_000, 2);
        let a = limiter.acquire().await;
        let _b = limiter.acquire().await;
        let third = tokio::time::timeout(Duration::from_millis(50), limiter.acquire()).await;
        assert!(third.is_err());
        drop(a);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), limiter.acquire())
                .await
                .is_ok()
        );
    }
}
