//! Retry policy: which failures are retried and how long to wait in between.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::pin::Pin;
use std::time::Duration;

/// Error codes (`error.details.error_code`) of a 429 that keeps failing until
/// the spend limit is lifted, so retrying it is pointless.
const SPEND_LIMIT_CODES: [&str; 2] = [
    "enforced_spend_limit_reached",
    "contract_spend_limit_reached",
];

/// How failed requests are retried.
///
/// Retried: 429, every 5xx (529 "overloaded" included) and transient transport
/// errors. Never retried: any other 4xx, a 429 caused by a spend limit, a
/// response the API marks with `x-should-retry: false`, and a `retry-after`
/// longer than [`RetryPolicy::max_retry_after`].
///
/// Without a `retry-after` header, the wait before retry `n` (starting at 1)
/// is `initial_backoff * 2^(n-1)`, capped at `max_backoff`, then shortened by
/// a random share of at most `jitter`.
#[derive(Debug, Clone, PartialEq)]
pub struct RetryPolicy {
    /// Total number of attempts, the first one included. `1` disables
    /// retries; `0` is treated as `1`.
    pub max_attempts: u32,
    /// Wait before the first retry.
    pub initial_backoff: Duration,
    /// Upper bound of the exponential backoff.
    pub max_backoff: Duration,
    /// Largest share of the backoff removed at random, from `0.0` (no jitter)
    /// to `1.0`. Values outside that range are clamped.
    pub jitter: f64,
    /// Longest `retry-after` the client waits for. When the API asks for
    /// more, the error is returned at once with the requested wait.
    pub max_retry_after: Duration,
}

impl Default for RetryPolicy {
    /// Three attempts, backoff from 0.5 s to 8 s with 25 % jitter, and
    /// `retry-after` honoured up to 60 s.
    fn default() -> Self {
        Self {
            max_attempts: 3,
            initial_backoff: Duration::from_millis(500),
            max_backoff: Duration::from_secs(8),
            jitter: 0.25,
            max_retry_after: Duration::from_secs(60),
        }
    }
}

impl RetryPolicy {
    /// A policy that never retries.
    pub fn none() -> Self {
        Self {
            max_attempts: 1,
            ..Self::default()
        }
    }

    /// Backoff before retry number `retry` (1 for the first retry).
    ///
    /// `random` is a sample in `[0, 1]` that picks the jitter: `0.0` gives the
    /// full capped backoff, `1.0` removes the whole `jitter` share.
    pub fn backoff(&self, retry: u32, random: f64) -> Duration {
        let doublings = retry.saturating_sub(1);
        let factor = 2u32.checked_pow(doublings).unwrap_or(u32::MAX);
        let capped = self
            .initial_backoff
            .checked_mul(factor)
            .unwrap_or(self.max_backoff)
            .min(self.max_backoff);
        let removed = unit_interval(self.jitter) * unit_interval(random);
        capped.mul_f64(1.0 - removed)
    }

    /// Wait before retry number `retry`, or `None` when the request must not
    /// be retried because the API asks for a longer wait than
    /// [`RetryPolicy::max_retry_after`].
    ///
    /// A `retry_after` sent by the API is used as it is; the backoff applies
    /// only when there is none.
    pub fn delay(
        &self,
        retry: u32,
        retry_after: Option<Duration>,
        random: f64,
    ) -> Option<Duration> {
        match retry_after {
            Some(wait) if wait > self.max_retry_after => None,
            Some(wait) => Some(wait),
            None => Some(self.backoff(retry, random)),
        }
    }
}

/// Clamps to `[0, 1]`, mapping NaN to `0`.
fn unit_interval(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Whether a response with an error status is worth another attempt.
///
/// `should_retry` is the API's `x-should-retry` header: when present it
/// decides, except for spend limits, which no retry can clear.
pub(crate) fn is_retryable_status(
    status: u16,
    should_retry: Option<bool>,
    error_code: Option<&str>,
) -> bool {
    if error_code.is_some_and(|code| SPEND_LIMIT_CODES.contains(&code)) {
        return false;
    }
    should_retry.unwrap_or(status == 429 || status >= 500)
}

/// Parses a `retry-after` header: a non-negative number of seconds.
pub(crate) fn parse_retry_after(value: &str) -> Option<Duration> {
    let seconds: f64 = value.trim().parse().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}

/// Parses an `x-should-retry` header.
pub(crate) fn parse_should_retry(value: &str) -> Option<bool> {
    match value.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// A sample in `[0, 1)` for the jitter.
///
/// Jitter only has to spread out clients that fail together, so the
/// randomly seeded hasher of the standard library is enough.
pub(crate) fn random_unit() -> f64 {
    let bits = RandomState::new().build_hasher().finish();
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

/// Waits between two attempts.
///
/// The client sleeps through this trait so that tests can record the waits
/// instead of living through them.
pub trait Sleeper: fmt::Debug + Send + Sync {
    /// Completes once `duration` has elapsed.
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// [`Sleeper`] backed by the tokio timer; what the client uses by default.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioSleeper;

impl Sleeper for TokioSleeper {
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(duration))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn policy() -> RetryPolicy {
        RetryPolicy::default()
    }

    #[test]
    fn default_policy_matches_the_documented_values() {
        let policy = RetryPolicy::default();

        assert_eq!(policy.max_attempts, 3);
        assert_eq!(policy.initial_backoff, Duration::from_millis(500));
        assert_eq!(policy.max_backoff, Duration::from_secs(8));
        assert_eq!(policy.jitter, 0.25);
        assert_eq!(policy.max_retry_after, Duration::from_secs(60));
    }

    #[test]
    fn none_makes_a_single_attempt() {
        assert_eq!(RetryPolicy::none().max_attempts, 1);
    }

    #[test]
    fn backoff_doubles_until_the_cap() {
        let waits: Vec<_> = (1..=7).map(|retry| policy().backoff(retry, 0.0)).collect();

        assert_eq!(
            waits,
            [500, 1000, 2000, 4000, 8000, 8000, 8000].map(Duration::from_millis)
        );
    }

    #[test]
    fn backoff_never_overflows() {
        assert_eq!(policy().backoff(u32::MAX, 0.0), Duration::from_secs(8));
        assert_eq!(policy().backoff(0, 0.0), Duration::from_millis(500));
    }

    #[test]
    fn jitter_only_shortens_the_backoff() {
        let policy = policy();

        assert_eq!(policy.backoff(1, 1.0), Duration::from_millis(375));
        assert_eq!(policy.backoff(1, 0.5), Duration::from_micros(437_500));
        assert_eq!(policy.backoff(5, 1.0), Duration::from_secs(6));
        for _ in 0..100 {
            let wait = policy.backoff(2, random_unit());
            assert!(wait > Duration::from_millis(750) && wait <= Duration::from_secs(1));
        }
    }

    #[test]
    fn out_of_range_jitter_and_samples_are_clamped() {
        let wild = RetryPolicy {
            jitter: 7.0,
            ..policy()
        };
        assert_eq!(wild.backoff(1, 1.0), Duration::ZERO);
        assert_eq!(wild.backoff(1, 9.0), Duration::ZERO);
        assert_eq!(wild.backoff(1, -1.0), Duration::from_millis(500));

        let nan = RetryPolicy {
            jitter: f64::NAN,
            ..policy()
        };
        assert_eq!(nan.backoff(1, 1.0), Duration::from_millis(500));
        assert_eq!(policy().backoff(1, f64::NAN), Duration::from_millis(500));
    }

    #[test]
    fn delay_prefers_retry_after_and_gives_up_beyond_the_cap() {
        let policy = policy();

        assert_eq!(policy.delay(2, None, 0.0), Some(Duration::from_secs(1)));
        assert_eq!(
            policy.delay(2, Some(Duration::from_secs(7)), 1.0),
            Some(Duration::from_secs(7))
        );
        assert_eq!(
            policy.delay(1, Some(Duration::from_secs(60)), 0.0),
            Some(Duration::from_secs(60))
        );
        assert_eq!(policy.delay(1, Some(Duration::from_secs(61)), 0.0), None);
    }

    #[test]
    fn retryable_statuses_are_429_and_5xx() {
        for status in [429, 500, 502, 503, 504, 529] {
            assert!(is_retryable_status(status, None, None), "{status}");
        }
        for status in [400, 401, 402, 403, 404, 408, 409, 413, 422] {
            assert!(!is_retryable_status(status, None, None), "{status}");
        }
    }

    #[test]
    fn should_retry_header_overrides_the_status() {
        assert!(!is_retryable_status(500, Some(false), None));
        assert!(!is_retryable_status(429, Some(false), None));
        assert!(is_retryable_status(409, Some(true), None));
    }

    #[test]
    fn spend_limits_are_never_retried() {
        for code in SPEND_LIMIT_CODES {
            assert!(!is_retryable_status(429, None, Some(code)));
            assert!(!is_retryable_status(429, Some(true), Some(code)));
        }
        assert!(is_retryable_status(429, None, Some("ramp_limit_exceeded")));
    }

    #[test]
    fn retry_after_is_a_number_of_seconds() {
        assert_eq!(parse_retry_after("7"), Some(Duration::from_secs(7)));
        assert_eq!(parse_retry_after(" 0 "), Some(Duration::ZERO));
        assert_eq!(parse_retry_after("1.5"), Some(Duration::from_millis(1500)));
        assert_eq!(parse_retry_after("-1"), None);
        assert_eq!(parse_retry_after("NaN"), None);
        assert_eq!(parse_retry_after("inf"), None);
        assert_eq!(parse_retry_after("Wed, 21 Oct 2026 07:28:00 GMT"), None);
        assert_eq!(parse_retry_after(""), None);
    }

    #[test]
    fn should_retry_header_is_true_or_false() {
        assert_eq!(parse_should_retry("true"), Some(true));
        assert_eq!(parse_should_retry(" false "), Some(false));
        assert_eq!(parse_should_retry("maybe"), None);
    }

    #[test]
    fn random_unit_stays_in_the_unit_interval() {
        for _ in 0..1000 {
            let sample = random_unit();
            assert!((0.0..1.0).contains(&sample));
        }
    }

    #[tokio::test]
    async fn tokio_sleeper_waits_for_the_duration() {
        let started = Instant::now();

        TokioSleeper.sleep(Duration::from_millis(20)).await;

        assert!(started.elapsed() >= Duration::from_millis(20));
    }
}
