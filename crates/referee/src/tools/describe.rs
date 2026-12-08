//! `describe`: one deployment or one pod in detail, with its events.

use common::agent_api::{DescribeArgs, ObjectKind};
use common::{RefusalReason, Service, Timestamp};

use super::events::{drop_order as event_drop_order, line as event_line, newest_first};
use super::secrecy::{hides_event, hides_pod};
use super::text::{age, clip, quoted, token, Lines, Note};
use super::{check_pod_name, unknown_pod, Failure, Refusal, Run, ToolContext, MAX_OUTPUT_CHARS};
use crate::cluster::{
    ClusterError, Condition, ContainerSpec, ContainerState, Deployment, Description, EnvVar, Event,
    EventKind, ObjectRef, Pod, PodPhase,
};

/// Longest value of an environment variable shown.
const MAX_ENV_CHARS: usize = 160;

/// Words that mark a variable whose value is a secret.
const SECRET_WORDS: [&str; 8] = [
    "PASSWORD",
    "PASSWD",
    "SECRET",
    "TOKEN",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "CREDENTIAL",
];

pub(super) fn check(args: &DescribeArgs) -> Result<(), Refusal> {
    match args.kind {
        ObjectKind::Deployment => args.name.parse::<Service>().map(drop).map_err(|_| {
            Refusal::new(
                RefusalReason::InvalidArguments,
                &format!(
                    "{} is not a deployment of the application: describe gateway, tasks or notifier",
                    quoted(&args.name, 80)
                ),
            )
        }),
        ObjectKind::Pod => check_pod_name(&args.name),
    }
}

pub(super) async fn run(context: &ToolContext<'_>, args: &DescribeArgs) -> Run {
    let cluster = context.cluster;
    let object = match args.kind {
        ObjectKind::Deployment => match args.name.parse::<Service>() {
            Ok(service) => ObjectRef::Deployment(service),
            Err(_) => {
                return Err(Failure::Refused(check(args).err().unwrap_or_else(|| {
                    Refusal::new(RefusalReason::InvalidArguments, "unknown deployment")
                })))
            }
        },
        ObjectKind::Pod if hides_pod(&args.name) => {
            return Err(Failure::Refused(unknown_pod(
                &args.name,
                cluster.namespace(),
            )));
        }
        ObjectKind::Pod => ObjectRef::Pod(args.name.clone()),
    };

    let description = match cluster.describe(&object).await {
        Ok(description) => description,
        Err(ClusterError::NotFound { kind, name }) if kind == "Pod" && name == args.name => {
            return Err(Failure::Refused(unknown_pod(
                &args.name,
                cluster.namespace(),
            )));
        }
        Err(error) => return Err(error.into()),
    };
    Ok(match description {
        Description::Deployment { deployment, events } => {
            render_deployment(context.now, &deployment, events)
        }
        Description::Pod { pod, events } => render_pod(context.now, &pod, events),
    })
}

/// Where a line of a description comes from, to decide what is given up
/// first when it does not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Detail,
    Variable,
    Event,
}

/// Fits a description: routine events are given up first (oldest first),
/// then environment variables (last ones first), then warnings.
fn fit(head: String, details: Vec<(Part, String)>, events: &[Event]) -> String {
    let event_start = details
        .iter()
        .position(|(part, _)| *part == Part::Event)
        .unwrap_or(details.len());
    let variables: Vec<usize> = (0..details.len())
        .rev()
        .filter(|&index| details[index].0 == Part::Variable)
        .collect();
    let (warnings, routine): (Vec<usize>, Vec<usize>) = event_drop_order(events)
        .into_iter()
        .partition(|&index| events[index].kind == EventKind::Warning);
    let drop_order: Vec<usize> = routine
        .into_iter()
        .map(|index| event_start + index)
        .chain(variables)
        .chain(warnings.into_iter().map(|index| event_start + index))
        .collect();
    let parts: Vec<Part> = details.iter().map(|(part, _)| *part).collect();

    Lines {
        head: vec![head],
        items: details.into_iter().map(|(_, line)| line).collect(),
        tail: Vec::new(),
        drop_order,
        note_at: Note::After,
        note: |dropped: &[usize]| {
            let count = |wanted: Part| {
                dropped
                    .iter()
                    .filter(|&&index| parts[index] == wanted)
                    .count()
            };
            let mut missing = Vec::new();
            match count(Part::Event) {
                0 => {}
                1 => missing.push("1 event".to_owned()),
                events => missing.push(format!("{events} events")),
            }
            match count(Part::Variable) {
                0 => {}
                1 => missing.push("1 variable".to_owned()),
                variables => missing.push(format!("{variables} variables")),
            }
            format!("… not shown: {}", missing.join(", "))
        },
    }
    .fit(MAX_OUTPUT_CHARS)
}

/// The events of an object: a title, then one line each, newest first.
fn event_lines(now: Timestamp, object: &str, events: &[Event]) -> Vec<(Part, String)> {
    if events.is_empty() {
        return vec![(Part::Detail, format!("no event about {object}"))];
    }
    let mut lines = vec![(
        Part::Detail,
        format!("events about {object}, newest first: {}", events.len()),
    )];
    lines.extend(
        events
            .iter()
            .map(|event| (Part::Event, event_line(now, event))),
    );
    lines
}

fn visible_events(events: Vec<Event>) -> Vec<Event> {
    newest_first(
        events
            .into_iter()
            .filter(|event| !hides_event(event))
            .collect(),
    )
}

fn render_deployment(now: Timestamp, deployment: &Deployment, events: Vec<Event>) -> String {
    let replicas = deployment.replicas;
    let revision = deployment.revision.map_or_else(
        || "revision unknown".to_owned(),
        |revision| format!("revision {revision}"),
    );
    let head = format!(
        "deployment {}: desired {}, updated {}, ready {}, available {}, {revision}",
        deployment.service, replicas.desired, replicas.updated, replicas.ready, replicas.available
    );

    let mut details = Vec::new();
    if !deployment.conditions.is_empty() {
        let conditions: Vec<String> = deployment.conditions.iter().map(condition).collect();
        details.push((
            Part::Detail,
            format!("conditions: {}", conditions.join(", ")),
        ));
    }
    if deployment.paused {
        details.push((Part::Detail, "rollouts are paused".to_owned()));
    }
    if let Some(restarted) = &deployment.template.restarted_at {
        let when = chrono::DateTime::parse_from_rfc3339(restarted)
            .map(|time| format!("{} ago", age(now, Some(time.to_utc()))))
            .unwrap_or_else(|_| "at an unreadable time".to_owned());
        details.push((
            Part::Detail,
            format!("pod template restarted {when} ({})", clip(restarted, 40)),
        ));
    }
    for container in &deployment.template.containers {
        details.extend(container_spec(container));
    }
    let events = visible_events(events);
    details.extend(event_lines(
        now,
        &format!("deployment/{}", deployment.service),
        &events,
    ));
    fit(head, details, &events)
}

/// `Available=True (MinimumReplicasAvailable)`; a condition that is not
/// `True` also gets its message.
fn condition(condition: &Condition) -> String {
    let mut text = format!(
        "{}={}",
        token(&condition.kind, 40),
        token(&condition.status, 16)
    );
    let reason = condition.reason.as_deref().map(|reason| token(reason, 60));
    let message = condition
        .message
        .as_deref()
        .filter(|_| condition.status != "True")
        .map(|message| clip(message, 120));
    match (reason, message) {
        (Some(reason), Some(message)) => text.push_str(&format!(" ({reason}: {message})")),
        (Some(reason), None) => text.push_str(&format!(" ({reason})")),
        (None, Some(message)) => text.push_str(&format!(" ({message})")),
        (None, None) => {}
    }
    text
}

fn container_spec(container: &ContainerSpec) -> Vec<(Part, String)> {
    let resources = &container.resources;
    let quantity = |value: &Option<String>| {
        value
            .as_deref()
            .map_or_else(|| "none".to_owned(), |value| token(value, 20))
    };
    let mut lines = vec![
        (
            Part::Detail,
            format!(
                "container {}: image {}",
                token(&container.name, 63),
                token(&container.image, 200)
            ),
        ),
        (
            Part::Detail,
            format!(
                "  cpu: request {}, limit {}",
                quantity(&resources.cpu_request),
                quantity(&resources.cpu_limit)
            ),
        ),
        (
            Part::Detail,
            format!(
                "  memory: request {}, limit {}",
                quantity(&resources.memory_request),
                quantity(&resources.memory_limit)
            ),
        ),
    ];
    lines.extend(
        container
            .env
            .iter()
            .map(|variable| (Part::Variable, format!("  env {}", variable_text(variable)))),
    );
    lines
}

/// `NAME=value`, or `NAME from secret name/key` for a variable whose value
/// comes from elsewhere (the value itself is never read).
pub(super) fn variable_text(variable: &EnvVar) -> String {
    format!("{}{}", token(&variable.name, 80), variable_value(variable))
}

/// The value part of [`variable_text`]: `=value` or ` from <source>`.
pub(super) fn variable_value(variable: &EnvVar) -> String {
    match (&variable.value, &variable.value_from) {
        (Some(value), _) => format!("={}", env_value(&variable.name, value)),
        (None, Some(source)) => format!(" from {}", clip(source, 120)),
        (None, None) => "=\"\"".to_owned(),
    }
}

/// A value written in the pod template, as shown: secrets are redacted.
///
/// A deployment can hold a secret in plain text; the manifests of the game
/// do not, but an output goes to the model and to the spectators, so a
/// variable named like a secret is shown as `<redacted>`, and a password in
/// a URL as `***`. A reference to another variable (`$(POSTGRES_PASSWORD)`)
/// is not a secret and is kept.
fn env_value(name: &str, value: &str) -> String {
    let upper = name.to_uppercase();
    let shown = if value.is_empty() || is_reference(value) {
        value.to_owned()
    } else if SECRET_WORDS.iter().any(|word| upper.contains(word)) {
        return "<redacted>".to_owned();
    } else {
        redact_url_password(value)
    };
    let plain = !shown.is_empty()
        && shown
            .chars()
            .all(|c| !c.is_whitespace() && !matches!(c, '"' | '\\'));
    if plain {
        clip(&shown, MAX_ENV_CHARS)
    } else {
        quoted(&shown, MAX_ENV_CHARS)
    }
}

/// Whether `value` is exactly a reference to another variable, `$(NAME)`.
fn is_reference(value: &str) -> bool {
    value
        .strip_prefix("$(")
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// `scheme://user:password@host/...` with its password replaced by `***`,
/// unless it is a reference to a variable.
fn redact_url_password(value: &str) -> String {
    let Some(scheme_end) = value.find("://") else {
        return value.to_owned();
    };
    let authority_start = scheme_end + 3;
    let rest = &value[authority_start..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let Some(at) = rest[..authority_end].rfind('@') else {
        return value.to_owned();
    };
    let Some(colon) = rest[..at].find(':') else {
        return value.to_owned();
    };
    let password = &rest[colon + 1..at];
    if password.is_empty() || is_reference(password) {
        return value.to_owned();
    }
    format!(
        "{}{}***{}",
        &value[..authority_start],
        &rest[..=colon],
        &rest[at..]
    )
}

fn render_pod(now: Timestamp, pod: &Pod, events: Vec<Event>) -> String {
    let started = match pod.started_at {
        Some(_) => format!("started {} ago", age(now, pod.started_at)),
        None => "not started".to_owned(),
    };
    let node = pod.node.as_deref().map_or_else(
        || "not scheduled".to_owned(),
        |node| format!("node {}", token(node, 63)),
    );
    let head = format!(
        "pod {}: {}, phase {}, ready {}/{}, {} restarts, {started}, {node}",
        token(&pod.name, 80),
        token(&pod.status, 32),
        phase(pod.phase),
        pod.ready_containers(),
        pod.containers.len(),
        pod.restarts()
    );

    let mut details = Vec::new();
    for container in &pod.containers {
        details.push((
            Part::Detail,
            format!(
                "container {}: {}, {}, {} restarts, image {}",
                token(&container.name, 63),
                state(now, &container.state),
                if container.ready {
                    "ready"
                } else {
                    "not ready"
                },
                container.restarts,
                token(&container.image, 200)
            ),
        ));
        if let Some(termination) = &container.last_termination {
            details.push((
                Part::Detail,
                format!(
                    "  last exit: {}, exit code {}, {} ago",
                    termination
                        .reason
                        .as_deref()
                        .map_or_else(|| "no reason given".to_owned(), |reason| token(reason, 40)),
                    termination.exit_code,
                    age(now, termination.finished_at)
                ),
            ));
        }
    }
    let events = visible_events(events);
    details.extend(event_lines(
        now,
        &format!("pod/{}", token(&pod.name, 80)),
        &events,
    ));
    fit(head, details, &events)
}

fn phase(phase: PodPhase) -> &'static str {
    match phase {
        PodPhase::Pending => "Pending",
        PodPhase::Running => "Running",
        PodPhase::Succeeded => "Succeeded",
        PodPhase::Failed => "Failed",
        PodPhase::Unknown => "Unknown",
    }
}

fn state(now: Timestamp, state: &ContainerState) -> String {
    match state {
        ContainerState::Running { started_at } => match started_at {
            Some(_) => format!("running for {}", age(now, *started_at)),
            None => "running".to_owned(),
        },
        ContainerState::Waiting { reason, message } => {
            let reason = reason.as_deref().map(|reason| token(reason, 40));
            let message = message.as_deref().map(|message| clip(message, 120));
            match (reason, message) {
                (Some(reason), Some(message)) => format!("waiting ({reason}: {message})"),
                (Some(reason), None) => format!("waiting ({reason})"),
                (None, Some(message)) => format!("waiting ({message})"),
                (None, None) => "waiting".to_owned(),
            }
        }
        ContainerState::Terminated(termination) => format!(
            "terminated ({}, exit code {}, {} ago)",
            termination
                .reason
                .as_deref()
                .map_or_else(|| "no reason given".to_owned(), |reason| token(reason, 40)),
            termination.exit_code,
            age(now, termination.finished_at)
        ),
        ContainerState::Unknown => "state unknown".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use common::agent_api::{DescribeArgs, ObjectKind, ToolArgs};
    use common::{RefusalReason, Service};

    use super::{env_value, redact_url_password};
    use crate::cluster::{
        Call, ClusterError, Condition, ContainerSpec, ContainerState, EnvVar, EventKind,
        FakeCluster, ObjectRef, Operation, PodTemplate, Resources, Termination,
    };
    use crate::tools::testing::{ago, call, error_text, event, healthy, output, pod, refusal};
    use crate::tools::MAX_OUTPUT_CHARS;

    fn describe(kind: ObjectKind, name: &str) -> ToolArgs {
        ToolArgs::Describe(DescribeArgs {
            kind,
            name: name.to_owned(),
        })
    }

    fn variable(name: &str, value: &str) -> EnvVar {
        EnvVar {
            name: name.to_owned(),
            value: Some(value.to_owned()),
            value_from: None,
        }
    }

    /// The template of `tasks` in the manifests of the game, shortened.
    fn tasks_template() -> PodTemplate {
        PodTemplate {
            containers: vec![ContainerSpec {
                name: "tasks".to_owned(),
                image: "ghcr.io/kowkowfr/chaos-arena-tasks:3f9c1e2".to_owned(),
                env: vec![
                    variable("LISTEN_ADDR", "0.0.0.0:8080"),
                    EnvVar {
                        name: "POSTGRES_PASSWORD".to_owned(),
                        value: None,
                        value_from: Some(
                            "secret postgres-credentials/POSTGRES_PASSWORD".to_owned(),
                        ),
                    },
                    variable(
                        "DATABASE_URL",
                        "postgres://tasks:$(POSTGRES_PASSWORD)@postgres:5432/tasks",
                    ),
                    variable("NOTIFIER_TIMEOUT_MS", "2000"),
                ],
                resources: Resources {
                    cpu_request: Some("50m".to_owned()),
                    cpu_limit: Some("200m".to_owned()),
                    memory_request: Some("48Mi".to_owned()),
                    memory_limit: Some("96Mi".to_owned()),
                },
            }],
            restarted_at: None,
        }
    }

    #[tokio::test]
    async fn a_deployment_with_its_template_and_events() {
        let cluster = healthy();
        cluster.add_deployment(Service::Tasks, 2, tasks_template());
        cluster.add_event(event(
            EventKind::Normal,
            "Deployment",
            "tasks",
            "ScalingReplicaSet",
            "Scaled up replica set tasks-rs1 to 2",
            3_600,
            1,
        ));

        let text = output(&call(&cluster, describe(ObjectKind::Deployment, "tasks")).await);

        assert_eq!(
            text,
            [
                "deployment tasks: desired 2, updated 2, ready 2, available 2, revision 1",
                "container tasks: image ghcr.io/kowkowfr/chaos-arena-tasks:3f9c1e2",
                "  cpu: request 50m, limit 200m",
                "  memory: request 48Mi, limit 96Mi",
                "  env LISTEN_ADDR=0.0.0.0:8080",
                "  env POSTGRES_PASSWORD from secret postgres-credentials/POSTGRES_PASSWORD",
                "  env DATABASE_URL=postgres://tasks:$(POSTGRES_PASSWORD)@postgres:5432/tasks",
                "  env NOTIFIER_TIMEOUT_MS=2000",
                "events about deployment/tasks, newest first: 1",
                "  60m Normal ScalingReplicaSet x1: Scaled up replica set tasks-rs1 to 2",
            ]
            .join("\n")
        );
        assert_eq!(
            cluster.calls(),
            [Call::Describe(ObjectRef::Deployment(Service::Tasks))]
        );
    }

    #[tokio::test]
    async fn a_restarted_and_paused_deployment_without_events() {
        let cluster = healthy();
        let mut template = FakeCluster::template(Service::Gateway);
        template.restarted_at = Some("2026-01-01T00:58:00Z".to_owned());
        cluster.add_deployment(Service::Gateway, 2, template);
        cluster.set_paused(Service::Gateway, true);

        let text = output(&call(&cluster, describe(ObjectKind::Deployment, "gateway")).await);

        assert_eq!(
            text,
            [
                "deployment gateway: desired 2, updated 2, ready 2, available 2, revision 1",
                "rollouts are paused",
                "pod template restarted 2m ago (2026-01-01T00:58:00Z)",
                "container gateway: image ghcr.io/kowkowfr/gateway:1.0.0",
                "  cpu: request 100m, limit 500m",
                "  memory: request 128Mi, limit 256Mi",
                "no event about deployment/gateway",
            ]
            .join("\n")
        );
    }

    #[test]
    fn conditions_say_why_when_they_are_not_true() {
        let available = Condition {
            kind: "Available".to_owned(),
            status: "False".to_owned(),
            reason: Some("MinimumReplicasUnavailable".to_owned()),
            message: Some("Deployment does not have minimum availability.".to_owned()),
        };
        let progressing = Condition {
            kind: "Progressing".to_owned(),
            status: "True".to_owned(),
            reason: Some("NewReplicaSetAvailable".to_owned()),
            message: Some("ReplicaSet \"tasks-5d4f7\" has successfully progressed.".to_owned()),
        };

        assert_eq!(
            super::condition(&available),
            "Available=False (MinimumReplicasUnavailable: Deployment does not have minimum availability.)"
        );
        assert_eq!(
            super::condition(&progressing),
            "Progressing=True (NewReplicaSetAvailable)"
        );
    }

    #[tokio::test]
    async fn a_crashing_pod_with_its_last_exit_and_events() {
        let cluster = healthy();
        let mut crashing = pod(Service::Tasks, "tasks-1", 3 * 3_600);
        crashing.status = "CrashLoopBackOff".to_owned();
        crashing.containers[0].ready = false;
        crashing.containers[0].restarts = 4;
        crashing.containers[0].state = ContainerState::Waiting {
            reason: Some("CrashLoopBackOff".to_owned()),
            message: Some(
                "back-off 40s restarting failed container=tasks pod=tasks-1_arena".to_owned(),
            ),
        };
        crashing.containers[0].last_termination = Some(Termination {
            reason: Some("OOMKilled".to_owned()),
            exit_code: 137,
            finished_at: ago(40),
        });
        cluster.put_pod(Some(Service::Tasks), crashing);
        cluster.add_event(event(
            EventKind::Warning,
            "Pod",
            "tasks-1",
            "BackOff",
            "Back-off restarting failed container tasks in pod tasks-1_arena",
            10,
            7,
        ));
        cluster.add_event(event(
            EventKind::Normal,
            "Pod",
            "tasks-2",
            "Pulled",
            "elsewhere",
            5,
            1,
        ));

        let text = output(&call(&cluster, describe(ObjectKind::Pod, "tasks-1")).await);

        assert_eq!(
            text,
            [
                "pod tasks-1: CrashLoopBackOff, phase Running, ready 0/1, 4 restarts, started 3h ago, node arena-1",
                "container tasks: waiting (CrashLoopBackOff: back-off 40s restarting failed container=tasks pod=tasks-1_arena), \
                 not ready, 4 restarts, image ghcr.io/kowkowfr/tasks:1.0.0",
                "  last exit: OOMKilled, exit code 137, 40s ago",
                "events about pod/tasks-1, newest first: 1",
                "  10s Warning BackOff x7: Back-off restarting failed container tasks in pod tasks-1_arena",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn container_states() {
        let cluster = healthy();
        let mut pod = pod(Service::Gateway, "gateway-1", 600);
        pod.containers[0].state = ContainerState::Running {
            started_at: ago(300),
        };
        let mut sidecar = pod.containers[0].clone();
        sidecar.name = "proxy".to_owned();
        sidecar.state = ContainerState::Terminated(Termination {
            reason: Some("Error".to_owned()),
            exit_code: 1,
            finished_at: ago(5),
        });
        let mut waiting = sidecar.clone();
        waiting.name = "init".to_owned();
        waiting.state = ContainerState::Waiting {
            reason: None,
            message: None,
        };
        let mut unknown = sidecar.clone();
        unknown.name = "other".to_owned();
        unknown.state = ContainerState::Unknown;
        pod.containers.extend([sidecar, waiting, unknown]);
        pod.node = None;
        cluster.put_pod(Some(Service::Gateway), pod);

        let text = output(&call(&cluster, describe(ObjectKind::Pod, "gateway-1")).await);
        let lines: Vec<&str> = text.lines().collect();

        assert!(
            lines[0].ends_with("started 10m ago, not scheduled"),
            "{text}"
        );
        assert!(
            lines[1].starts_with("container gateway: running for 5m, ready"),
            "{text}"
        );
        assert!(
            lines[2].starts_with("container proxy: terminated (Error, exit code 1, 5s ago)"),
            "{text}"
        );
        assert!(
            lines[3].starts_with("container init: waiting, ready"),
            "{text}"
        );
        assert!(
            lines[4].starts_with("container other: state unknown"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_pod_that_does_not_exist_or_is_hidden_is_refused_the_same_way() {
        let cluster = healthy();
        cluster.put_pod(None, pod(Service::Gateway, "chaos-daemon-x2x4k", 60));

        let missing = refusal(&call(&cluster, describe(ObjectKind::Pod, "tasks-9")).await);
        let hidden =
            refusal(&call(&cluster, describe(ObjectKind::Pod, "chaos-daemon-x2x4k")).await);

        assert_eq!(
            missing,
            (
                RefusalReason::InvalidArguments,
                "no pod \"tasks-9\" in arena: `pods` lists the pods".to_owned()
            )
        );
        assert_eq!(
            hidden,
            (
                RefusalReason::InvalidArguments,
                "no pod \"chaos-daemon-x2x4k\" in arena: `pods` lists the pods".to_owned()
            )
        );
    }

    #[tokio::test]
    async fn only_the_deployments_of_the_application_can_be_described() {
        let cluster = healthy();

        for name in ["k6", "postgres", "Tasks", ""] {
            let (reason, message) =
                refusal(&call(&cluster, describe(ObjectKind::Deployment, name)).await);
            assert_eq!(reason, RefusalReason::InvalidArguments);
            assert!(
                message.ends_with(
                    "is not a deployment of the application: describe gateway, tasks or notifier"
                ),
                "{message}"
            );
        }
        let (_, message) = refusal(&call(&cluster, describe(ObjectKind::Pod, "a/b")).await);
        assert_eq!(
            message,
            "\"a/b\" is not a valid pod name: `pods` lists the pods"
        );
        assert_eq!(cluster.calls(), []);
    }

    #[tokio::test]
    async fn a_missing_deployment_or_an_unreachable_cluster_is_an_error_result() {
        let empty = FakeCluster::new();
        let cluster = healthy();
        cluster.fail_next(
            Operation::Describe,
            ClusterError::Unreachable("timeout".to_owned()),
        );

        assert_eq!(
            error_text(&call(&empty, describe(ObjectKind::Deployment, "tasks")).await),
            "describe failed: Deployment `tasks` not found"
        );
        assert_eq!(
            error_text(&call(&cluster, describe(ObjectKind::Pod, "tasks-1")).await),
            "describe failed: cannot reach the API server: timeout"
        );
    }

    #[tokio::test]
    async fn a_long_description_gives_up_events_then_variables() {
        let cluster = healthy();
        let mut template = tasks_template();
        template.containers[0].env = (0..40)
            .map(|index| variable(&format!("SETTING_{index:02}"), &"v".repeat(40)))
            .collect();
        cluster.add_deployment(Service::Tasks, 2, template);
        for index in 0..30 {
            cluster.add_event(event(
                if index == 0 {
                    EventKind::Warning
                } else {
                    EventKind::Normal
                },
                "Deployment",
                "tasks",
                "ScalingReplicaSet",
                "Scaled replica set",
                100 + index,
                1,
            ));
        }

        let text = output(&call(&cluster, describe(ObjectKind::Deployment, "tasks")).await);

        assert!(
            text.chars().count() <= MAX_OUTPUT_CHARS,
            "{}",
            text.chars().count()
        );
        assert!(
            text.contains("events about deployment/tasks, newest first: 30"),
            "{text}"
        );
        assert!(
            text.contains("Warning ScalingReplicaSet"),
            "the warning is kept: {text}"
        );
        let note = text.lines().last().unwrap();
        assert!(note.starts_with("… not shown: 29 events, "), "{note}");
        assert!(note.ends_with(" variables"), "{note}");
        assert!(
            text.contains("SETTING_00="),
            "the first variables are kept: {text}"
        );
    }

    #[test]
    fn secrets_written_in_the_template_are_redacted() {
        assert_eq!(env_value("POSTGRES_PASSWORD", "hunter2"), "<redacted>");
        assert_eq!(env_value("api_token", "abc"), "<redacted>");
        assert_eq!(env_value("CLIENT_SECRET", ""), "\"\"");
        assert_eq!(
            env_value("DB_PASSWORD", "$(POSTGRES_PASSWORD)"),
            "$(POSTGRES_PASSWORD)"
        );
        assert_eq!(
            env_value(
                "DATABASE_URL",
                "postgres://tasks:hunter2@postgres:5432/tasks"
            ),
            "postgres://tasks:***@postgres:5432/tasks"
        );
        assert_eq!(env_value("NOTIFY_DELAY_MS", "5000"), "5000");
        assert_eq!(env_value("GREETING", "hello world"), "\"hello world\"");
    }

    #[test]
    fn url_passwords_are_redacted_but_references_are_kept() {
        let cases = [
            ("postgres://u:p@h/db", "postgres://u:***@h/db"),
            (
                "postgres://u:$(PASSWORD)@h/db",
                "postgres://u:$(PASSWORD)@h/db",
            ),
            ("http://u@h/path", "http://u@h/path"),
            ("http://h/path?x=a:b@c", "http://h/path?x=a:b@c"),
            ("redis://:secret@cache:6379", "redis://:***@cache:6379"),
            ("not a url", "not a url"),
            ("http://u:p:q@h", "http://u:***@h"),
        ];

        for (value, expected) in cases {
            assert_eq!(redact_url_password(value), expected, "{value}");
        }
    }
}
