//! The error of every cluster operation.

use common::Service;
use thiserror::Error;

/// Why a [`Cluster`](super::Cluster) operation failed.
///
/// The error carries text and plain values only, never a `kube` type: the
/// fake builds the same errors as the real client, tests compare them with
/// `==`, and callers can turn them into a tool result without knowing the
/// Kubernetes client.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ClusterError {
    /// The object does not exist in the namespace of the client.
    #[error("{kind} `{name}` not found")]
    NotFound {
        /// Kind of the object, as Kubernetes spells it (`Pod`, `Deployment`,
        /// `NetworkChaos`, ...).
        kind: String,
        /// Name of the object.
        name: String,
    },

    /// The service account of the referee is not allowed to do this
    /// (HTTP 401 or 403). It points at a gap in the RBAC of the referee.
    #[error("forbidden by the API server: {0}")]
    Forbidden(String),

    /// The request conflicts with the state of the cluster (HTTP 409): the
    /// object already exists, or it changed while it was being modified.
    #[error("conflict: {0}")]
    Conflict(String),

    /// The API server refused the content of the request (HTTP 400 or 422),
    /// for example a memory limit lower than the memory request.
    #[error("rejected by the API server: {0}")]
    Invalid(String),

    /// The deployment has a single revision: there is nothing to roll back
    /// to.
    #[error("deployment `{0}` has no previous revision to roll back to")]
    NoPreviousRevision(Service),

    /// The deployment is paused: a rollback would not be rolled out.
    #[error("deployment `{0}` is paused")]
    Paused(Service),

    /// The deployment has several containers and none is named after the
    /// service, so the client cannot tell which one to patch.
    #[error("deployment `{service}` has no container named `{service}` among {containers:?}")]
    AmbiguousContainer {
        /// The deployment that was inspected.
        service: Service,
        /// The names of its containers.
        containers: Vec<String>,
    },

    /// Any other error answered by the API server.
    #[error("the API server answered {code} {reason}: {message}")]
    Api {
        /// HTTP status code.
        code: u16,
        /// Machine-readable reason of the Kubernetes `Status`.
        reason: String,
        /// Human-readable message of the Kubernetes `Status`.
        message: String,
    },

    /// The API server could not be reached, or the connection broke.
    #[error("cannot reach the API server: {0}")]
    Unreachable(String),

    /// The API server answered something the client cannot use, or the client
    /// could not build its request.
    #[error("unexpected exchange with the API server: {0}")]
    Malformed(String),
}

impl ClusterError {
    /// Builds a [`ClusterError::NotFound`].
    #[must_use]
    pub fn not_found(kind: &str, name: &str) -> Self {
        Self::NotFound {
            kind: kind.to_owned(),
            name: name.to_owned(),
        }
    }

    /// Whether the error says that the object does not exist.
    ///
    /// Cleanup code deletes objects that may already be gone and treats this
    /// case as success.
    #[must_use]
    pub const fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
    }
}

#[cfg(test)]
mod tests {
    use common::Service;

    use super::ClusterError;

    #[test]
    fn not_found_names_the_object() {
        let error = ClusterError::not_found("Pod", "tasks-7d9f-abcde");

        assert_eq!(
            error,
            ClusterError::NotFound {
                kind: "Pod".to_owned(),
                name: "tasks-7d9f-abcde".to_owned(),
            }
        );
        assert_eq!(error.to_string(), "Pod `tasks-7d9f-abcde` not found");
    }

    #[test]
    fn is_not_found_singles_out_missing_objects() {
        assert!(ClusterError::not_found("Pod", "p").is_not_found());
        assert!(!ClusterError::Forbidden("no".to_owned()).is_not_found());
        assert!(!ClusterError::NoPreviousRevision(Service::Tasks).is_not_found());
    }

    #[test]
    fn messages_are_readable() {
        let cases = [
            (
                ClusterError::Forbidden("pods is forbidden".to_owned()),
                "forbidden by the API server: pods is forbidden",
            ),
            (
                ClusterError::Conflict("already exists".to_owned()),
                "conflict: already exists",
            ),
            (
                ClusterError::Invalid("limit below request".to_owned()),
                "rejected by the API server: limit below request",
            ),
            (
                ClusterError::NoPreviousRevision(Service::Tasks),
                "deployment `tasks` has no previous revision to roll back to",
            ),
            (
                ClusterError::Paused(Service::Gateway),
                "deployment `gateway` is paused",
            ),
            (
                ClusterError::AmbiguousContainer {
                    service: Service::Tasks,
                    containers: vec!["app".to_owned(), "proxy".to_owned()],
                },
                "deployment `tasks` has no container named `tasks` among [\"app\", \"proxy\"]",
            ),
            (
                ClusterError::Api {
                    code: 500,
                    reason: "InternalError".to_owned(),
                    message: "etcd is down".to_owned(),
                },
                "the API server answered 500 InternalError: etcd is down",
            ),
            (
                ClusterError::Unreachable("connection refused".to_owned()),
                "cannot reach the API server: connection refused",
            ),
            (
                ClusterError::Malformed("missing spec".to_owned()),
                "unexpected exchange with the API server: missing spec",
            ),
        ];

        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
        }
    }
}
