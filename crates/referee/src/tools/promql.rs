//! `promql`: an instant query, rendered compactly.

use common::agent_api::PromqlArgs;
use common::RefusalReason;

use super::prometheus::{HttpPrometheus, Labels, Point, QueryData, QueryResult, SampleValue};
use super::secrecy::{forbids_query, hides_series, reveals};
use super::text::{clip, duration, is_invisible, number, quoted, width, Lines, Note};
use super::{Refusal, Run, ToolContext, MAX_OUTPUT_CHARS, MAX_QUERY_CHARS};

/// Most samples shown for one series of a range vector: the newest.
const MAX_POINTS: usize = 12;
/// Longest label value shown.
const MAX_LABEL_CHARS: usize = 120;
/// Longest line of a series.
const MAX_LINE_CHARS: usize = 400;
/// Most warnings, and most infos, shown.
const MAX_NOTES: usize = 3;
/// Functions after which Prometheus keeps the order of the series.
const SORTING: [&str; 4] = ["sort", "sort_desc", "sort_by_label", "sort_by_label_desc"];

pub(super) fn check(args: &PromqlArgs) -> Result<(), Refusal> {
    let query = &args.query;
    if query.trim().is_empty() {
        return Err(Refusal::new(
            RefusalReason::InvalidArguments,
            "query is empty: write a PromQL expression",
        ));
    }
    let length = width(query);
    if length > MAX_QUERY_CHARS {
        return Err(Refusal::new(
            RefusalReason::OutOfBounds,
            &format!("query must be at most {MAX_QUERY_CHARS} characters, got {length}"),
        ));
    }
    if query
        .chars()
        .any(|c| is_invisible(c) && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(Refusal::new(
            RefusalReason::InvalidArguments,
            "query contains control or invisible characters",
        ));
    }
    if forbids_query(query) {
        return Err(Refusal::new(
            RefusalReason::OutOfBounds,
            "promql reads the metrics of the target application only: \
             Chaos Mesh, the referee and arena-system are out of bounds",
        ));
    }
    Ok(())
}

pub(super) async fn run(context: &ToolContext<'_>, args: &PromqlArgs) -> Run {
    let result = context.prometheus.query(&args.query).await?;
    Ok(render(&result, keeps_order(&args.query)))
}

/// Whether the query sorts its result, in which case the order of
/// Prometheus is the answer and is kept.
fn keeps_order(query: &str) -> bool {
    let mut rest = query;
    while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic() || c == '_') {
        let word_end = rest[start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
            .map_or(rest.len(), |end| start + end);
        let word = &rest[start..word_end];
        let after = rest[word_end..].trim_start();
        if SORTING.contains(&word) && after.starts_with('(') {
            return true;
        }
        rest = &rest[word_end..];
    }
    false
}

fn render(result: &QueryResult, keep_order: bool) -> String {
    let notes: Vec<String> = result
        .warnings
        .iter()
        .filter(|warning| !reveals(warning))
        .take(MAX_NOTES)
        .map(|warning| format!("warning: {}", clip(warning, 200)))
        .chain(
            result
                .infos
                .iter()
                .filter(|info| !reveals(info))
                .take(MAX_NOTES)
                .map(|info| format!("info: {}", clip(info, 200))),
        )
        .collect();

    let (kind, mut series): (&str, Vec<(&Labels, String)>) = match &result.data {
        QueryData::Scalar(value) => {
            return with_notes(format!("scalar: {}", number(*value)), notes)
        }
        QueryData::String(text) => {
            return with_notes(format!("string: {}", quoted(text, 1_000)), notes);
        }
        QueryData::Vector(samples) => (
            "vector",
            samples
                .iter()
                .map(|sample| (&sample.labels, value(sample.value)))
                .collect(),
        ),
        QueryData::Matrix(series) => (
            "matrix",
            series
                .iter()
                .map(|series| (&series.labels, points(&series.points)))
                .collect(),
        ),
    };
    series.retain(|(labels, _)| !hides_series(labels));
    if !keep_order {
        series.sort_by(|a, b| a.0.cmp(b.0));
    }

    let mut header = format!("{kind}: {} series", series.len());
    if result.truncated {
        header.push_str(&format!(
            " (Prometheus has more: the referee reads the first {})",
            HttpPrometheus::MAX_SERIES
        ));
    } else if series.is_empty() {
        header.push_str(" (nothing matched at this instant)");
    } else if kind == "matrix" {
        header.push_str(", samples oldest first");
    }
    let items: Vec<String> = series
        .iter()
        .map(|(labels, value)| clip(&format!("{} {value}", name(labels)), MAX_LINE_CHARS))
        .collect();

    Lines {
        head: vec![header],
        drop_order: (0..items.len()).rev().collect(),
        items,
        tail: notes,
        note_at: Note::After,
        note: |dropped: &[usize]| format!("… {} more series not shown", dropped.len()),
    }
    .fit(MAX_OUTPUT_CHARS)
}

fn with_notes(first: String, notes: Vec<String>) -> String {
    Lines {
        head: vec![first],
        items: Vec::new(),
        tail: notes,
        drop_order: Vec::new(),
        note_at: Note::After,
        note: |_: &[usize]| String::new(),
    }
    .fit(MAX_OUTPUT_CHARS)
}

/// A series as Prometheus writes it: `name{label="value", ...}`, labels
/// sorted by name, `{}` when it has none.
fn name(labels: &Labels) -> String {
    let metric = labels
        .get("__name__")
        .map(|name| label_name(name))
        .unwrap_or_default();
    let pairs: Vec<String> = labels
        .iter()
        .filter(|(label, _)| *label != "__name__")
        .map(|(label, value)| format!("{}={}", label_name(label), quoted(value, MAX_LABEL_CHARS)))
        .collect();
    format!("{metric}{{{}}}", pairs.join(", "))
}

/// A metric or label name: as it is when it is a classic name, quoted
/// otherwise (Prometheus 3 accepts any UTF-8 name, quoted).
fn label_name(name: &str) -> String {
    let classic = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':');
    if classic {
        clip(name, 120)
    } else {
        quoted(name, 120)
    }
}

fn value(value: SampleValue) -> String {
    match value {
        SampleValue::Float(value) => number(value),
        SampleValue::Histogram { count, sum } => {
            format!("histogram(count={}, sum={})", number(count), number(sum))
        }
    }
}

/// The samples of a range: how many over how long, then the newest values.
fn points(points: &[Point]) -> String {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return "no sample".to_owned();
    };
    let span = duration((last.at - first.at).max(0.0).round() as u64);
    let shown: Vec<String> = points
        .iter()
        .skip(points.len().saturating_sub(MAX_POINTS))
        .map(|point| value(point.value))
        .collect();
    let samples = match points.len() {
        1 => "1 sample".to_owned(),
        count => format!("{count} samples over {span}"),
    };
    if points.len() > MAX_POINTS {
        format!("{samples}, last {MAX_POINTS}: {}", shown.join(" "))
    } else {
        format!("{samples}: {}", shown.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use common::agent_api::{PromqlArgs, ToolArgs};
    use common::RefusalReason;

    use super::keeps_order;
    use crate::tools::prometheus::{
        FakePrometheus, Point, PrometheusError, QueryData, QueryResult, RangeSeries, Sample,
        SampleValue,
    };
    use crate::tools::testing::{error_text, output, query, refusal};
    use crate::tools::{MAX_OUTPUT_CHARS, MAX_QUERY_CHARS};

    const ERRORS_BY_SERVICE: &str =
        "sum by (service) (rate(http_server_requests_total{status=~\"5..\"}[1m]))";

    fn promql(query: &str) -> ToolArgs {
        ToolArgs::Promql(PromqlArgs {
            query: query.to_owned(),
        })
    }

    async fn answer(result: QueryResult, expression: &str) -> String {
        let prometheus = FakePrometheus::new();
        prometheus.answer(expression, result);
        output(&query(&prometheus, promql(expression)).await)
    }

    #[tokio::test]
    async fn a_vector_one_series_per_line_sorted_by_labels() {
        let result = QueryResult::vector(vec![
            Sample::float(&[("service", "tasks")], 0.456_78),
            Sample::float(&[("service", "gateway")], 0.041_234),
            Sample::float(&[("service", "notifier")], 0.0),
        ]);

        assert_eq!(
            answer(result, ERRORS_BY_SERVICE).await,
            [
                "vector: 3 series",
                "{service=\"gateway\"} 0.04123",
                "{service=\"notifier\"} 0",
                "{service=\"tasks\"} 0.4568",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn metric_names_special_values_and_histograms() {
        let result = QueryResult::vector(vec![
            Sample::float(
                &[("__name__", "up"), ("job", "tasks"), ("namespace", "arena")],
                1.0,
            ),
            Sample::float(&[("__name__", "slo:gateway_latency_p95:30s")], f64::NAN),
            Sample::float(&[("le", "+Inf")], f64::INFINITY),
            Sample {
                labels: [("__name__".to_owned(), "latency".to_owned())].into(),
                value: SampleValue::Histogram {
                    count: 120.0,
                    sum: 3.5,
                },
            },
            Sample::float(&[("odd.name", "a\"b\nc")], -2.5),
        ]);

        assert_eq!(
            answer(result, "anything").await,
            [
                "vector: 5 series",
                "latency{} histogram(count=120, sum=3.5)",
                "slo:gateway_latency_p95:30s{} NaN",
                "up{job=\"tasks\", namespace=\"arena\"} 1",
                "{le=\"+Inf\"} +Inf",
                "{\"odd.name\"=\"a\\\"b\\nc\"} -2.5",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn a_scalar_a_string_and_an_empty_vector() {
        assert_eq!(
            answer(QueryResult::scalar(0.25), "scalar(x)").await,
            "scalar: 0.25"
        );
        assert_eq!(
            answer(
                QueryResult {
                    data: QueryData::String("hello\u{1b}[0m".to_owned()),
                    ..QueryResult::default()
                },
                "\"hello\""
            )
            .await,
            "string: \"hello\\u{1b}[0m\""
        );
        assert_eq!(
            answer(QueryResult::vector(vec![]), "absent_metric").await,
            "vector: 0 series (nothing matched at this instant)"
        );
    }

    #[tokio::test]
    async fn a_range_vector_shows_its_newest_samples() {
        let series = |pod: &str, count: usize| RangeSeries {
            labels: [("pod".to_owned(), pod.to_owned())].into(),
            points: (0..count)
                .map(|index| Point {
                    at: 1_000.0 + 5.0 * index as f64,
                    value: SampleValue::Float(index as f64 / 10.0),
                })
                .collect(),
        };
        let result = QueryResult {
            data: QueryData::Matrix(vec![
                series("tasks-2", 15),
                series("tasks-1", 3),
                series("tasks-3", 1),
            ]),
            ..QueryResult::default()
        };

        assert_eq!(
            answer(result, "up[1m]").await,
            [
                "matrix: 3 series, samples oldest first",
                "{pod=\"tasks-1\"} 3 samples over 10s: 0 0.1 0.2",
                "{pod=\"tasks-2\"} 15 samples over 70s, last 12: 0.3 0.4 0.5 0.6 0.7 0.8 0.9 1 1.1 1.2 1.3 1.4",
                "{pod=\"tasks-3\"} 1 sample: 0",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn a_sorted_query_keeps_the_order_of_prometheus() {
        let result = QueryResult::vector(vec![
            Sample::float(&[("service", "tasks")], 3.0),
            Sample::float(&[("service", "gateway")], 2.0),
        ]);

        let text = answer(result, "sort_desc(sum by (service) (x))").await;

        assert_eq!(
            text,
            "vector: 2 series\n{service=\"tasks\"} 3\n{service=\"gateway\"} 2"
        );
    }

    #[test]
    fn sorting_functions_are_recognised_as_calls() {
        assert!(keeps_order("sort(up)"));
        assert!(keeps_order("sort_desc (rate(x[1m]))"));
        assert!(keeps_order("topk(3, sort_by_label(up, \"pod\"))"));
        assert!(!keeps_order("up{sort=\"x\"}"));
        assert!(!keeps_order("resort(up)"));
        assert!(!keeps_order("sum by (service) (up)"));
        assert!(!keeps_order("topk(3, up)"));
    }

    #[tokio::test]
    async fn warnings_and_infos_follow_the_series() {
        let result = QueryResult {
            data: QueryData::Vector(vec![Sample::float(&[], 1.0)]),
            warnings: vec!["some samples could not be read".to_owned()],
            infos: vec!["PromQL info: metric might not be a counter".to_owned()],
            truncated: false,
        };

        assert_eq!(
            answer(result, "x").await,
            "vector: 1 series\n{} 1\nwarning: some samples could not be read\n\
             info: PromQL info: metric might not be a counter"
        );
    }

    #[tokio::test]
    async fn many_series_are_cut_and_counted() {
        let samples = (0..300)
            .map(|index| Sample::float(&[("pod", &format!("tasks-{index:03}"))], f64::from(index)))
            .collect();
        let result = QueryResult {
            data: QueryData::Vector(samples),
            truncated: true,
            ..QueryResult::default()
        };

        let text = answer(result, "x").await;

        assert!(text.chars().count() <= MAX_OUTPUT_CHARS);
        assert!(
            text.starts_with(
                "vector: 300 series (Prometheus has more: the referee reads the first 1000)"
            ),
            "{text}"
        );
        let note = text.lines().last().unwrap();
        let hidden: usize = note.split(' ').nth(1).unwrap().parse().unwrap();
        assert_eq!(text.lines().count() - 2 + hidden, 300);
        assert!(text.contains("{pod=\"tasks-000\"} 0"));
    }

    #[tokio::test]
    async fn series_and_notes_outside_the_application_are_left_out() {
        let result = QueryResult {
            data: QueryData::Vector(vec![
                Sample::float(&[("namespace", "arena"), ("pod", "tasks-1")], 1.0),
                Sample::float(
                    &[("namespace", "chaos-mesh"), ("pod", "chaos-daemon-1")],
                    1.0,
                ),
                Sample::float(&[("kind", "NetworkChaos")], 1.0),
                Sample::float(&[("label_arena_fault", "packet_loss")], 1.0),
            ]),
            warnings: vec!["metric chaos_mesh_experiments is stale".to_owned()],
            infos: vec![],
            truncated: false,
        };

        assert_eq!(
            answer(result, "{__name__=~\"c.+\"}").await,
            "vector: 1 series\n{namespace=\"arena\", pod=\"tasks-1\"} 1"
        );
    }

    #[tokio::test]
    async fn the_query_is_checked_before_it_is_sent() {
        let prometheus = FakePrometheus::new();
        let longest = format!("up{{job=\"{}\"}}", "a".repeat(MAX_QUERY_CHARS - 10));
        let too_long = format!("{longest}a");
        assert_eq!(longest.chars().count(), MAX_QUERY_CHARS);

        let cases = [
            (
                "",
                RefusalReason::InvalidArguments,
                "query is empty: write a PromQL expression".to_owned(),
            ),
            (
                "  \n ",
                RefusalReason::InvalidArguments,
                "query is empty: write a PromQL expression".to_owned(),
            ),
            (
                &too_long,
                RefusalReason::OutOfBounds,
                "query must be at most 2000 characters, got 2001".to_owned(),
            ),
            (
                "up\u{0}",
                RefusalReason::InvalidArguments,
                "query contains control or invisible characters".to_owned(),
            ),
            (
                "up{job=\"a\u{202e}b\"}",
                RefusalReason::InvalidArguments,
                "query contains control or invisible characters".to_owned(),
            ),
            (
                "chaos_mesh_experiments",
                RefusalReason::OutOfBounds,
                "promql reads the metrics of the target application only: Chaos Mesh, the referee \
                 and arena-system are out of bounds"
                    .to_owned(),
            ),
        ];
        for (expression, reason, message) in cases {
            assert_eq!(
                refusal(&query(&prometheus, promql(expression)).await),
                (reason, message),
                "{expression:?}"
            );
        }
        assert_eq!(prometheus.queries(), Vec::<String>::new());

        output(&query(&prometheus, promql(&longest)).await);
        output(&query(&prometheus, promql("sum(\n  rate(x[1m])\t)")).await);
        assert_eq!(prometheus.queries().len(), 2);
    }

    /// The tool end to end on a real Prometheus that scrapes itself, when
    /// `REFEREE_TEST_PROMETHEUS_URL` points at one (see the client's test).
    #[tokio::test]
    #[ignore = "needs a running Prometheus: set REFEREE_TEST_PROMETHEUS_URL"]
    async fn against_a_real_prometheus() {
        let base = std::env::var("REFEREE_TEST_PROMETHEUS_URL").unwrap();
        let prometheus =
            crate::tools::prometheus::HttpPrometheus::new(&base.parse().unwrap()).unwrap();
        let cluster = crate::cluster::FakeCluster::new();
        let context = crate::tools::ToolContext {
            cluster: &cluster,
            prometheus: &prometheus,
            round: crate::tools::testing::round(),
            side: common::Side::Blue,
            now: crate::tools::testing::now(),
        };
        let run = |expression: &'static str| async move {
            let outcome = crate::tools::execute(&context, &promql(expression)).await;
            println!(
                "$ {expression}\n{}\n",
                super::super::testing::shown_text(&outcome)
            );
            outcome
        };

        let up = output(&run("up").await);
        assert!(
            up.starts_with(
                "vector: 1 series\nup{instance=\"127.0.0.1:19090\", job=\"prometheus\"} 1"
            ),
            "{up}"
        );
        let range = output(&run("up[5s]").await);
        assert!(
            range.starts_with("matrix: 1 series, samples oldest first\nup{"),
            "{range}"
        );
        let info = output(&run("rate(prometheus_build_info[1m])").await);
        assert!(
            info.contains("\ninfo: PromQL info: metric might not be a counter"),
            "{info}"
        );
        let many = output(&run("{__name__=~\"prometheus_.+\"}").await);
        assert!(
            many.chars().count() <= MAX_OUTPUT_CHARS && many.ends_with("more series not shown"),
            "{many}"
        );
        let scalar = output(&run("scalar(sum(up))").await);
        assert_eq!(scalar, "scalar: 1");
        let error = error_text(&run("sum(").await);
        assert_eq!(
            error,
            "promql failed: bad_data: invalid parameter \"query\": 1:5: parse error: unclosed left parenthesis"
        );
    }

    #[tokio::test]
    async fn an_error_of_prometheus_is_an_error_result() {
        let prometheus = FakePrometheus::new();
        prometheus.fail_next(PrometheusError::Query {
            error_type: "bad_data".to_owned(),
            message: "invalid parameter \"query\": 1:4: parse error: unexpected end of input"
                .to_owned(),
        });
        prometheus.fail_next(PrometheusError::Timeout(Duration::from_secs(12)));
        prometheus.fail_next(PrometheusError::Unreachable(
            "error sending request: connection refused".to_owned(),
        ));

        assert_eq!(
            error_text(&query(&prometheus, promql("sum(")).await),
            "promql failed: bad_data: invalid parameter \"query\": 1:4: parse error: unexpected end of input"
        );
        assert_eq!(
            error_text(&query(&prometheus, promql("up")).await),
            "promql failed: no answer from Prometheus within 12 s"
        );
        assert_eq!(
            error_text(&query(&prometheus, promql("up")).await),
            "promql failed: cannot reach Prometheus: error sending request: connection refused"
        );
    }
}
