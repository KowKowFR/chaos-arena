//! Faults and Red's attack.

use serde::{Deserialize, Serialize};

use crate::wire::wire_names;
use crate::Service;

/// The eight kinds of fault Red can inject.
///
/// In JSON each kind is its snake_case name, listed below with the label the
/// UI shows and the technique the referee uses to inject it:
///
/// | JSON                | UI label          | Technique                                 |
/// | ------------------- | ----------------- | ----------------------------------------- |
/// | `"pod_kill"`        | Pod killed        | Chaos Mesh `PodChaos`                     |
/// | `"network_latency"` | Network latency   | Chaos Mesh `NetworkChaos`, delay          |
/// | `"packet_loss"`     | Packet loss       | Chaos Mesh `NetworkChaos`, loss           |
/// | `"http_error"`      | Error responses   | Chaos Mesh `HTTPChaos`, abort             |
/// | `"cpu_stress"`      | CPU saturated     | Chaos Mesh `StressChaos`, CPU             |
/// | `"memory_stress"`   | Memory saturated  | Chaos Mesh `StressChaos`, memory          |
/// | `"bad_config"`      | Bad configuration | deployment patch, wrong variable          |
/// | `"scale_to_zero"`   | Service stopped   | deployment patch, `replicas = 0`          |
///
/// The mapping to Chaos Mesh objects and deployment patches, and the bounds
/// of each kind, belong to the referee's fault catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// A pod of the target service is killed.
    PodKill,
    /// Latency is added to the network traffic of the target service.
    NetworkLatency,
    /// A share of the network packets of the target service is dropped.
    PacketLoss,
    /// HTTP requests to the target service are aborted and fail.
    HttpError,
    /// The CPU of the target service is saturated.
    CpuStress,
    /// The memory of the target service is saturated.
    MemoryStress,
    /// The target deployment is patched with a wrong environment variable.
    BadConfig,
    /// The target deployment is scaled down to zero replicas.
    ScaleToZero,
}

wire_names!(FaultKind as "fault kind" {
    PodKill => "pod_kill",
    NetworkLatency => "network_latency",
    PacketLoss => "packet_loss",
    HttpError => "http_error",
    CpuStress => "cpu_stress",
    MemoryStress => "memory_stress",
    BadConfig => "bad_config",
    ScaleToZero => "scale_to_zero",
});

/// One fault of an attack: a kind of fault on one service, with its
/// intensity.
///
/// ```json
/// { "kind": "http_error", "target": "tasks", "intensity": null }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Fault {
    /// The kind of fault to inject.
    pub kind: FaultKind,
    /// The service the fault is applied to.
    pub target: Service,
    /// How hard the fault hits, for the kinds that take a parameter; `null`
    /// for the others. See [`Attack::intensity`].
    #[serde(default)]
    pub intensity: Option<u32>,
}

/// Red's move for a round: one fault on one service, or a combination of
/// two faults, with its justification.
///
/// This is both the body Red submits to `POST /agents/rounds/{id}/attack` and
/// the hidden answer sheet Blue's [`Diagnosis`](crate::Diagnosis) is compared
/// with. It is also the payload of the `red.attack` event.
///
/// The first fault is written in the fields of the attack itself, as before
/// combined attacks existed: a single fault reads and writes the same JSON
/// as always, and attacks stored before combinations still read. A combined
/// attack adds its other fault in [`second`](Self::second), which is absent
/// otherwise. The referee's catalogue says which pairs are allowed.
///
/// **Secret until the round is finished.** An `Attack` must never reach Blue
/// while the round is played; see [`Event`](crate::Event) for what that means
/// for the live stream.
///
/// ```json
/// {
///   "kind": "network_latency",
///   "target": "notifier",
///   "intensity": 600,
///   "justification": "Blue missed two network faults out of six."
/// }
/// ```
///
/// ```json
/// {
///   "kind": "network_latency",
///   "target": "notifier",
///   "intensity": 600,
///   "justification": "The latency hides the errors of tasks behind it.",
///   "second": { "kind": "http_error", "target": "tasks", "intensity": null }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Attack {
    /// The kind of the first fault.
    pub kind: FaultKind,
    /// The service the first fault is applied to. Blue has to name it, with
    /// its kind, in a diagnosis.
    pub target: Service,
    /// How hard the first fault hits, for the kinds that take a parameter;
    /// `null` for the others.
    ///
    /// The unit depends on [`kind`](Self::kind) and is fixed, together with
    /// the allowed bounds, by the referee's fault catalogue. The design
    /// mockups use milliseconds of added delay for `network_latency` (`600`)
    /// and a percentage of dropped packets for `packet_loss` (`30`).
    pub intensity: Option<u32>,
    /// Red's one-sentence reason for choosing this attack.
    pub justification: String,
    /// The second fault of a combined attack, applied together with the
    /// first; absent for an attack of one fault. Blue has to name each fault
    /// in a diagnosis of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub second: Option<Fault>,
}

impl Attack {
    /// An attack of one fault.
    #[must_use]
    pub fn single(fault: Fault, justification: impl Into<String>) -> Self {
        Self {
            kind: fault.kind,
            target: fault.target,
            intensity: fault.intensity,
            justification: justification.into(),
            second: None,
        }
    }

    /// The first fault of the attack.
    #[must_use]
    pub const fn first(&self) -> Fault {
        Fault {
            kind: self.kind,
            target: self.target,
            intensity: self.intensity,
        }
    }

    /// The faults of the attack, the first one first: one or two.
    #[must_use]
    pub fn faults(&self) -> Vec<Fault> {
        let mut faults = vec![self.first()];
        faults.extend(self.second);
        faults
    }

    /// Whether the attack combines two faults.
    #[must_use]
    pub const fn is_combined(&self) -> bool {
        self.second.is_some()
    }

    /// Whether `kind` is the kind of one of the faults.
    #[must_use]
    pub fn has_kind(&self, kind: FaultKind) -> bool {
        self.kind == kind || self.second.is_some_and(|second| second.kind == kind)
    }

    /// Whether `service` is the target of one of the faults.
    #[must_use]
    pub fn hits(&self, service: Service) -> bool {
        self.target == service || self.second.is_some_and(|second| second.target == service)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Attack, Fault, FaultKind};
    use crate::testing::{assert_json, assert_wire_names};
    use crate::Service;

    #[test]
    fn fault_kind_wire_names() {
        assert_wire_names(
            &FaultKind::ALL,
            &[
                "pod_kill",
                "network_latency",
                "packet_loss",
                "http_error",
                "cpu_stress",
                "memory_stress",
                "bad_config",
                "scale_to_zero",
            ],
        );
    }

    #[test]
    fn there_are_eight_fault_kinds() {
        assert_eq!(FaultKind::ALL.len(), 8);
    }

    #[test]
    fn attack_with_intensity_json() {
        let attack = Attack {
            kind: FaultKind::NetworkLatency,
            target: Service::Notifier,
            intensity: Some(600),
            justification: "Blue missed two network faults out of six.".to_owned(),
            second: None,
        };

        assert_json(
            &attack,
            json!({
                "kind": "network_latency",
                "target": "notifier",
                "intensity": 600,
                "justification": "Blue missed two network faults out of six."
            }),
        );
    }

    #[test]
    fn attack_without_intensity_json() {
        let attack = Attack {
            kind: FaultKind::ScaleToZero,
            target: Service::Tasks,
            intensity: None,
            justification: "No replica, no service.".to_owned(),
            second: None,
        };

        assert_json(
            &attack,
            json!({
                "kind": "scale_to_zero",
                "target": "tasks",
                "intensity": null,
                "justification": "No replica, no service."
            }),
        );
    }

    #[test]
    fn intensity_may_be_omitted_on_input() {
        let attack: Attack = serde_json::from_value(json!({
            "kind": "pod_kill",
            "target": "gateway",
            "justification": "Start simple."
        }))
        .unwrap();

        assert_eq!(attack.intensity, None);
    }

    #[test]
    fn unknown_fault_kinds_and_services_are_rejected() {
        let unknown_kind = json!({ "kind": "disk_full", "target": "tasks", "justification": "" });
        let unknown_target =
            json!({ "kind": "pod_kill", "target": "postgres", "justification": "" });

        assert!(serde_json::from_value::<Attack>(unknown_kind).is_err());
        assert!(serde_json::from_value::<Attack>(unknown_target).is_err());
    }
    #[test]
    fn combined_attack_json() {
        let attack = Attack {
            kind: FaultKind::NetworkLatency,
            target: Service::Notifier,
            intensity: Some(600),
            justification: "The latency hides the errors of tasks behind it.".to_owned(),
            second: Some(Fault {
                kind: FaultKind::HttpError,
                target: Service::Tasks,
                intensity: None,
            }),
        };

        assert_json(
            &attack,
            json!({
                "kind": "network_latency",
                "target": "notifier",
                "intensity": 600,
                "justification": "The latency hides the errors of tasks behind it.",
                "second": { "kind": "http_error", "target": "tasks", "intensity": null }
            }),
        );
        assert!(attack.is_combined());
        assert_eq!(
            attack.faults(),
            [
                Fault {
                    kind: FaultKind::NetworkLatency,
                    target: Service::Notifier,
                    intensity: Some(600),
                },
                Fault {
                    kind: FaultKind::HttpError,
                    target: Service::Tasks,
                    intensity: None,
                },
            ]
        );
        assert!(
            attack.has_kind(FaultKind::HttpError) && attack.has_kind(FaultKind::NetworkLatency)
        );
        assert!(!attack.has_kind(FaultKind::PodKill));
        assert!(attack.hits(Service::Tasks) && attack.hits(Service::Notifier));
        assert!(!attack.hits(Service::Gateway));
    }

    #[test]
    fn an_attack_stored_before_combinations_reads_as_one_fault() {
        let attack: Attack = serde_json::from_value(json!({
            "kind": "pod_kill",
            "target": "gateway",
            "intensity": null,
            "justification": "Start simple."
        }))
        .unwrap();

        assert_eq!(attack.second, None);
        assert!(!attack.is_combined());
        assert_eq!(attack.faults(), [attack.first()]);
        assert_eq!(
            attack,
            Attack::single(
                Fault {
                    kind: FaultKind::PodKill,
                    target: Service::Gateway,
                    intensity: None,
                },
                "Start simple."
            )
        );
    }

    #[test]
    fn the_intensity_of_the_second_fault_may_be_omitted() {
        let fault: Fault =
            serde_json::from_value(json!({ "kind": "http_error", "target": "tasks" })).unwrap();

        assert_eq!(fault.intensity, None);
    }
}
