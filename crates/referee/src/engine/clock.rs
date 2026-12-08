//! The engine's clock.

use std::time::SystemTime;

use chrono::TimeDelta;
use common::Timestamp;
use tokio::time::Instant;

/// Wall-clock instants that advance with Tokio's clock.
///
/// The engine stamps everything it records with [`Clock::now`] and sleeps
/// until a deadline with [`Clock::instant_at`]. Both follow the same Tokio
/// clock, so in tests whose runtime starts paused, time is virtual: a round
/// that times out after five minutes does so at once, and at the exact
/// instant. In production the Tokio clock is the monotonic clock of the
/// system, anchored once to the wall clock: a step of the system clock
/// does not move a deadline.
///
/// Every instant is truncated to the microsecond, the precision of the
/// database, so that an instant read back from storage is the one that was
/// computed.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    anchor: Timestamp,
    origin: Instant,
}

impl Clock {
    /// A clock that starts at the current time of the system.
    #[must_use]
    pub fn system() -> Self {
        Self::starting_at(Timestamp::from(SystemTime::now()))
    }

    /// A clock that reads `anchor` now and advances with Tokio's clock.
    #[must_use]
    pub fn starting_at(anchor: Timestamp) -> Self {
        Self {
            anchor: micros(anchor),
            origin: Instant::now(),
        }
    }

    /// The current instant.
    #[must_use]
    pub fn now(&self) -> Timestamp {
        let elapsed = TimeDelta::from_std(self.origin.elapsed()).unwrap_or(TimeDelta::MAX);
        micros(
            self.anchor
                .checked_add_signed(elapsed)
                .unwrap_or(Timestamp::MAX_UTC),
        )
    }

    /// The Tokio instant at which this clock reads `at`: what to sleep until
    /// to wake up at `at`. An instant before the start of the clock is its
    /// start.
    #[must_use]
    pub fn instant_at(&self, at: Timestamp) -> Instant {
        // Far enough in the future to never come: about thirty years.
        const FAR: std::time::Duration = std::time::Duration::from_secs(1 << 30);

        let ahead = (at - self.anchor).to_std().unwrap_or_default();
        self.origin
            .checked_add(ahead)
            .or_else(|| self.origin.checked_add(FAR))
            .unwrap_or(self.origin)
    }
}

/// `at`, without what is below the microsecond.
fn micros(at: Timestamp) -> Timestamp {
    Timestamp::from_timestamp_micros(at.timestamp_micros()).unwrap_or(at)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use common::Timestamp;

    use super::Clock;

    fn at(rfc_3339: &str) -> Timestamp {
        rfc_3339.parse().unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn the_clock_advances_with_tokio_time() {
        let clock = Clock::starting_at(at("2026-12-07T14:45:00Z"));

        tokio::time::sleep(Duration::from_millis(2_500)).await;

        assert_eq!(clock.now(), at("2026-12-07T14:45:02.500Z"));
    }

    #[tokio::test(start_paused = true)]
    async fn sleeping_until_an_instant_wakes_up_at_that_instant() {
        let clock = Clock::starting_at(at("2026-12-07T14:45:00Z"));
        let deadline = at("2026-12-07T14:50:00Z");

        tokio::time::sleep_until(clock.instant_at(deadline)).await;

        assert_eq!(clock.now(), deadline);
    }

    #[tokio::test(start_paused = true)]
    async fn an_instant_in_the_past_is_the_start_of_the_clock() {
        let clock = Clock::starting_at(at("2026-12-07T14:45:00Z"));

        let instant = clock.instant_at(at("2026-12-07T14:00:00Z"));

        assert!(instant <= tokio::time::Instant::now());
    }

    #[tokio::test(start_paused = true)]
    async fn instants_are_truncated_to_the_microsecond() {
        let clock = Clock::starting_at(at("2026-12-07T14:45:00.123456789Z"));

        assert_eq!(clock.now(), at("2026-12-07T14:45:00.123456Z"));
    }

    #[tokio::test]
    async fn the_system_clock_reads_the_current_time() {
        let before = Timestamp::from(std::time::SystemTime::now());

        let now = Clock::system().now();

        assert!((now - before).num_seconds().abs() < 5, "{before} {now}");
    }
}
