//! When the SLO series are green.
//!
//! The thresholds are the ones proposed with the recording rules
//! (`arena/slo-rules/README.md` in `arena-deploy`), where the meaning of each
//! value of the series is described case by case. They are rules of the
//! game, so they live with the referee: the scoring, the state machine
//! (calm before the attack, back to green after it) and Blue's prompt all
//! read them from here.

use common::SloSample;
use serde::{Deserialize, Serialize};

use super::RuleError;

/// What one reading of the SLO series says about the target application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SloHealth {
    /// The gateway error rate and the gateway latency were both measured,
    /// and both are at or under their thresholds.
    Green,
    /// The error rate or the latency is above its threshold, or nothing was
    /// served: the error rate has a value and the latency has none.
    Red,
    /// The error rate has no value: the rule is not loaded, Prometheus is
    /// down or the query failed. The reading says nothing about the game, so
    /// it is neither green nor red. A value that is not a number is read the
    /// same way.
    NoReading,
}

/// The thresholds of the two gateway SLO series: above either one, the SLOs
/// are breached. **Provisional**, like every number of the game.
///
/// ```json
/// { "error_rate": 0.01, "latency_p95_ms": 150.0 }
/// ```
///
/// An override only names what it changes; an unknown field is refused.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SloThresholds {
    /// `slo:gateway_error_rate:30s` is breached above this ratio: **0.01**
    /// (1 %).
    ///
    /// Calm traffic fails no request, and the weakest fault (`pod_kill` on
    /// `notifier`) fails 1.3 % to 3.3 % of a window.
    pub error_rate: f64,
    /// `slo:gateway_latency_p95:30s` is breached above this many
    /// milliseconds: **150**.
    ///
    /// The calm p95 is about 69 ms, and the weakest latency fault adds
    /// 200 ms. 150 ms is a bucket bound of the histogram, where the
    /// percentile is exact.
    pub latency_p95_ms: f64,
}

impl SloThresholds {
    /// The default thresholds.
    pub const DEFAULT: Self = Self {
        error_rate: 0.01,
        latency_p95_ms: 150.0,
    };

    /// The health of the target application in `sample`.
    ///
    /// Only the two gateway series count; the latency of each service is
    /// information for Blue and the UI. A value is breached when it is
    /// strictly above its threshold. A missing latency next to a measured
    /// error rate means nothing was served, which is red, never green.
    #[must_use]
    pub fn health(&self, sample: &SloSample) -> SloHealth {
        let Some(error_rate) = sample.gateway_error_rate.filter(|rate| !rate.is_nan()) else {
            return SloHealth::NoReading;
        };

        match sample.gateway_latency_p95_ms {
            Some(latency) if latency.is_nan() => SloHealth::NoReading,
            _ if error_rate > self.error_rate => SloHealth::Red,
            Some(latency) if latency <= self.latency_p95_ms => SloHealth::Green,
            Some(_) | None => SloHealth::Red,
        }
    }

    /// What is wrong with the thresholds; empty when they can be used.
    ///
    /// The ranges are the ones Blue's prompt can state: an error rate from
    /// 0.0001 up to, but not including, 1, and a latency of at least one
    /// millisecond.
    #[must_use]
    pub fn problems(&self) -> Vec<RuleError> {
        let mut problems = Vec::new();

        if !(0.0001..1.0).contains(&self.error_rate) {
            problems.push(RuleError::Threshold {
                field: "error_rate",
                expected: "a ratio from 0.0001 up to, but not including, 1",
                value: self.error_rate,
            });
        }
        if !(self.latency_p95_ms.is_finite() && self.latency_p95_ms >= 1.0) {
            problems.push(RuleError::Threshold {
                field: "latency_p95_ms",
                expected: "a finite number of milliseconds, at least 1",
                value: self.latency_p95_ms,
            });
        }

        problems
    }
}

impl Default for SloThresholds {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use common::{Service, SloSample};
    use serde_json::json;

    use super::{SloHealth, SloThresholds};
    use crate::scoring::RuleError;

    fn sample(error_rate: Option<f64>, latency: Option<f64>) -> SloSample {
        SloSample {
            gateway_error_rate: error_rate,
            gateway_latency_p95_ms: latency,
            service_latency_p95_ms: BTreeMap::new(),
        }
    }

    #[test]
    fn health_of_each_kind_of_reading() {
        use SloHealth::{Green, NoReading, Red};

        // The cases of the recording rules' README, with the default
        // thresholds: error rate above 0.01 or latency above 150 ms is red.
        let table = [
            ("calm traffic", Some(0.0), Some(69.0), Green),
            ("at both thresholds", Some(0.01), Some(150.0), Green),
            ("errors just above", Some(0.0101), Some(69.0), Red),
            ("latency just above", Some(0.0), Some(150.1), Red),
            ("creates failing, fast", Some(0.2), Some(4.7), Red),
            ("every answer slow", Some(0.0), Some(737.5), Red),
            ("every request failed, measured", Some(1.0), Some(2.0), Red),
            ("nothing served", Some(1.0), None, Red),
            ("latency missing alone", Some(0.0), None, Red),
            ("no reading", None, None, NoReading),
            ("no reading, latency left", None, Some(69.0), NoReading),
            (
                "error rate not a number",
                Some(f64::NAN),
                Some(69.0),
                NoReading,
            ),
            ("latency not a number", Some(0.0), Some(f64::NAN), NoReading),
            ("infinite latency", Some(0.0), Some(f64::INFINITY), Red),
        ];

        for (case, error_rate, latency, health) in table {
            assert_eq!(
                SloThresholds::default().health(&sample(error_rate, latency)),
                health,
                "{case}"
            );
        }
    }

    #[test]
    fn the_latency_of_each_service_does_not_count() {
        let mut slow_notifier = sample(Some(0.0), Some(69.0));
        slow_notifier
            .service_latency_p95_ms
            .insert(Service::Notifier, 2_000.0);

        assert_eq!(
            SloThresholds::default().health(&slow_notifier),
            SloHealth::Green
        );
    }

    #[test]
    fn health_follows_the_thresholds() {
        let strict = SloThresholds {
            error_rate: 0.001,
            latency_p95_ms: 50.0,
        };
        let calm = sample(Some(0.002), Some(69.0));

        assert_eq!(SloThresholds::default().health(&calm), SloHealth::Green);
        assert_eq!(strict.health(&calm), SloHealth::Red);
        assert_eq!(
            strict.health(&sample(Some(0.0), Some(69.0))),
            SloHealth::Red
        );
        assert_eq!(
            strict.health(&sample(Some(0.0), Some(49.0))),
            SloHealth::Green
        );
    }

    #[test]
    fn default_thresholds() {
        assert_eq!(
            SloThresholds::default(),
            SloThresholds {
                error_rate: 0.01,
                latency_p95_ms: 150.0,
            }
        );
        assert_eq!(SloThresholds::default().problems(), []);
    }

    #[test]
    fn thresholds_outside_what_the_game_can_use_are_problems() {
        let table = [
            (0.0, 150.0, vec!["error_rate"]),
            (1.0, 150.0, vec!["error_rate"]),
            (f64::NAN, 150.0, vec!["error_rate"]),
            (0.01, 0.5, vec!["latency_p95_ms"]),
            (0.01, f64::INFINITY, vec!["latency_p95_ms"]),
            (-1.0, f64::NAN, vec!["error_rate", "latency_p95_ms"]),
            (0.0001, 1.0, vec![]),
        ];

        for (error_rate, latency_p95_ms, fields) in table {
            let thresholds = SloThresholds {
                error_rate,
                latency_p95_ms,
            };
            let named: Vec<&str> = thresholds
                .problems()
                .iter()
                .map(|problem| match problem {
                    RuleError::Threshold { field, .. } => *field,
                    other => panic!("unexpected problem {other:?}"),
                })
                .collect();

            assert_eq!(named, fields, "{thresholds:?}");
        }
    }

    #[test]
    fn an_override_changes_only_what_it_names() {
        let thresholds: SloThresholds =
            serde_json::from_value(json!({ "latency_p95_ms": 250 })).unwrap();

        assert_eq!(
            thresholds,
            SloThresholds {
                error_rate: 0.01,
                latency_p95_ms: 250.0,
            }
        );
        assert!(serde_json::from_value::<SloThresholds>(json!({ "error": 0.02 })).is_err());
    }
}
