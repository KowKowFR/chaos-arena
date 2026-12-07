//! From Kubernetes objects to the referee's own types.
//!
//! Pure functions: they take what the API server returned and never do I/O,
//! so they are tested on JSON fixtures shaped like real API answers.

use std::collections::BTreeMap;

use common::{Service, Timestamp};
use k8s_openapi::api::apps::v1::{Deployment as KubeDeployment, ReplicaSet};
use k8s_openapi::api::core::v1::{
    ContainerState as KubeContainerState, ContainerStateTerminated,
    ContainerStatus as KubeContainerStatus, EnvVar as KubeEnvVar, Event as KubeEvent,
    Pod as KubePod, PodTemplateSpec, ResourceRequirements,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff;
use kube::core::{DynamicObject, Selector};
use serde_json::Value;

use super::request::{rollback_patch, RESTARTED_AT};
use super::{
    ClusterError, Condition, Container, ContainerSpec, ContainerState, CustomKind, CustomObject,
    Deployment, EnvVar, Event, EventKind, Pod, PodPhase, PodTemplate, Replicas, Resources,
    Revision, Rollback, Termination,
};

/// Annotation holding the revision number of a deployment and of each of
/// its ReplicaSets.
const REVISION: &str = "deployment.kubernetes.io/revision";

/// Annotation holding the reason of a rollout, when someone recorded one.
const CHANGE_CAUSE: &str = "kubernetes.io/change-cause";

/// Converts a Kubernetes time to the project's timestamp.
pub(crate) fn timestamp(time: jiff::Timestamp) -> Option<Timestamp> {
    let nanoseconds = u32::try_from(time.subsec_nanosecond()).unwrap_or(0);
    Timestamp::from_timestamp(time.as_second(), nanoseconds)
}

/// A count reported by Kubernetes as a signed integer.
fn count(value: Option<i32>) -> u32 {
    value
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(0)
}

/// Converts a pod.
///
/// The containers are those of the pod spec, in spec order, completed with
/// what the node reports about each. Init and ephemeral containers are left
/// out.
pub(crate) fn pod(pod: &KubePod) -> Pod {
    let status = pod.status.as_ref();
    let statuses: &[KubeContainerStatus] = status
        .and_then(|status| status.container_statuses.as_deref())
        .unwrap_or_default();

    let containers = pod
        .spec
        .as_ref()
        .map(|spec| spec.containers.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|spec| {
            let reported = statuses.iter().find(|status| status.name == spec.name);
            Container {
                name: spec.name.clone(),
                image: reported
                    .map(|status| status.image.clone())
                    .filter(|image| !image.is_empty())
                    .or_else(|| spec.image.clone())
                    .unwrap_or_default(),
                ready: reported.is_some_and(|status| status.ready),
                restarts: count(reported.map(|status| status.restart_count)),
                state: container_state(reported.and_then(|status| status.state.as_ref())),
                last_termination: reported
                    .and_then(|status| status.last_state.as_ref())
                    .and_then(|state| state.terminated.as_ref())
                    .map(termination),
            }
        })
        .collect();

    Pod {
        name: pod.metadata.name.clone().unwrap_or_default(),
        phase: pod_phase(status.and_then(|status| status.phase.as_deref())),
        status: pod_status(pod),
        node: pod.spec.as_ref().and_then(|spec| spec.node_name.clone()),
        started_at: status
            .and_then(|status| status.start_time.as_ref())
            .and_then(|time| timestamp(time.0)),
        containers,
    }
}

fn pod_phase(phase: Option<&str>) -> PodPhase {
    match phase {
        Some("Pending") => PodPhase::Pending,
        Some("Running") => PodPhase::Running,
        Some("Succeeded") => PodPhase::Succeeded,
        Some("Failed") => PodPhase::Failed,
        _ => PodPhase::Unknown,
    }
}

/// The one-word status of a pod, close to the `STATUS` column of `kubectl
/// get pods`: `Terminating` for a pod being deleted, else the pod-level
/// reason (`Evicted`), else the reason of the first container that is
/// waiting or terminated (`CrashLoopBackOff`, `OOMKilled`), else the phase.
fn pod_status(pod: &KubePod) -> String {
    if pod.metadata.deletion_timestamp.is_some() {
        return "Terminating".to_owned();
    }
    let Some(status) = pod.status.as_ref() else {
        return "Unknown".to_owned();
    };
    if let Some(reason) = status.reason.as_deref().filter(|reason| !reason.is_empty()) {
        return reason.to_owned();
    }

    let states = status
        .container_statuses
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|container| container.state.as_ref());
    for state in states {
        if let Some(waiting) = &state.waiting {
            if let Some(reason) = waiting
                .reason
                .as_deref()
                .filter(|reason| !reason.is_empty())
            {
                return reason.to_owned();
            }
        }
        if let Some(terminated) = &state.terminated {
            return terminated
                .reason
                .clone()
                .filter(|reason| !reason.is_empty())
                .unwrap_or_else(|| format!("ExitCode:{}", terminated.exit_code));
        }
    }

    status
        .phase
        .clone()
        .filter(|phase| !phase.is_empty())
        .unwrap_or_else(|| "Unknown".to_owned())
}

fn container_state(state: Option<&KubeContainerState>) -> ContainerState {
    let Some(state) = state else {
        return ContainerState::Unknown;
    };
    if let Some(running) = &state.running {
        ContainerState::Running {
            started_at: running
                .started_at
                .as_ref()
                .and_then(|time| timestamp(time.0)),
        }
    } else if let Some(terminated) = &state.terminated {
        ContainerState::Terminated(termination(terminated))
    } else if let Some(waiting) = &state.waiting {
        ContainerState::Waiting {
            reason: waiting.reason.clone(),
            message: waiting.message.clone(),
        }
    } else {
        ContainerState::Unknown
    }
}

fn termination(terminated: &ContainerStateTerminated) -> Termination {
    Termination {
        reason: terminated.reason.clone(),
        exit_code: terminated.exit_code,
        finished_at: terminated
            .finished_at
            .as_ref()
            .and_then(|time| timestamp(time.0)),
    }
}

/// Converts an event.
///
/// The time of the last occurrence is taken from the first field that is
/// set among `lastTimestamp`, `eventTime`, `firstTimestamp` and the creation
/// of the event object: recent Kubernetes components fill `eventTime` only.
pub(crate) fn event(event: &KubeEvent) -> Event {
    let last_seen = event
        .last_timestamp
        .as_ref()
        .map(|time| time.0)
        .or_else(|| event.event_time.as_ref().map(|time| time.0))
        .or_else(|| event.first_timestamp.as_ref().map(|time| time.0))
        .or_else(|| {
            event
                .metadata
                .creation_timestamp
                .as_ref()
                .map(|time| time.0)
        })
        .and_then(timestamp);

    let occurrences = event
        .count
        .or_else(|| event.series.as_ref().and_then(|series| series.count))
        .and_then(|count| u32::try_from(count).ok())
        .unwrap_or(1);

    Event {
        kind: if event.type_.as_deref() == Some("Warning") {
            EventKind::Warning
        } else {
            EventKind::Normal
        },
        reason: event.reason.clone().unwrap_or_default(),
        message: event.message.clone().unwrap_or_default(),
        object_kind: event.involved_object.kind.clone().unwrap_or_default(),
        object_name: event.involved_object.name.clone().unwrap_or_default(),
        count: occurrences,
        last_seen,
    }
}

/// Sorts events from the oldest to the most recent; events without a time
/// come first. The API server returns them in no useful order.
pub(crate) fn sort_events(events: &mut [Event]) {
    events.sort_by_key(|event| event.last_seen);
}

/// Converts a deployment.
pub(crate) fn deployment(service: Service, deployment: &KubeDeployment) -> Deployment {
    let spec = deployment.spec.as_ref();
    let status = deployment.status.as_ref();

    Deployment {
        service,
        revision: revision_of(deployment.metadata.annotations.as_ref()),
        paused: spec.and_then(|spec| spec.paused).unwrap_or(false),
        replicas: Replicas {
            // Kubernetes defaults `spec.replicas` to 1.
            desired: spec
                .and_then(|spec| spec.replicas)
                .map_or(1, |replicas| count(Some(replicas))),
            updated: count(status.and_then(|status| status.updated_replicas)),
            ready: count(status.and_then(|status| status.ready_replicas)),
            available: count(status.and_then(|status| status.available_replicas)),
        },
        template: spec
            .map(|spec| pod_template(&spec.template))
            .unwrap_or_default(),
        conditions: status
            .and_then(|status| status.conditions.as_deref())
            .unwrap_or_default()
            .iter()
            .map(|condition| Condition {
                kind: condition.type_.clone(),
                status: condition.status.clone(),
                reason: condition.reason.clone(),
                message: condition.message.clone(),
            })
            .collect(),
    }
}

/// Converts a pod template.
pub(crate) fn pod_template(template: &PodTemplateSpec) -> PodTemplate {
    let containers = template
        .spec
        .as_ref()
        .map(|spec| spec.containers.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|container| ContainerSpec {
            name: container.name.clone(),
            image: container.image.clone().unwrap_or_default(),
            env: container
                .env
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(env_var)
                .collect(),
            resources: resources(container.resources.as_ref()),
        })
        .collect();

    PodTemplate {
        containers,
        restarted_at: template
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.annotations.as_ref())
            .and_then(|annotations| annotations.get(RESTARTED_AT))
            .cloned(),
    }
}

fn env_var(variable: &KubeEnvVar) -> EnvVar {
    let value_from = variable.value_from.as_ref().map(|source| {
        if let Some(secret) = &source.secret_key_ref {
            format!("secret {}/{}", secret.name, secret.key)
        } else if let Some(config_map) = &source.config_map_key_ref {
            format!("configmap {}/{}", config_map.name, config_map.key)
        } else if let Some(field) = &source.field_ref {
            format!("field {}", field.field_path)
        } else if let Some(resource) = &source.resource_field_ref {
            format!("resource {}", resource.resource)
        } else {
            "unknown source".to_owned()
        }
    });

    EnvVar {
        name: variable.name.clone(),
        value: variable.value.clone(),
        value_from,
    }
}

fn resources(requirements: Option<&ResourceRequirements>) -> Resources {
    let quantity = |list: Option<&BTreeMap<String, Quantity>>, resource: &str| {
        list.and_then(|list| list.get(resource))
            .map(|quantity| quantity.0.clone())
    };
    let requests = requirements.and_then(|requirements| requirements.requests.as_ref());
    let limits = requirements.and_then(|requirements| requirements.limits.as_ref());

    Resources {
        cpu_request: quantity(requests, "cpu"),
        cpu_limit: quantity(limits, "cpu"),
        memory_request: quantity(requests, "memory"),
        memory_limit: quantity(limits, "memory"),
    }
}

/// The label selector, in the form the list API takes, that matches the pods
/// and the ReplicaSets of a deployment.
pub(crate) fn pod_selector(deployment: &KubeDeployment) -> Result<String, ClusterError> {
    let selector = deployment
        .spec
        .as_ref()
        .map(|spec| spec.selector.clone())
        .ok_or_else(|| ClusterError::Malformed("deployment without a spec".to_owned()))?;
    let selector = Selector::try_from(selector)
        .map_err(|error| ClusterError::Malformed(format!("deployment selector: {error}")))?;

    if selector.selects_all() {
        // An empty selector would list every pod of the namespace.
        return Err(ClusterError::Malformed(
            "deployment with an empty selector".to_owned(),
        ));
    }
    Ok(selector.to_string())
}

fn revision_of(annotations: Option<&BTreeMap<String, String>>) -> Option<u64> {
    annotations?.get(REVISION)?.parse().ok()
}

/// The revision number of a ReplicaSet, given its metadata, if it is a
/// revision of `deployment`.
///
/// A ReplicaSet counts when the deployment is one of its owners and it
/// carries a revision number. Owners are compared by UID, so a ReplicaSet
/// left behind by a deleted deployment of the same name is ignored.
fn revision_in(deployment: &KubeDeployment, replica_set: &ObjectMeta) -> Option<u64> {
    let name = deployment.metadata.name.as_deref();
    let uid = deployment.metadata.uid.as_deref();

    let owned = replica_set
        .owner_references
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|owner| match uid {
            Some(uid) => owner.uid == uid,
            None => owner.kind == "Deployment" && Some(owner.name.as_str()) == name,
        });
    if owned {
        revision_of(replica_set.annotations.as_ref())
    } else {
        None
    }
}

/// The ReplicaSets that are revisions of `deployment`, oldest revision
/// first. `metadata` gives the metadata of a ReplicaSet, whatever type it
/// was read as.
fn history<'a, T>(
    deployment: &KubeDeployment,
    replica_sets: &'a [T],
    metadata: impl Fn(&T) -> &ObjectMeta,
) -> Vec<(u64, &'a T)> {
    let mut history: Vec<(u64, &T)> = replica_sets
        .iter()
        .filter_map(|replica_set| {
            let revision = revision_in(deployment, metadata(replica_set))?;
            Some((revision, replica_set))
        })
        .collect();
    history.sort_by_key(|(revision, _)| *revision);
    history
}

/// The rollout history of a deployment, oldest revision first.
pub(crate) fn revisions(deployment: &KubeDeployment, replica_sets: &[ReplicaSet]) -> Vec<Revision> {
    let history = history(deployment, replica_sets, |replica_set| {
        &replica_set.metadata
    });
    let current = revision_of(deployment.metadata.annotations.as_ref())
        .or_else(|| history.last().map(|(revision, _)| *revision));

    history
        .into_iter()
        .map(|(revision, replica_set)| Revision {
            revision,
            replica_set: replica_set.metadata.name.clone().unwrap_or_default(),
            created_at: replica_set
                .metadata
                .creation_timestamp
                .as_ref()
                .and_then(|time| timestamp(time.0)),
            change_cause: replica_set
                .metadata
                .annotations
                .as_ref()
                .and_then(|annotations| annotations.get(CHANGE_CAUSE))
                .cloned(),
            replicas: count(replica_set.status.as_ref().map(|status| status.replicas)),
            current: Some(revision) == current,
            template: replica_set
                .spec
                .as_ref()
                .and_then(|spec| spec.template.as_ref())
                .map(pod_template)
                .unwrap_or_default(),
        })
        .collect()
}

/// Decides what a rollback of `deployment` does: which revisions are
/// involved, and the JSON patch that restores the previous pod template.
///
/// "Previous" is the second highest revision, as for `kubectl rollout undo`.
///
/// The ReplicaSets are taken as untyped objects so that the template goes
/// back to the API server exactly as it came, including fields added by a
/// Kubernetes version more recent than the types this client is built with.
pub(crate) fn rollback_plan(
    service: Service,
    deployment: &KubeDeployment,
    replica_sets: &[DynamicObject],
) -> Result<(Rollback, Value), ClusterError> {
    let paused = deployment
        .spec
        .as_ref()
        .and_then(|spec| spec.paused)
        .unwrap_or(false);
    if paused {
        return Err(ClusterError::Paused(service));
    }

    let history = history(deployment, replica_sets, |replica_set| {
        &replica_set.metadata
    });
    let [.., (to, previous), (from, _)] = history.as_slice() else {
        return Err(ClusterError::NoPreviousRevision(service));
    };
    let template = previous
        .data
        .pointer("/spec/template")
        .filter(|template| template.is_object())
        .ok_or_else(|| {
            ClusterError::Malformed(format!("revision {to} of `{service}` has no pod template"))
        })?;

    Ok((
        Rollback {
            from: *from,
            to: *to,
        },
        rollback_patch(template),
    ))
}

/// Converts a custom object read from the API server.
pub(crate) fn custom_object(kind: &CustomKind, object: &DynamicObject) -> CustomObject {
    CustomObject {
        kind: kind.clone(),
        name: object.metadata.name.clone().unwrap_or_default(),
        labels: object.metadata.labels.clone().unwrap_or_default(),
        spec: object.data.get("spec").cloned().unwrap_or(Value::Null),
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! Kubernetes objects shaped like real API answers, shared by the tests
    //! of the conversions and of the real client.

    use serde_json::{json, Value};

    /// The `tasks` deployment at revision 3, two replicas, one of them
    /// unavailable.
    pub(crate) fn deployment() -> Value {
        json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {
                "name": "tasks",
                "namespace": "arena",
                "uid": "d-uid",
                "annotations": { "deployment.kubernetes.io/revision": "3" }
            },
            "spec": {
                "replicas": 2,
                "selector": { "matchLabels": { "app": "tasks" } },
                "template": {
                    "metadata": {
                        "labels": { "app": "tasks" },
                        "annotations": {
                            "kubectl.kubernetes.io/restartedAt": "2026-12-07T14:40:00Z"
                        }
                    },
                    "spec": {
                        "containers": [{
                            "name": "tasks",
                            "image": "ghcr.io/kowkowfr/tasks:1.1.0",
                            "env": [
                                { "name": "NOTIFIER_URL", "value": "http://notifier:8080" },
                                {
                                    "name": "DATABASE_URL",
                                    "valueFrom": {
                                        "secretKeyRef": { "name": "tasks-db", "key": "url" }
                                    }
                                }
                            ],
                            "resources": {
                                "requests": { "cpu": "100m", "memory": "128Mi" },
                                "limits": { "cpu": "500m", "memory": "256Mi" }
                            }
                        }]
                    }
                }
            },
            "status": {
                "replicas": 2,
                "updatedReplicas": 2,
                "readyReplicas": 1,
                "availableReplicas": 1,
                "unavailableReplicas": 1,
                "conditions": [{
                    "type": "Available",
                    "status": "False",
                    "reason": "MinimumReplicasUnavailable",
                    "message": "Deployment does not have minimum availability."
                }]
            }
        })
    }

    /// A ReplicaSet of the `tasks` deployment.
    pub(crate) fn replica_set(name: &str, revision: u64, image: &str, replicas: u32) -> Value {
        json!({
            "apiVersion": "apps/v1",
            "kind": "ReplicaSet",
            "metadata": {
                "name": name,
                "namespace": "arena",
                "creationTimestamp": format!("2026-12-07T14:0{revision}:00Z"),
                "annotations": { "deployment.kubernetes.io/revision": revision.to_string() },
                "ownerReferences": [{
                    "apiVersion": "apps/v1",
                    "kind": "Deployment",
                    "name": "tasks",
                    "uid": "d-uid",
                    "controller": true
                }]
            },
            "spec": {
                "replicas": replicas,
                "selector": { "matchLabels": { "app": "tasks", "pod-template-hash": name } },
                "template": {
                    "metadata": { "labels": { "app": "tasks", "pod-template-hash": name } },
                    "spec": { "containers": [{ "name": "tasks", "image": image }] }
                }
            },
            "status": { "replicas": replicas }
        })
    }

    /// A pod of `tasks` whose container is in `CrashLoopBackOff` after being
    /// killed for using too much memory.
    pub(crate) fn crashing_pod() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Pod",
            "metadata": { "name": "tasks-7d9f-abcde", "namespace": "arena" },
            "spec": {
                "nodeName": "arena-1",
                "containers": [{ "name": "tasks", "image": "ghcr.io/kowkowfr/tasks:1.1.0" }]
            },
            "status": {
                "phase": "Running",
                "startTime": "2026-12-07T14:30:00Z",
                "containerStatuses": [{
                    "name": "tasks",
                    "image": "ghcr.io/kowkowfr/tasks:1.1.0",
                    "imageID": "ghcr.io/kowkowfr/tasks@sha256:abc",
                    "ready": false,
                    "restartCount": 4,
                    "state": {
                        "waiting": {
                            "reason": "CrashLoopBackOff",
                            "message": "back-off 40s restarting failed container"
                        }
                    },
                    "lastState": {
                        "terminated": {
                            "reason": "OOMKilled",
                            "exitCode": 137,
                            "finishedAt": "2026-12-07T14:44:50Z"
                        }
                    }
                }]
            }
        })
    }

    /// A healthy pod of `tasks`.
    pub(crate) fn running_pod() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Pod",
            "metadata": { "name": "tasks-7d9f-fghij", "namespace": "arena" },
            "spec": {
                "nodeName": "arena-1",
                "containers": [{ "name": "tasks", "image": "ghcr.io/kowkowfr/tasks:1.1.0" }]
            },
            "status": {
                "phase": "Running",
                "startTime": "2026-12-07T14:30:00Z",
                "containerStatuses": [{
                    "name": "tasks",
                    "image": "ghcr.io/kowkowfr/tasks:1.1.0",
                    "imageID": "ghcr.io/kowkowfr/tasks@sha256:abc",
                    "ready": true,
                    "restartCount": 0,
                    "state": { "running": { "startedAt": "2026-12-07T14:30:05Z" } }
                }]
            }
        })
    }

    /// A `BackOff` warning about the crashing pod.
    pub(crate) fn back_off_event() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Event",
            "metadata": { "name": "tasks-7d9f-abcde.1", "namespace": "arena" },
            "type": "Warning",
            "reason": "BackOff",
            "message": "Back-off restarting failed container tasks",
            "involvedObject": { "kind": "Pod", "name": "tasks-7d9f-abcde", "namespace": "arena" },
            "count": 7,
            "firstTimestamp": "2026-12-07T14:41:00Z",
            "lastTimestamp": "2026-12-07T14:45:00Z"
        })
    }

    /// A `Pulled` event about the crashing pod, older than the warning.
    pub(crate) fn pulled_event() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Event",
            "metadata": { "name": "tasks-7d9f-abcde.0", "namespace": "arena" },
            "type": "Normal",
            "reason": "Pulled",
            "message": "Container image already present on machine",
            "involvedObject": { "kind": "Pod", "name": "tasks-7d9f-abcde", "namespace": "arena" },
            "count": 5,
            "lastTimestamp": "2026-12-07T14:44:00Z"
        })
    }
}

#[cfg(test)]
mod tests {
    use common::{Service, Timestamp};
    use k8s_openapi::api::apps::v1::{Deployment as KubeDeployment, ReplicaSet};
    use k8s_openapi::api::core::v1::{Event as KubeEvent, Pod as KubePod, PodTemplateSpec};
    use k8s_openapi::jiff;
    use kube::core::DynamicObject;
    use serde::de::DeserializeOwned;
    use serde_json::{json, Value};

    use super::fixtures;
    use crate::cluster::{
        ClusterError, Condition, Container, ContainerSpec, ContainerState, CustomKind,
        CustomObject, Deployment, EnvVar, Event, EventKind, Pod, PodPhase, PodTemplate, Replicas,
        Resources, Rollback, Termination,
    };

    fn parse<T: DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).unwrap()
    }

    fn at(rfc_3339: &str) -> Option<Timestamp> {
        Some(rfc_3339.parse().unwrap())
    }

    /// The three revisions of `tasks`, in the arbitrary order of a list
    /// answer, as typed or untyped objects.
    fn history<T: DeserializeOwned>() -> Vec<T> {
        vec![
            parse(fixtures::replica_set("tasks-ccc", 3, "tasks:1.1.0", 2)),
            parse(fixtures::replica_set("tasks-aaa", 1, "tasks:0.9.0", 0)),
            parse(fixtures::replica_set("tasks-bbb", 2, "tasks:1.0.0", 0)),
        ]
    }

    #[test]
    fn timestamp_keeps_the_instant() {
        let time: jiff::Timestamp = "2026-12-07T14:45:08.25Z".parse().unwrap();

        assert_eq!(super::timestamp(time), at("2026-12-07T14:45:08.250Z"));
    }

    #[test]
    fn pod_with_a_crash_looping_container() {
        let pod = super::pod(&parse::<KubePod>(fixtures::crashing_pod()));

        assert_eq!(
            pod,
            Pod {
                name: "tasks-7d9f-abcde".to_owned(),
                phase: PodPhase::Running,
                status: "CrashLoopBackOff".to_owned(),
                node: Some("arena-1".to_owned()),
                started_at: at("2026-12-07T14:30:00Z"),
                containers: vec![Container {
                    name: "tasks".to_owned(),
                    image: "ghcr.io/kowkowfr/tasks:1.1.0".to_owned(),
                    ready: false,
                    restarts: 4,
                    state: ContainerState::Waiting {
                        reason: Some("CrashLoopBackOff".to_owned()),
                        message: Some("back-off 40s restarting failed container".to_owned()),
                    },
                    last_termination: Some(Termination {
                        reason: Some("OOMKilled".to_owned()),
                        exit_code: 137,
                        finished_at: at("2026-12-07T14:44:50Z"),
                    }),
                }],
            }
        );
    }

    #[test]
    fn running_pod_is_ready() {
        let pod = super::pod(&parse::<KubePod>(fixtures::running_pod()));

        assert_eq!(pod.status, "Running");
        assert!(pod.is_ready());
        assert_eq!(
            pod.containers[0].state,
            ContainerState::Running {
                started_at: at("2026-12-07T14:30:05Z"),
            }
        );
        assert_eq!(pod.containers[0].last_termination, None);
    }

    #[test]
    fn pending_pod_lists_its_spec_containers_with_an_unknown_state() {
        let pod = super::pod(&parse::<KubePod>(json!({
            "metadata": { "name": "tasks-new" },
            "spec": { "containers": [{ "name": "tasks", "image": "tasks:1.1.0" }] },
            "status": { "phase": "Pending" }
        })));

        assert_eq!(pod.phase, PodPhase::Pending);
        assert_eq!(pod.status, "Pending");
        assert_eq!(pod.node, None);
        assert_eq!(pod.started_at, None);
        assert_eq!(
            pod.containers,
            vec![Container {
                name: "tasks".to_owned(),
                image: "tasks:1.1.0".to_owned(),
                ready: false,
                restarts: 0,
                state: ContainerState::Unknown,
                last_termination: None,
            }]
        );
    }

    #[test]
    fn pod_without_a_status_is_unknown() {
        let pod = super::pod(&parse::<KubePod>(
            json!({ "metadata": { "name": "ghost" } }),
        ));

        assert_eq!(pod.phase, PodPhase::Unknown);
        assert_eq!(pod.status, "Unknown");
        assert!(pod.containers.is_empty());
    }

    #[test]
    fn pod_phases() {
        let phase = |phase: &str| {
            super::pod(&parse::<KubePod>(json!({ "status": { "phase": phase } }))).phase
        };

        assert_eq!(phase("Pending"), PodPhase::Pending);
        assert_eq!(phase("Running"), PodPhase::Running);
        assert_eq!(phase("Succeeded"), PodPhase::Succeeded);
        assert_eq!(phase("Failed"), PodPhase::Failed);
        assert_eq!(phase("Sleeping"), PodPhase::Unknown);
    }

    #[test]
    fn pod_status_prefers_the_most_specific_information() {
        let status = |pod: Value| super::pod(&parse::<KubePod>(pod)).status;
        let container = |state: Value| {
            json!([{
                "name": "tasks", "image": "i", "imageID": "", "ready": false,
                "restartCount": 0, "state": state
            }])
        };

        assert_eq!(
            status(json!({
                "metadata": { "deletionTimestamp": "2026-12-07T14:45:08Z" },
                "status": { "phase": "Running", "reason": "Evicted" }
            })),
            "Terminating"
        );
        assert_eq!(
            status(json!({ "status": { "phase": "Failed", "reason": "Evicted" } })),
            "Evicted"
        );
        assert_eq!(
            status(json!({ "status": {
                "phase": "Pending",
                "containerStatuses": container(json!({ "waiting": { "reason": "ImagePullBackOff" } }))
            } })),
            "ImagePullBackOff"
        );
        assert_eq!(
            status(json!({ "status": {
                "phase": "Running",
                "containerStatuses": container(json!({ "terminated": { "reason": "OOMKilled", "exitCode": 137 } }))
            } })),
            "OOMKilled"
        );
        assert_eq!(
            status(json!({ "status": {
                "phase": "Running",
                "containerStatuses": container(json!({ "terminated": { "exitCode": 2 } }))
            } })),
            "ExitCode:2"
        );
        assert_eq!(
            status(json!({ "status": {
                "phase": "Running",
                "containerStatuses": container(json!({ "running": {} }))
            } })),
            "Running"
        );
    }

    #[test]
    fn terminated_container_state() {
        let pod = super::pod(&parse::<KubePod>(json!({
            "spec": { "containers": [{ "name": "tasks" }] },
            "status": { "containerStatuses": [{
                "name": "tasks", "image": "tasks:1", "imageID": "", "ready": false,
                "restartCount": -1,
                "state": { "terminated": { "reason": "Error", "exitCode": 1 } }
            }] }
        })));

        assert_eq!(
            pod.containers[0].state,
            ContainerState::Terminated(Termination {
                reason: Some("Error".to_owned()),
                exit_code: 1,
                finished_at: None,
            })
        );
        assert_eq!(pod.containers[0].restarts, 0);
        assert_eq!(pod.containers[0].image, "tasks:1");
    }

    #[test]
    fn event_conversion() {
        let event = super::event(&parse::<KubeEvent>(fixtures::back_off_event()));

        assert_eq!(
            event,
            Event {
                kind: EventKind::Warning,
                reason: "BackOff".to_owned(),
                message: "Back-off restarting failed container tasks".to_owned(),
                object_kind: "Pod".to_owned(),
                object_name: "tasks-7d9f-abcde".to_owned(),
                count: 7,
                last_seen: at("2026-12-07T14:45:00Z"),
            }
        );
    }

    #[test]
    fn event_time_falls_back_to_the_other_time_fields() {
        let last_seen = |fields: Value| {
            let mut event = json!({
                "metadata": { "name": "e", "creationTimestamp": "2026-12-07T14:00:01Z" },
                "involvedObject": {}
            });
            event
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            super::event(&parse::<KubeEvent>(event)).last_seen
        };

        assert_eq!(
            last_seen(json!({
                "lastTimestamp": "2026-12-07T14:00:04Z",
                "eventTime": "2026-12-07T14:00:03.000000Z",
                "firstTimestamp": "2026-12-07T14:00:02Z"
            })),
            at("2026-12-07T14:00:04Z")
        );
        assert_eq!(
            last_seen(json!({
                "eventTime": "2026-12-07T14:00:03.000000Z",
                "firstTimestamp": "2026-12-07T14:00:02Z"
            })),
            at("2026-12-07T14:00:03Z")
        );
        assert_eq!(
            last_seen(json!({ "firstTimestamp": "2026-12-07T14:00:02Z" })),
            at("2026-12-07T14:00:02Z")
        );
        assert_eq!(last_seen(json!({})), at("2026-12-07T14:00:01Z"));
    }

    #[test]
    fn event_defaults() {
        let event = super::event(&parse::<KubeEvent>(json!({
            "metadata": {},
            "involvedObject": {},
            "series": { "count": 12, "lastObservedTime": "2026-12-07T14:00:03.000000Z" }
        })));

        assert_eq!(
            event,
            Event {
                kind: EventKind::Normal,
                reason: String::new(),
                message: String::new(),
                object_kind: String::new(),
                object_name: String::new(),
                count: 12,
                last_seen: None,
            }
        );

        let bare = super::event(&parse::<KubeEvent>(
            json!({ "metadata": {}, "involvedObject": {} }),
        ));
        assert_eq!(bare.count, 1);
    }

    #[test]
    fn sort_events_puts_the_oldest_first() {
        let event = |reason: &str, last_seen: Option<Timestamp>| Event {
            kind: EventKind::Normal,
            reason: reason.to_owned(),
            message: String::new(),
            object_kind: "Pod".to_owned(),
            object_name: "p".to_owned(),
            count: 1,
            last_seen,
        };
        let mut events = vec![
            event("third", at("2026-12-07T14:00:03Z")),
            event("first", None),
            event("second", at("2026-12-07T14:00:02Z")),
            event("fourth", at("2026-12-07T14:00:03Z")),
        ];

        super::sort_events(&mut events);

        let reasons: Vec<&str> = events.iter().map(|event| event.reason.as_str()).collect();
        assert_eq!(reasons, ["first", "second", "third", "fourth"]);
    }

    #[test]
    fn deployment_conversion() {
        let deployment = super::deployment(
            Service::Tasks,
            &parse::<KubeDeployment>(fixtures::deployment()),
        );

        assert_eq!(
            deployment,
            Deployment {
                service: Service::Tasks,
                revision: Some(3),
                paused: false,
                replicas: Replicas {
                    desired: 2,
                    updated: 2,
                    ready: 1,
                    available: 1,
                },
                template: PodTemplate {
                    containers: vec![ContainerSpec {
                        name: "tasks".to_owned(),
                        image: "ghcr.io/kowkowfr/tasks:1.1.0".to_owned(),
                        env: vec![
                            EnvVar {
                                name: "NOTIFIER_URL".to_owned(),
                                value: Some("http://notifier:8080".to_owned()),
                                value_from: None,
                            },
                            EnvVar {
                                name: "DATABASE_URL".to_owned(),
                                value: None,
                                value_from: Some("secret tasks-db/url".to_owned()),
                            },
                        ],
                        resources: Resources {
                            cpu_request: Some("100m".to_owned()),
                            cpu_limit: Some("500m".to_owned()),
                            memory_request: Some("128Mi".to_owned()),
                            memory_limit: Some("256Mi".to_owned()),
                        },
                    }],
                    restarted_at: Some("2026-12-07T14:40:00Z".to_owned()),
                },
                conditions: vec![Condition {
                    kind: "Available".to_owned(),
                    status: "False".to_owned(),
                    reason: Some("MinimumReplicasUnavailable".to_owned()),
                    message: Some("Deployment does not have minimum availability.".to_owned()),
                }],
            }
        );
    }

    #[test]
    fn deployment_defaults() {
        let bare = super::deployment(
            Service::Gateway,
            &parse::<KubeDeployment>(json!({
                "metadata": { "name": "gateway" },
                "spec": {
                    "paused": true,
                    "selector": {},
                    "template": {}
                }
            })),
        );

        assert_eq!(bare.revision, None);
        assert!(bare.paused);
        assert_eq!(
            bare.replicas,
            Replicas {
                desired: 1,
                updated: 0,
                ready: 0,
                available: 0,
            }
        );
        assert_eq!(bare.template, PodTemplate::default());
        assert!(bare.conditions.is_empty());

        let stopped = super::deployment(
            Service::Gateway,
            &parse::<KubeDeployment>(json!({
                "metadata": { "name": "gateway" },
                "spec": { "replicas": 0, "selector": {}, "template": {} }
            })),
        );
        assert_eq!(stopped.replicas.desired, 0);
    }

    #[test]
    fn env_var_sources_are_named_without_their_value() {
        let template = super::pod_template(&parse::<PodTemplateSpec>(json!({
            "spec": { "containers": [{
                "name": "tasks",
                "env": [
                    { "name": "A", "valueFrom": { "configMapKeyRef": { "name": "cfg", "key": "a" } } },
                    { "name": "B", "valueFrom": { "fieldRef": { "fieldPath": "metadata.name" } } },
                    { "name": "C", "valueFrom": { "resourceFieldRef": { "resource": "limits.memory" } } },
                    { "name": "D", "valueFrom": {} }
                ]
            }] }
        })));

        let sources: Vec<Option<&str>> = template.containers[0]
            .env
            .iter()
            .map(|variable| variable.value_from.as_deref())
            .collect();
        assert_eq!(
            sources,
            [
                Some("configmap cfg/a"),
                Some("field metadata.name"),
                Some("resource limits.memory"),
                Some("unknown source"),
            ]
        );
        assert_eq!(template.containers[0].image, "");
        assert_eq!(template.containers[0].resources, Resources::default());
        assert_eq!(template.restarted_at, None);
    }

    #[test]
    fn pod_selector_is_the_selector_of_the_deployment() {
        let deployment = parse::<KubeDeployment>(fixtures::deployment());

        assert_eq!(super::pod_selector(&deployment).unwrap(), "app=tasks");
    }

    #[test]
    fn pod_selector_supports_several_labels_and_expressions() {
        let deployment = parse::<KubeDeployment>(json!({
            "spec": {
                "selector": {
                    "matchLabels": { "app": "tasks", "tier": "api" },
                    "matchExpressions": [{ "key": "track", "operator": "In", "values": ["stable"] }]
                },
                "template": {}
            }
        }));

        let selector = super::pod_selector(&deployment).unwrap();
        let mut parts: Vec<&str> = selector.split(',').collect();
        parts.sort_unstable();

        assert_eq!(parts, ["app=tasks", "tier=api", "track in (stable)"]);
    }

    #[test]
    fn pod_selector_refuses_to_select_everything() {
        let empty = parse::<KubeDeployment>(json!({ "spec": { "selector": {}, "template": {} } }));
        let no_spec = parse::<KubeDeployment>(json!({ "metadata": { "name": "tasks" } }));

        assert_eq!(
            super::pod_selector(&empty),
            Err(ClusterError::Malformed(
                "deployment with an empty selector".to_owned()
            ))
        );
        assert_eq!(
            super::pod_selector(&no_spec),
            Err(ClusterError::Malformed(
                "deployment without a spec".to_owned()
            ))
        );
    }

    #[test]
    fn revisions_are_sorted_and_the_current_one_is_marked() {
        let deployment = parse::<KubeDeployment>(fixtures::deployment());

        let revisions = super::revisions(&deployment, &history::<ReplicaSet>());

        let summary: Vec<(u64, &str, u32, bool, &str)> = revisions
            .iter()
            .map(|revision| {
                (
                    revision.revision,
                    revision.replica_set.as_str(),
                    revision.replicas,
                    revision.current,
                    revision.template.containers[0].image.as_str(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (1, "tasks-aaa", 0, false, "tasks:0.9.0"),
                (2, "tasks-bbb", 0, false, "tasks:1.0.0"),
                (3, "tasks-ccc", 2, true, "tasks:1.1.0"),
            ]
        );
        assert_eq!(revisions[0].created_at, at("2026-12-07T14:01:00Z"));
        assert_eq!(revisions[0].change_cause, None);
    }

    #[test]
    fn revisions_keep_the_change_cause() {
        let deployment = parse::<KubeDeployment>(fixtures::deployment());
        let mut replica_set = fixtures::replica_set("tasks-ccc", 3, "tasks:1.1.0", 2);
        replica_set["metadata"]["annotations"]["kubernetes.io/change-cause"] =
            json!("release 1.1.0");

        let revisions = super::revisions(&deployment, &[parse(replica_set)]);

        assert_eq!(revisions[0].change_cause.as_deref(), Some("release 1.1.0"));
    }

    #[test]
    fn revisions_ignore_replica_sets_of_other_owners_or_without_a_revision() {
        let deployment = parse::<KubeDeployment>(fixtures::deployment());
        let mut foreign = fixtures::replica_set("tasks-old", 9, "tasks:0.1.0", 0);
        foreign["metadata"]["ownerReferences"][0]["uid"] = json!("another-uid");
        let mut orphan = fixtures::replica_set("tasks-orphan", 8, "tasks:0.1.0", 0);
        orphan["metadata"]
            .as_object_mut()
            .unwrap()
            .remove("ownerReferences");
        let mut unnumbered = fixtures::replica_set("tasks-new", 4, "tasks:2.0.0", 0);
        unnumbered["metadata"]["annotations"] = json!({});

        let revisions = super::revisions(
            &deployment,
            &[
                parse(foreign),
                parse(orphan),
                parse(unnumbered),
                parse(fixtures::replica_set("tasks-ccc", 3, "tasks:1.1.0", 2)),
            ],
        );

        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0].replica_set, "tasks-ccc");
    }

    #[test]
    fn revisions_match_owners_by_name_when_the_deployment_has_no_uid() {
        let mut deployment = fixtures::deployment();
        deployment["metadata"]
            .as_object_mut()
            .unwrap()
            .remove("uid");
        deployment["metadata"]["annotations"] = json!({});
        let deployment = parse::<KubeDeployment>(deployment);

        let revisions = super::revisions(&deployment, &history::<ReplicaSet>());

        assert_eq!(revisions.len(), 3);
        // Without a revision on the deployment, the highest one is current.
        assert!(revisions[2].current);
        assert!(!revisions[1].current);
    }

    #[test]
    fn rollback_plan_restores_the_second_highest_revision() {
        let deployment = parse::<KubeDeployment>(fixtures::deployment());

        let (rollback, patch) =
            super::rollback_plan(Service::Tasks, &deployment, &history::<DynamicObject>()).unwrap();

        assert_eq!(rollback, Rollback { from: 3, to: 2 });
        assert_eq!(
            patch,
            json!([{
                "op": "replace",
                "path": "/spec/template",
                "value": {
                    "metadata": { "labels": { "app": "tasks" } },
                    "spec": { "containers": [{ "name": "tasks", "image": "tasks:1.0.0" }] }
                }
            }])
        );
    }

    #[test]
    fn rollback_plan_needs_two_revisions() {
        let deployment = parse::<KubeDeployment>(fixtures::deployment());
        let single: [DynamicObject; 1] = [parse(fixtures::replica_set(
            "tasks-ccc",
            3,
            "tasks:1.1.0",
            2,
        ))];

        assert_eq!(
            super::rollback_plan(Service::Tasks, &deployment, &single),
            Err(ClusterError::NoPreviousRevision(Service::Tasks))
        );
        assert_eq!(
            super::rollback_plan(Service::Tasks, &deployment, &[]),
            Err(ClusterError::NoPreviousRevision(Service::Tasks))
        );
    }

    #[test]
    fn rollback_plan_refuses_a_paused_deployment() {
        let mut deployment = fixtures::deployment();
        deployment["spec"]["paused"] = json!(true);

        assert_eq!(
            super::rollback_plan(
                Service::Tasks,
                &parse(deployment),
                &history::<DynamicObject>()
            ),
            Err(ClusterError::Paused(Service::Tasks))
        );
    }

    #[test]
    fn rollback_plan_reports_a_revision_without_a_template() {
        let deployment = parse::<KubeDeployment>(fixtures::deployment());
        let mut previous = fixtures::replica_set("tasks-bbb", 2, "tasks:1.0.0", 0);
        previous["spec"].as_object_mut().unwrap().remove("template");
        let replica_sets: [DynamicObject; 2] = [
            parse(previous),
            parse(fixtures::replica_set("tasks-ccc", 3, "tasks:1.1.0", 2)),
        ];

        assert_eq!(
            super::rollback_plan(Service::Tasks, &deployment, &replica_sets),
            Err(ClusterError::Malformed(
                "revision 2 of `tasks` has no pod template".to_owned()
            ))
        );
    }

    #[test]
    fn custom_object_conversion() {
        let kind = CustomKind::new("chaos-mesh.org", "v1alpha1", "PodChaos", "podchaos");
        let object = parse::<DynamicObject>(json!({
            "apiVersion": "chaos-mesh.org/v1alpha1",
            "kind": "PodChaos",
            "metadata": {
                "name": "round-12",
                "namespace": "arena",
                "labels": { "arena/round": "12" }
            },
            "spec": { "action": "pod-kill" },
            "status": { "experiment": {} }
        }));

        assert_eq!(
            super::custom_object(&kind, &object),
            CustomObject {
                kind: kind.clone(),
                name: "round-12".to_owned(),
                labels: [("arena/round".to_owned(), "12".to_owned())].into(),
                spec: json!({ "action": "pod-kill" }),
            }
        );

        let bare = parse::<DynamicObject>(json!({ "metadata": {} }));
        assert_eq!(super::custom_object(&kind, &bare).spec, Value::Null);
    }
}
