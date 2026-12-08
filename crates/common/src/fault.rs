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

/// Red's move for a round: one fault on one service, with its justification.
///
/// This is both the body Red submits to `POST /agents/rounds/{id}/attack` and
/// the hidden answer sheet Blue's [`Diagnosis`](crate::Diagnosis) is compared
/// with. It is also the payload of the `red.attack` event.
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
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Attack {
    /// The kind of fault to inject.
    pub kind: FaultKind,
    /// The service the fault is applied to. It is the service Blue has to name
    /// in its diagnosis.
    pub target: Service,
    /// How hard the fault hits, for the kinds that take a parameter; `null`
    /// for the others.
    ///
    /// The unit depends on [`kind`](Self::kind) and is fixed, together with
    /// the allowed bounds, by the referee's fault catalogue. The design
    /// mockups use milliseconds of added delay for `network_latency` (`600`)
    /// and a percentage of dropped packets for `packet_loss` (`30`).
    pub intensity: Option<u32>,
    /// Red's one-sentence reason for choosing this attack.
    pub justification: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Attack, FaultKind};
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
}
