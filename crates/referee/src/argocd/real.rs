//! The real [`Applications`], on `kube`.

use super::{sync_operation, Application, Applications};
use crate::cluster::{api_error, with_request_timeout, ClusterError};
use async_trait::async_trait;
use common::RoundId;
use kube::api::{Api, Patch, PatchParams};
use kube::core::{ApiResource, DynamicObject, GroupVersionKind};
use kube::{Client, Config};

/// The kind of the Argo CD applications.
fn application_resource() -> ApiResource {
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("argoproj.io", "v1alpha1", "Application"),
        "applications",
    )
}

/// One `Application` of Argo CD on a real API server: `get` and a merge
/// `patch` of that one object, the two verbs the Role of the referee grants
/// in the namespace of Argo CD.
#[derive(Clone)]
pub struct KubeApplications {
    api: Api<DynamicObject>,
    namespace: String,
    name: String,
}

impl KubeApplications {
    /// The application `name` of `namespace`, through `client`.
    #[must_use]
    pub fn new(client: Client, namespace: &str, name: &str) -> Self {
        Self {
            api: Api::namespaced_with(client, namespace, &application_resource()),
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        }
    }

    /// Builds a client from the environment, like
    /// [`KubeCluster::connect`](crate::cluster::KubeCluster::connect).
    /// Nothing is sent to the API server.
    ///
    /// # Errors
    ///
    /// When no Kubernetes configuration is found.
    pub async fn connect(namespace: &str, name: &str) -> Result<Self, ClusterError> {
        let config = Config::infer()
            .await
            .map_err(|error| ClusterError::Unreachable(error.to_string()))?;
        let client = Client::try_from(with_request_timeout(config))
            .map_err(|error| ClusterError::Unreachable(error.to_string()))?;
        Ok(Self::new(client, namespace, name))
    }
}

#[async_trait]
impl Applications for KubeApplications {
    fn target(&self) -> String {
        format!("{}/{}", self.namespace, self.name)
    }

    async fn get(&self) -> Result<Application, ClusterError> {
        let object = self
            .api
            .get(&self.name)
            .await
            .map_err(|error| api_error(&error, Some(("Application", &self.name))))?;
        // Everything but the metadata and the type, `status` included.
        Ok(Application::from_json(&object.data))
    }

    async fn request_sync(&self, round: RoundId) -> Result<(), ClusterError> {
        self.api
            .patch(
                &self.name,
                &PatchParams::default(),
                &Patch::Merge(sync_operation(round)),
            )
            .await
            .map(drop)
            .map_err(|error| api_error(&error, Some(("Application", &self.name))))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::convert::Infallible;
    use std::sync::{Arc, Mutex};

    use common::RoundId;
    use kube::client::Body;
    use kube::Client;
    use serde_json::{json, Value};
    use sqlx::types::Uuid;

    use super::KubeApplications;
    use crate::argocd::{sync_operation, Applications, OperationPhase};
    use crate::cluster::ClusterError;

    type Sent = Arc<Mutex<Vec<(String, String, Option<String>, Value)>>>;

    /// Applications on an in-process service that records each request and
    /// answers the next scripted `(status, body)`.
    fn applications(answers: Vec<(u16, Value)>) -> (KubeApplications, Sent) {
        let sent = Sent::default();
        let answers = Arc::new(Mutex::new(VecDeque::from(answers)));
        let recorded = Arc::clone(&sent);
        let service = tower::service_fn(move |request: http::Request<Body>| {
            let recorded = Arc::clone(&recorded);
            let answers = Arc::clone(&answers);
            async move {
                let (parts, body) = request.into_parts();
                let body = body.collect_bytes().await.unwrap();
                recorded.lock().unwrap().push((
                    parts.method.to_string(),
                    parts.uri.to_string(),
                    parts
                        .headers
                        .get(http::header::CONTENT_TYPE)
                        .map(|value| value.to_str().unwrap().to_owned()),
                    serde_json::from_slice(&body).unwrap_or(Value::Null),
                ));
                let (status, body) = answers.lock().unwrap().pop_front().unwrap();
                Ok::<_, Infallible>(
                    http::Response::builder()
                        .status(status)
                        .body(Body::from(body.to_string().into_bytes()))
                        .unwrap(),
                )
            }
        });
        let client = Client::new(service, "default");
        (KubeApplications::new(client, "argocd", "arena"), sent)
    }

    fn application(extra: Value) -> Value {
        let mut object = json!({
            "apiVersion": "argoproj.io/v1alpha1",
            "kind": "Application",
            "metadata": { "name": "arena", "namespace": "argocd" },
        });
        for (key, value) in extra.as_object().unwrap() {
            object[key] = value.clone();
        }
        object
    }

    fn failure(code: u16, reason: &str, message: &str) -> Value {
        json!({
            "kind": "Status", "apiVersion": "v1", "metadata": {},
            "status": "Failure", "message": message, "reason": reason, "code": code
        })
    }

    #[tokio::test]
    async fn get_reads_the_application_of_argocd() {
        let round = RoundId(Uuid::from_u128(7));
        let (apps, sent) = applications(vec![(
            200,
            application(json!({
                "status": {
                    "sync": { "status": "Synced" },
                    "health": { "status": "Healthy" },
                    "operationState": {
                        "phase": "Succeeded",
                        "message": "done",
                        "operation": { "info": [{ "name": "chaos-arena-round", "value": round.to_string() }] }
                    }
                }
            })),
        )]);

        let read = apps.get().await.unwrap();

        assert!(read.is_synced_and_healthy());
        assert_eq!(
            read.ended_operation_of(round).map(|op| &op.phase),
            Some(&OperationPhase::Succeeded)
        );
        let sent = sent.lock().unwrap();
        assert_eq!(sent[0].0, "GET");
        assert_eq!(
            sent[0].1,
            "/apis/argoproj.io/v1alpha1/namespaces/argocd/applications/arena"
        );
        assert_eq!(apps.target(), "argocd/arena");
    }

    #[tokio::test]
    async fn request_sync_merge_patches_the_operation_of_that_one_application() {
        let round = RoundId(Uuid::from_u128(7));
        let (apps, sent) = applications(vec![(200, application(json!({})))]);

        apps.request_sync(round).await.unwrap();

        let sent = sent.lock().unwrap();
        assert_eq!(sent[0].0, "PATCH");
        assert!(sent[0]
            .1
            .starts_with("/apis/argoproj.io/v1alpha1/namespaces/argocd/applications/arena?"));
        assert_eq!(sent[0].2.as_deref(), Some("application/merge-patch+json"));
        assert_eq!(sent[0].3, sync_operation(round));
    }

    #[tokio::test]
    async fn errors_of_the_api_server_are_cluster_errors() {
        let (apps, _) = applications(vec![
            (
                403,
                failure(
                    403,
                    "Forbidden",
                    "applications.argoproj.io \"arena\" is forbidden",
                ),
            ),
            (404, failure(404, "NotFound", "not found")),
        ]);

        assert!(matches!(
            apps.get().await,
            Err(ClusterError::Forbidden(message)) if message.contains("forbidden")
        ));
        assert_eq!(
            apps.request_sync(RoundId(Uuid::from_u128(1))).await,
            Err(ClusterError::not_found("Application", "arena"))
        );
    }
}
