//! `rollout_history`: the revisions of a deployment and what changed in
//! each.

use common::agent_api::RolloutHistoryArgs;
use common::Timestamp;

use super::describe::{variable_text, variable_value};
use super::text::{age, clip, token, Lines, Note};
use super::{Run, ToolContext, MAX_OUTPUT_CHARS};
use crate::cluster::{ContainerSpec, EnvVar, PodTemplate, Revision};

/// Longest line of a revision.
const MAX_LINE_CHARS: usize = 400;

pub(super) async fn run(context: &ToolContext<'_>, args: &RolloutHistoryArgs) -> Run {
    let revisions = context.cluster.rollout_history(args.service).await?;
    Ok(render(context.now, &args.service.to_string(), &revisions))
}

fn render(now: Timestamp, service: &str, revisions: &[Revision]) -> String {
    if revisions.is_empty() {
        return format!("deployment {service}: no revision");
    }
    let current = revisions
        .iter()
        .find(|revision| revision.current)
        .map_or_else(
            || "unknown".to_owned(),
            |revision| revision.revision.to_string(),
        );
    let head = format!(
        "deployment {service}: {} revisions kept, current revision {current}",
        revisions.len()
    );

    // `revisions` are oldest first; each is compared with the one before.
    let mut lines: Vec<String> = revisions
        .iter()
        .enumerate()
        .map(|(index, revision)| {
            let changes = match index.checked_sub(1).map(|previous| &revisions[previous]) {
                Some(previous) => changes(&previous.template, &revision.template).join(", "),
                None => oldest(&revision.template),
            };
            line(now, revision, &changes)
        })
        .collect();
    lines.reverse();

    Lines {
        head: vec![head],
        drop_order: (0..lines.len()).rev().collect(),
        items: lines,
        tail: Vec::new(),
        note_at: Note::After,
        note: |dropped: &[usize]| format!("… {} older revisions not shown", dropped.len()),
    }
    .fit(MAX_OUTPUT_CHARS)
}

/// `revision 3 (current), 2 pods, created 2m ago: env NOTIFIER_TIMEOUT_MS=1 (was 2000)`
fn line(now: Timestamp, revision: &Revision, changes: &str) -> String {
    let current = if revision.current { " (current)" } else { "" };
    let pods = match revision.replicas {
        1 => "1 pod".to_owned(),
        count => format!("{count} pods"),
    };
    let cause = revision
        .change_cause
        .as_deref()
        .map(|cause| format!(", change-cause {}", super::text::quoted(cause, 120)))
        .unwrap_or_default();
    clip(
        &format!(
            "revision {}{current}, {pods}, created {} ago{cause}: {changes}",
            revision.revision,
            age(now, revision.created_at)
        ),
        MAX_LINE_CHARS,
    )
}

/// What the oldest revision kept runs.
fn oldest(template: &PodTemplate) -> String {
    let images: Vec<String> = template
        .containers
        .iter()
        .map(|container| format!("image {}", token(&container.image, 200)))
        .collect();
    if images.is_empty() {
        "oldest revision kept".to_owned()
    } else {
        format!("oldest revision kept, {}", images.join(", "))
    }
}

/// What changed from the pod template `before` to `after`: images,
/// environment variables, requests and limits, containers added or
/// removed, and a restart.
pub(super) fn changes(before: &PodTemplate, after: &PodTemplate) -> Vec<String> {
    let single = before.containers.len() == 1 && after.containers.len() == 1;
    let mut out = Vec::new();
    for container in &after.containers {
        let prefix = if single {
            String::new()
        } else {
            format!("container {}: ", token(&container.name, 63))
        };
        let previous = before
            .containers
            .iter()
            .find(|previous| previous.name == container.name)
            .or_else(|| single.then(|| &before.containers[0]));
        match previous {
            Some(previous) => out.extend(
                container_changes(previous, container)
                    .into_iter()
                    .map(|change| format!("{prefix}{change}")),
            ),
            None => out.push(format!(
                "container {} added, image {}",
                token(&container.name, 63),
                token(&container.image, 200)
            )),
        }
    }
    for removed in &before.containers {
        let kept = after
            .containers
            .iter()
            .any(|container| container.name == removed.name)
            || single;
        if !kept {
            out.push(format!("container {} removed", token(&removed.name, 63)));
        }
    }
    if after.restarted_at.is_some() && after.restarted_at != before.restarted_at {
        out.push("restart".to_owned());
    }
    if out.is_empty() {
        out.push("no change to the images, environment or resources".to_owned());
    }
    out
}

fn container_changes(before: &ContainerSpec, after: &ContainerSpec) -> Vec<String> {
    let mut out = Vec::new();
    if before.name != after.name {
        out.push(format!(
            "container {} renamed {}",
            token(&before.name, 63),
            token(&after.name, 63)
        ));
    }
    if before.image != after.image {
        out.push(format!(
            "image {} (was {})",
            token(&after.image, 200),
            token(&before.image, 200)
        ));
    }
    out.extend(env_changes(&before.env, &after.env));

    let resources = [
        (
            "cpu request",
            &before.resources.cpu_request,
            &after.resources.cpu_request,
        ),
        (
            "cpu limit",
            &before.resources.cpu_limit,
            &after.resources.cpu_limit,
        ),
        (
            "memory request",
            &before.resources.memory_request,
            &after.resources.memory_request,
        ),
        (
            "memory limit",
            &before.resources.memory_limit,
            &after.resources.memory_limit,
        ),
    ];
    for (name, before, after) in resources {
        if before != after {
            let show = |value: &Option<String>| {
                value
                    .as_deref()
                    .map_or_else(|| "unset".to_owned(), |value| token(value, 20))
            };
            out.push(format!("{name} {} (was {})", show(after), show(before)));
        }
    }
    out
}

/// `env NAME=new (was old)`, `env NAME=new (was unset)`, `env NAME unset
/// (was old)`.
fn env_changes(before: &[EnvVar], after: &[EnvVar]) -> Vec<String> {
    let was = |variable: &EnvVar| {
        let value = variable_value(variable);
        value
            .strip_prefix('=')
            .or_else(|| value.strip_prefix(' '))
            .unwrap_or(&value)
            .to_owned()
    };
    let mut out = Vec::new();
    for variable in after {
        match before
            .iter()
            .find(|previous| previous.name == variable.name)
        {
            None => out.push(format!("env {} (was unset)", variable_text(variable))),
            Some(previous) if previous != variable => out.push(format!(
                "env {} (was {})",
                variable_text(variable),
                was(previous)
            )),
            Some(_) => {}
        }
    }
    for previous in before {
        if !after.iter().any(|variable| variable.name == previous.name) {
            out.push(format!(
                "env {} unset (was {})",
                token(&previous.name, 80),
                was(previous)
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use common::agent_api::{RolloutHistoryArgs, ToolArgs};
    use common::Service;

    use super::changes;
    use crate::cluster::{
        Cluster, ClusterError, ContainerSpec, EnvVar, FakeCluster, MemoryLimit, Operation,
        PodTemplate, Resources,
    };
    use crate::tools::testing::{call, error_text, healthy, output};
    use crate::tools::MAX_OUTPUT_CHARS;

    fn history(service: Service) -> ToolArgs {
        ToolArgs::RolloutHistory(RolloutHistoryArgs { service })
    }

    fn with_variable(service: Service, name: &str, value: &str) -> PodTemplate {
        let mut template = FakeCluster::template(service);
        template.containers[0].env.push(EnvVar {
            name: name.to_owned(),
            value: Some(value.to_owned()),
            value_from: None,
        });
        template
    }

    /// A fake whose clock is far enough before NOW for ages to read well:
    /// its revisions are created at 2026-01-01T00:00:00Z and one second
    /// apart.
    fn cluster() -> FakeCluster {
        let cluster = healthy();
        cluster.add_deployment(
            Service::Tasks,
            2,
            with_variable(Service::Tasks, "NOTIFIER_TIMEOUT_MS", "2000"),
        );
        cluster
    }

    #[tokio::test]
    async fn revisions_newest_first_with_what_changed() {
        let cluster = cluster();
        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(512))
            .await
            .unwrap();
        cluster
            .set_env_var(Service::Tasks, "NOTIFIER_TIMEOUT_MS", Some("1"))
            .await
            .unwrap();

        let text = output(&call(&cluster, history(Service::Tasks)).await);

        assert_eq!(
            text,
            [
                "deployment tasks: 3 revisions kept, current revision 3",
                "revision 3 (current), 2 pods, created 59m ago: env NOTIFIER_TIMEOUT_MS=1 (was 2000)",
                "revision 2, 0 pods, created 60m ago: memory limit 512Mi (was 256Mi)",
                "revision 1, 0 pods, created 60m ago: oldest revision kept, image ghcr.io/kowkowfr/tasks:1.0.0",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn a_rollback_shows_the_change_it_undid() {
        let cluster = cluster();
        cluster
            .set_env_var(Service::Tasks, "NOTIFIER_TIMEOUT_MS", Some("1"))
            .await
            .unwrap();
        cluster.restart(Service::Tasks).await.unwrap();
        cluster.rollback(Service::Tasks).await.unwrap();

        let text = output(&call(&cluster, history(Service::Tasks)).await);
        let lines: Vec<&str> = text.lines().collect();

        assert_eq!(
            lines[0],
            "deployment tasks: 3 revisions kept, current revision 4"
        );
        // Revision 2 (the bad config) came back as revision 4, the restart
        // stamp gone.
        assert!(
            lines[1].starts_with("revision 4 (current), 2 pods, created 60m ago: "),
            "{text}"
        );
        assert!(
            lines[1].ends_with(": no change to the images, environment or resources"),
            "{text}"
        );
        assert!(
            lines[2].ends_with(": env NOTIFIER_TIMEOUT_MS=1 (was 2000), restart"),
            "{text}"
        );
        assert!(
            lines[3].ends_with(": oldest revision kept, image ghcr.io/kowkowfr/tasks:1.0.0"),
            "{text}"
        );
    }

    #[test]
    fn changes_between_two_templates() {
        let before = with_variable(Service::Tasks, "A", "1");
        let mut after = before.clone();
        after.containers[0].image = "ghcr.io/kowkowfr/tasks:2.0.0".to_owned();
        after.containers[0].env = vec![
            EnvVar {
                name: "A".to_owned(),
                value: None,
                value_from: Some("configmap settings/a".to_owned()),
            },
            EnvVar {
                name: "B".to_owned(),
                value: Some("two words".to_owned()),
                value_from: None,
            },
        ];
        after.containers[0].resources.cpu_limit = None;
        after.restarted_at = Some("2026-01-01T00:30:00Z".to_owned());

        assert_eq!(
            changes(&before, &after),
            [
                "image ghcr.io/kowkowfr/tasks:2.0.0 (was ghcr.io/kowkowfr/tasks:1.0.0)",
                "env A from configmap settings/a (was 1)",
                "env B=\"two words\" (was unset)",
                "cpu limit unset (was 500m)",
                "restart",
            ]
        );
        assert_eq!(
            changes(&after, &before),
            [
                "image ghcr.io/kowkowfr/tasks:1.0.0 (was ghcr.io/kowkowfr/tasks:2.0.0)",
                "env A=1 (was from configmap settings/a)",
                "env B unset (was \"two words\")",
                "cpu limit 500m (was unset)",
            ]
        );
    }

    #[test]
    fn containers_added_and_removed() {
        let spec = |name: &str| ContainerSpec {
            name: name.to_owned(),
            image: format!("{name}:1"),
            env: vec![],
            resources: Resources::default(),
        };
        let before = PodTemplate {
            containers: vec![spec("tasks"), spec("proxy")],
            restarted_at: None,
        };
        let after = PodTemplate {
            containers: vec![spec("tasks"), spec("cache")],
            restarted_at: None,
        };

        assert_eq!(
            changes(&before, &after),
            [
                "container cache added, image cache:1",
                "container proxy removed"
            ]
        );
        assert_eq!(
            changes(&before, &before),
            ["no change to the images, environment or resources"]
        );
    }

    #[tokio::test]
    async fn many_revisions_keep_the_newest() {
        let cluster = cluster();
        for index in 0..60 {
            cluster
                .set_env_var(
                    Service::Tasks,
                    "PADDING",
                    Some(&format!("{index}-{}", "p".repeat(40))),
                )
                .await
                .unwrap();
        }

        let text = output(&call(&cluster, history(Service::Tasks)).await);

        assert!(text.chars().count() <= MAX_OUTPUT_CHARS);
        assert!(
            text.lines()
                .nth(1)
                .unwrap()
                .starts_with("revision 61 (current)"),
            "{text}"
        );
        assert!(text.ends_with("older revisions not shown"), "{text}");
    }

    #[tokio::test]
    async fn a_missing_deployment_is_an_error_result() {
        let cluster = FakeCluster::new();
        let failing = healthy();
        failing.fail_next(
            Operation::RolloutHistory,
            ClusterError::Malformed("replica set: missing spec".to_owned()),
        );

        assert_eq!(
            error_text(&call(&cluster, history(Service::Notifier)).await),
            "rollout_history failed: Deployment `notifier` not found"
        );
        assert_eq!(
            error_text(&call(&failing, history(Service::Notifier)).await),
            "rollout_history failed: unexpected exchange with the API server: replica set: missing spec"
        );
    }
}
