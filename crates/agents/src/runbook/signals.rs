//! What the runbook reads from the outputs of `pods` and `promql`, parsed the
//! way the contract of the referee's tools says (`referee::tools`, "Contract
//! for the runbook baseline"; the referee's test `runbook_signals_can_be_read`
//! is the reference reader).

use common::Service;

/// The column of the service table that holds the replicas a deployment
/// asks for.
const DESIRED: &str = "DESIRED";
/// The columns of the pod table the runbook reads.
const SERVICE: &str = "SERVICE";
const STATUS: &str = "STATUS";
const LAST_EXIT: &str = "LAST_EXIT";

/// The `STATUS` of a pod whose container keeps dying.
const CRASH_LOOP: &str = "CrashLoopBackOff";
/// The start of the `LAST_EXIT` of a container killed for its memory.
const OOM_KILLED: &str = "OOMKilled(";

/// The three signals of the `pods` table, each with the services that show
/// it, in the order of the table (gateway, tasks, notifier), without
/// duplicates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PodSignals {
    /// Services whose deployment asks for zero replicas (`DESIRED` is `0`).
    pub zero_replicas: Vec<Service>,
    /// Services with a pod whose container last ended `OOMKilled`.
    pub oom_killed: Vec<Service>,
    /// Services with a pod in `CrashLoopBackOff`.
    pub crash_loop: Vec<Service>,
}

impl PodSignals {
    /// Whether no signal shows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.zero_replicas.is_empty() && self.oom_killed.is_empty() && self.crash_loop.is_empty()
    }
}

/// Reads the signals of the output of `pods` without argument.
///
/// The output is two tables whose cells never contain a space: the services
/// (`SERVICE DESIRED PODS READY`), then the pods (a header starting with
/// `POD`). Lines starting with `…` and the line `no pod` are not rows. A row
/// that does not have one cell per column, a pod of no service (`-`) and a
/// service the runbook does not know are skipped: the reading never fails,
/// it finds fewer signals.
#[must_use]
pub fn read_pods(output: &str) -> PodSignals {
    let mut signals = PodSignals::default();
    let mut header: Vec<&str> = Vec::new();
    let mut in_pods = false;

    for line in output.lines() {
        if line.starts_with('…') || line.trim() == "no pod" {
            continue;
        }
        let cells: Vec<&str> = line.split_whitespace().collect();
        match cells.first() {
            None => continue,
            Some(&"SERVICE") => {
                header = cells;
                in_pods = false;
                continue;
            }
            Some(&"POD") => {
                header = cells;
                in_pods = true;
                continue;
            }
            Some(_) => {}
        }
        if cells.len() != header.len() {
            continue;
        }
        let cell = |column: &str| {
            header
                .iter()
                .position(|name| *name == column)
                .and_then(|index| cells.get(index).copied())
        };
        let Some(service) = cell(SERVICE).and_then(|name| name.parse::<Service>().ok()) else {
            continue;
        };

        if in_pods {
            if cell(STATUS) == Some(CRASH_LOOP) {
                push(&mut signals.crash_loop, service);
            }
            if cell(LAST_EXIT).is_some_and(|exit| exit.starts_with(OOM_KILLED)) {
                push(&mut signals.oom_killed, service);
            }
        } else if cell(DESIRED) == Some("0") {
            push(&mut signals.zero_replicas, service);
        }
    }
    signals
}

fn push(services: &mut Vec<Service>, service: Service) {
    if !services.contains(&service) {
        services.push(service);
    }
}

/// The service of the series with the largest value in the output of a
/// `promql` query of one series per service, when that value is above zero.
///
/// The first line is `vector: <n> series`; each line after it, until the
/// first one starting with `…`, `warning:` or `info:`, is one series whose
/// value is last and alone. `NaN` is no value; `+Inf` is the largest. A tie
/// goes to the series listed first. `None` when the output is not a vector,
/// when no series names a known service, or when no service has errors.
#[must_use]
pub fn most_errors(output: &str) -> Option<Service> {
    let mut lines = output.lines();
    if !lines.next()?.starts_with("vector: ") {
        return None;
    }
    let mut best: Option<(Service, f64)> = None;
    for line in lines {
        if line.starts_with('…') || line.starts_with("warning:") || line.starts_with("info:") {
            break;
        }
        let Some((series, value)) = line.rsplit_once(' ') else {
            continue;
        };
        let Ok(value) = value.parse::<f64>() else {
            continue;
        };
        let Some(service) = series
            .split("service=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .and_then(|name| name.parse::<Service>().ok())
        else {
            continue;
        };
        if value.is_nan() || value <= 0.0 {
            continue;
        }
        if best.is_none_or(|(_, largest)| value > largest) {
            best = Some((service, value));
        }
    }
    best.map(|(service, _)| service)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of the referee's documentation: tasks crash-loops after
    /// an OOM kill, notifier is scaled to zero.
    const TROUBLED: &str = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     1
tasks     1        1     0
notifier  0        0     0
POD        SERVICE  READY  STATUS            RESTARTS  LAST_EXIT       EXITED  AGE
gateway-1  gateway  1/1    Running           0         -               -       3h
tasks-1    tasks    0/1    CrashLoopBackOff  4         OOMKilled(137)  40s     3h
k6-7d9f8   -        1/1    Running           0         -               -       3h
… 3 more pods not shown";

    #[test]
    fn the_three_pod_signals_are_read_with_their_service() {
        assert_eq!(
            read_pods(TROUBLED),
            PodSignals {
                zero_replicas: vec![Service::Notifier],
                oom_killed: vec![Service::Tasks],
                crash_loop: vec![Service::Tasks],
            }
        );
    }

    #[test]
    fn a_healthy_cluster_shows_no_signal() {
        let healthy = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     1
tasks     1        1     1
notifier  1        1     1
POD         SERVICE   READY  STATUS   RESTARTS  LAST_EXIT  EXITED  AGE
gateway-1   gateway   1/1    Running  0         -          -       3h
tasks-1     tasks     1/1    Running  0         -          -       3h
notifier-1  notifier  1/1    Running  0         -          -       3h";

        assert!(read_pods(healthy).is_empty());
        assert!(read_pods("").is_empty());
        assert!(read_pods("the referee could not list the pods").is_empty());
    }

    #[test]
    fn a_crash_without_an_oom_kill_and_an_exit_of_another_reason_are_told_apart() {
        let output = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     0
tasks     1        1     1
notifier  1        1     1
POD         SERVICE   READY  STATUS            RESTARTS  LAST_EXIT  EXITED  AGE
gateway-1   gateway   0/1    CrashLoopBackOff  3         Error(1)   12s     3m
tasks-1     tasks     1/1    Running           1         exit(143)  2m      3h
notifier-1  notifier  1/1    Running           0         -          -       3h";

        assert_eq!(
            read_pods(output),
            PodSignals {
                crash_loop: vec![Service::Gateway],
                ..PodSignals::default()
            }
        );
    }

    #[test]
    fn no_pod_at_all_still_reads_the_service_table() {
        let output = "\
SERVICE   DESIRED  PODS  READY
gateway   0        0     0
tasks     0        0     0
notifier  1        0     0
no pod";

        assert_eq!(
            read_pods(output).zero_replicas,
            [Service::Gateway, Service::Tasks]
        );
    }

    #[test]
    fn rows_that_do_not_fit_their_header_are_skipped() {
        let output = "\
SERVICE   DESIRED  PODS  READY
gateway   0
tasks     0        0     0
POD        SERVICE  READY  STATUS            RESTARTS  LAST_EXIT  EXITED  AGE
tasks-1    tasks    0/1    CrashLoopBackOff
billing-1  billing  0/1    CrashLoopBackOff  4         -          -       3h";

        assert_eq!(
            read_pods(output),
            PodSignals {
                zero_replicas: vec![Service::Tasks],
                ..PodSignals::default()
            }
        );
    }

    #[test]
    fn the_service_with_the_most_errors_is_the_largest_series() {
        let output = "\
vector: 3 series
{service=\"gateway\"} 0.25
{service=\"notifier\"} NaN
{service=\"tasks\"} 2.5
warning: 9.5 is not a series";

        assert_eq!(most_errors(output), Some(Service::Tasks));
    }

    #[test]
    fn labels_and_a_metric_name_around_the_service_are_read() {
        let output = "\
vector: 2 series (sorted by the query)
http_server_requests_total{namespace=\"arena\", service=\"notifier\", status=\"502\"} +Inf
http_server_requests_total{namespace=\"arena\", service=\"gateway\", status=\"502\"} 4";

        assert_eq!(most_errors(output), Some(Service::Notifier));
    }

    #[test]
    fn a_tie_goes_to_the_series_listed_first() {
        let output = "vector: 2 series\n{service=\"gateway\"} 1\n{service=\"tasks\"} 1";

        assert_eq!(most_errors(output), Some(Service::Gateway));
    }

    #[test]
    fn no_errors_no_series_or_no_vector_name_no_service() {
        for output in [
            "vector: 3 series\n{service=\"gateway\"} 0\n{service=\"notifier\"} 0\n{service=\"tasks\"} NaN",
            "vector: 0 series (nothing matched at this instant)",
            "scalar: 4",
            "",
            "vector: 1 series\n… 1 more series not shown\n{service=\"tasks\"} 3",
            "vector: 1 series\n{service=\"billing\"} 3",
            "vector: 1 series\n{service=\"tasks\"} lots",
        ] {
            assert_eq!(most_errors(output), None, "{output}");
        }
    }
}
