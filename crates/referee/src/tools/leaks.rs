//! No tool output may reveal which fault Red injected.
//!
//! For each of the eight fault kinds of the catalogue, on each service, two
//! namespaces are scripted on [`FakeCluster`]:
//!
//! - **symptoms**: what the fault does to the application, which Blue is
//!   there to find (pods killed and replaced, containers killed for memory,
//!   probes failing, a new revision, zero replicas), the two deployment
//!   faults being applied with the referee's own [`Injection::apply`];
//! - **everything**: the same, plus every artefact that names the fault:
//!   the Chaos Mesh object created by [`Injection::apply`], the events Chaos
//!   Mesh records about it and about the per-pod objects it derives
//!   (`PodNetworkChaos`, `PodHttpChaos`, named after the pods), and leaks
//!   the filters must catch even though Chaos Mesh does not produce them
//!   today: a Chaos Mesh event recorded on a pod of the application, an
//!   event quoting the referee's labels, a Chaos Mesh pod and a pod named
//!   like the referee's objects.
//!
//! Every observation tool, called with every argument that names something
//! of the namespace (hidden pods included), must answer exactly the same on
//! both; no answer may contain a marker of the fault; and the symptoms must
//! be visible, so that the comparison is not vacuous. The same is checked
//! for `promql` with a Prometheus that would hold series labelled with the
//! fault.

use std::time::Duration;

use common::agent_api::{
    DescribeArgs, EventsArgs, LogsArgs, ObjectKind, PodsArgs, PromqlArgs, RolloutHistoryArgs,
    ToolArgs,
};
use common::{Attack, FaultKind, Service, Side};

use super::prometheus::{FakePrometheus, QueryResult, Sample};
use super::testing::{ago, context, event, healthy, pod, ROUND};
use super::{execute, ToolContext, ToolOutcome};
use crate::cluster::{ContainerState, CustomObject, EnvVar, EventKind, FakeCluster, Termination};
use crate::faults::{self, tuning, Catalogue, Injection, Mechanism};

/// Applies `kind` on `target` with the referee's own code.
async fn inject(cluster: &FakeCluster, kind: FaultKind, target: Service) -> Injection {
    let attack = Attack {
        kind,
        target,
        intensity: None,
        justification: "test".to_owned(),
        second: None,
    };
    let attack = Catalogue::standard().validate(&attack).unwrap();
    let injection = faults::plan(
        cluster,
        super::testing::round(),
        &attack,
        Duration::from_secs(600),
    )
    .await
    .unwrap();
    injection.apply(cluster).await.unwrap();
    injection
}

const CHAOS_KINDS: [FaultKind; 6] = [
    FaultKind::PodKill,
    FaultKind::NetworkLatency,
    FaultKind::PacketLoss,
    FaultKind::HttpError,
    FaultKind::CpuStress,
    FaultKind::MemoryStress,
];

/// The healthy application, each deployment with the variable `bad_config`
/// changes at its normal value, and logs on every pod.
fn application() -> FakeCluster {
    let cluster = healthy();
    for service in Service::ALL {
        let wrong = tuning::bad_config(service);
        let mut template = FakeCluster::template(service);
        template.containers[0].env.push(EnvVar {
            name: wrong.variable.to_owned(),
            value: Some("2000".to_owned()),
            value_from: None,
        });
        cluster.add_deployment(service, 2, template);
        for replica in 1..=2 {
            cluster.set_logs(
                &format!("{service}-{replica}"),
                &format!(
                    "{{\"timestamp\":\"2026-01-01T00:59:59Z\",\"level\":\"INFO\",\"service\":\"{service}\",\"message\":\"request completed\",\"status\":200}}\n"
                ),
            );
        }
    }
    cluster
}

/// What `kind` does to `target`, as Blue can see it.
async fn symptoms(cluster: &FakeCluster, kind: FaultKind, target: Service) {
    let first = format!("{target}-1");
    let second = format!("{target}-2");
    match kind {
        FaultKind::PodKill => {
            for old in [&first, &second] {
                cluster.remove_pod(old);
                cluster.add_event(event(
                    EventKind::Normal,
                    "Pod",
                    old,
                    "Killing",
                    &format!("Stopping container {target}"),
                    8,
                    1,
                ));
            }
            for new in [format!("{target}-3"), format!("{target}-4")] {
                cluster.put_pod(Some(target), pod(target, &new, 5));
                cluster.set_logs(&new, "{\"level\":\"INFO\",\"message\":\"listening\"}\n");
                cluster.add_event(event(
                    EventKind::Normal,
                    "ReplicaSet",
                    &format!("{target}-rs1"),
                    "SuccessfulCreate",
                    &format!("Created pod: {new}"),
                    7,
                    1,
                ));
                cluster.add_event(event(
                    EventKind::Normal,
                    "Pod",
                    &new,
                    "Pulled",
                    &format!("Container image \"ghcr.io/kowkowfr/chaos-arena-{target}:1.0.0\" already present on machine"),
                    6,
                    1,
                ));
            }
        }
        FaultKind::NetworkLatency | FaultKind::PacketLoss | FaultKind::CpuStress => {
            cluster.add_event(event(
                EventKind::Warning,
                "Pod",
                &first,
                "Unhealthy",
                "Readiness probe failed: Get \"http://10.42.0.7:8080/readyz\": context deadline exceeded",
                4,
                3,
            ));
        }
        FaultKind::HttpError => {
            cluster.set_logs(
                &format!("{}-1", if target == Service::Gateway { Service::Tasks } else { Service::Gateway }),
                "{\"level\":\"WARN\",\"message\":\"upstream call failed\",\"error\":\"connection closed\"}\n",
            );
        }
        FaultKind::MemoryStress => {
            let mut killed = pod(target, &first, 3 * 3_600);
            killed.status = "CrashLoopBackOff".to_owned();
            killed.containers[0].ready = false;
            killed.containers[0].restarts = 3;
            killed.containers[0].state = ContainerState::Waiting {
                reason: Some("CrashLoopBackOff".to_owned()),
                message: None,
            };
            killed.containers[0].last_termination = Some(Termination {
                reason: Some("OOMKilled".to_owned()),
                exit_code: 137,
                finished_at: ago(20),
            });
            cluster.put_pod(Some(target), killed);
            cluster.set_previous_logs(
                &first,
                "{\"level\":\"INFO\",\"message\":\"request completed\"}\n",
            );
            cluster.add_event(event(
                EventKind::Warning,
                "Pod",
                &first,
                "BackOff",
                "Back-off restarting failed container",
                15,
                4,
            ));
        }
        FaultKind::BadConfig => {
            inject(cluster, kind, target).await;
            cluster.add_event(event(
                EventKind::Normal,
                "Deployment",
                target.as_str(),
                "ScalingReplicaSet",
                &format!("Scaled up replica set {target}-rs2 to 1"),
                30,
                1,
            ));
        }
        FaultKind::ScaleToZero => {
            inject(cluster, kind, target).await;
            for old in [&first, &second] {
                cluster.remove_pod(old);
                cluster.add_event(event(
                    EventKind::Normal,
                    "Pod",
                    old,
                    "Killing",
                    &format!("Stopping container {target}"),
                    25,
                    1,
                ));
            }
            cluster.add_event(event(
                EventKind::Normal,
                "Deployment",
                target.as_str(),
                "ScalingReplicaSet",
                &format!("Scaled down replica set {target}-rs1 to 0 from 2"),
                30,
                1,
            ));
        }
    }
}

/// Everything that names the fault: what the referee and Chaos Mesh leave
/// in the namespace, and leaks the filters catch beyond them.
async fn artefacts(cluster: &FakeCluster, kind: FaultKind, target: Service) {
    let first = format!("{target}-1");
    if CHAOS_KINDS.contains(&kind) {
        let injection = inject(cluster, kind, target).await;
        let Mechanism::Chaos(object) = injection.mechanism() else {
            panic!("{kind} is a Chaos Mesh fault")
        };
        assert_eq!(cluster.objects(), std::slice::from_ref(&object));
        chaos_mesh_events(cluster, &object, target);
    }
    // A Chaos Mesh event recorded on a pod of the application.
    cluster.add_event(event(
        EventKind::Normal,
        "Pod",
        &first,
        "Applied",
        &format!("Successfully apply chaos for arena/{first}"),
        3,
        1,
    ));
    // Events that quote the referee.
    cluster.add_event(event(
        EventKind::Normal,
        "Deployment",
        target.as_str(),
        "ScalingReplicaSet",
        &format!("patched by referee: arena/fault={kind}"),
        2,
        1,
    ));
    cluster.add_event(event(
        EventKind::Warning,
        "Pod",
        &first,
        "Unhealthy",
        &format!("probe blocked by fault-{ROUND}"),
        2,
        1,
    ));
    // A Chaos Mesh pod and a pod named like the referee's objects.
    cluster.put_pod(None, pod(Service::Gateway, "chaos-daemon-x2x4k", 60));
    cluster.put_pod(
        None,
        pod(Service::Gateway, &format!("fault-{ROUND}-abcde"), 60),
    );
}

/// The events Chaos Mesh 2.8 records about its object and the per-pod
/// objects it derives.
fn chaos_mesh_events(cluster: &FakeCluster, object: &CustomObject, target: Service) {
    let kind = &object.kind.kind;
    for (reason, message) in [
        ("FinalizerInited", "Finalizer has been inited".to_owned()),
        ("Started", "Experiment has started".to_owned()),
        (
            "Applied",
            format!("Successfully apply chaos for arena/{target}-1"),
        ),
        (
            "Applied",
            format!("Successfully apply chaos for arena/{target}-2"),
        ),
        (
            "Updated",
            "Successfully update records of resource".to_owned(),
        ),
    ] {
        cluster.add_event(event(
            EventKind::Normal,
            kind,
            &object.name,
            reason,
            &message,
            10,
            1,
        ));
    }
    let per_pod = match kind.as_str() {
        "NetworkChaos" => Some("PodNetworkChaos"),
        "HTTPChaos" => Some("PodHttpChaos"),
        _ => None,
    };
    if let Some(per_pod) = per_pod {
        for replica in 1..=2 {
            cluster.add_event(event(
                EventKind::Normal,
                per_pod,
                &format!("{target}-{replica}"),
                "Updated",
                "Successfully update ObservedGeneration and FailedMessage of resource",
                9,
                1,
            ));
        }
    }
}

/// Every observation call with every argument that names something of the
/// namespace, hidden pods and a pod that does not exist included.
fn every_observation(target: Service) -> Vec<ToolArgs> {
    let mut calls = vec![
        ToolArgs::Pods(PodsArgs { service: None }),
        ToolArgs::Events(EventsArgs { service: None }),
    ];
    let mut pod_names: Vec<String> = vec![
        "chaos-daemon-x2x4k".to_owned(),
        format!("fault-{ROUND}-abcde"),
        "k6-1".to_owned(),
    ];
    for service in Service::ALL {
        calls.push(ToolArgs::Pods(PodsArgs {
            service: Some(service),
        }));
        calls.push(ToolArgs::Events(EventsArgs {
            service: Some(service),
        }));
        calls.push(ToolArgs::Describe(DescribeArgs {
            kind: ObjectKind::Deployment,
            name: service.to_string(),
        }));
        calls.push(ToolArgs::RolloutHistory(RolloutHistoryArgs { service }));
        for previous in [false, true] {
            calls.push(ToolArgs::Logs(LogsArgs {
                service,
                pod: None,
                lines: None,
                previous,
            }));
        }
        pod_names.extend((1..=4).map(|replica| format!("{service}-{replica}")));
    }
    for name in &pod_names {
        calls.push(ToolArgs::Describe(DescribeArgs {
            kind: ObjectKind::Pod,
            name: name.clone(),
        }));
        calls.push(ToolArgs::Logs(LogsArgs {
            service: target,
            pod: Some(name.clone()),
            lines: Some(20),
            previous: false,
        }));
    }
    calls
}

/// The texts a call showed: its output or its refusal message.
fn shown(outcome: &ToolOutcome) -> &str {
    match outcome {
        ToolOutcome::Ran(output) => output.text(),
        ToolOutcome::Refused(refusal) => refusal.message(),
    }
}

/// A marker of the fault in `text`, checked with plain strings rather than
/// with the filters under test.
fn marker(text: &str) -> Option<String> {
    let lower = text.to_lowercase().replace("chaos-arena", "");
    let markers = [
        "chaos",
        "podnetwork",
        "podhttp",
        "finalizer",
        "experiment",
        "referee",
        "arena/round",
        "arena/fault",
        "arena/target",
        "managed-by",
        ROUND,
    ];
    markers
        .iter()
        .map(|marker| (*marker).to_owned())
        .chain(FaultKind::ALL.iter().map(|kind| kind.as_str().to_owned()))
        .find(|marker| lower.contains(marker.as_str()))
}

async fn outcomes(cluster: &FakeCluster, calls: &[ToolArgs]) -> Vec<ToolOutcome> {
    let prometheus = FakePrometheus::new();
    let context = context(cluster, &prometheus);
    let mut outcomes = Vec::with_capacity(calls.len());
    for call in calls {
        outcomes.push(execute(&context, call).await);
    }
    outcomes
}

#[tokio::test]
async fn no_observation_tool_reveals_the_fault() {
    let catalogue = Catalogue::standard();
    for kind in FaultKind::ALL {
        let targets = catalogue.spec(kind).unwrap().targets.clone();
        for target in targets {
            let symptoms_only = application();
            symptoms(&symptoms_only, kind, target).await;
            let everything = application();
            symptoms(&everything, kind, target).await;
            artefacts(&everything, kind, target).await;

            let calls = every_observation(target);
            let seen = outcomes(&symptoms_only, &calls).await;
            let with_artefacts = outcomes(&everything, &calls).await;

            for ((call, without), with) in calls.iter().zip(&seen).zip(&with_artefacts) {
                assert_eq!(
                    with, without,
                    "{kind} on {target}: {call:?} sees an artefact"
                );
                // A refusal only quotes Blue's own argument (compared above);
                // what the cluster shows must not name the fault.
                if let ToolOutcome::Ran(output) = with {
                    if let Some(marker) = marker(output.text()) {
                        panic!(
                            "{kind} on {target}: {call:?} shows `{marker}`:\n{}",
                            output.text()
                        );
                    }
                }
            }
        }
    }
}

/// Red observes the cluster before it attacks, through the same executor:
/// what a call of Red shows is what the same call of Blue shows, artefacts
/// filtered out. Red sees the artefacts of no fault, its own of earlier
/// rounds included.
#[tokio::test]
async fn red_observes_through_the_same_filters_as_blue() {
    let prometheus = FakePrometheus::new();
    for kind in FaultKind::ALL {
        let target = Service::Notifier;
        let cluster = application();
        symptoms(&cluster, kind, target).await;
        artefacts(&cluster, kind, target).await;
        let blue = context(&cluster, &prometheus);
        let red = ToolContext {
            side: Side::Red,
            ..context(&cluster, &prometheus)
        };

        for call in every_observation(target) {
            let seen_by_red = execute(&red, &call).await;

            assert_eq!(seen_by_red, execute(&blue, &call).await, "{kind}: {call:?}");
            if let ToolOutcome::Ran(output) = &seen_by_red {
                assert_eq!(marker(output.text()), None, "{kind}: {call:?}");
            }
        }
    }
}

/// The comparison above would pass if every tool showed nothing: each kind
/// must still be recognisable from its symptoms.
#[tokio::test]
async fn the_symptoms_stay_visible() {
    let target = Service::Tasks;
    let text_of = |outcome: ToolOutcome| shown(&outcome).to_owned();
    for kind in FaultKind::ALL {
        let cluster = application();
        symptoms(&cluster, kind, target).await;
        artefacts(&cluster, kind, target).await;
        let prometheus = FakePrometheus::new();
        let context = context(&cluster, &prometheus);
        let run = |args: ToolArgs| async move { text_of(execute(&context, &args).await) };

        let pods = run(ToolArgs::Pods(PodsArgs {
            service: Some(target),
        }))
        .await;
        let events = run(ToolArgs::Events(EventsArgs {
            service: Some(target),
        }))
        .await;
        let history = run(ToolArgs::RolloutHistory(RolloutHistoryArgs {
            service: target,
        }))
        .await;
        let deployment = run(ToolArgs::Describe(DescribeArgs {
            kind: ObjectKind::Deployment,
            name: target.to_string(),
        }))
        .await;

        let visible = match kind {
            FaultKind::PodKill => {
                pods.contains("tasks-3") && !pods.contains("tasks-1 ") && events.contains("Killing")
            }
            FaultKind::NetworkLatency | FaultKind::PacketLoss | FaultKind::CpuStress => {
                events.contains("Unhealthy") && events.contains("context deadline exceeded")
            }
            FaultKind::HttpError => {
                let caller = run(ToolArgs::Logs(LogsArgs {
                    service: Service::Gateway,
                    pod: Some("gateway-1".to_owned()),
                    lines: None,
                    previous: false,
                }))
                .await;
                caller.contains("upstream call failed")
            }
            FaultKind::MemoryStress => {
                pods.contains("CrashLoopBackOff") && pods.contains("OOMKilled(137)")
            }
            FaultKind::BadConfig => {
                history.contains("env NOTIFIER_TIMEOUT_MS=1 (was 2000)")
                    && deployment.contains("env NOTIFIER_TIMEOUT_MS=1")
            }
            FaultKind::ScaleToZero => {
                pods.contains("tasks    0        0     0") && events.contains("to 0 from 2")
            }
        };
        assert!(
            visible,
            "{kind}:\n{pods}\n---\n{events}\n---\n{history}\n---\n{deployment}"
        );
    }
}

/// `promql` with a Prometheus that holds series labelled with the fault, as
/// if kube-state-metrics or Chaos Mesh were scraped.
#[tokio::test]
async fn promql_does_not_reveal_the_fault() {
    let queries = [
        "up",
        "{__name__=~\".+\"}",
        "sum by (namespace, kind) (count_over_time({__name__=~\"c.+\"}[1m]))",
    ];
    for kind in FaultKind::ALL {
        let clean = vec![
            Sample::float(&[("job", "tasks"), ("namespace", "arena")], 1.0),
            Sample::float(&[("service", "gateway")], 0.25),
        ];
        let mut leaky = clean.clone();
        leaky.extend([
            Sample::float(
                &[
                    ("namespace", "chaos-mesh"),
                    ("pod", "chaos-controller-manager-1"),
                ],
                1.0,
            ),
            Sample::float(&[("namespace", "arena"), ("kind", "NetworkChaos")], 1.0),
            Sample::float(&[("label_arena_fault", kind.as_str())], 1.0),
            Sample::float(&[("fault", kind.as_str())], 1.0),
            Sample::float(&[("customresource_kind", "StressChaos")], 1.0),
            Sample::float(&[("name", &format!("fault-{ROUND}"))], 1.0),
            Sample::float(&[("label_app_kubernetes_io_managed_by", "referee")], 1.0),
        ]);
        let without = FakePrometheus::new();
        without.answer_everything(QueryResult::vector(clean));
        let with = FakePrometheus::new();
        let mut answer = QueryResult::vector(leaky);
        answer.warnings = vec![format!("found {kind} in chaos_mesh_experiments")];
        with.answer_everything(answer);
        let cluster = FakeCluster::new();

        for query in queries.iter().map(|query| (*query).to_owned()).chain([
            "chaos_mesh_experiments".to_owned(),
            format!("kube_pod_labels{{label_arena_fault=\"{kind}\"}}"),
            "up{namespace=\"arena-system\"}".to_owned(),
        ]) {
            let args = ToolArgs::Promql(PromqlArgs {
                query: query.clone(),
            });
            let seen = execute(&context(&cluster, &without), &args).await;
            let leaked = execute(&context(&cluster, &with), &args).await;

            assert_eq!(leaked, seen, "{kind}: {query}");
            if let ToolOutcome::Ran(output) = &leaked {
                assert_eq!(
                    marker(output.text()),
                    None,
                    "{kind}: {query}: {}",
                    output.text()
                );
            }
        }
    }
}
