//! Preventive defences of the demo app, switched on per round by the
//! referee through environment variables, and off in Git.
//!
//! | Variable | Service | Defence |
//! |---|---|---|
//! | `CONFIG_GUARD` | all three | an absurd timing setting is replaced by its safe default |
//! | `NOTIFY_QUEUE` | `tasks` | the notification is sent after the answer, with retries |
//! | `TASKS_PEERS` | `gateway` | each copy of `tasks` is called directly; a failing one is set aside |
//!
//! A defence is on when its variable says `on` (or `true`, `1`); anything
//! else, or nothing, is off.

use std::time::Duration;

/// Switches the config guard on.
pub const CONFIG_GUARD_VAR: &str = "CONFIG_GUARD";
/// Switches the notification queue of `tasks` on.
pub const NOTIFY_QUEUE_VAR: &str = "NOTIFY_QUEUE";

/// The shortest timeout the config guard accepts: below, a call cannot
/// succeed even on a healthy network.
pub const MIN_SAFE_TIMEOUT: Duration = Duration::from_millis(100);
/// The longest simulated delay the config guard accepts.
pub const MAX_SAFE_DELAY: Duration = Duration::from_millis(1_000);

/// Whether a switch variable is on.
#[must_use]
pub fn switched_on(value: Option<&str>) -> bool {
    matches!(
        value
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref(),
        Some("on" | "true" | "1")
    )
}

/// `timeout`, or `default` when the guard is on and `timeout` is too short
/// for any call to succeed.
#[must_use]
pub fn guard_timeout(guard: bool, timeout: Duration, default: Duration) -> Duration {
    if guard && timeout < MIN_SAFE_TIMEOUT {
        tracing::warn!(
            timeout_ms = timeout.as_millis(),
            default_ms = default.as_millis(),
            "config guard: timeout too short, the safe default is used"
        );
        default
    } else {
        timeout
    }
}

/// `delay`, or `default` when the guard is on and `delay` is too long.
#[must_use]
pub fn guard_delay(guard: bool, delay: Duration, default: Duration) -> Duration {
    if guard && delay > MAX_SAFE_DELAY {
        tracing::warn!(
            delay_ms = delay.as_millis(),
            default_ms = default.as_millis(),
            "config guard: delay too long, the safe default is used"
        );
        default
    } else {
        delay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_on_only_when_it_says_so() {
        for on in ["on", "ON", " true ", "1"] {
            assert!(switched_on(Some(on)), "{on}");
        }
        for off in ["off", "", "yes please", "0"] {
            assert!(!switched_on(Some(off)), "{off}");
        }
        assert!(!switched_on(None));
    }

    #[test]
    fn the_guard_replaces_absurd_timings_only_when_on() {
        let default = Duration::from_millis(2_000);
        let one = Duration::from_millis(1);
        assert_eq!(guard_timeout(true, one, default), default);
        assert_eq!(guard_timeout(false, one, default), one);
        let fine = Duration::from_millis(500);
        assert_eq!(guard_timeout(true, fine, default), fine);

        let slow = Duration::from_millis(5_000);
        let delay = Duration::from_millis(50);
        assert_eq!(guard_delay(true, slow, delay), delay);
        assert_eq!(guard_delay(false, slow, delay), slow);
        assert_eq!(guard_delay(true, delay, delay), delay);
    }
}
