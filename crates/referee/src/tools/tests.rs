//! Tests of the executor: the outcome types, the refusal-versus-error rule
//! for the observation tools, the logs, and the contract of the runbook.

use std::time::Duration;

use common::agent_api::{
    DescribeArgs, EventsArgs, LogsArgs, ObjectKind, PodsArgs, PromqlArgs, RolloutHistoryArgs,
    ToolArgs,
};
use common::{
    Diagnosis, FaultKind, RefusalReason, Service, ToolCallId, ToolName, ToolResult, ToolVerdict,
};
use serde_json::{json, Value};

use super::prometheus::{FakePrometheus, PrometheusError};
use super::testing::{call, class, context, error_text, healthy, refusal, Class, LogCapture};
use super::{
    check, execute, storable_args, storable_tool, summary, text, Refusal, ToolOutcome, ToolOutput,
    MAX_OUTPUT_CHARS,
};
use crate::cluster::{ClusterError, FakeCluster, Operation};

fn call_id() -> ToolCallId {
    "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02".parse().unwrap()
}

fn logs(pod: Option<&str>, lines: Option<u32>) -> ToolArgs {
    ToolArgs::Logs(LogsArgs {
        service: Service::Tasks,
        pod: pod.map(str::to_owned),
        lines,
        previous: false,
    })
}

fn promql(query: &str) -> ToolArgs {
    ToolArgs::Promql(PromqlArgs {
        query: query.to_owned(),
    })
}

fn events() -> ToolArgs {
    ToolArgs::Events(EventsArgs { service: None })
}

#[test]
fn an_executed_call_is_allowed_and_has_a_result() {
    let outcome = ToolOutcome::Ran(ToolOutput::new("SERVICE ...", false));

    assert_eq!(outcome.verdict(), ToolVerdict::Allowed);
    assert_eq!(
        outcome.result(call_id()),
        Some(ToolResult {
            call_id: call_id(),
            output: "SERVICE ...".to_owned(),
            is_error: false,
            diagnosis: None,
        })
    );
}

#[test]
fn a_failed_call_is_allowed_and_its_result_is_an_error() {
    let outcome = ToolOutcome::Ran(ToolOutput::new("events failed: timeout", true));

    assert_eq!(outcome.verdict(), ToolVerdict::Allowed);
    assert!(outcome.result(call_id()).unwrap().is_error);
}

#[test]
fn a_refused_call_has_a_verdict_and_no_result() {
    let outcome = ToolOutcome::Refused(Refusal::new(
        RefusalReason::OutOfBounds,
        "lines must be at least 1 (the referee reads at most 500)",
    ));

    assert_eq!(
        outcome.verdict(),
        ToolVerdict::Refused {
            reason: RefusalReason::OutOfBounds,
            message: "lines must be at least 1 (the referee reads at most 500)".to_owned(),
        }
    );
    assert_eq!(outcome.result(call_id()), None);
}

#[test]
fn an_output_is_bounded_and_escaped_whatever_it_is_given() {
    let output = ToolOutput::new(
        &format!("a\0b\u{1b}c\nline\r\n{}", "x".repeat(5_000)),
        false,
    );

    assert!(output.text().chars().count() <= MAX_OUTPUT_CHARS);
    assert!(output.text().starts_with("a\\u{0}b\\u{1b}c\nline\\r\n"));
    assert!(output.text().ends_with("… output cut at 2000 characters"));
}

#[tokio::test]
async fn the_cause_of_a_failure_stays_on_one_line() {
    let cluster = healthy();
    cluster.fail_next(
        Operation::ListEvents,
        ClusterError::Invalid("line one\nline two\u{1b}[0m".to_owned()),
    );

    let outcome = call(&cluster, events()).await;

    assert_eq!(
        error_text(&outcome),
        "events failed: rejected by the API server: line one\\nline two\\u{1b}[0m"
    );
}

#[test]
fn a_failure_names_the_tool_and_keeps_its_cause_on_one_line() {
    let output = ToolOutput::failure(&ToolName::Scale, "no answer\nwithin 25 s\0");

    assert!(output.is_error());
    assert_eq!(output.text(), "scale failed: no answer\\nwithin 25 s\\u{0}");
}

#[test]
fn stored_arguments_have_their_nul_escaped_and_nothing_else_changed() {
    let sent = json!({
        "query": "up\u{0}",
        "service": "tasks",
        "lines": 50,
        "previous": false,
        "pod": null,
        "nested": { "a\u{0}b": ["x\u{0}", 1, { "deep": "\u{0}\u{0}" }] },
        "escape": "\u{1b}[2J and \\ stay as sent"
    });

    let stored = storable_args(sent.as_object().unwrap());

    assert_eq!(
        Value::Object(stored.clone()),
        json!({
            "query": "up\\u{0}",
            "service": "tasks",
            "lines": 50,
            "previous": false,
            "pod": null,
            "nested": { "a\\u{0}b": ["x\\u{0}", 1, { "deep": "\\u{0}\\u{0}" }] },
            "escape": "\u{1b}[2J and \\ stay as sent"
        })
    );
    assert!(!serde_json::to_string(&stored).unwrap().contains("\\u0000"));
    // The escape of the outputs, exactly.
    assert_eq!(stored["query"], json!(format!("up{}", text::escape("\0"))));
    // Arguments without NUL are kept as they are.
    let clean = json!({ "service": "tasks", "replicas": 3 });
    assert_eq!(
        Value::Object(storable_args(clean.as_object().unwrap())),
        clean
    );
}

#[test]
fn a_stored_tool_name_has_its_nul_escaped() {
    assert_eq!(
        storable_tool(&ToolName::from("ex\u{0}ec")),
        ToolName::Other("ex\\u{0}ec".to_owned())
    );
    assert_eq!(storable_tool(&ToolName::Logs), ToolName::Logs);
    assert_eq!(
        storable_tool(&ToolName::from("exec")),
        ToolName::Other("exec".to_owned())
    );
}

#[test]
fn a_refusal_message_is_bounded_and_escaped() {
    let refusal = Refusal::new(
        RefusalReason::InvalidArguments,
        &format!("bad\0{}", "y".repeat(400)),
    );

    assert_eq!(refusal.message().chars().count(), super::MAX_MESSAGE_CHARS);
    assert!(refusal.message().starts_with("bad\\u{0}y"));
    assert!(!refusal.message().contains('\0'));
}

/// The rule for the observation tools: a refusal is decided from the
/// arguments (and, for a pod, from whether it exists); what Kubernetes or
/// Prometheus answer with an error is an executed call that failed; an
/// empty answer is an answer.
#[tokio::test]
async fn observations_follow_the_refusal_versus_error_rule() {
    let describe = |kind, name: &str| {
        ToolArgs::Describe(DescribeArgs {
            kind,
            name: name.to_owned(),
        })
    };

    let refused = [
        (logs(None, Some(0)), RefusalReason::OutOfBounds),
        (
            logs(Some("Bad_Name"), None),
            RefusalReason::InvalidArguments,
        ),
        (
            logs(Some("gateway-1"), None),
            RefusalReason::InvalidArguments,
        ),
        (
            describe(ObjectKind::Pod, "tasks-9"),
            RefusalReason::InvalidArguments,
        ),
        (
            describe(ObjectKind::Deployment, "postgres"),
            RefusalReason::InvalidArguments,
        ),
        (promql(""), RefusalReason::InvalidArguments),
        (promql(&"x".repeat(2_001)), RefusalReason::OutOfBounds),
        (
            promql("up{namespace=\"chaos-mesh\"}"),
            RefusalReason::OutOfBounds,
        ),
        (
            ToolArgs::Declare(Diagnosis {
                service: Service::Tasks,
                kind: FaultKind::PodKill,
            }),
            RefusalReason::ToolNotAllowed,
        ),
    ];
    for (args, reason) in refused {
        assert_eq!(
            class(&call(&healthy(), args.clone()).await),
            Class::Refused(reason),
            "{args:?}"
        );
    }

    // The cluster answered with an error: unreachable, a missing deployment.
    let cluster = healthy();
    cluster.fail_next(
        Operation::ListPods,
        ClusterError::Unreachable("down".to_owned()),
    );
    assert_eq!(class(&call(&cluster, logs(None, None)).await), Class::Error);
    let history = ToolArgs::RolloutHistory(RolloutHistoryArgs {
        service: Service::Tasks,
    });
    assert_eq!(
        class(&call(&FakeCluster::new(), history).await),
        Class::Error
    );

    // Prometheus answered with an error, even for a malformed expression:
    // the referee does not parse PromQL.
    let prometheus = FakePrometheus::new();
    prometheus.fail_next(PrometheusError::Query {
        error_type: "bad_data".to_owned(),
        message: "parse error".to_owned(),
    });
    prometheus.fail_next(PrometheusError::Timeout(Duration::from_secs(12)));
    let empty = FakeCluster::new();
    for _ in 0..2 {
        let outcome = execute(&context(&empty, &prometheus), &promql("sum(")).await;
        assert_eq!(class(&outcome), Class::Error);
    }

    // Everything else ran, an empty answer included.
    let cluster = healthy();
    let ok = [
        logs(None, None),
        logs(Some("tasks-1"), Some(1)),
        ToolArgs::Pods(PodsArgs { service: None }),
        events(),
        describe(ObjectKind::Pod, "tasks-1"),
        describe(ObjectKind::Deployment, "tasks"),
        promql("absent_metric"),
    ];
    for args in ok {
        assert_eq!(
            class(&call(&cluster, args.clone()).await),
            Class::Ok,
            "{args:?}"
        );
    }
}

#[tokio::test]
async fn check_applies_the_rules_without_touching_anything() {
    let cluster = healthy();
    let prometheus = FakePrometheus::new();
    let context = context(&cluster, &prometheus);
    let declare = ToolArgs::Declare(Diagnosis {
        service: Service::Tasks,
        kind: FaultKind::HttpError,
    });

    assert_eq!(
        check(&context, &logs(None, Some(0))).map_err(|refusal| refusal.reason()),
        Err(RefusalReason::OutOfBounds)
    );
    assert_eq!(check(&context, &logs(Some("tasks-9"), Some(3))), Ok(()));
    // `declare` has no bound here: it is graded elsewhere.
    assert_eq!(check(&context, &declare), Ok(()));
    assert_eq!(cluster.calls(), []);
    assert_eq!(prometheus.queries(), Vec::<String>::new());

    // `execute` refuses what `check` refuses, with the same words.
    let checked = check(&context, &promql("")).unwrap_err();
    assert_eq!(
        execute(&context, &promql("")).await,
        ToolOutcome::Refused(checked)
    );
}

#[tokio::test]
async fn refusals_are_logged_with_the_tool_the_side_and_the_reason() {
    let (captured, _guard) = LogCapture::start();
    let cluster = healthy();

    let outcome = call(&cluster, logs(Some("tasks-9"), None)).await;

    assert_eq!(refusal(&outcome).0, RefusalReason::InvalidArguments);
    let lines = captured.lines();
    let refused: Vec<_> = lines
        .iter()
        .filter(|line| line["fields"]["message"] == "tool call refused")
        .collect();
    assert_eq!(refused.len(), 1, "{lines:?}");
    let fields = &refused[0]["fields"];
    assert_eq!(refused[0]["level"], "WARN");
    assert_eq!(fields["tool"], "logs");
    assert_eq!(fields["side"], "blue");
    assert_eq!(fields["reason"], "invalid_arguments");
    assert_eq!(fields["round"], super::testing::ROUND);
    assert_eq!(
        fields["args"],
        "service=tasks pod=\"tasks-9\" lines=- previous=false"
    );
    assert_eq!(
        fields["detail"],
        "\"tasks-9\" is not a pod of tasks; its pods: tasks-1, tasks-2"
    );
}

#[tokio::test]
async fn failures_are_logged_and_large_arguments_are_summed_up() {
    let (captured, _guard) = LogCapture::start();
    let cluster = healthy();
    cluster.fail_next(
        Operation::ListEvents,
        ClusterError::Unreachable("down".to_owned()),
    );
    let huge = format!("sum(rate({}[1m]))", "x".repeat(1_500));

    call(&cluster, events()).await;
    call(&cluster, promql(&huge)).await;

    let lines = captured.lines();
    let failed = lines
        .iter()
        .find(|line| line["fields"]["message"] == "tool call failed")
        .unwrap();
    assert_eq!(failed["fields"]["tool"], "events");
    assert_eq!(
        failed["fields"]["error"],
        "events failed: cannot reach the API server: down"
    );
    let ran = lines
        .iter()
        .find(|line| line["fields"]["tool"] == "promql")
        .unwrap();
    let args = ran["fields"]["args"].as_str().unwrap();
    assert!(args.chars().count() < 120, "{args}");
    assert!(args.ends_with("(1515 chars)"), "{args}");
}

#[test]
fn summaries_name_the_arguments_briefly() {
    let cases = [
        (
            ToolArgs::Logs(LogsArgs {
                service: Service::Tasks,
                pod: Some("tasks-1".to_owned()),
                lines: None,
                previous: true,
            }),
            "service=tasks pod=\"tasks-1\" lines=- previous=true",
        ),
        (
            ToolArgs::Describe(DescribeArgs {
                kind: ObjectKind::Pod,
                name: "a\nb".to_owned(),
            }),
            "kind=pod name=\"a\\nb\"",
        ),
        (ToolArgs::Pods(PodsArgs { service: None }), "service=-"),
        (
            ToolArgs::Declare(Diagnosis {
                service: Service::Gateway,
                kind: FaultKind::BadConfig,
            }),
            "service=gateway kind=bad_config",
        ),
    ];

    for (args, expected) in cases {
        assert_eq!(summary(&args), expected);
    }
}

#[test]
fn the_executor_can_run_in_a_request_handler() {
    fn is_send<T: Send>(_: &T) {}

    let cluster = FakeCluster::new();
    let prometheus = FakePrometheus::new();
    let context = context(&cluster, &prometheus);
    let args = ToolArgs::Pods(PodsArgs { service: None });

    is_send(&execute(&context, &args));
}

/// What the runbook baseline (M4-11) reads, parsed the way the contract in
/// the module documentation says: a reference reader for the four signals.
mod runbook {
    use std::collections::BTreeMap;

    use common::agent_api::{PodsArgs, PromqlArgs, ToolArgs};
    use common::Service;

    use crate::cluster::{Cluster, ContainerState, Termination};
    use crate::tools::prometheus::{FakePrometheus, QueryResult, Sample};
    use crate::tools::testing::{ago, call, healthy, output, pod, query};

    const ERRORS: &str = "sum by (service) (rate(http_server_requests_total{status=~\"5..\"}[1m]))";

    #[derive(Debug, Default, PartialEq, Eq)]
    struct Signals {
        crash_loop: Vec<String>,
        oom_killed: Vec<String>,
        zero_replicas: Vec<String>,
    }

    /// A row of a table, keyed by the names of its columns.
    type Row = BTreeMap<String, String>;

    /// Splits the two tables of `pods` into their rows.
    fn tables(text: &str) -> (Vec<Row>, Vec<Row>) {
        let mut services = Vec::new();
        let mut pods = Vec::new();
        let mut header: Vec<String> = Vec::new();
        let mut in_pods = false;
        for line in text.lines() {
            if line.starts_with('…') || line == "no pod" {
                continue;
            }
            let cells: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            if cells.first().map(String::as_str) == Some("SERVICE") {
                header = cells;
                continue;
            }
            if cells.first().map(String::as_str) == Some("POD") {
                header = cells;
                in_pods = true;
                continue;
            }
            assert_eq!(
                cells.len(),
                header.len(),
                "a row has one cell per column: {line}"
            );
            let row = header.iter().cloned().zip(cells).collect();
            if in_pods {
                pods.push(row);
            } else {
                services.push(row);
            }
        }
        (services, pods)
    }

    fn signals(text: &str) -> Signals {
        let (services, pods) = tables(text);
        Signals {
            crash_loop: pods
                .iter()
                .filter(|row| row["STATUS"] == "CrashLoopBackOff")
                .map(|row| row["SERVICE"].clone())
                .collect(),
            oom_killed: pods
                .iter()
                .filter(|row| row["LAST_EXIT"].starts_with("OOMKilled("))
                .map(|row| row["SERVICE"].clone())
                .collect(),
            zero_replicas: services
                .iter()
                .filter(|row| row["DESIRED"] == "0")
                .map(|row| row["SERVICE"].clone())
                .collect(),
        }
    }

    /// The service of the series with the largest value.
    fn most_errors(text: &str) -> Option<String> {
        let mut lines = text.lines();
        assert!(lines.next()?.starts_with("vector: "), "{text}");
        lines
            .take_while(|line| {
                !line.starts_with('…')
                    && !line.starts_with("warning:")
                    && !line.starts_with("info:")
            })
            .filter_map(|line| {
                let (series, value) = line.rsplit_once(' ')?;
                let value: f64 = value.parse().ok()?;
                let service = series.split("service=\"").nth(1)?.split('"').next()?;
                Some((service.to_owned(), value))
            })
            .filter(|(_, value)| !value.is_nan())
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(service, _)| service)
    }

    #[tokio::test]
    async fn runbook_signals_can_be_read() {
        let cluster = healthy();
        // tasks: one pod crashing after being killed for memory.
        let mut crashing = pod(Service::Tasks, "tasks-1", 3_600);
        crashing.status = "CrashLoopBackOff".to_owned();
        crashing.containers[0].ready = false;
        crashing.containers[0].restarts = 2;
        crashing.containers[0].state = ContainerState::Waiting {
            reason: Some("CrashLoopBackOff".to_owned()),
            message: None,
        };
        crashing.containers[0].last_termination = Some(Termination {
            reason: Some("OOMKilled".to_owned()),
            exit_code: 137,
            finished_at: ago(30),
        });
        cluster.put_pod(Some(Service::Tasks), crashing);
        // notifier: scaled to zero.
        cluster.scale(Service::Notifier, 0).await.unwrap();
        cluster.remove_pod("notifier-1");
        cluster.remove_pod("notifier-2");
        // Enough pods of no service to make the output cut.
        for index in 0..80 {
            cluster.put_pod(None, pod(Service::Gateway, &format!("load-{index:02}"), 60));
        }

        let text = output(&call(&cluster, ToolArgs::Pods(PodsArgs { service: None })).await);

        assert!(text.contains("\n… "), "the output is cut: {text}");
        assert_eq!(
            signals(&text),
            Signals {
                crash_loop: vec!["tasks".to_owned()],
                oom_killed: vec!["tasks".to_owned()],
                zero_replicas: vec!["notifier".to_owned()],
            }
        );
        assert_eq!(
            signals(&output(
                &call(&healthy(), ToolArgs::Pods(PodsArgs { service: None })).await
            )),
            Signals::default()
        );
    }

    #[tokio::test]
    async fn the_service_with_the_most_errors_can_be_read() {
        let prometheus = FakePrometheus::new();
        let mut result = QueryResult::vector(vec![
            Sample::float(&[("service", "gateway")], 0.25),
            Sample::float(&[("service", "notifier")], f64::NAN),
            Sample::float(&[("service", "tasks")], 2.5),
        ]);
        result.warnings = vec!["9.5 is not a series".to_owned()];
        prometheus.answer(ERRORS, result);

        let text = output(
            &query(
                &prometheus,
                ToolArgs::Promql(PromqlArgs {
                    query: ERRORS.to_owned(),
                }),
            )
            .await,
        );

        assert_eq!(most_errors(&text).as_deref(), Some("tasks"), "{text}");
        assert_eq!(
            most_errors("vector: 0 series (nothing matched at this instant)"),
            None
        );
    }
}
