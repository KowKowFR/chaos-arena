//! Every value of the catalogue that the fault smoke test may change.
//!
//! **All of these are provisional.** The roadmap says that faults have bounds
//! and gives none. The values below were chosen on paper, from how the target
//! application is built (about 20 requests per second, 2-second timeouts
//! between services, one small node) and from what the documentation and the
//! source of Chaos Mesh 2.8.9 say. Nothing was run against a cluster. The
//! fault smoke test (M2-13) is where they get measured; this file is the one
//! place to change them.
//!
//! A bound has two jobs:
//!
//! - The **minimum** keeps a fault visible. A round whose fault never turns
//!   an SLO red cannot be detected, and an undetected fault is a win for Red:
//!   the weakest value Red may ask for must still hurt. The smoke test should
//!   therefore measure each minimum, not only each default.
//! - The **maximum** keeps the node alive and the round winnable. It is
//!   where a stronger value would stop adding to the fault and start costing
//!   the node or turning the fault into another one.

use std::time::Duration;

use common::Service;

use super::catalogue::Bounds;

/// Delay added by `network_latency` to every packet the pods send, in
/// milliseconds.
///
/// - **Minimum, 200 ms.** The weakest path is a service that only answers
///   (`notifier`): one delayed exchange per request. 200 ms on that single
///   exchange is several times what the application takes when healthy, so
///   the latency SLO should move even there.
/// - **Maximum, 1,000 ms.** Half of the 2-second timeouts of `gateway` and
///   `tasks`: a request that crosses one delayed exchange still completes, so
///   the fault stays a latency fault. Beyond that every request times out,
///   which is an outage, and other kinds already do that. It also bounds what
///   happens to probes: the answer to a probe crosses two delayed exchanges
///   (handshake, then response), so the probes of the target need a timeout
///   above twice this value.
/// - **Default, 600 ms.** The value of the design mockups.
///
/// **The maximum already breaks the round** (staging, 2026-12-09, one
/// replica per service, 60 s holds, issue #201): 1,000 ms on `tasks` turned
/// the gateway error rate red at once and to 1 within 20 s, `tasks` and
/// `gateway` unready, green 11 s after the removal; 1,000 ms on `gateway`
/// went to an error rate of 0.99 then 1 (the gateway unready), green 28 s
/// after. 1,500 ms did the same on both, no faster, and no container
/// restarted. A higher maximum adds no damage, so it stays at 1,000 ms; what
/// was missing in the tournament of 2026-12-08 was a Red that asks for it.
pub const NETWORK_LATENCY_MS: Bounds = Bounds {
    min: 200,
    max: 1_000,
    default: 600,
};

/// Share of the packets the pods send that `packet_loss` drops, in percent.
///
/// - **Minimum, 10 %.** The p95 only moves when more than 5 % of the
///   requests are slowed. At 10 %, one answer in ten waits for a TCP
///   retransmission (200 ms at least).
/// - **Maximum, 60 %.** Most requests then need several retransmissions and
///   many exceed the 2-second timeouts: both SLOs are red. Above it TCP
///   barely completes a handshake within the timeout and the fault is a
///   network partition, not a lossy link.
/// - **Default, 30 %.** The value of the design mockups.
///
/// **The maximum already breaks the round** (staging, 2026-12-09, 60 s
/// holds, issue #201): 60 % on `tasks` took the gateway error rate to 0.98
/// within 30 s, with a p95 of 2.47 s, the pods ready and running; green 29 s
/// after the removal. On `notifier`, which only creations reach, 60 % turned
/// the p95 red in 12 s (0.3 to 0.83 s) with an error rate of 0.02, green 15 s
/// after: diluted, as expected. A higher maximum adds nothing on `tasks` and
/// turns the fault into a partition, so it stays at 60 %.
pub const PACKET_LOSS_PERCENT: Bounds = Bounds {
    min: 10,
    max: 60,
    default: 30,
};

/// Number of busy threads `cpu_stress` runs in the container of each pod,
/// each at [`CPU_STRESS_LOAD_PERCENT`].
///
/// The threads run inside the cgroup of the container, so what they really
/// burn is capped by the CPU limit of the container: 200m by default and one
/// CPU at most in `arena` (its `LimitRange`). The node is protected by that
/// limit, not by this bound.
///
/// - **Minimum, 1.** One thread asks for a whole core, which is at least any
///   CPU limit a container of `arena` can have: the weakest value already
///   saturates the limit and gets the service throttled.
/// - **Maximum, 4.** More threads take a larger share of the same limit from
///   the service. Past a few, the service only gets a sliver of each period
///   and the rest buys nothing but scheduler work on a small node.
/// - **Default, 2.**
pub const CPU_STRESS_WORKERS: Bounds = Bounds {
    min: 1,
    max: 4,
    default: 2,
};

/// Load of each `cpu_stress` thread, in percent of one core.
pub const CPU_STRESS_LOAD_PERCENT: u32 = 100;

/// Memory `memory_stress` allocates in the container of each pod, in MiB.
///
/// The allocation happens inside the cgroup of the container, so it cannot
/// use more than the memory limit of the container (1 GiB at most in
/// `arena`): the kernel kills in that cgroup first. As for the CPU, the node
/// is protected by the limit.
///
/// - **Minimum, 256 MiB.** The fault only shows when the allocation and the
///   service together exceed the limit. 256 MiB does for any limit up to
///   256 MiB, whatever the service itself uses: the default limit of `arena`
///   is 128 MiB. **The memory limit of the three services must not be above
///   this minimum**, or the weakest stress goes unnoticed.
/// - **Maximum, 1,024 MiB.** The largest limit a container of `arena` can
///   have, and the largest limit Blue can set. More cannot be allocated.
/// - **Default, 512 MiB.**
pub const MEMORY_STRESS_MIB: Bounds = Bounds {
    min: 256,
    max: 1_024,
    default: 512,
};

/// Grace period of `pod_kill`, in seconds. Zero kills at once, so the
/// requests in flight fail instead of being drained.
pub const POD_KILL_GRACE_PERIOD_S: u32 = 0;

/// The TCP port the three services listen on (their default `LISTEN_ADDR`).
/// `http_error` intercepts that port.
pub const SERVICE_PORT: u16 = 8080;

/// The request paths `http_error` aborts on `service`, as a wildcard
/// pattern.
///
/// Only the application routes: `/healthz`, `/readyz` and `/metrics` are left
/// alone. With every path aborted the kubelet would restart the containers
/// and Prometheus would lose the service, which is another fault.
#[must_use]
pub const fn http_error_path(service: Service) -> &'static str {
    match service {
        Service::Gateway | Service::Tasks => "/api/*",
        Service::Notifier => "/events",
    }
}

/// An environment variable and the wrong value `bad_config` gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BadConfig {
    /// Name of the variable.
    pub variable: &'static str,
    /// The wrong value.
    pub value: &'static str,
}

/// The wrong variable of each service.
///
/// Each is a timing setting the service reads at startup (see the `Config`
/// of its crate). The wrong value is one the service accepts: it starts,
/// answers its probes, and then fails its requests.
///
/// That is on purpose. A value the service refuses at startup (an invalid
/// `LISTEN_ADDR`) makes the new pods crash, and a rolling update never
/// removes a healthy pod for one that does not become ready: the old pods
/// would keep serving and no SLO would move. The same goes for a wrong
/// upstream URL once readiness checks the dependencies.
///
/// - `gateway`: `UPSTREAM_TIMEOUT_MS=1`. No call to `tasks` completes in one
///   millisecond: every proxied request answers `504`.
/// - `tasks`: `NOTIFIER_TIMEOUT_MS=1`. Every creation answers `504`; reads
///   still work.
/// - `notifier`: `NOTIFY_DELAY_MS=5000`. A notification takes longer than
///   the 2 seconds `tasks` waits: every creation answers `504`, after 2
///   seconds.
///
/// It only works if the readiness probe of the service does not go through
/// the setting that was changed.
#[must_use]
pub const fn bad_config(service: Service) -> BadConfig {
    match service {
        Service::Gateway => BadConfig {
            variable: "UPSTREAM_TIMEOUT_MS",
            value: "1",
        },
        Service::Tasks => BadConfig {
            variable: "NOTIFIER_TIMEOUT_MS",
            value: "1",
        },
        Service::Notifier => BadConfig {
            variable: "NOTIFY_DELAY_MS",
            value: "5000",
        },
    }
}

/// How long after the longest possible round a Chaos Mesh fault expires by
/// itself. See [`safety_duration`](super::safety_duration).
pub const SAFETY_MARGIN: Duration = Duration::from_secs(5 * 60);

/// The longest lifetime ever written in a Chaos Mesh object, whatever the
/// round configuration says.
pub const MAX_SAFETY_DURATION: Duration = Duration::from_secs(24 * 60 * 60);

/// Limits the values above must respect whatever the smoke test finds. A
/// change that breaks one does not compile.
const _: () = {
    // A delayed exchange has to fit in the 2-second timeouts.
    assert!(NETWORK_LATENCY_MS.max < 2_000);
    // A loss of 100 % is a partition.
    assert!(PACKET_LOSS_PERCENT.max < 100);
    // No container of `arena` can have more than 1 GiB.
    assert!(MEMORY_STRESS_MIB.max <= 1_024);
    assert!(CPU_STRESS_LOAD_PERCENT <= 100);
    assert!(SAFETY_MARGIN.as_secs() > 0);
    assert!(SAFETY_MARGIN.as_secs() < MAX_SAFETY_DURATION.as_secs());
};

#[cfg(test)]
mod tests {
    use common::Service;

    use super::{
        bad_config, http_error_path, BadConfig, CPU_STRESS_WORKERS, MEMORY_STRESS_MIB,
        NETWORK_LATENCY_MS, PACKET_LOSS_PERCENT,
    };

    #[test]
    fn bounds_are_ordered() {
        for bounds in [
            NETWORK_LATENCY_MS,
            PACKET_LOSS_PERCENT,
            CPU_STRESS_WORKERS,
            MEMORY_STRESS_MIB,
        ] {
            assert!(bounds.min >= 1, "{bounds:?}");
            assert!(bounds.min <= bounds.default, "{bounds:?}");
            assert!(bounds.default <= bounds.max, "{bounds:?}");
        }
    }

    #[test]
    fn the_values_of_the_design_mockups_are_the_defaults() {
        assert_eq!(NETWORK_LATENCY_MS.default, 600);
        assert_eq!(PACKET_LOSS_PERCENT.default, 30);
    }

    #[test]
    fn http_error_paths_leave_probes_and_metrics_alone() {
        assert_eq!(http_error_path(Service::Gateway), "/api/*");
        assert_eq!(http_error_path(Service::Tasks), "/api/*");
        assert_eq!(http_error_path(Service::Notifier), "/events");

        for service in Service::ALL {
            let pattern = http_error_path(service);
            let prefix = pattern.trim_end_matches('*');
            for spared in ["/healthz", "/readyz", "/metrics"] {
                assert!(!spared.starts_with(prefix), "{pattern} matches {spared}");
            }
        }
    }

    #[test]
    fn bad_config_names_one_timing_variable_per_service() {
        assert_eq!(
            bad_config(Service::Gateway),
            BadConfig {
                variable: "UPSTREAM_TIMEOUT_MS",
                value: "1",
            }
        );
        assert_eq!(
            bad_config(Service::Tasks),
            BadConfig {
                variable: "NOTIFIER_TIMEOUT_MS",
                value: "1",
            }
        );
        assert_eq!(
            bad_config(Service::Notifier),
            BadConfig {
                variable: "NOTIFY_DELAY_MS",
                value: "5000",
            }
        );
    }

    #[test]
    fn bad_config_values_are_numbers_the_services_accept() {
        for service in Service::ALL {
            let value: u64 = bad_config(service).value.parse().unwrap();
            assert!(value > 0);
        }
    }
}
