//! What Blue must not be shown: the referee's work, as opposed to its
//! effects.
//!
//! A fault leaves two kinds of traces. Its **symptoms** (a killed pod, a new
//! revision, a container killed for memory, a deployment at zero replicas,
//! slow or failing requests) are what Blue is there to find, and every tool
//! shows them. Its **artefacts** name it: the Chaos Mesh object the referee
//! created (`NetworkChaos fault-<round id>`, labelled `arena/fault:
//! network_latency`), the per-pod objects Chaos Mesh derives from it
//! (`PodNetworkChaos`, `PodHttpChaos`), the events Chaos Mesh records about
//! them (`Applied`, "Successfully apply chaos for arena/tasks-1"), and any
//! metric labelled with them. No tool shows an artefact.
//!
//! The filters are silent: a hidden event or series is not counted and no
//! line says that something was hidden, because "something was hidden" would
//! itself tell a Chaos Mesh fault from a deployment fault. A refusal caused
//! by a hidden name reads exactly like the refusal of a name that does not
//! exist.
//!
//! Rules, each applied wherever its kind of data appears:
//!
//! - **Events** are shown only when they are about a built-in kind of the
//!   application ([`EVENT_KINDS`]): every Chaos Mesh kind is left out
//!   whatever its name. On top of that, an event with a reason only Chaos
//!   Mesh uses, or whose reason, object or message [reveals](reveals) the
//!   referee, is left out.
//! - **Pods** whose name reveals the referee or Chaos Mesh are left out of
//!   `pods`, and treated as missing by `describe` and `logs`. The referee
//!   creates no pod today; this keeps a future one out of sight.
//! - **PromQL**: a query that names Chaos Mesh, the referee or its namespace
//!   is refused; a series from another namespace than `arena`, or one with a
//!   label that reveals the referee or names a fault kind, is left out of
//!   the answer. This cannot be complete: a query can aggregate the labels
//!   away or spell a name with a regular expression. What makes `promql`
//!   safe is that Prometheus stores no series naming a fault (no
//!   kube-state-metrics, Chaos Mesh not scraped, the referee exports no
//!   metric); the filters are a second line.
//!
//! Logs are the application's own output and are never filtered: hiding a
//! line would be tampering with the evidence, and nothing in the cluster
//! writes the fault into them.

use std::collections::BTreeMap;

use common::FaultKind;

use crate::cluster::{Event, ARENA_NAMESPACE};

/// The kinds of object whose events Blue sees: the built-in kinds the
/// application is made of. Chaos Mesh records its events on its own objects,
/// none of which is here.
pub(crate) const EVENT_KINDS: [&str; 13] = [
    "Pod",
    "Deployment",
    "ReplicaSet",
    "StatefulSet",
    "DaemonSet",
    "Job",
    "CronJob",
    "Service",
    "Endpoints",
    "EndpointSlice",
    "HorizontalPodAutoscaler",
    "PodDisruptionBudget",
    "PersistentVolumeClaim",
];

/// Event reasons that only Chaos Mesh records (its `recorder` package,
/// 2.8). Its generic ones (`Started`, `Failed`, `Updated`, `Deleted`) are
/// also used by Kubernetes on pods and are left to the other rules.
const CHAOS_MESH_REASONS: [&str; 9] = [
    "FinalizerInited",
    "FinalizerRemoved",
    "Applied",
    "Recovered",
    "TimeUp",
    "Paused",
    "NotSupported",
    "MissSchedule",
    "Spawned",
];

/// Names that only the referee's own objects and namespace carry: its
/// namespace, its labels (as Kubernetes and as Prometheus write them) and
/// its name.
const REFEREE_MARKERS: [&str; 8] = [
    "referee",
    "arena-system",
    "arena/round",
    "arena/fault",
    "arena/target",
    "arena_round",
    "arena_fault",
    "arena_target",
];

/// Prefix of the name of every object the referee creates, followed by the
/// id of the round.
const OBJECT_PREFIX: &str = "fault-";

/// Whether `text` names Chaos Mesh or the referee: the word `chaos` in any
/// case outside the project name `chaos-arena`, one of the referee's
/// markers, or the name of one of its objects (`fault-<round id>`).
pub(crate) fn reveals(text: &str) -> bool {
    let lower = text.to_lowercase();
    let outside_project = lower.replace("chaos-arena", "").replace("chaos_arena", "");
    outside_project.contains("chaos")
        || REFEREE_MARKERS.iter().any(|marker| lower.contains(marker))
        || names_an_object(&lower)
}

/// Whether `lower` holds a word starting with `fault-` and eight hexadecimal
/// digits: the start of `fault-<round id>`, round ids being UUIDs.
fn names_an_object(lower: &str) -> bool {
    lower.match_indices(OBJECT_PREFIX).any(|(start, _)| {
        let starts_a_word = lower[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let mut id = lower[start + OBJECT_PREFIX.len()..].chars();
        starts_a_word && (0..8).all(|_| id.next().is_some_and(|c| c.is_ascii_hexdigit()))
    })
}

/// Whether `text` is the name of a fault kind (`network_latency`, ...).
fn is_fault_kind(text: &str) -> bool {
    FaultKind::ALL.iter().any(|kind| kind.as_str() == text)
}

/// Whether the event must be left out of every output.
pub(crate) fn hides_event(event: &Event) -> bool {
    !EVENT_KINDS.contains(&event.object_kind.as_str())
        || CHAOS_MESH_REASONS.contains(&event.reason.as_str())
        || [
            &event.reason,
            &event.message,
            &event.object_kind,
            &event.object_name,
        ]
        .iter()
        .any(|text| reveals(text))
}

/// Whether the pod must be left out of every output.
pub(crate) fn hides_pod(name: &str) -> bool {
    reveals(name)
}

/// Whether a series of a PromQL answer must be left out.
pub(crate) fn hides_series(labels: &BTreeMap<String, String>) -> bool {
    labels
        .get("namespace")
        .is_some_and(|namespace| namespace != ARENA_NAMESPACE)
        || labels
            .iter()
            .any(|(name, value)| reveals(name) || reveals(value) || is_fault_kind(value))
}

/// Whether the PromQL query names something outside the target
/// application: Chaos Mesh, the referee or its namespace.
pub(crate) fn forbids_query(query: &str) -> bool {
    reveals(query)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use common::FaultKind;

    use super::{forbids_query, hides_event, hides_pod, hides_series, reveals, EVENT_KINDS};
    use crate::cluster::{Event, EventKind};
    use crate::faults::chaos;

    const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

    fn event(object_kind: &str, object_name: &str, reason: &str, message: &str) -> Event {
        Event {
            kind: EventKind::Normal,
            reason: reason.to_owned(),
            message: message.to_owned(),
            object_kind: object_kind.to_owned(),
            object_name: object_name.to_owned(),
            count: 1,
            last_seen: None,
        }
    }

    fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn reveals_chaos_mesh_but_not_the_project() {
        for text in [
            "NetworkChaos",
            "podnetworkchaos",
            "chaos-mesh.org/v1alpha1",
            "Successfully apply chaos for arena/tasks-1",
            "chaos-daemon-x2x4k",
            "CHAOS",
        ] {
            assert!(reveals(text), "{text}");
        }
        for text in [
            "ghcr.io/kowkowfr/chaos-arena-tasks:3f9c1e2",
            "app.kubernetes.io/part-of=chaos-arena",
            "chaos_arena",
            "Pulling image \"ghcr.io/kowkowfr/chaos-arena-gateway:1.0.0\"",
        ] {
            assert!(!reveals(text), "{text}");
        }
        assert!(reveals("chaos-arenachaos"));
    }

    #[test]
    fn reveals_the_referee_and_its_objects() {
        for text in [
            format!("fault-{ROUND}"),
            chaos::ROUND_LABEL.to_owned(),
            chaos::FAULT_LABEL.to_owned(),
            chaos::TARGET_LABEL.to_owned(),
            "label_arena_fault".to_owned(),
            "system:serviceaccount:arena-system:referee".to_owned(),
            "Referee".to_owned(),
        ] {
            assert!(reveals(&text), "{text}");
        }
        for text in [
            "default-backoff",
            "default-0193a0c2",
            "fault-tolerant",
            "fault-0193",
            "faulty",
            "arena",
        ] {
            assert!(!reveals(text), "{text}");
        }
    }

    #[test]
    fn the_labels_of_every_referee_object_are_recognised() {
        for kind in FaultKind::ALL {
            let round = ROUND.parse().unwrap();
            for (name, value) in chaos::labels(round, kind, common::Service::Tasks) {
                let pair = format!("{name}={value}");
                // The part-of label is shared with the application; every
                // other label of the referee's objects names it.
                if name != chaos::PART_OF_LABEL {
                    assert!(reveals(&pair), "{pair}");
                }
            }
            assert!(reveals(&chaos::object_name(round)));
        }
    }

    #[test]
    fn events_about_chaos_mesh_objects_are_hidden_whatever_they_say() {
        let name = format!("fault-{ROUND}");
        for kind in ["NetworkChaos", "PodChaos", "HTTPChaos", "StressChaos"] {
            assert!(hides_event(&event(
                kind,
                &name,
                "Started",
                "Experiment has started"
            )));
        }
        // Per-pod objects carry the name of the pod they act on.
        for kind in [
            "PodNetworkChaos",
            "PodHttpChaos",
            "PodIOChaos",
            "Schedule",
            "Workflow",
        ] {
            assert!(hides_event(&event(kind, "tasks-1", "Updated", "")));
        }
    }

    #[test]
    fn events_of_the_application_are_kept() {
        let kept = [
            event(
                "Pod",
                "tasks-1",
                "BackOff",
                "Back-off restarting failed container tasks",
            ),
            event("Pod", "tasks-1", "Killing", "Stopping container tasks"),
            event("Pod", "tasks-1", "Started", "Started container tasks"),
            event("Pod", "tasks-1", "Failed", "Error: ImagePullBackOff"),
            event(
                "Pod",
                "tasks-1",
                "Pulled",
                "Successfully pulled image \"ghcr.io/kowkowfr/chaos-arena-tasks:3f9c1e2\"",
            ),
            event(
                "Deployment",
                "tasks",
                "ScalingReplicaSet",
                "Scaled down replica set tasks-5d4f7 to 0 from 1",
            ),
            event(
                "ReplicaSet",
                "tasks-5d4f7",
                "SuccessfulCreate",
                "Created pod: tasks-5d4f7-x2x4k",
            ),
        ];

        for event in kept {
            assert!(!hides_event(&event), "{event:?}");
        }
        assert!(EVENT_KINDS.contains(&"Pod"));
    }

    #[test]
    fn events_that_reveal_the_fault_on_an_application_object_are_hidden() {
        let hidden = [
            event(
                "Pod",
                "tasks-1",
                "Applied",
                "Successfully apply chaos for arena/tasks-1",
            ),
            event("Pod", "tasks-1", "Recovered", ""),
            event(
                "Pod",
                "tasks-1",
                "Unhealthy",
                "injected by NetworkChaos fault-0193a0c2",
            ),
            event(
                "Deployment",
                "tasks",
                "ScalingReplicaSet",
                "arena/fault=scale_to_zero",
            ),
            event("Pod", &format!("fault-{ROUND}-abcde"), "Scheduled", ""),
        ];

        for event in hidden {
            assert!(hides_event(&event), "{event:?}");
        }
    }

    #[test]
    fn pods_of_chaos_mesh_or_of_the_referee_are_hidden() {
        assert!(hides_pod("chaos-daemon-x2x4k"));
        assert!(hides_pod(&format!("fault-{ROUND}-x2x4k")));
        assert!(!hides_pod("tasks-5d4f7-x2x4k"));
        assert!(!hides_pod("chaos-arena-load-7d9f8"));
        assert!(!hides_pod("k6-7d9f8-abcde"));
    }

    #[test]
    fn series_outside_the_application_are_hidden() {
        let hidden = [
            labels(&[("namespace", "chaos-mesh"), ("pod", "chaos-daemon-1")]),
            labels(&[("namespace", "arena-system"), ("pod", "postgres-0")]),
            labels(&[("namespace", "monitoring")]),
            labels(&[("namespace", "arena"), ("kind", "NetworkChaos")]),
            labels(&[("pod", "chaos-controller-manager-1")]),
            labels(&[("label_arena_fault", "network_latency")]),
            labels(&[("fault", "packet_loss")]),
            labels(&[("label_app_kubernetes_io_managed_by", "referee")]),
        ];
        let kept = [
            labels(&[]),
            labels(&[("service", "tasks")]),
            labels(&[
                ("namespace", "arena"),
                ("pod", "tasks-1"),
                ("container", "tasks"),
            ]),
            labels(&[("image", "ghcr.io/kowkowfr/chaos-arena-tasks:3f9c1e2")]),
        ];

        for labels in hidden {
            assert!(hides_series(&labels), "{labels:?}");
        }
        for labels in kept {
            assert!(!hides_series(&labels), "{labels:?}");
        }
    }

    #[test]
    fn queries_about_chaos_mesh_or_the_referee_are_forbidden() {
        for query in [
            "chaos_mesh_experiments",
            "sum by (kind) (chaos_controller_manager_chaos_experiments)",
            "up{namespace=\"chaos-mesh\"}",
            "container_memory_working_set_bytes{namespace=\"arena-system\"}",
            "up{job=\"referee\"}",
            "kube_pod_labels{label_arena_fault!=\"\"}",
        ] {
            assert!(forbids_query(query), "{query}");
        }
        for query in [
            "slo:gateway_error_rate:30s",
            "sum by (service) (rate(http_server_requests_total{status=~\"5..\"}[1m]))",
            "container_memory_working_set_bytes{namespace=\"arena\", image=~\".*chaos-arena.*\"}",
            "up{job=\"tasks\"}",
        ] {
            assert!(!forbids_query(query), "{query}");
        }
    }
}
