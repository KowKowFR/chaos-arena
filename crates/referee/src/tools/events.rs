//! `events`: the recent Kubernetes events of the namespace or of a service.

use std::cmp::Reverse;

use common::agent_api::EventsArgs;
use common::{Service, Timestamp};

use super::secrecy::hides_event;
use super::text::{age, clip, table, token, Lines, Note};
use super::{Run, ToolContext, MAX_OUTPUT_CHARS};
use crate::cluster::{Event, EventKind};

/// Longest event message shown.
const MAX_MESSAGE_CHARS: usize = 200;

pub(super) async fn run(context: &ToolContext<'_>, args: &EventsArgs) -> Run {
    let events = context.cluster.list_events(None).await?;
    let selected: Vec<Event> = events
        .into_iter()
        .filter(|event| !hides_event(event))
        .filter(|event| args.service.is_none_or(|service| concerns(event, service)))
        .collect();
    let scope = match args.service {
        Some(service) => format!("about {service}"),
        None => format!("in {}", context.cluster.namespace()),
    };
    Ok(render(context.now, &scope, selected))
}

/// Whether an event is about the deployment of `service`, one of its
/// ReplicaSets or one of its pods, past ones included: their names start
/// with the name of the deployment.
pub(super) fn concerns(event: &Event, service: Service) -> bool {
    match event.object_kind.as_str() {
        "Deployment" => event.object_name == service.as_str(),
        "ReplicaSet" | "Pod" => event
            .object_name
            .strip_prefix(service.as_str())
            .is_some_and(|rest| rest.starts_with('-')),
        _ => false,
    }
}

/// Events newest first; those without a time last.
pub(super) fn newest_first(mut events: Vec<Event>) -> Vec<Event> {
    events.sort_by_key(|event| Reverse(event.last_seen));
    events
}

/// The order in which events are given up when they do not all fit: routine
/// ones before warnings, the oldest first. `events` are newest first.
pub(super) fn drop_order(events: &[Event]) -> Vec<usize> {
    let (normal, warning): (Vec<usize>, Vec<usize>) = (0..events.len())
        .rev()
        .partition(|&index| events[index].kind == EventKind::Normal);
    normal.into_iter().chain(warning).collect()
}

/// What the note says about events that were given up.
pub(super) fn dropped_note(events: &[Event], dropped: &[usize]) -> String {
    let warnings = dropped
        .iter()
        .filter(|&&index| events[index].kind == EventKind::Warning)
        .count();
    match warnings {
        0 => format!("… {} more events not shown", dropped.len()),
        warnings => format!(
            "… {} more events not shown, {warnings} of them Warning",
            dropped.len()
        ),
    }
}

/// `Warning` or `Normal`, as Kubernetes writes them.
pub(super) fn kind_name(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Normal => "Normal",
        EventKind::Warning => "Warning",
    }
}

/// One event about an object already named, for `describe`:
/// `  12s Warning BackOff x7: Back-off restarting failed container`.
pub(super) fn line(now: Timestamp, event: &Event) -> String {
    format!(
        "  {} {} {} x{}: {}",
        age(now, event.last_seen),
        kind_name(event.kind),
        token(&event.reason, 40),
        event.count,
        clip(&event.message, MAX_MESSAGE_CHARS)
    )
}

fn render(now: Timestamp, scope: &str, events: Vec<Event>) -> String {
    if events.is_empty() {
        return format!("no event {scope}");
    }
    let events = newest_first(events);
    let warnings = events
        .iter()
        .filter(|event| event.kind == EventKind::Warning)
        .count();
    let header = format!(
        "events {scope}, newest first: {} ({warnings} Warning)",
        events.len()
    );

    let mut rows = vec![["AGE", "TYPE", "REASON", "OBJECT", "COUNT", "MESSAGE"]
        .map(str::to_owned)
        .to_vec()];
    rows.extend(events.iter().map(|event| {
        vec![
            age(now, event.last_seen),
            kind_name(event.kind).to_owned(),
            token(&event.reason, 40),
            token(
                &format!("{}/{}", event.object_kind.to_lowercase(), event.object_name),
                80,
            ),
            event.count.to_string(),
            clip(&event.message, MAX_MESSAGE_CHARS),
        ]
    }));
    let mut items = table(&rows);
    let columns = items.remove(0);

    Lines {
        head: vec![header, columns],
        items,
        tail: Vec::new(),
        drop_order: drop_order(&events),
        note_at: Note::After,
        note: |dropped: &[usize]| dropped_note(&events, dropped),
    }
    .fit(MAX_OUTPUT_CHARS)
}

#[cfg(test)]
mod tests {
    use common::agent_api::{EventsArgs, ToolArgs};
    use common::Service;

    use super::concerns;
    use crate::cluster::{ClusterError, EventKind, Operation};
    use crate::tools::testing::{call, error_text, event, healthy, output};
    use crate::tools::MAX_OUTPUT_CHARS;

    fn events(service: Option<Service>) -> ToolArgs {
        ToolArgs::Events(EventsArgs { service })
    }

    fn scripted() -> crate::cluster::FakeCluster {
        let cluster = healthy();
        cluster.add_event(event(
            EventKind::Normal,
            "Deployment",
            "tasks",
            "ScalingReplicaSet",
            "Scaled up replica set tasks-5d4f7 to 2",
            3_600,
            1,
        ));
        cluster.add_event(event(
            EventKind::Normal,
            "Pod",
            "tasks-1",
            "Killing",
            "Container tasks failed liveness probe, will be restarted",
            120,
            1,
        ));
        cluster.add_event(event(
            EventKind::Warning,
            "Pod",
            "tasks-1",
            "BackOff",
            "Back-off restarting failed container tasks in pod tasks-1",
            10,
            7,
        ));
        cluster.add_event(event(
            EventKind::Warning,
            "Pod",
            "gateway-1",
            "Unhealthy",
            "Readiness probe failed: HTTP probe failed with statuscode: 503",
            30,
            3,
        ));
        cluster
    }

    #[tokio::test]
    async fn every_event_of_the_namespace_newest_first() {
        let text = output(&call(&scripted(), events(None)).await);

        assert_eq!(
            text,
            [
                "events in arena, newest first: 4 (2 Warning)",
                "AGE  TYPE     REASON             OBJECT            COUNT  MESSAGE",
                "10s  Warning  BackOff            pod/tasks-1       7      Back-off restarting failed container tasks in pod tasks-1",
                "30s  Warning  Unhealthy          pod/gateway-1     3      Readiness probe failed: HTTP probe failed with statuscode: 503",
                "2m   Normal   Killing            pod/tasks-1       1      Container tasks failed liveness probe, will be restarted",
                "60m  Normal   ScalingReplicaSet  deployment/tasks  1      Scaled up replica set tasks-5d4f7 to 2",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn the_events_of_one_service() {
        let text = output(&call(&scripted(), events(Some(Service::Tasks))).await);

        assert_eq!(
            text,
            [
                "events about tasks, newest first: 3 (1 Warning)",
                "AGE  TYPE     REASON             OBJECT            COUNT  MESSAGE",
                "10s  Warning  BackOff            pod/tasks-1       7      Back-off restarting failed container tasks in pod tasks-1",
                "2m   Normal   Killing            pod/tasks-1       1      Container tasks failed liveness probe, will be restarted",
                "60m  Normal   ScalingReplicaSet  deployment/tasks  1      Scaled up replica set tasks-5d4f7 to 2",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn no_event() {
        let cluster = healthy();

        assert_eq!(
            output(&call(&cluster, events(None)).await),
            "no event in arena"
        );
        assert_eq!(
            output(&call(&cluster, events(Some(Service::Notifier))).await),
            "no event about notifier"
        );
    }

    #[tokio::test]
    async fn an_error_of_the_cluster_is_an_error_result() {
        let cluster = scripted();
        cluster.fail_next(
            Operation::ListEvents,
            ClusterError::Forbidden("events is forbidden".to_owned()),
        );

        assert_eq!(
            error_text(&call(&cluster, events(None)).await),
            "events failed: forbidden by the API server: events is forbidden"
        );
    }

    #[test]
    fn an_event_concerns_the_deployment_its_replica_sets_and_its_pods() {
        let about =
            |kind: &str, name: &str| event(EventKind::Normal, kind, name, "Reason", "", 0, 1);

        assert!(concerns(&about("Deployment", "tasks"), Service::Tasks));
        assert!(concerns(
            &about("ReplicaSet", "tasks-5d4f7"),
            Service::Tasks
        ));
        assert!(concerns(&about("Pod", "tasks-5d4f7-x2x4k"), Service::Tasks));
        assert!(!concerns(&about("Deployment", "tasks-db"), Service::Tasks));
        assert!(!concerns(&about("Pod", "taskstore-1"), Service::Tasks));
        assert!(!concerns(&about("Pod", "gateway-1"), Service::Tasks));
        assert!(!concerns(&about("Service", "tasks"), Service::Tasks));
    }

    #[tokio::test]
    async fn many_events_are_cut_keeping_the_warnings() {
        let cluster = healthy();
        for index in 0..80 {
            cluster.add_event(event(
                EventKind::Normal,
                "Pod",
                &format!("gateway-{index}"),
                "Pulled",
                "Container image \"ghcr.io/kowkowfr/chaos-arena-gateway:1.0.0\" already present on machine",
                i64::from(index),
                1,
            ));
        }
        cluster.add_event(event(
            EventKind::Warning,
            "Pod",
            "tasks-1",
            "BackOff",
            "Back-off restarting failed container",
            3_000,
            9,
        ));

        let text = output(&call(&cluster, events(None)).await);

        assert!(text.chars().count() <= MAX_OUTPUT_CHARS);
        assert!(
            text.starts_with("events in arena, newest first: 81 (1 Warning)"),
            "{text}"
        );
        assert!(text.contains("BackOff"), "{text}");
        let note = text.lines().last().unwrap();
        assert!(
            note.starts_with('…') && note.ends_with("more events not shown"),
            "{note}"
        );
        let hidden: usize = note.split(' ').nth(1).unwrap().parse().unwrap();
        let shown = text.lines().count() - 3;
        assert_eq!(shown + hidden, 81);
    }
}
