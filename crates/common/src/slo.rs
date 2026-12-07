//! Samples of the SLO series.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Service;

/// One reading of the SLO series, taken by the referee from Prometheus.
///
/// Payload of the `slo.sample` event. The values come from the recording rules
/// `slo:gateway_error_rate:30s` and `slo:gateway_latency_p95:30s`, plus the
/// p95 latency of each service. The referee converts them to the units below.
///
/// A series can have no value at a given instant (a service scaled to zero
/// reports nothing). That is `null` for the two gateway fields and a missing
/// key in the per-service map; it is never `NaN` or `0`.
///
/// ```json
/// {
///   "gateway_error_rate": 0.041,
///   "gateway_latency_p95_ms": 660.0,
///   "service_latency_p95_ms": {
///     "gateway": 660.0,
///     "tasks": 640.0,
///     "notifier": 31.0
///   }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SloSample {
    /// Share of gateway requests that failed, as a ratio between 0 and 1
    /// (`0.041` is 4.1 %).
    pub gateway_error_rate: Option<f64>,
    /// 95th percentile of the gateway latency, in milliseconds.
    pub gateway_latency_p95_ms: Option<f64>,
    /// 95th percentile of the latency of each service, in milliseconds.
    /// Services without a value are absent.
    pub service_latency_p95_ms: BTreeMap<Service, f64>,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::SloSample;
    use crate::testing::assert_json;
    use crate::Service;

    #[test]
    fn slo_sample_json() {
        let sample = SloSample {
            gateway_error_rate: Some(0.041),
            gateway_latency_p95_ms: Some(660.0),
            service_latency_p95_ms: BTreeMap::from([
                (Service::Gateway, 660.0),
                (Service::Tasks, 640.0),
                (Service::Notifier, 31.0),
            ]),
        };

        assert_json(
            &sample,
            json!({
                "gateway_error_rate": 0.041,
                "gateway_latency_p95_ms": 660.0,
                "service_latency_p95_ms": {
                    "gateway": 660.0,
                    "tasks": 640.0,
                    "notifier": 31.0
                }
            }),
        );
    }

    #[test]
    fn missing_series_are_null_or_absent() {
        let sample = SloSample {
            gateway_error_rate: None,
            gateway_latency_p95_ms: None,
            service_latency_p95_ms: BTreeMap::from([(Service::Notifier, 31.0)]),
        };

        assert_json(
            &sample,
            json!({
                "gateway_error_rate": null,
                "gateway_latency_p95_ms": null,
                "service_latency_p95_ms": { "notifier": 31.0 }
            }),
        );
    }

    #[test]
    fn integer_values_are_accepted_on_input() {
        let sample: SloSample = serde_json::from_value(json!({
            "gateway_error_rate": 0,
            "gateway_latency_p95_ms": 120,
            "service_latency_p95_ms": { "gateway": 120 }
        }))
        .unwrap();

        assert_eq!(sample.gateway_error_rate, Some(0.0));
        assert_eq!(sample.gateway_latency_p95_ms, Some(120.0));
        assert_eq!(
            sample.service_latency_p95_ms.get(&Service::Gateway),
            Some(&120.0)
        );
    }

    #[test]
    fn unknown_services_are_rejected() {
        let sample = json!({
            "gateway_error_rate": null,
            "gateway_latency_p95_ms": null,
            "service_latency_p95_ms": { "postgres": 4.0 }
        });

        assert!(serde_json::from_value::<SloSample>(sample).is_err());
    }
}
