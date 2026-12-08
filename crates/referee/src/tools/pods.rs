//! `pods`: the pods of the namespace, and how many each service should have.

use std::collections::BTreeSet;

use common::agent_api::PodsArgs;
use common::{Service, Timestamp};

use super::text::{age, table, token, Lines, Note};
use super::{read_deployment, visible, Run, ToolContext, MAX_OUTPUT_CHARS};
use crate::cluster::Pod;

/// The pods of one service, with the number its deployment asks for.
struct Group {
    service: Service,
    desired: u32,
    pods: Vec<Pod>,
}

pub(super) async fn run(context: &ToolContext<'_>, args: &PodsArgs) -> Run {
    let cluster = context.cluster;
    let services = args
        .service
        .map_or_else(|| Service::ALL.to_vec(), |service| vec![service]);

    let mut groups = Vec::with_capacity(services.len());
    for service in services {
        let desired = read_deployment(cluster, service).await?.replicas.desired;
        let pods = visible(cluster.list_pods(Some(service)).await?);
        groups.push(Group {
            service,
            desired,
            pods,
        });
    }
    let others = match args.service {
        Some(_) => Vec::new(),
        None => {
            let listed: BTreeSet<&str> = groups
                .iter()
                .flat_map(|group| group.pods.iter().map(|pod| pod.name.as_str()))
                .collect();
            visible(cluster.list_pods(None).await?)
                .into_iter()
                .filter(|pod| !listed.contains(pod.name.as_str()))
                .collect()
        }
    };
    Ok(render(context.now, &groups, &others, args.service))
}

/// Whether a pod looks fine: every container ready, none restarted.
fn healthy(pod: &Pod) -> bool {
    pod.is_ready() && pod.restarts() == 0
}

fn render(now: Timestamp, groups: &[Group], others: &[Pod], filter: Option<Service>) -> String {
    let mut services = vec![cells(&["SERVICE", "DESIRED", "PODS", "READY"])];
    services.extend(groups.iter().map(|group| {
        let ready = group.pods.iter().filter(|pod| pod.is_ready()).count();
        vec![
            group.service.to_string(),
            group.desired.to_string(),
            group.pods.len().to_string(),
            ready.to_string(),
        ]
    }));
    let mut head = table(&services);

    let pods: Vec<(Option<Service>, &Pod)> = groups
        .iter()
        .flat_map(|group| group.pods.iter().map(|pod| (Some(group.service), pod)))
        .chain(others.iter().map(|pod| (None, pod)))
        .collect();
    if pods.is_empty() {
        head.push(match filter {
            Some(service) => format!("no pod of {service}"),
            None => "no pod".to_owned(),
        });
        return super::text::cut(&head.join("\n"), MAX_OUTPUT_CHARS);
    }

    let mut rows = vec![cells(&[
        "POD",
        "SERVICE",
        "READY",
        "STATUS",
        "RESTARTS",
        "LAST_EXIT",
        "EXITED",
        "AGE",
    ])];
    rows.extend(pods.iter().map(|(service, pod)| row(now, *service, pod)));
    let mut items = table(&rows);
    head.push(items.remove(0));

    // Healthy pods are given up first, the last ones first.
    let (fine, troubled): (Vec<usize>, Vec<usize>) = (0..pods.len())
        .rev()
        .partition(|&index| healthy(pods[index].1));
    Lines {
        head,
        items,
        tail: Vec::new(),
        drop_order: fine.into_iter().chain(troubled).collect(),
        note_at: Note::After,
        note: |dropped: &[usize]| format!("… {} more pods not shown", dropped.len()),
    }
    .fit(MAX_OUTPUT_CHARS)
}

fn cells(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// One pod as a row of the table.
fn row(now: Timestamp, service: Option<Service>, pod: &Pod) -> Vec<String> {
    // The most recent end among the containers that were restarted.
    let last_exit = pod
        .containers
        .iter()
        .filter_map(|container| container.last_termination.as_ref())
        .max_by_key(|termination| termination.finished_at);
    let (exit, exited) = match last_exit {
        Some(termination) => (
            format!(
                "{}({})",
                termination
                    .reason
                    .as_deref()
                    .map_or_else(|| "exit".to_owned(), |reason| token(reason, 32)),
                termination.exit_code
            ),
            age(now, termination.finished_at),
        ),
        None => ("-".to_owned(), "-".to_owned()),
    };
    vec![
        token(&pod.name, 80),
        service.map_or_else(|| "-".to_owned(), |service| service.to_string()),
        format!("{}/{}", pod.ready_containers(), pod.containers.len()),
        token(&pod.status, 32),
        pod.restarts().to_string(),
        exit,
        exited,
        age(now, pod.started_at),
    ]
}

#[cfg(test)]
mod tests {
    use common::agent_api::{PodsArgs, ToolArgs};
    use common::Service;

    use crate::cluster::{
        Cluster, ClusterError, ContainerState, FakeCluster, Operation, Termination,
    };
    use crate::tools::testing::{ago, call, error_text, healthy, output, pod};
    use crate::tools::MAX_OUTPUT_CHARS;

    fn pods(service: Option<Service>) -> ToolArgs {
        ToolArgs::Pods(PodsArgs { service })
    }

    /// The healthy application, pods started three hours ago, `tasks-1`
    /// crashing after being killed for memory, and the load generator.
    fn cluster() -> FakeCluster {
        let cluster = healthy();
        let mut crashing = pod(Service::Tasks, "tasks-1", 3 * 3_600);
        crashing.status = "CrashLoopBackOff".to_owned();
        crashing.containers[0].ready = false;
        crashing.containers[0].restarts = 4;
        crashing.containers[0].state = ContainerState::Waiting {
            reason: Some("CrashLoopBackOff".to_owned()),
            message: None,
        };
        crashing.containers[0].last_termination = Some(Termination {
            reason: Some("OOMKilled".to_owned()),
            exit_code: 137,
            finished_at: ago(40),
        });
        cluster.put_pod(Some(Service::Tasks), crashing);
        cluster.put_pod(None, pod(Service::Gateway, "k6-7d9f8", 3 * 3_600));
        cluster
    }

    #[tokio::test]
    async fn every_service_then_every_pod() {
        let cluster = cluster();
        cluster.scale(Service::Notifier, 0).await.unwrap();
        cluster.remove_pod("notifier-1");
        cluster.remove_pod("notifier-2");

        let text = output(&call(&cluster, pods(None)).await);

        assert_eq!(
            text,
            [
                "SERVICE   DESIRED  PODS  READY",
                "gateway   2        2     2",
                "tasks     2        2     1",
                "notifier  0        0     0",
                "POD        SERVICE  READY  STATUS            RESTARTS  LAST_EXIT       EXITED  AGE",
                "gateway-1  gateway  1/1    Running           0         -               -       3h",
                "gateway-2  gateway  1/1    Running           0         -               -       3h",
                "tasks-1    tasks    0/1    CrashLoopBackOff  4         OOMKilled(137)  40s     3h",
                "tasks-2    tasks    1/1    Running           0         -               -       3h",
                "k6-7d9f8   -        1/1    Running           0         -               -       3h",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn one_service() {
        let text = output(&call(&cluster(), pods(Some(Service::Tasks))).await);

        assert_eq!(
            text,
            [
                "SERVICE  DESIRED  PODS  READY",
                "tasks    2        2     1",
                "POD      SERVICE  READY  STATUS            RESTARTS  LAST_EXIT       EXITED  AGE",
                "tasks-1  tasks    0/1    CrashLoopBackOff  4         OOMKilled(137)  40s     3h",
                "tasks-2  tasks    1/1    Running           0         -               -       3h",
            ]
            .join("\n")
        );
    }

    #[tokio::test]
    async fn a_service_without_pods() {
        let cluster = healthy();
        cluster.scale(Service::Tasks, 0).await.unwrap();
        cluster.remove_pod("tasks-1");
        cluster.remove_pod("tasks-2");

        let text = output(&call(&cluster, pods(Some(Service::Tasks))).await);

        assert_eq!(
            text,
            "SERVICE  DESIRED  PODS  READY\ntasks    0        0     0\nno pod of tasks"
        );
    }

    #[tokio::test]
    async fn an_empty_namespace_has_services_without_pods() {
        let cluster = FakeCluster::new();
        for service in Service::ALL {
            cluster.add_deployment(service, 1, FakeCluster::template(service));
        }

        let text = output(&call(&cluster, pods(None)).await);

        assert!(
            text.ends_with("notifier  1        0     0\nno pod"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn an_error_of_the_cluster_is_an_error_result() {
        let cluster = cluster();
        cluster.fail_next(
            Operation::ListPods,
            ClusterError::Unreachable("connection refused".to_owned()),
        );

        let text = error_text(&call(&cluster, pods(None)).await);

        assert_eq!(
            text,
            "pods failed: cannot reach the API server: connection refused"
        );
    }

    #[tokio::test]
    async fn a_missing_deployment_is_an_error_result() {
        let cluster = FakeCluster::new();

        let text = error_text(&call(&cluster, pods(Some(Service::Gateway))).await);

        assert_eq!(text, "pods failed: Deployment `gateway` not found");
    }

    #[tokio::test]
    async fn many_pods_are_cut_keeping_those_in_trouble() {
        let cluster = cluster();
        for index in 0..60 {
            cluster.put_pod(
                None,
                pod(Service::Gateway, &format!("filler-{index:02}"), 60),
            );
        }

        let text = output(&call(&cluster, pods(None)).await);

        assert!(text.chars().count() <= MAX_OUTPUT_CHARS);
        assert!(
            text.lines().any(|line| line.split_whitespace().take(4).eq([
                "tasks-1",
                "tasks",
                "0/1",
                "CrashLoopBackOff"
            ])),
            "{text}"
        );
        assert!(text.ends_with("more pods not shown"), "{text}");
        let shown = text.lines().filter(|line| line.contains("Running")).count();
        let note = text.lines().last().unwrap();
        let hidden: usize = note.split(' ').nth(1).unwrap().parse().unwrap();
        // Every pod is either shown or counted in the note.
        assert_eq!(shown + 1 + hidden, 67, "{text}");
    }
}
