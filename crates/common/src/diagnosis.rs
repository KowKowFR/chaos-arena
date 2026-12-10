//! Blue's diagnosis and how the referee grades it.

use serde::{Deserialize, Serialize};

use crate::wire::wire_names;
use crate::{FaultKind, Service};

/// Blue's claim about the fault of the round: which service is hit, by which
/// kind of fault.
///
/// This is the body Blue submits to `POST /agents/rounds/{id}/diagnosis`. The
/// referee compares it with Red's [`Attack`](crate::Attack) and answers with a
/// [`GradedDiagnosis`].
///
/// ```json
/// { "service": "tasks", "kind": "packet_loss" }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Diagnosis {
    /// The service Blue believes is under attack.
    pub service: Service,
    /// The kind of fault Blue believes was injected.
    pub kind: FaultKind,
}

/// How a [`Diagnosis`] compares with the answer sheet.
///
/// In JSON: `"correct"`, `"partial"` or `"wrong"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiagnosisOutcome {
    /// Right service and right kind of fault. The referee lifts the fault.
    Correct,
    /// Only one of the two is right: the service or the kind of fault.
    Partial,
    /// Neither the service nor the kind of fault is right.
    Wrong,
}

wire_names!(DiagnosisOutcome as "diagnosis outcome" {
    Correct => "correct",
    Partial => "partial",
    Wrong => "wrong",
});

/// The words that end the output of a `correct` diagnosis that leaves
/// another fault of a combined attack active: the round goes on, and Blue
/// has to find the other fault. Which one it is, is not said.
///
/// ```text
/// correct: 2 attempt(s) left; another fault is still active
/// ```
pub const ANOTHER_FAULT_ACTIVE: &str = "another fault is still active";

/// The end of the output of a `correct` diagnosis in a tournament whose
/// referee does not lift faults
/// ([`Rules::referee_repairs`](crate::read_api::Rules::referee_repairs) is
/// `false`): the fault stays in place, and Blue has to repair the service
/// with its own actions. The round ends when the SLOs are healthy again, or
/// at its deadline.
///
/// ```text
/// correct: 2 attempt(s) left; the fault stays in place: repair the service
/// ```
pub const REPAIR_REQUIRED: &str = "the fault stays in place: repair the service";

/// A [`Diagnosis`] once the referee has graded it.
///
/// It is the referee's answer to Blue and the record it keeps of the attempt.
/// Blue has a limited number of attempts per round (three).
///
/// ```json
/// {
///   "diagnosis": { "service": "tasks", "kind": "packet_loss" },
///   "outcome": "partial",
///   "attempt": 1,
///   "attempts_left": 2
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GradedDiagnosis {
    /// What Blue declared.
    pub diagnosis: Diagnosis,
    /// The referee's grade.
    pub outcome: DiagnosisOutcome,
    /// Which attempt of the round this was, starting at 1.
    pub attempt: u8,
    /// How many attempts Blue still has in this round after this one.
    pub attempts_left: u8,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Diagnosis, DiagnosisOutcome, GradedDiagnosis};
    use crate::testing::{assert_json, assert_wire_names};
    use crate::{FaultKind, Service};

    #[test]
    fn outcome_wire_names() {
        assert_wire_names(&DiagnosisOutcome::ALL, &["correct", "partial", "wrong"]);
    }

    #[test]
    fn diagnosis_json() {
        let diagnosis = Diagnosis {
            service: Service::Tasks,
            kind: FaultKind::PacketLoss,
        };

        assert_json(
            &diagnosis,
            json!({ "service": "tasks", "kind": "packet_loss" }),
        );
    }

    #[test]
    fn graded_diagnosis_json() {
        let graded = GradedDiagnosis {
            diagnosis: Diagnosis {
                service: Service::Tasks,
                kind: FaultKind::PacketLoss,
            },
            outcome: DiagnosisOutcome::Partial,
            attempt: 1,
            attempts_left: 2,
        };

        assert_json(
            &graded,
            json!({
                "diagnosis": { "service": "tasks", "kind": "packet_loss" },
                "outcome": "partial",
                "attempt": 1,
                "attempts_left": 2
            }),
        );
    }

    #[test]
    fn incomplete_diagnosis_is_rejected() {
        assert!(serde_json::from_value::<Diagnosis>(json!({ "service": "tasks" })).is_err());
    }
}
