//! The requests and answers of `/api/v1/query`, as pure functions.
//!
//! Format, from the Prometheus HTTP API documentation: every answer is an
//! envelope `{"status": "success" | "error", "data": ..., "errorType": ...,
//! "error": ..., "warnings": [...], "infos": [...]}`; `data` is `{"resultType":
//! "vector" | "matrix" | "scalar" | "string", "result": ...}`; sample values
//! are strings (`"NaN"`, `"+Inf"` included) next to a Unix time in seconds;
//! a native histogram sample has `histogram` (or `histograms`) instead of
//! `value` (or `values`). An error answer has status 400 (invalid
//! parameters), 422 (expression that cannot be executed) or 503 (timeout,
//! abort).

use std::time::Duration;

use serde::Deserialize;

use super::{
    Labels, Point, PrometheusError, QueryData, QueryResult, RangeSeries, Sample, SampleValue,
};

/// The warning Prometheus adds when `limit` cut the answer. The client says
/// it with [`QueryResult::truncated`] instead.
const TRUNCATED_WARNING: &str = "results truncated due to limit";

/// Longest excerpt of a body that is not the API's JSON kept in an error.
const EXCERPT_CHARS: usize = 200;

/// The form body of an instant query: the expression, the evaluation
/// timeout and the most series wanted. `limit` asks for one series more
/// than `max_series`, so that an answer with more series is recognised.
pub(super) fn form_body(query: &str, timeout: Duration, max_series: usize) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("query", query)
        .append_pair("timeout", &format!("{}ms", timeout.as_millis().max(1)))
        .append_pair("limit", &max_series.saturating_add(1).to_string())
        .finish()
}

#[derive(Deserialize)]
struct Envelope {
    status: String,
    data: Option<Data>,
    #[serde(rename = "errorType")]
    error_type: Option<String>,
    error: Option<String>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    infos: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "resultType", content = "result", rename_all = "lowercase")]
enum Data {
    Vector(Vec<WireSample>),
    Matrix(Vec<WireSeries>),
    Scalar(WirePoint),
    String(WirePoint),
}

#[derive(Deserialize)]
struct WireSample {
    #[serde(default)]
    metric: Labels,
    value: Option<WirePoint>,
    histogram: Option<WireHistogramPoint>,
}

#[derive(Deserialize)]
struct WireSeries {
    #[serde(default)]
    metric: Labels,
    #[serde(default)]
    values: Vec<WirePoint>,
    #[serde(default)]
    histograms: Vec<WireHistogramPoint>,
}

/// `[<unix time>, "<value>"]`.
type WirePoint = (f64, String);

/// `[<unix time>, {"count": "<count>", "sum": "<sum>", "buckets": [...]}]`.
type WireHistogramPoint = (f64, WireHistogram);

#[derive(Deserialize)]
struct WireHistogram {
    count: String,
    sum: String,
}

/// Reads the answer of an instant query from its HTTP status and body.
///
/// An envelope with status `error` is [`PrometheusError::Query`], whatever
/// the HTTP status; a body that is not the API's JSON is
/// [`PrometheusError::Status`] when the HTTP status says it failed, and
/// [`PrometheusError::Malformed`] otherwise. A vector or matrix with more
/// than `max_series` series keeps its first `max_series` and is flagged as
/// truncated.
pub(super) fn parse_answer(
    status: u16,
    body: &[u8],
    max_series: usize,
) -> Result<QueryResult, PrometheusError> {
    let failed = !(200..300).contains(&status);
    let envelope: Envelope = match serde_json::from_slice(body) {
        Ok(envelope) => envelope,
        Err(_) if failed => {
            return Err(PrometheusError::Status {
                status,
                body: excerpt(body),
            })
        }
        Err(error) => return Err(PrometheusError::Malformed(error.to_string())),
    };

    match (envelope.status.as_str(), envelope.data) {
        ("error", _) => Err(PrometheusError::Query {
            error_type: envelope.error_type.unwrap_or_else(|| "unknown".to_owned()),
            message: envelope.error.unwrap_or_default(),
        }),
        ("success", Some(data)) if !failed => {
            let (data, truncated) = convert(data, max_series)?;
            let warnings = envelope
                .warnings
                .into_iter()
                .filter(|warning| !(truncated && warning == TRUNCATED_WARNING))
                .collect();
            Ok(QueryResult {
                data,
                warnings,
                infos: envelope.infos,
                truncated,
            })
        }
        _ if failed => Err(PrometheusError::Status {
            status,
            body: excerpt(body),
        }),
        (other, _) => Err(PrometheusError::Malformed(format!(
            "status `{other}` without data"
        ))),
    }
}

/// The start of a body, for an error message.
fn excerpt(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let text = text.trim();
    let mut out: String = text.chars().take(EXCERPT_CHARS).collect();
    if text.chars().count() > EXCERPT_CHARS {
        out.push('…');
    }
    out
}

fn convert(data: Data, max_series: usize) -> Result<(QueryData, bool), PrometheusError> {
    Ok(match data {
        Data::Vector(samples) => {
            let truncated = samples.len() > max_series;
            let samples = samples
                .into_iter()
                .take(max_series)
                .map(sample)
                .collect::<Result<_, _>>()?;
            (QueryData::Vector(samples), truncated)
        }
        Data::Matrix(series) => {
            let truncated = series.len() > max_series;
            let series = series
                .into_iter()
                .take(max_series)
                .map(range_series)
                .collect::<Result<_, _>>()?;
            (QueryData::Matrix(series), truncated)
        }
        Data::Scalar((_, value)) => (QueryData::Scalar(float(&value)?), false),
        Data::String((_, value)) => (QueryData::String(value), false),
    })
}

fn sample(wire: WireSample) -> Result<Sample, PrometheusError> {
    let value = match (wire.value, wire.histogram) {
        (Some((_, value)), _) => SampleValue::Float(float(&value)?),
        (None, Some((_, histogram))) => histogram_value(&histogram)?,
        (None, None) => {
            return Err(PrometheusError::Malformed(
                "a sample has neither `value` nor `histogram`".to_owned(),
            ))
        }
    };
    Ok(Sample {
        labels: wire.metric,
        value,
    })
}

fn range_series(wire: WireSeries) -> Result<RangeSeries, PrometheusError> {
    let mut points = wire
        .values
        .iter()
        .map(|(at, value)| {
            Ok(Point {
                at: *at,
                value: SampleValue::Float(float(value)?),
            })
        })
        .chain(wire.histograms.iter().map(|(at, histogram)| {
            Ok(Point {
                at: *at,
                value: histogram_value(histogram)?,
            })
        }))
        .collect::<Result<Vec<_>, PrometheusError>>()?;
    // A series can hold both kinds of samples: one timeline.
    points.sort_by(|a, b| a.at.total_cmp(&b.at));
    Ok(RangeSeries {
        labels: wire.metric,
        points,
    })
}

fn histogram_value(histogram: &WireHistogram) -> Result<SampleValue, PrometheusError> {
    Ok(SampleValue::Histogram {
        count: float(&histogram.count)?,
        sum: float(&histogram.sum)?,
    })
}

/// A sample value as Prometheus writes it: a decimal number, `NaN`, `+Inf`
/// or `-Inf`.
fn float(text: &str) -> Result<f64, PrometheusError> {
    text.parse()
        .map_err(|_| PrometheusError::Malformed(format!("`{text}` is not a sample value")))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::{form_body, parse_answer};
    use crate::tools::prometheus::{
        Point, PrometheusError, QueryData, QueryResult, RangeSeries, Sample, SampleValue,
    };

    fn body(value: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&value).unwrap()
    }

    fn ok(value: serde_json::Value) -> Result<QueryResult, PrometheusError> {
        parse_answer(200, &body(value), 100)
    }

    #[test]
    fn form_body_carries_the_query_the_timeout_and_the_limit() {
        let body = form_body(
            "sum by (service) (rate(http_server_requests_total{status=~\"5..\"}[1m]))",
            Duration::from_secs(10),
            1_000,
        );

        assert_eq!(
            body,
            "query=sum+by+%28service%29+%28rate%28http_server_requests_total%7Bstatus%3D%7E%225..%22%7D%5B1m%5D%29%29\
             &timeout=10000ms&limit=1001"
        );
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(body.as_bytes())
            .into_owned()
            .collect();
        assert_eq!(
            pairs[0].1,
            "sum by (service) (rate(http_server_requests_total{status=~\"5..\"}[1m]))"
        );
    }

    #[test]
    fn a_vector_answer() {
        let result = ok(json!({
            "status": "success",
            "data": {
                "resultType": "vector",
                "result": [
                    { "metric": { "service": "tasks" }, "value": [1_767_229_200.5, "0.25"] },
                    { "metric": {}, "value": [1_767_229_200.5, "NaN"] },
                    { "metric": { "le": "+Inf" }, "value": [1_767_229_200.5, "+Inf"] },
                    { "metric": { "x": "y" }, "value": [1_767_229_200.5, "-Inf"] }
                ]
            }
        }))
        .unwrap();

        let QueryData::Vector(samples) = &result.data else {
            panic!("{result:?}")
        };
        assert_eq!(samples[0], Sample::float(&[("service", "tasks")], 0.25));
        assert!(matches!(samples[1].value, SampleValue::Float(v) if v.is_nan()));
        assert_eq!(samples[2].value, SampleValue::Float(f64::INFINITY));
        assert_eq!(samples[3].value, SampleValue::Float(f64::NEG_INFINITY));
        assert!(result.warnings.is_empty() && result.infos.is_empty() && !result.truncated);
    }

    #[test]
    fn a_native_histogram_sample() {
        let result = ok(json!({
            "status": "success",
            "data": {
                "resultType": "vector",
                "result": [{
                    "metric": { "__name__": "latency" },
                    "histogram": [1.5, { "count": "12", "sum": "3.25", "buckets": [[0, "0.1", "0.2", "12"]] }]
                }]
            }
        }))
        .unwrap();

        assert_eq!(
            result.data,
            QueryData::Vector(vec![Sample {
                labels: [("__name__".to_owned(), "latency".to_owned())].into(),
                value: SampleValue::Histogram {
                    count: 12.0,
                    sum: 3.25
                },
            }])
        );
    }

    #[test]
    fn a_matrix_answer_merges_floats_and_histograms_in_time_order() {
        let result = ok(json!({
            "status": "success",
            "data": {
                "resultType": "matrix",
                "result": [{
                    "metric": { "pod": "tasks-1" },
                    "values": [[10.0, "1"], [20.0, "2"]],
                    "histograms": [[15.0, { "count": "4", "sum": "1" }]]
                }]
            }
        }))
        .unwrap();

        assert_eq!(
            result.data,
            QueryData::Matrix(vec![RangeSeries {
                labels: [("pod".to_owned(), "tasks-1".to_owned())].into(),
                points: vec![
                    Point {
                        at: 10.0,
                        value: SampleValue::Float(1.0)
                    },
                    Point {
                        at: 15.0,
                        value: SampleValue::Histogram {
                            count: 4.0,
                            sum: 1.0
                        }
                    },
                    Point {
                        at: 20.0,
                        value: SampleValue::Float(2.0)
                    },
                ],
            }])
        );
    }

    #[test]
    fn scalar_and_string_answers() {
        let scalar = ok(json!({
            "status": "success",
            "data": { "resultType": "scalar", "result": [1.0, "0.5"] }
        }))
        .unwrap();
        let string = ok(json!({
            "status": "success",
            "data": { "resultType": "string", "result": [1.0, "hello"] }
        }))
        .unwrap();

        assert_eq!(scalar.data, QueryData::Scalar(0.5));
        assert_eq!(string.data, QueryData::String("hello".to_owned()));
    }

    #[test]
    fn warnings_and_infos_are_kept() {
        let result = ok(json!({
            "status": "success",
            "data": { "resultType": "vector", "result": [] },
            "warnings": ["some data could not be read"],
            "infos": ["PromQL info: metric might not be a counter"]
        }))
        .unwrap();

        assert_eq!(result.warnings, ["some data could not be read"]);
        assert_eq!(result.infos, ["PromQL info: metric might not be a counter"]);
    }

    #[test]
    fn more_series_than_wanted_are_cut_and_flagged() {
        let samples: Vec<serde_json::Value> = (0..5)
            .map(|index| json!({ "metric": { "i": index.to_string() }, "value": [1.0, "1"] }))
            .collect();
        let answer = json!({
            "status": "success",
            "data": { "resultType": "vector", "result": samples },
            "warnings": ["results truncated due to limit", "another warning"]
        });

        let result = parse_answer(200, &body(answer.clone()), 3).unwrap();
        let complete = parse_answer(200, &body(answer), 5).unwrap();

        let QueryData::Vector(samples) = &result.data else {
            panic!()
        };
        assert_eq!(samples.len(), 3);
        assert!(result.truncated);
        assert_eq!(result.warnings, ["another warning"]);
        assert!(!complete.truncated);
        assert_eq!(complete.warnings.len(), 2);
    }

    #[test]
    fn an_error_answer_is_a_query_error_whatever_the_status() {
        let answer = json!({
            "status": "error",
            "errorType": "bad_data",
            "error": "1:9: parse error: unexpected right parenthesis ')'"
        });

        for status in [400, 422, 503, 200] {
            assert_eq!(
                parse_answer(status, &body(answer.clone()), 10),
                Err(PrometheusError::Query {
                    error_type: "bad_data".to_owned(),
                    message: "1:9: parse error: unexpected right parenthesis ')'".to_owned(),
                })
            );
        }
        assert_eq!(
            parse_answer(503, &body(json!({ "status": "error" })), 10),
            Err(PrometheusError::Query {
                error_type: "unknown".to_owned(),
                message: String::new(),
            })
        );
    }

    #[test]
    fn a_failed_status_without_the_api_json_is_a_status_error() {
        assert_eq!(
            parse_answer(502, b"<html>Bad Gateway</html>", 10),
            Err(PrometheusError::Status {
                status: 502,
                body: "<html>Bad Gateway</html>".to_owned(),
            })
        );
        let long = "x".repeat(500);
        let Err(PrometheusError::Status { body: excerpt, .. }) =
            parse_answer(404, long.as_bytes(), 10)
        else {
            panic!()
        };
        assert_eq!(excerpt.chars().count(), 201);
        assert_eq!(
            parse_answer(404, &body(json!({ "status": "success" })), 10),
            Err(PrometheusError::Status {
                status: 404,
                body: "{\"status\":\"success\"}".to_owned(),
            })
        );
    }

    #[test]
    fn answers_that_do_not_follow_the_api_are_malformed() {
        let cases = [
            b"not json".to_vec(),
            body(json!({ "status": "success" })),
            body(json!({ "status": "success", "data": { "resultType": "table", "result": [] } })),
            body(
                json!({ "status": "success", "data": { "resultType": "scalar", "result": [1.0, "many"] } }),
            ),
            body(
                json!({ "status": "success", "data": { "resultType": "vector", "result": [{ "metric": {} }] } }),
            ),
            body(json!({ "status": "partial", "data": null })),
        ];

        for case in cases {
            let result = parse_answer(200, &case, 10);
            assert!(
                matches!(result, Err(PrometheusError::Malformed(_))),
                "{}: {result:?}",
                String::from_utf8_lossy(&case)
            );
        }
    }
}
