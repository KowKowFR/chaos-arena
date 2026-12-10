//! A [`Cluster`] for a referee that could not build a client: every
//! operation fails.

use std::collections::BTreeMap;

use async_trait::async_trait;
use common::Service;

use super::{
    Cluster, ClusterError, CustomKind, CustomObject, Description, Event, LogQuery, MemoryLimit,
    ObjectRef, Pod, Revision, Rollback, ARENA_NAMESPACE,
};

/// The cluster of a referee started where no Kubernetes configuration is
/// found (a laptop, the tests of the binary): it is bound to `arena` and
/// answers every operation with [`ClusterError::Unreachable`] and the reason
/// the client could not be built.
///
/// The referee still serves the UI and the record. A tournament started on
/// it stops before its first round: the load generator cannot be seen.
#[derive(Debug, Clone)]
pub struct UnavailableCluster {
    reason: String,
}

impl UnavailableCluster {
    /// A cluster that fails with `reason`.
    #[must_use]
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }

    fn fail<T>(&self) -> Result<T, ClusterError> {
        Err(ClusterError::Unreachable(self.reason.clone()))
    }
}

#[async_trait]
impl Cluster for UnavailableCluster {
    fn namespace(&self) -> &str {
        ARENA_NAMESPACE
    }

    async fn list_pods(&self, _service: Option<Service>) -> Result<Vec<Pod>, ClusterError> {
        self.fail()
    }

    async fn logs(&self, _query: &LogQuery) -> Result<String, ClusterError> {
        self.fail()
    }

    async fn list_events(&self, _about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError> {
        self.fail()
    }

    async fn describe(&self, _object: &ObjectRef) -> Result<Description, ClusterError> {
        self.fail()
    }

    async fn scale_spare(&self, _service: Service, _replicas: u32) -> Result<(), ClusterError> {
        self.fail()
    }

    async fn rollout_history(&self, _service: Service) -> Result<Vec<Revision>, ClusterError> {
        self.fail()
    }

    async fn scale(&self, _service: Service, _replicas: u32) -> Result<(), ClusterError> {
        self.fail()
    }

    async fn restart(&self, _service: Service) -> Result<(), ClusterError> {
        self.fail()
    }

    async fn rollback(&self, _service: Service) -> Result<Rollback, ClusterError> {
        self.fail()
    }

    async fn set_memory_limit(
        &self,
        _service: Service,
        _limit: MemoryLimit,
    ) -> Result<(), ClusterError> {
        self.fail()
    }

    async fn set_env_var(
        &self,
        _service: Service,
        _name: &str,
        _value: Option<&str>,
    ) -> Result<(), ClusterError> {
        self.fail()
    }

    async fn create_object(&self, _object: &CustomObject) -> Result<(), ClusterError> {
        self.fail()
    }

    async fn delete_object(&self, _kind: &CustomKind, _name: &str) -> Result<(), ClusterError> {
        self.fail()
    }

    async fn list_objects(
        &self,
        _kind: &CustomKind,
        _labels: &BTreeMap<String, String>,
    ) -> Result<Vec<CustomObject>, ClusterError> {
        self.fail()
    }
}

#[cfg(test)]
mod tests {
    use common::Service;

    use super::UnavailableCluster;
    use crate::cluster::{Cluster, ClusterError, ObjectRef, ARENA_NAMESPACE};

    #[tokio::test]
    async fn every_operation_fails_with_the_reason() {
        let cluster = UnavailableCluster::new("no kubeconfig");
        let unreachable = ClusterError::Unreachable("no kubeconfig".to_owned());

        assert_eq!(cluster.namespace(), ARENA_NAMESPACE);
        assert_eq!(cluster.list_pods(None).await, Err(unreachable.clone()));
        assert_eq!(
            cluster.scale(Service::Tasks, 2).await,
            Err(unreachable.clone())
        );
        assert_eq!(
            cluster
                .describe(&ObjectRef::Deployment(Service::Gateway))
                .await,
            Err(unreachable)
        );
    }
}
