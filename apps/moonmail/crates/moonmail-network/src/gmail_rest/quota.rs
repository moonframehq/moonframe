//! Two-lane Gmail quota limiter honoring Google's 6,000 quota units/user/minute
//! budget, with interactive `Lane::Now` strictly preempting `Lane::Background`
//! and shared `Retry-After` backoff coordination on HTTP 429/503 responses.
use {
    crate::gmail_rest::{GmailError, Result},
    std::{
        collections::HashMap,
        sync::{Arc, Condvar, Mutex, OnceLock},
        time::{Duration, Instant},
    },
};

/// Gmail API per-user quota budget per minute (effective May 2026).
pub const GMAIL_QUOTA_PER_MINUTE: u32 = 6_000;
/// Cost of metadata-only requests (`messages.get?format=metadata`, `messages.list`,
/// `labels.list`, `history.list`, `profile`).
pub const COST_METADATA: u32 = 20;
/// Cost of full raw message requests (`messages.get?format=raw`, `messages.send`, `drafts.*`).
pub const COST_RAW: u32 = 60;
/// Cost of message/label metadata mutations (`messages.modify`, `trash`/`untrash`, `labels.*`).
pub const COST_MUTATION: u32 = 20;

const POLL_SLICE: Duration = Duration::from_millis(25);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lane {
    /// Interactive user request (opening a message, immediate send/action).
    /// Preempts all waiting `Background` requests.
    Now,
    /// Background sync and prefetch work. Yields whenever any `Now` request is waiting.
    Background,
}

struct State {
    capacity: f64,
    refill_per_sec: f64,
    tokens: f64,
    last_refill: Instant,
    backoff_until: Option<Instant>,
    now_waiters: usize,
}

impl State {
    fn refill(&mut self, now: Instant) {
        let elapsed = now
            .saturating_duration_since(self.last_refill)
            .as_secs_f64();
        if elapsed > 0.0 {
            self.tokens = (self.tokens + elapsed * self.refill_per_sec).min(self.capacity);
            self.last_refill = now;
        }
        if self.backoff_until.is_some_and(|until| now >= until) {
            self.backoff_until = None;
        }
    }

    fn wait_duration(&self, cost: f64, now: Instant) -> Duration {
        let backoff = self
            .backoff_until
            .map(|until| until.saturating_duration_since(now))
            .unwrap_or(Duration::ZERO);
        let token_wait = if self.tokens >= cost {
            Duration::ZERO
        } else {
            let deficit = cost - self.tokens;
            let secs = if self.refill_per_sec > 0.0 {
                deficit / self.refill_per_sec
            } else {
                1.0
            };
            Duration::from_secs_f64(secs.max(0.001))
        };
        backoff.max(token_wait)
    }
}

/// Thread-safe, two-lane token-bucket quota limiter for one Gmail account.
pub struct QuotaLimiter {
    state: Mutex<State>,
    wakeup: Condvar,
}

impl QuotaLimiter {
    /// Return the process-wide shared [`QuotaLimiter`] for `account` so sync,
    /// on-demand body fetches, and outbox delivery share one 6,000 units/min
    /// budget and HTTP 429/503 `Retry-After` backoff state.
    pub fn for_account(account: &str) -> Arc<Self> {
        static REGISTRY: OnceLock<Mutex<HashMap<String, Arc<QuotaLimiter>>>> = OnceLock::new();
        let key = account.trim().to_ascii_lowercase();
        let map = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(
            guard
                .entry(key)
                .or_insert_with(|| Arc::new(Self::gmail_default())),
        )
    }

    /// Standard Gmail REST v1 limiter: 6,000 quota units per minute (100/sec).
    pub fn gmail_default() -> Self {
        Self::with_rate(
            f64::from(GMAIL_QUOTA_PER_MINUTE),
            f64::from(GMAIL_QUOTA_PER_MINUTE) / 60.0,
        )
    }

    /// Custom capacity and refill rate (units/second), primarily for tests.
    pub fn with_rate(capacity: f64, refill_per_sec: f64) -> Self {
        let cap = capacity.max(1.0);
        Self {
            state: Mutex::new(State {
                capacity: cap,
                refill_per_sec: refill_per_sec.max(0.001),
                tokens: cap,
                last_refill: Instant::now(),
                backoff_until: None,
                now_waiters: 0,
            }),
            wakeup: Condvar::new(),
        }
    }

    /// Current available tokens (for diagnostics and tests).
    pub fn available_tokens(&self) -> f64 {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.refill(Instant::now());
        guard.tokens
    }

    /// Record a server-requested backoff (from HTTP 429 or 503 `Retry-After`).
    /// Both lanes honor this window before issuing new requests.
    pub fn record_backoff(&self, delay: Duration) {
        let clamped = delay.min(MAX_RETRY_AFTER);
        let until = Instant::now() + clamped;
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.backoff_until = Some(match guard.backoff_until {
            Some(existing) if existing > until => existing,
            _ => until,
        });
        self.wakeup.notify_all();
    }

    /// Acquire `units` of quota on `lane`, blocking until available or `stop()` returns true.
    /// `Lane::Now` always preempts `Lane::Background`.
    pub fn acquire(&self, lane: Lane, units: u32, stop: &impl Fn() -> bool) -> Result<()> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cost = f64::from(units).min(guard.capacity);
        if lane == Lane::Now {
            guard.now_waiters += 1;
        }
        struct NowGuard<'a> {
            lane: Lane,
            limiter: &'a QuotaLimiter,
            active: bool,
        }
        impl Drop for NowGuard<'_> {
            fn drop(&mut self) {
                if self.active && self.lane == Lane::Now {
                    let mut g = self
                        .limiter
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    g.now_waiters = g.now_waiters.saturating_sub(1);
                    self.limiter.wakeup.notify_all();
                }
            }
        }
        let mut now_guard = NowGuard {
            lane,
            limiter: self,
            active: true,
        };
        loop {
            if stop() {
                if lane == Lane::Now {
                    guard.now_waiters = guard.now_waiters.saturating_sub(1);
                    now_guard.active = false;
                    self.wakeup.notify_all();
                }
                return Err(GmailError::Cancelled);
            }
            let now = Instant::now();
            guard.refill(now);
            let blocked_by_backoff = guard.backoff_until.is_some_and(|until| now < until);
            let preempted = lane == Lane::Background && guard.now_waiters > 0;
            if !blocked_by_backoff && !preempted && guard.tokens >= cost {
                guard.tokens -= cost;
                if lane == Lane::Now {
                    guard.now_waiters = guard.now_waiters.saturating_sub(1);
                    now_guard.active = false;
                    self.wakeup.notify_all();
                }
                return Ok(());
            }
            let wait = if preempted {
                POLL_SLICE
            } else {
                guard.wait_duration(cost, now).min(POLL_SLICE)
            };
            let (next, _) = self
                .wakeup
                .wait_timeout(guard, wait)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard = next;
        }
    }
}

/// Parse an HTTP `Retry-After` header value (delay-seconds or RFC 2822 HTTP-date).
pub(crate) fn parse_retry_after(header: Option<&str>, attempt: u32) -> Duration {
    if let Some(raw) = header.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(seconds) = raw.parse::<u64>() {
            return Duration::from_secs(seconds).min(MAX_RETRY_AFTER);
        }
        if let Ok(date) =
            time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc2822)
        {
            let now = time::OffsetDateTime::now_utc();
            let diff = (date - now).whole_seconds().max(0) as u64;
            return Duration::from_secs(diff).min(MAX_RETRY_AFTER);
        }
    }
    // Exponential fallback when header is omitted or unparseable: 1s, 2s, 4s, 8s...
    let secs = 1u64 << attempt.min(5);
    Duration::from_secs(secs).min(MAX_RETRY_AFTER)
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        std::sync::{Arc, mpsc},
    };

    /// Fill the bucket by hand, so no test outcome depends on elapsed time.
    fn grant(limiter: &QuotaLimiter) {
        let mut guard = limiter
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.tokens = guard.capacity;
        limiter.wakeup.notify_all();
    }

    #[test]
    fn now_lane_preempts_background_under_contention() -> Result<()> {
        const TIMEOUT: Duration = Duration::from_secs(30);
        // The bucket practically never refills by itself: only `grant` lets a request through.
        let limiter = Arc::new(QuotaLimiter::with_rate(60.0, 0.0));
        limiter.acquire(Lane::Background, 60, &|| false)?;

        let (acquired, order) = mpsc::channel();
        for lane in [Lane::Background, Lane::Now] {
            let limiter = Arc::clone(&limiter);
            let acquired = acquired.clone();
            let (polled, waiting) = mpsc::channel();
            std::thread::spawn(move || {
                // `acquire` calls `stop` with the state locked and only unlocks it to wait,
                // so after the first call `grant` always finds this request waiting.
                let result = limiter.acquire(lane, 60, &|| {
                    let _ = polled.send(());
                    false
                });
                let _ = acquired.send(result.map(|()| lane));
            });
            assert!(waiting.recv_timeout(TIMEOUT).is_ok());
        }

        // Each grant covers exactly one request.
        grant(&limiter);
        assert!(matches!(order.recv_timeout(TIMEOUT), Ok(Ok(Lane::Now))));
        grant(&limiter);
        assert!(matches!(
            order.recv_timeout(TIMEOUT),
            Ok(Ok(Lane::Background))
        ));
        Ok(())
    }

    #[test]
    fn retry_after_parses_seconds_and_falls_back_exponentially() {
        assert_eq!(parse_retry_after(Some("3"), 0), Duration::from_secs(3));
        assert_eq!(parse_retry_after(Some("9999"), 0), Duration::from_secs(300));
        assert_eq!(parse_retry_after(None, 0), Duration::from_secs(1));
        assert_eq!(parse_retry_after(None, 1), Duration::from_secs(2));
        assert_eq!(parse_retry_after(None, 2), Duration::from_secs(4));
    }

    #[test]
    fn gmail_default_matches_6000_units_per_minute() {
        let limiter = QuotaLimiter::gmail_default();
        assert!((limiter.available_tokens() - 6000.0).abs() < 1.0);
    }

    #[test]
    fn for_account_shares_quota_and_backoff_case_insensitively() {
        let a = QuotaLimiter::for_account("QuotaTestUser@Gmail.com");
        let b = QuotaLimiter::for_account("  quotatestuser@gmail.com ");
        assert!(Arc::ptr_eq(&a, &b));
        a.record_backoff(Duration::from_secs(5));
        let stop = std::sync::atomic::AtomicBool::new(false);
        let result = b.acquire(Lane::Now, COST_RAW, &|| {
            stop.swap(true, std::sync::atomic::Ordering::AcqRel)
        });
        assert!(matches!(result, Err(GmailError::Cancelled)));
    }
}
