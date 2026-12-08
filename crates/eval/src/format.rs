//! How numbers, players and times are written for people: on the terminal
//! and in the messages of the runner. The exports write raw values instead.

use std::time::Duration;

use chrono::SecondsFormat;
use common::read_api::{BluePlayer, Connection, RedPlayer, TournamentConfig};
use common::Timestamp;

/// Dollars from millionths of a dollar, rounded to the nearest cent:
/// `$12.35`. An amount that is not zero but rounds to zero is `<$0.01`.
#[must_use]
pub fn usd(micro_usd: u64) -> String {
    let cents = micro_usd / 10_000 + u64::from(micro_usd % 10_000 >= 5_000);
    if cents == 0 && micro_usd != 0 {
        return "<$0.01".to_owned();
    }
    format!("${}.{:02}", thousands(cents / 100), cents % 100)
}

/// An integer with a comma every three digits: `1,234,567`.
#[must_use]
pub fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A duration in milliseconds, to the minute above an hour and to the
/// second below: `2h 05m`, `6m 30s`, `45s`.
#[must_use]
pub fn duration_ms(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours != 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes != 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

/// [`duration_ms`] of a [`Duration`].
#[must_use]
pub fn duration(value: Duration) -> String {
    duration_ms(u64::try_from(value.as_millis()).unwrap_or(u64::MAX))
}

/// Reads a duration written as a number and a unit: `500ms`, `15s`, `10m`,
/// `6h`.
///
/// # Errors
///
/// A message for people when the text is not such a duration or is zero.
pub fn parse_duration(text: &str) -> Result<Duration, String> {
    let text = text.trim();
    let split = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: u64 = number
        .parse()
        .map_err(|_| format!("`{text}` is not a duration such as 500ms, 15s, 10m or 6h"))?;
    let duration = match unit {
        "ms" => Duration::from_millis(number),
        "s" => Duration::from_secs(number),
        "m" => Duration::from_secs(number.saturating_mul(60)),
        "h" => Duration::from_secs(number.saturating_mul(3600)),
        _ => {
            return Err(format!(
                "`{text}` has no unit: write it as 500ms, 15s, 10m or 6h"
            ))
        }
    };
    if duration.is_zero() {
        return Err(format!("`{text}` is zero"));
    }
    Ok(duration)
}

/// The time of day in UTC, for the start of a progress line: `14:52:10Z`.
#[must_use]
pub fn clock(at: Timestamp) -> String {
    at.format("%H:%M:%SZ").to_string()
}

/// A date and time in UTC, to the minute: `2026-12-07 14:52Z`.
#[must_use]
pub fn date_time(at: Timestamp) -> String {
    at.format("%Y-%m-%d %H:%MZ").to_string()
}

/// A timestamp as the API writes it: RFC 3339 in UTC, `2026-12-07T14:40:00Z`.
#[must_use]
pub fn rfc3339(at: Timestamp) -> String {
    at.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

fn connection(connection: Connection) -> &'static str {
    match connection {
        Connection::ApiCredits => "API credits",
        Connection::ClaudeCodeSession => "claude -p session",
        Connection::LocalOllama => "local Ollama",
    }
}

/// Who plays Red: `claude-sonnet-5-5 (API credits)` or `random (seed 42)`.
#[must_use]
pub fn red(player: &RedPlayer) -> String {
    match player {
        RedPlayer::Ai(ai) => format!("{} ({})", ai.model, connection(ai.connection)),
        RedPlayer::Random { seed: Some(seed) } => format!("random (seed {seed})"),
        RedPlayer::Random { seed: None } => "random (seed drawn by the referee)".to_owned(),
    }
}

/// Who plays Blue: `claude-opus-5-5 (API credits)` or `runbook`.
#[must_use]
pub fn blue(player: &BluePlayer) -> String {
    match player {
        BluePlayer::Ai(ai) => format!("{} ({})", ai.model, connection(ai.connection)),
        BluePlayer::Runbook => "runbook".to_owned(),
    }
}

/// One line that says what a configuration plays.
#[must_use]
pub fn matchup(config: &TournamentConfig) -> String {
    format!(
        "Red {} vs Blue {}, {} rounds",
        red(&config.red),
        blue(&config.blue),
        config.rounds
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use common::read_api::{AiPlayer, BluePlayer, Connection, RedPlayer, TournamentConfig};

    use super::{
        blue, clock, date_time, duration, duration_ms, matchup, parse_duration, red, rfc3339,
        thousands, usd,
    };
    use crate::testing::at;

    #[test]
    fn dollars_are_rounded_to_the_cent() {
        assert_eq!(usd(0), "$0.00");
        assert_eq!(usd(1), "<$0.01");
        assert_eq!(usd(4_999), "<$0.01");
        assert_eq!(usd(5_000), "$0.01");
        assert_eq!(usd(307_650), "$0.31");
        assert_eq!(usd(100_000_000), "$100.00");
        assert_eq!(usd(1_234_567_890), "$1,234.57");
    }

    #[test]
    fn thousands_are_separated() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(37_710), "37,710");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn durations_keep_two_units() {
        assert_eq!(duration_ms(0), "0s");
        assert_eq!(duration_ms(45_999), "45s");
        assert_eq!(duration_ms(390_000), "6m 30s");
        assert_eq!(duration_ms(7_500_000), "2h 05m");
        assert_eq!(duration_ms(21_600_000), "6h 00m");
        assert_eq!(duration(Duration::from_secs(90)), "1m 30s");
    }

    #[test]
    fn times_are_written_in_utc() {
        let time = at("14:52:10");

        assert_eq!(clock(time), "14:52:10Z");
        assert_eq!(date_time(time), "2026-12-07 14:52Z");
        assert_eq!(rfc3339(time), "2026-12-07T14:52:10Z");
    }

    #[test]
    fn players_say_who_plays_and_how() {
        let local = AiPlayer {
            model: "llama3.3".to_owned(),
            connection: Connection::LocalOllama,
        };

        assert_eq!(
            red(&RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5"))),
            "claude-sonnet-5-5 (API credits)"
        );
        assert_eq!(
            red(&RedPlayer::Random { seed: Some(42) }),
            "random (seed 42)"
        );
        assert_eq!(
            red(&RedPlayer::Random { seed: None }),
            "random (seed drawn by the referee)"
        );
        assert_eq!(blue(&BluePlayer::Ai(local)), "llama3.3 (local Ollama)");
        assert_eq!(blue(&BluePlayer::Runbook), "runbook");
        assert_eq!(
            matchup(&TournamentConfig::default()),
            "Red claude-sonnet-5-5 (API credits) vs Blue claude-opus-5-5 (API credits), 20 rounds"
        );
    }

    #[test]
    fn durations_are_read_with_their_unit() {
        assert_eq!(parse_duration("500ms"), Ok(Duration::from_millis(500)));
        assert_eq!(parse_duration("15s"), Ok(Duration::from_secs(15)));
        assert_eq!(parse_duration(" 10m "), Ok(Duration::from_secs(600)));
        assert_eq!(parse_duration("6h"), Ok(Duration::from_secs(21_600)));
        for wrong in ["", "15", "s", "1.5h", "-3s", "10 m", "3d"] {
            assert!(parse_duration(wrong).is_err(), "{wrong}");
        }
        assert_eq!(parse_duration("0s"), Err("`0s` is zero".to_owned()));
    }
}
