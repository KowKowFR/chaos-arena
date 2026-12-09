//! The Chaos Mesh objects of the six faults that are injected with one.
//!
//! Pure functions: the exact content of every object the referee can create
//! is pinned by the tests below. Field names and their meaning were read in
//! the documentation and in the API types of Chaos Mesh 2.8.9, the version
//! deployed; see the [module documentation](super) for what that reading
//! could not confirm.
//!
//! Every field is written out, including those that have a default
//! (`direction`, `jitter`, `correlation`), so that an object reads the same
//! whatever defaults the admission webhook of Chaos Mesh applies.

use std::collections::BTreeMap;

use common::{FaultKind, RoundId, Service};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::tuning;
use crate::cluster::{CustomKind, CustomObject, ARENA_NAMESPACE};

/// API group of the Chaos Mesh resources.
pub const GROUP: &str = "chaos-mesh.org";
/// API version of the Chaos Mesh resources.
pub const VERSION: &str = "v1alpha1";

/// Label of the pods of a service: its value is the name of the service.
/// This is the label the selector of every fault matches on.
pub const SERVICE_LABEL: &str = "app.kubernetes.io/name";

/// Label, with [`MANAGED_BY`] as value, carried by every object the referee
/// creates: the label a cleanup lists by.
pub const MANAGED_BY_LABEL: &str = "app.kubernetes.io/managed-by";
/// Value of [`MANAGED_BY_LABEL`].
pub const MANAGED_BY: &str = "referee";
/// Label, with [`PART_OF`] as value, that ties the object to the project.
pub const PART_OF_LABEL: &str = "app.kubernetes.io/part-of";
/// Value of [`PART_OF_LABEL`].
pub const PART_OF: &str = "chaos-arena";
/// Label holding the id of the round the fault belongs to.
pub const ROUND_LABEL: &str = "arena/round";
/// Label holding the kind of the fault, e.g. `network_latency`.
pub const FAULT_LABEL: &str = "arena/fault";
/// Label holding the service the fault is applied to.
pub const TARGET_LABEL: &str = "arena/target";

/// The `PodChaos` resource (`pod_kill`).
#[must_use]
pub fn pod_chaos() -> CustomKind {
    CustomKind::new(GROUP, VERSION, "PodChaos", "podchaos")
}

/// The `NetworkChaos` resource (`network_latency`, `packet_loss`).
#[must_use]
pub fn network_chaos() -> CustomKind {
    CustomKind::new(GROUP, VERSION, "NetworkChaos", "networkchaos")
}

/// The `HTTPChaos` resource (`http_error`).
#[must_use]
pub fn http_chaos() -> CustomKind {
    CustomKind::new(GROUP, VERSION, "HTTPChaos", "httpchaos")
}

/// The `StressChaos` resource (`cpu_stress`, `memory_stress`).
#[must_use]
pub fn stress_chaos() -> CustomKind {
    CustomKind::new(GROUP, VERSION, "StressChaos", "stresschaos")
}

/// The four resources the catalogue uses: exactly those the service account
/// of the referee may create, list and delete.
#[must_use]
pub fn resources() -> [CustomKind; 4] {
    [pod_chaos(), network_chaos(), http_chaos(), stress_chaos()]
}

/// The resource a fault kind is injected with, or `None` for the two kinds
/// that patch the deployment.
#[must_use]
pub fn resource_of(kind: FaultKind) -> Option<CustomKind> {
    match kind {
        FaultKind::PodKill => Some(pod_chaos()),
        FaultKind::NetworkLatency | FaultKind::PacketLoss => Some(network_chaos()),
        FaultKind::HttpError => Some(http_chaos()),
        FaultKind::CpuStress | FaultKind::MemoryStress => Some(stress_chaos()),
        FaultKind::BadConfig | FaultKind::ScaleToZero => None,
    }
}

/// The name of the object of a round: `fault-<round id>`. A round has one
/// attack, so it has at most one object per fault, and creating it twice
/// conflicts instead of injecting twice.
#[must_use]
pub fn object_name(round: RoundId) -> String {
    format!("fault-{round}")
}

/// The name of the object of the second fault of a combined attack:
/// `fault-<round id>-2`. The two faults of a pair may be objects of the same
/// resource (`http_error` on two services), so each has a name of its own.
#[must_use]
pub fn second_object_name(round: RoundId) -> String {
    format!("fault-{round}-2")
}

/// The name of the object of the first fault of `round`, or of its second
/// one.
#[must_use]
pub fn object_name_of(round: RoundId, second: bool) -> String {
    if second {
        second_object_name(round)
    } else {
        object_name(round)
    }
}

/// The labels of the object of a fault.
#[must_use]
pub fn labels(round: RoundId, kind: FaultKind, target: Service) -> BTreeMap<String, String> {
    let mut labels = owned_by_the_referee(Some(round));
    labels.insert(PART_OF_LABEL.to_owned(), PART_OF.to_owned());
    labels.insert(FAULT_LABEL.to_owned(), kind.as_str().to_owned());
    labels.insert(TARGET_LABEL.to_owned(), target.as_str().to_owned());
    labels
}

/// The labels a cleanup lists by: every object the referee created, or only
/// those of `round`.
#[must_use]
pub fn owned_by_the_referee(round: Option<RoundId>) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::from([(MANAGED_BY_LABEL.to_owned(), MANAGED_BY.to_owned())]);
    if let Some(round) = round {
        labels.insert(ROUND_LABEL.to_owned(), round.to_string());
    }
    labels
}

/// The selector of every fault on `target`: the pods of `arena` whose
/// [`SERVICE_LABEL`] is the name of the service, and nothing else.
///
/// Chaos Mesh combines the two fields with "and". No other selector field is
/// ever written; `pods` in particular would make Chaos Mesh ignore both.
fn selector(target: Service) -> Value {
    json!({
        "namespaces": [ARENA_NAMESPACE],
        "labelSelectors": { SERVICE_LABEL: target.as_str() },
    })
}

/// A lifetime as Chaos Mesh reads it: whole seconds, at least one.
fn lifetime(seconds: u64) -> String {
    format!("{}s", seconds.max(1))
}

/// One of the six faults that are injected with a Chaos Mesh object, with
/// its parameters in the unit Chaos Mesh takes them.
///
/// `expires_after_s` is the `duration` of the object, in seconds: the time
/// after which Chaos Mesh stops the fault by itself, counted from the
/// creation of the object.
///
/// In JSON it is an object tagged by `kind`, e.g.
/// `{ "kind": "network_latency", "latency_ms": 600, "expires_after_s": 900 }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChaosFault {
    /// Every pod of the target stops serving: Chaos Mesh replaces the image
    /// of its container with a pause image, until the object is deleted.
    PodKill {
        /// Lifetime of the object, in seconds.
        expires_after_s: u64,
    },
    /// Every packet the pods send is delayed.
    NetworkLatency {
        /// The delay, in milliseconds.
        latency_ms: u32,
        /// Lifetime of the object, in seconds.
        expires_after_s: u64,
    },
    /// A share of the packets the pods send is dropped.
    PacketLoss {
        /// The share, in percent.
        loss_percent: u32,
        /// Lifetime of the object, in seconds.
        expires_after_s: u64,
    },
    /// The requests on the application routes are aborted.
    HttpError {
        /// Lifetime of the object, in seconds.
        expires_after_s: u64,
    },
    /// Busy threads run in the container of each pod.
    CpuStress {
        /// The number of threads.
        workers: u32,
        /// Lifetime of the object, in seconds.
        expires_after_s: u64,
    },
    /// Memory is allocated in the container of each pod.
    MemoryStress {
        /// The amount, in MiB.
        mebibytes: u32,
        /// Lifetime of the object, in seconds.
        expires_after_s: u64,
    },
}

impl ChaosFault {
    /// The kind of fault.
    #[must_use]
    pub const fn kind(&self) -> FaultKind {
        match self {
            Self::PodKill { .. } => FaultKind::PodKill,
            Self::NetworkLatency { .. } => FaultKind::NetworkLatency,
            Self::PacketLoss { .. } => FaultKind::PacketLoss,
            Self::HttpError { .. } => FaultKind::HttpError,
            Self::CpuStress { .. } => FaultKind::CpuStress,
            Self::MemoryStress { .. } => FaultKind::MemoryStress,
        }
    }

    /// The intensity of the fault, in the unit of its kind; `None` for the
    /// kinds without a parameter.
    #[must_use]
    pub const fn intensity(&self) -> Option<u32> {
        match self {
            Self::PodKill { .. } | Self::HttpError { .. } => None,
            Self::NetworkLatency { latency_ms, .. } => Some(*latency_ms),
            Self::PacketLoss { loss_percent, .. } => Some(*loss_percent),
            Self::CpuStress { workers, .. } => Some(*workers),
            Self::MemoryStress { mebibytes, .. } => Some(*mebibytes),
        }
    }

    /// The Chaos Mesh resource the fault is an object of.
    #[must_use]
    pub fn resource(&self) -> CustomKind {
        match self {
            Self::PodKill { .. } => pod_chaos(),
            Self::NetworkLatency { .. } | Self::PacketLoss { .. } => network_chaos(),
            Self::HttpError { .. } => http_chaos(),
            Self::CpuStress { .. } | Self::MemoryStress { .. } => stress_chaos(),
        }
    }

    /// The `spec` of the object, for a fault on `target`.
    fn spec(&self, target: Service) -> Value {
        let selector = selector(target);

        match *self {
            Self::PodKill { expires_after_s } => json!({
                "action": "pod-failure",
                "mode": "all",
                "selector": selector,
                "duration": lifetime(expires_after_s),
            }),
            Self::NetworkLatency {
                latency_ms,
                expires_after_s,
            } => json!({
                "action": "delay",
                "mode": "all",
                "selector": selector,
                "direction": "to",
                "delay": {
                    "latency": format!("{latency_ms}ms"),
                    "jitter": "0ms",
                    "correlation": "0",
                },
                "duration": lifetime(expires_after_s),
            }),
            Self::PacketLoss {
                loss_percent,
                expires_after_s,
            } => json!({
                "action": "loss",
                "mode": "all",
                "selector": selector,
                "direction": "to",
                "loss": {
                    "loss": loss_percent.to_string(),
                    "correlation": "0",
                },
                "duration": lifetime(expires_after_s),
            }),
            Self::HttpError { expires_after_s } => json!({
                "mode": "all",
                "selector": selector,
                "target": "Request",
                "port": tuning::SERVICE_PORT,
                "path": tuning::http_error_path(target),
                "abort": true,
                "duration": lifetime(expires_after_s),
            }),
            Self::CpuStress {
                workers,
                expires_after_s,
            } => json!({
                "mode": "all",
                "selector": selector,
                "stressors": {
                    "cpu": {
                        "workers": workers,
                        "load": tuning::CPU_STRESS_LOAD_PERCENT,
                    },
                },
                "duration": lifetime(expires_after_s),
            }),
            Self::MemoryStress {
                mebibytes,
                expires_after_s,
            } => json!({
                "mode": "all",
                "selector": selector,
                "stressors": {
                    "memory": {
                        "workers": 1,
                        "size": format!("{mebibytes}MiB"),
                    },
                },
                "duration": lifetime(expires_after_s),
            }),
        }
    }

    /// The object that injects the fault on `target` for `round`: its first
    /// fault, or the second one of a combined attack.
    #[must_use]
    pub fn object(&self, round: RoundId, target: Service, second: bool) -> CustomObject {
        CustomObject {
            kind: self.resource(),
            name: object_name_of(round, second),
            labels: labels(round, self.kind(), target),
            spec: self.spec(target),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use common::{FaultKind, RoundId, Service};
    use serde_json::{json, Value};

    use super::{
        labels, lifetime, object_name, object_name_of, owned_by_the_referee, resource_of,
        resources, second_object_name, ChaosFault,
    };
    use crate::cluster::CustomObject;
    use crate::faults::tuning;

    const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
    /// A quarter of an hour, in seconds.
    const QUARTER: u64 = 900;

    const CHAOS_KINDS: [FaultKind; 6] = [
        FaultKind::PodKill,
        FaultKind::NetworkLatency,
        FaultKind::PacketLoss,
        FaultKind::HttpError,
        FaultKind::CpuStress,
        FaultKind::MemoryStress,
    ];

    fn round() -> RoundId {
        ROUND.parse().unwrap()
    }

    /// The fault of `kind` with `intensity`, or with the default of the
    /// kind.
    fn fault(kind: FaultKind, intensity: Option<u32>) -> ChaosFault {
        let expires_after_s = QUARTER;
        match kind {
            FaultKind::PodKill => ChaosFault::PodKill { expires_after_s },
            FaultKind::NetworkLatency => ChaosFault::NetworkLatency {
                latency_ms: intensity.unwrap_or(tuning::NETWORK_LATENCY_MS.default),
                expires_after_s,
            },
            FaultKind::PacketLoss => ChaosFault::PacketLoss {
                loss_percent: intensity.unwrap_or(tuning::PACKET_LOSS_PERCENT.default),
                expires_after_s,
            },
            FaultKind::HttpError => ChaosFault::HttpError { expires_after_s },
            FaultKind::CpuStress => ChaosFault::CpuStress {
                workers: intensity.unwrap_or(tuning::CPU_STRESS_WORKERS.default),
                expires_after_s,
            },
            FaultKind::MemoryStress => ChaosFault::MemoryStress {
                mebibytes: intensity.unwrap_or(tuning::MEMORY_STRESS_MIB.default),
                expires_after_s,
            },
            FaultKind::BadConfig | FaultKind::ScaleToZero => {
                panic!("`{kind}` is not injected with a Chaos Mesh object")
            }
        }
    }

    fn build(kind: FaultKind, target: Service, intensity: Option<u32>) -> CustomObject {
        fault(kind, intensity).object(round(), target, false)
    }

    fn tasks_selector() -> Value {
        json!({
            "namespaces": ["arena"],
            "labelSelectors": { "app.kubernetes.io/name": "tasks" }
        })
    }

    #[test]
    fn resources_are_the_four_the_referee_may_use() {
        let names: Vec<(String, String, String)> = resources()
            .iter()
            .map(|kind| (kind.api_version(), kind.kind.clone(), kind.plural.clone()))
            .collect();
        let expected = [
            ("PodChaos", "podchaos"),
            ("NetworkChaos", "networkchaos"),
            ("HTTPChaos", "httpchaos"),
            ("StressChaos", "stresschaos"),
        ]
        .map(|(kind, plural)| {
            (
                "chaos-mesh.org/v1alpha1".to_owned(),
                kind.to_owned(),
                plural.to_owned(),
            )
        });

        assert_eq!(names, expected);
    }

    #[test]
    fn each_kind_has_its_resource() {
        let resource = |kind| resource_of(kind).map(|resource| resource.kind);

        assert_eq!(resource(FaultKind::PodKill).as_deref(), Some("PodChaos"));
        assert_eq!(
            resource(FaultKind::NetworkLatency).as_deref(),
            Some("NetworkChaos")
        );
        assert_eq!(
            resource(FaultKind::PacketLoss).as_deref(),
            Some("NetworkChaos")
        );
        assert_eq!(resource(FaultKind::HttpError).as_deref(), Some("HTTPChaos"));
        assert_eq!(
            resource(FaultKind::CpuStress).as_deref(),
            Some("StressChaos")
        );
        assert_eq!(
            resource(FaultKind::MemoryStress).as_deref(),
            Some("StressChaos")
        );
        assert_eq!(resource(FaultKind::BadConfig), None);
        assert_eq!(resource(FaultKind::ScaleToZero), None);
        for kind in CHAOS_KINDS {
            let resource = resource_of(kind).unwrap();
            assert!(resources().contains(&resource));
            assert_eq!(fault(kind, None).resource(), resource);
        }
    }

    #[test]
    fn a_chaos_fault_knows_its_kind_and_its_intensity() {
        let intensities = [None, Some(600), Some(30), None, Some(2), Some(512)];

        for (kind, intensity) in CHAOS_KINDS.into_iter().zip(intensities) {
            let fault = fault(kind, intensity);

            assert_eq!(fault.kind(), kind);
            assert_eq!(fault.intensity(), intensity, "{kind}");
        }
    }

    #[test]
    fn chaos_fault_json() {
        let cases = [
            (
                fault(FaultKind::PodKill, None),
                json!({ "kind": "pod_kill", "expires_after_s": 900 }),
            ),
            (
                fault(FaultKind::NetworkLatency, Some(600)),
                json!({ "kind": "network_latency", "latency_ms": 600, "expires_after_s": 900 }),
            ),
            (
                fault(FaultKind::PacketLoss, Some(40)),
                json!({ "kind": "packet_loss", "loss_percent": 40, "expires_after_s": 900 }),
            ),
            (
                fault(FaultKind::HttpError, None),
                json!({ "kind": "http_error", "expires_after_s": 900 }),
            ),
            (
                fault(FaultKind::CpuStress, Some(2)),
                json!({ "kind": "cpu_stress", "workers": 2, "expires_after_s": 900 }),
            ),
            (
                fault(FaultKind::MemoryStress, Some(512)),
                json!({ "kind": "memory_stress", "mebibytes": 512, "expires_after_s": 900 }),
            ),
        ];

        for (fault, expected) in cases {
            assert_eq!(serde_json::to_value(fault).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<ChaosFault>(expected).unwrap(),
                fault
            );
        }
        // The two deployment faults are not Chaos Mesh faults.
        for kind in ["bad_config", "scale_to_zero", "disk_full"] {
            assert!(serde_json::from_value::<ChaosFault>(json!({ "kind": kind })).is_err());
        }
        // Every Chaos Mesh fault lasts, `pod_kill` included: a record
        // without a lifetime is not one of them.
        assert!(serde_json::from_value::<ChaosFault>(json!({ "kind": "pod_kill" })).is_err());
    }

    #[test]
    fn the_object_of_the_second_fault_has_a_name_of_its_own() {
        assert_eq!(
            second_object_name(round()),
            "fault-0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01-2"
        );
        assert_eq!(object_name_of(round(), false), object_name(round()));
        assert_eq!(object_name_of(round(), true), second_object_name(round()));
        let second = fault(FaultKind::HttpError, None).object(round(), Service::Tasks, true);
        assert_eq!(second.name, second_object_name(round()));
        assert_eq!(
            second.labels,
            labels(round(), FaultKind::HttpError, Service::Tasks)
        );
    }

    #[test]
    fn the_object_is_named_after_the_round() {
        assert_eq!(
            object_name(round()),
            "fault-0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01"
        );
        for kind in CHAOS_KINDS {
            assert_eq!(
                build(kind, Service::Tasks, None).name,
                "fault-0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01"
            );
        }
    }

    #[test]
    fn labels_identify_the_fault_and_its_round() {
        let expected = BTreeMap::from(
            [
                ("app.kubernetes.io/managed-by", "referee"),
                ("app.kubernetes.io/part-of", "chaos-arena"),
                ("arena/fault", "network_latency"),
                ("arena/round", ROUND),
                ("arena/target", "notifier"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
        );

        assert_eq!(
            labels(round(), FaultKind::NetworkLatency, Service::Notifier),
            expected
        );
        assert_eq!(
            build(FaultKind::NetworkLatency, Service::Notifier, Some(600)).labels,
            expected
        );
    }

    #[test]
    fn cleanup_labels_are_carried_by_every_object() {
        let everything = owned_by_the_referee(None);
        let of_the_round = owned_by_the_referee(Some(round()));

        assert_eq!(
            everything,
            BTreeMap::from([(
                "app.kubernetes.io/managed-by".to_owned(),
                "referee".to_owned()
            )])
        );
        assert_eq!(
            of_the_round,
            BTreeMap::from([
                (
                    "app.kubernetes.io/managed-by".to_owned(),
                    "referee".to_owned()
                ),
                ("arena/round".to_owned(), ROUND.to_owned()),
            ])
        );
        for kind in CHAOS_KINDS {
            for target in Service::ALL {
                let object = build(kind, target, None);
                for wanted in [&everything, &of_the_round] {
                    for (key, value) in wanted {
                        assert_eq!(object.labels.get(key), Some(value), "{kind} {key}");
                    }
                }
            }
        }
    }

    /// Kubernetes only accepts label values of at most 63 characters made of
    /// letters, digits, `-`, `_` and `.`, starting and ending with a letter
    /// or a digit.
    #[test]
    fn label_values_are_valid_for_kubernetes() {
        for kind in FaultKind::ALL {
            for target in Service::ALL {
                for value in labels(round(), kind, target).values() {
                    let edge = |c: char| c.is_ascii_alphanumeric();
                    assert!(value.len() <= 63, "{value}");
                    assert!(value.starts_with(edge) && value.ends_with(edge), "{value}");
                    assert!(
                        value
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)),
                        "{value}"
                    );
                }
            }
        }
    }

    /// `pod-failure`, not `pod-kill`: a killed pod is replaced by the
    /// deployment in about two seconds, too short for a round (measured on
    /// the staging cluster). A failed pod stays down until the object goes.
    #[test]
    fn pod_kill_object() {
        let object = build(FaultKind::PodKill, Service::Tasks, None);

        assert_eq!(object.kind, super::pod_chaos());
        assert_eq!(
            object.spec,
            json!({
                "action": "pod-failure",
                "mode": "all",
                "selector": tasks_selector(),
                "duration": "900s"
            })
        );
    }

    #[test]
    fn network_latency_object() {
        let object = build(FaultKind::NetworkLatency, Service::Tasks, Some(600));

        assert_eq!(object.kind, super::network_chaos());
        assert_eq!(
            object.spec,
            json!({
                "action": "delay",
                "mode": "all",
                "selector": tasks_selector(),
                "direction": "to",
                "delay": { "latency": "600ms", "jitter": "0ms", "correlation": "0" },
                "duration": "900s"
            })
        );
    }

    #[test]
    fn packet_loss_object() {
        let object = build(FaultKind::PacketLoss, Service::Tasks, Some(40));

        assert_eq!(object.kind, super::network_chaos());
        assert_eq!(
            object.spec,
            json!({
                "action": "loss",
                "mode": "all",
                "selector": tasks_selector(),
                "direction": "to",
                "loss": { "loss": "40", "correlation": "0" },
                "duration": "900s"
            })
        );
    }

    #[test]
    fn http_error_object() {
        let object = build(FaultKind::HttpError, Service::Tasks, None);

        assert_eq!(object.kind, super::http_chaos());
        assert_eq!(
            object.spec,
            json!({
                "mode": "all",
                "selector": tasks_selector(),
                "target": "Request",
                "port": 8080,
                "path": "/api/*",
                "abort": true,
                "duration": "900s"
            })
        );
        assert_eq!(
            build(FaultKind::HttpError, Service::Gateway, None).spec["path"],
            json!("/api/*")
        );
        assert_eq!(
            build(FaultKind::HttpError, Service::Notifier, None).spec["path"],
            json!("/events")
        );
    }

    #[test]
    fn cpu_stress_object() {
        let object = build(FaultKind::CpuStress, Service::Tasks, Some(4));

        assert_eq!(object.kind, super::stress_chaos());
        assert_eq!(
            object.spec,
            json!({
                "mode": "all",
                "selector": tasks_selector(),
                "stressors": { "cpu": { "workers": 4, "load": 100 } },
                "duration": "900s"
            })
        );
    }

    #[test]
    fn memory_stress_object() {
        let object = build(FaultKind::MemoryStress, Service::Tasks, Some(256));

        assert_eq!(object.kind, super::stress_chaos());
        assert_eq!(
            object.spec,
            json!({
                "mode": "all",
                "selector": tasks_selector(),
                "stressors": { "memory": { "workers": 1, "size": "256MiB" } },
                "duration": "900s"
            })
        );
    }

    #[test]
    fn every_chaos_fault_expires_by_itself() {
        for kind in CHAOS_KINDS {
            let spec = build(kind, Service::Gateway, None).spec;

            assert_eq!(spec["duration"], json!("900s"), "{kind}");
        }
    }

    #[test]
    fn lifetime_is_written_in_seconds() {
        assert_eq!(lifetime(900), "900s");
        assert_eq!(lifetime(86_400), "86400s");
        // Never zero: Chaos Mesh would stop the fault as soon as it starts.
        assert_eq!(lifetime(0), "1s");
    }

    /// A pod as a selector sees it.
    struct PodLike<'a> {
        namespace: &'a str,
        labels: &'a [(&'a str, &'a str)],
    }

    /// Whether a Chaos Mesh pod selector matches `pod`, for the two fields
    /// the catalogue writes: the namespaces and the label selectors, combined
    /// with "and". Any other field makes the test fail: it would have to be
    /// understood before being trusted.
    fn selects(selector: &Value, pod: &PodLike<'_>) -> bool {
        let fields = selector.as_object().unwrap();
        for field in fields.keys() {
            assert!(
                field == "namespaces" || field == "labelSelectors",
                "unexpected selector field `{field}`"
            );
        }
        let namespaces: Vec<&str> = fields["namespaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|namespace| namespace.as_str().unwrap())
            .collect();
        let wanted = fields["labelSelectors"].as_object().unwrap();
        // An empty list of namespaces or of labels would select more than
        // one service.
        assert!(!namespaces.is_empty() && !wanted.is_empty());

        namespaces.contains(&pod.namespace)
            && wanted.iter().all(|(key, value)| {
                pod.labels
                    .iter()
                    .any(|(name, found)| *name == key.as_str() && Some(*found) == value.as_str())
            })
    }

    /// Every key of `value`, at any depth.
    fn keys(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                for (key, nested) in fields {
                    found.push(key.clone());
                    keys(nested, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| keys(item, found)),
            _ => {}
        }
    }

    /// Every (kind, target, intensity) the catalogue can generate: the six
    /// kinds on the three services, at both ends of the bounds and at the
    /// default.
    fn every_object() -> Vec<(FaultKind, Service, CustomObject)> {
        let mut objects = Vec::new();
        for kind in CHAOS_KINDS {
            let bounds = match kind {
                FaultKind::NetworkLatency => Some(tuning::NETWORK_LATENCY_MS),
                FaultKind::PacketLoss => Some(tuning::PACKET_LOSS_PERCENT),
                FaultKind::CpuStress => Some(tuning::CPU_STRESS_WORKERS),
                FaultKind::MemoryStress => Some(tuning::MEMORY_STRESS_MIB),
                _ => None,
            };
            let intensities = match bounds {
                Some(bounds) => vec![None, Some(bounds.min), Some(bounds.max)],
                None => vec![None],
            };
            for target in Service::ALL {
                for &intensity in &intensities {
                    objects.push((kind, target, build(kind, target, intensity)));
                }
            }
        }
        objects
    }

    #[test]
    fn the_selector_is_exactly_the_namespace_and_the_label_of_the_target() {
        for (kind, target, object) in every_object() {
            assert_eq!(
                object.spec["selector"],
                json!({
                    "namespaces": ["arena"],
                    "labelSelectors": { "app.kubernetes.io/name": target.as_str() }
                }),
                "{kind} on {target}"
            );
        }
    }

    #[test]
    fn a_fault_selects_the_pods_of_its_target_and_no_other_pod() {
        let pod_of = |service: Service| -> &'static [(&'static str, &'static str)] {
            match service {
                Service::Gateway => &[
                    ("app.kubernetes.io/name", "gateway"),
                    ("app.kubernetes.io/part-of", "chaos-arena"),
                    ("pod-template-hash", "7d9f8c6b5"),
                ],
                Service::Tasks => &[
                    ("app.kubernetes.io/name", "tasks"),
                    ("app.kubernetes.io/part-of", "chaos-arena"),
                    ("pod-template-hash", "5b6c8f9d7"),
                ],
                Service::Notifier => &[
                    ("app.kubernetes.io/name", "notifier"),
                    ("app.kubernetes.io/part-of", "chaos-arena"),
                    ("pod-template-hash", "6c5b7d8f9"),
                ],
            }
        };

        for (kind, target, object) in every_object() {
            let selector = &object.spec["selector"];
            let context = format!("{kind} on {target}");

            for service in Service::ALL {
                let in_arena = PodLike {
                    namespace: "arena",
                    labels: pod_of(service),
                };
                assert_eq!(
                    selects(selector, &in_arena),
                    service == target,
                    "{context}: pod of {service}"
                );

                // The same pod in any other namespace is out of reach.
                for namespace in ["arena-system", "monitoring", "chaos-mesh", "kube-system"] {
                    let elsewhere = PodLike {
                        namespace,
                        labels: pod_of(service),
                    };
                    assert!(
                        !selects(selector, &elsewhere),
                        "{context}: {service} in {namespace}"
                    );
                }
            }

            let others: [&[(&str, &str)]; 5] = [
                // The load generator, under the names it could be given.
                &[("app.kubernetes.io/name", "k6")],
                &[
                    ("app.kubernetes.io/name", "load-generator"),
                    ("app.kubernetes.io/part-of", "chaos-arena"),
                ],
                // A pod that names the service under another label.
                &[
                    ("app", target.as_str()),
                    ("app.kubernetes.io/component", target.as_str()),
                ],
                // A database or a debug pod of the namespace.
                &[("app.kubernetes.io/name", "postgres")],
                &[],
            ];
            for labels in others {
                let pod = PodLike {
                    namespace: "arena",
                    labels,
                };
                assert!(!selects(selector, &pod), "{context}: {labels:?}");
            }
        }
    }

    /// The fields through which a Chaos Mesh object can reach something
    /// else than the pods of its selector. None may ever be generated.
    #[test]
    fn no_object_carries_a_field_that_widens_its_reach() {
        let forbidden = [
            // Other ways to select pods. `pods` replaces the whole selector.
            "pods",
            "fieldSelectors",
            "expressionSelectors",
            "annotationSelectors",
            "nodes",
            "nodeSelectors",
            "podPhaseSelectors",
            // NetworkChaos: a second selector, and hosts outside the cluster.
            "externalTargets",
            "targetDevice",
            "device",
            // Another cluster.
            "remoteCluster",
            // Free-form arguments passed to the stress tools.
            "stressngStressors",
            "options",
        ];

        for (kind, target, object) in every_object() {
            let mut found = Vec::new();
            keys(&object.spec, &mut found);
            let context = format!("{kind} on {target}");

            for field in forbidden {
                assert!(
                    !found.iter().any(|key| key == field),
                    "{context}: `{field}`"
                );
            }
            // One selector, with one list of namespaces: no `target` selector
            // hides a second one. (`target` is also the name of a plain
            // string field of HTTPChaos, checked here to be a string.)
            assert_eq!(
                found.iter().filter(|key| *key == "selector").count(),
                1,
                "{context}"
            );
            assert_eq!(
                found.iter().filter(|key| *key == "namespaces").count(),
                1,
                "{context}"
            );
            assert!(
                object.spec.get("target").is_none_or(Value::is_string),
                "{context}"
            );
            // Every pod of the service, whatever their number: no value to
            // get wrong.
            assert_eq!(object.spec["mode"], json!("all"), "{context}");
            assert_eq!(object.spec.get("value"), None, "{context}");
        }
    }

    #[test]
    fn intensities_are_written_in_the_unit_of_the_kind() {
        let latency = tuning::NETWORK_LATENCY_MS;
        let loss = tuning::PACKET_LOSS_PERCENT;
        let workers = tuning::CPU_STRESS_WORKERS;
        let memory = tuning::MEMORY_STRESS_MIB;
        let spec = |kind, intensity| build(kind, Service::Notifier, Some(intensity)).spec;

        for (value, written) in [(latency.min, "200ms"), (latency.max, "1000ms")] {
            assert_eq!(
                spec(FaultKind::NetworkLatency, value)["delay"]["latency"],
                json!(written)
            );
        }
        for (value, written) in [(loss.min, "40"), (loss.max, "60")] {
            assert_eq!(
                spec(FaultKind::PacketLoss, value)["loss"]["loss"],
                json!(written)
            );
        }
        for value in [workers.min, workers.max] {
            assert_eq!(
                spec(FaultKind::CpuStress, value)["stressors"]["cpu"]["workers"],
                json!(value)
            );
        }
        for (value, written) in [(memory.min, "256MiB"), (memory.max, "1024MiB")] {
            assert_eq!(
                spec(FaultKind::MemoryStress, value)["stressors"]["memory"]["size"],
                json!(written)
            );
        }
    }
}
