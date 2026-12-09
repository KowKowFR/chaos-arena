//! An in-memory [`Applications`] for tests.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use common::RoundId;

use super::{Application, Applications, OperationPhase, OperationState};
use crate::cluster::ClusterError;

/// How the fake controller of Argo CD carries out an operation once it is
/// written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeController {
    /// Reads during which the operation runs.
    pub running_reads: usize,
    /// How it ends.
    pub outcome: OperationPhase,
    /// What Argo CD says about its end.
    pub message: String,
    /// Reads after its end during which the application is `Progressing`
    /// before it is `Healthy` (when it succeeded).
    pub progressing_reads: usize,
}

impl Default for FakeController {
    /// One read running, a success, one read progressing.
    fn default() -> Self {
        Self {
            running_reads: 1,
            outcome: OperationPhase::Succeeded,
            message: "successfully synced (all tasks run)".to_owned(),
            progressing_reads: 1,
        }
    }
}

#[derive(Debug, Default)]
struct State {
    application: Application,
    controller: FakeController,
    /// What the next reads answer, before the state of the application.
    answers: VecDeque<Result<Application, ClusterError>>,
    /// Why the next writes of an operation fail.
    request_failures: VecDeque<ClusterError>,
    /// The rounds of the operations written.
    requests: Vec<RoundId>,
    reads: usize,
}

/// An `Application` in memory, with a fake controller that runs the
/// operations written to it ([`FakeController`]). The test scripts the answers
/// of the next reads and writes, and sees what was asked.
#[derive(Debug, Default)]
pub struct FakeApplications {
    state: Mutex<State>,
}

impl FakeApplications {
    /// A synced and healthy application, whose operations succeed.
    #[must_use]
    pub fn healthy() -> Self {
        let fake = Self::default();
        fake.set(Application {
            sync_status: Some("Synced".to_owned()),
            health: Some("Healthy".to_owned()),
            ..Application::default()
        });
        fake
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the application.
    pub fn set(&self, application: Application) {
        self.state().application = application;
    }

    /// Replaces how the controller runs the next operations.
    pub fn set_controller(&self, controller: FakeController) {
        self.state().controller = controller;
    }

    /// The next reads answer these, in order, before the application.
    pub fn answer_next_reads(&self, answers: Vec<Result<Application, ClusterError>>) {
        self.state().answers.extend(answers);
    }

    /// The next write of an operation fails with `error`.
    pub fn fail_next_request(&self, error: ClusterError) {
        self.state().request_failures.push_back(error);
    }

    /// The rounds of the operations written so far.
    #[must_use]
    pub fn requests(&self) -> Vec<RoundId> {
        self.state().requests.clone()
    }

    /// How many times the application was read.
    #[must_use]
    pub fn reads(&self) -> usize {
        self.state().reads
    }
}

#[async_trait]
impl Applications for FakeApplications {
    fn target(&self) -> String {
        "argocd/arena".to_owned()
    }

    async fn get(&self) -> Result<Application, ClusterError> {
        let mut state = self.state();
        state.reads += 1;
        if let Some(answer) = state.answers.pop_front() {
            return answer;
        }
        let current = state.application.clone();
        // The controller moves on after each read.
        let State {
            application,
            controller,
            ..
        } = &mut *state;
        if let Some(operation) = &mut application.last_operation {
            if operation.phase == OperationPhase::Running && application.operation_requested {
                if controller.running_reads > 0 {
                    controller.running_reads -= 1;
                } else {
                    operation.phase = controller.outcome.clone();
                    operation.message = controller.message.clone();
                    application.operation_requested = false;
                    if operation.phase == OperationPhase::Succeeded {
                        application.sync_status = Some("Synced".to_owned());
                        application.health = Some("Progressing".to_owned());
                    }
                }
            } else if application.health.as_deref() == Some("Progressing")
                && operation.phase == OperationPhase::Succeeded
            {
                if controller.progressing_reads > 0 {
                    controller.progressing_reads -= 1;
                } else {
                    application.health = Some("Healthy".to_owned());
                }
            }
        }
        Ok(current)
    }

    async fn request_sync(&self, round: RoundId) -> Result<(), ClusterError> {
        let mut state = self.state();
        if let Some(error) = state.request_failures.pop_front() {
            return Err(error);
        }
        state.requests.push(round);
        state.application.operation_requested = true;
        state.application.last_operation = Some(OperationState {
            phase: OperationPhase::Running,
            message: String::new(),
            round: Some(round.to_string()),
        });
        Ok(())
    }
}
