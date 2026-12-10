//! The real implementation of [`Cluster`], on `kube`.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use common::{Service, Timestamp};
use k8s_openapi::api::apps::v1::{Deployment as KubeDeployment, ReplicaSet};
use k8s_openapi::api::core::v1::{Event as KubeEvent, Pod as KubePod};
use k8s_openapi::NamespaceResourceScope;
use kube::api::{Api, DeleteParams, ListParams, LogParams, Patch, PatchParams, PostParams};
use kube::core::{ApiResource, DynamicObject};
use kube::{Client, Config, Resource};
use serde::Serialize;

use super::request::{
    custom_object_manifest, env_var_patch, event_field_selector, label_selector,
    memory_limit_patch, replica_count, restart_patch, scale_patch, validate_env_name,
    validate_name,
};
use super::{
    convert, Cluster, ClusterError, CustomKind, CustomObject, Description, Event, LogQuery,
    MemoryLimit, ObjectRef, Pod, Revision, Rollback,
};

/// How long the client waits for an answer of the API server. A tool call
/// must fail rather than hang when the API server stops answering.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// [`Cluster`] on a real Kubernetes API server.
///
/// It keeps no state besides the connection: every operation reads what it
/// needs from the API server.
#[derive(Clone)]
pub struct KubeCluster {
    client: Client,
    namespace: String,
    clock: fn() -> Timestamp,
}

impl KubeCluster {
    /// Binds `client` to `namespace`.
    #[must_use]
    pub fn new(client: Client, namespace: impl Into<String>) -> Self {
        Self {
            client,
            namespace: namespace.into(),
            clock: now,
        }
    }

    /// Builds a client from the environment and binds it to `namespace`:
    /// the service account of the pod when running in the cluster, the
    /// local kubeconfig otherwise.
    ///
    /// Nothing is sent to the API server: a wrong address or missing
    /// permissions show up at the first operation.
    pub async fn connect(namespace: impl Into<String>) -> Result<Self, ClusterError> {
        let config = Config::infer()
            .await
            .map_err(|error| ClusterError::Unreachable(error.to_string()))?;
        let client = Client::try_from(with_request_timeout(config))
            .map_err(|error| ClusterError::Unreachable(error.to_string()))?;

        Ok(Self::new(client, namespace))
    }

    /// Replaces the clock that stamps restarts.
    #[cfg(test)]
    fn with_clock(mut self, clock: fn() -> Timestamp) -> Self {
        self.clock = clock;
        self
    }

    fn api<K>(&self) -> Api<K>
    where
        K: Resource<Scope = NamespaceResourceScope>,
        K::DynamicType: Default,
    {
        Api::namespaced(self.client.clone(), &self.namespace)
    }

    fn objects(&self, kind: &CustomKind) -> Api<DynamicObject> {
        let resource = ApiResource {
            group: kind.group.clone(),
            version: kind.version.clone(),
            api_version: kind.api_version(),
            kind: kind.kind.clone(),
            plural: kind.plural.clone(),
        };
        Api::namespaced_with(self.client.clone(), &self.namespace, &resource)
    }

    async fn deployment(&self, service: Service) -> Result<KubeDeployment, ClusterError> {
        self.api::<KubeDeployment>()
            .get(service.as_str())
            .await
            .map_err(|error| api_error(&error, Some(("Deployment", service.as_str()))))
    }

    async fn patch_deployment<P>(
        &self,
        service: Service,
        patch: &Patch<P>,
    ) -> Result<(), ClusterError>
    where
        P: Serialize + Debug,
    {
        self.api::<KubeDeployment>()
            .patch(service.as_str(), &PatchParams::default(), patch)
            .await
            .map(drop)
            .map_err(|error| api_error(&error, Some(("Deployment", service.as_str()))))
    }

    /// The ReplicaSets matched by the selector of `deployment`, untyped so
    /// that a rollback can send a pod template back exactly as it was read.
    async fn replica_sets(
        &self,
        deployment: &KubeDeployment,
    ) -> Result<Vec<DynamicObject>, ClusterError> {
        let params = ListParams::default().labels(&convert::pod_selector(deployment)?);
        let resource = ApiResource::erase::<ReplicaSet>(&());
        Api::<DynamicObject>::namespaced_with(self.client.clone(), &self.namespace, &resource)
            .list(&params)
            .await
            .map(|list| list.items)
            .map_err(|error| api_error(&error, None))
    }

    async fn events(&self, about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError> {
        let params = match about {
            Some(object) => {
                validate_name(object.kind(), object.name())?;
                ListParams::default().fields(&event_field_selector(object))
            }
            None => ListParams::default(),
        };
        let list = self
            .api::<KubeEvent>()
            .list(&params)
            .await
            .map_err(|error| api_error(&error, None))?;

        let mut events: Vec<Event> = list.items.iter().map(convert::event).collect();
        convert::sort_events(&mut events);
        Ok(events)
    }
}

/// The name of the spare deployment of `service`.
fn spare_name(service: Service) -> String {
    format!("{}-spare", service.as_str())
}

#[async_trait]
impl Cluster for KubeCluster {
    fn namespace(&self) -> &str {
        &self.namespace
    }

    async fn list_pods(&self, service: Option<Service>) -> Result<Vec<Pod>, ClusterError> {
        let params = match service {
            Some(service) => {
                let deployment = self.deployment(service).await?;
                ListParams::default().labels(&convert::pod_selector(&deployment)?)
            }
            None => ListParams::default(),
        };
        let list = self
            .api::<KubePod>()
            .list(&params)
            .await
            .map_err(|error| api_error(&error, None))?;

        let mut pods: Vec<Pod> = list.items.iter().map(convert::pod).collect();
        pods.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(pods)
    }

    async fn logs(&self, query: &LogQuery) -> Result<String, ClusterError> {
        validate_name("Pod", &query.pod)?;
        if let Some(container) = &query.container {
            validate_name("container", container)?;
        }
        let params = LogParams {
            container: query.container.clone(),
            previous: query.previous,
            tail_lines: query.tail_lines.map(i64::from),
            ..LogParams::default()
        };

        self.api::<KubePod>()
            .logs(&query.pod, &params)
            .await
            .map_err(|error| api_error(&error, Some(("Pod", &query.pod))))
    }

    async fn list_events(&self, about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError> {
        self.events(about).await
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Description, ClusterError> {
        match object {
            ObjectRef::Deployment(service) => {
                let deployment = self.deployment(*service).await?;
                Ok(Description::Deployment {
                    deployment: convert::deployment(*service, &deployment),
                    events: self.events(Some(object)).await?,
                })
            }
            ObjectRef::Pod(name) => {
                validate_name("Pod", name)?;
                let pod = self
                    .api::<KubePod>()
                    .get(name)
                    .await
                    .map_err(|error| api_error(&error, Some(("Pod", name))))?;
                Ok(Description::Pod {
                    pod: convert::pod(&pod),
                    events: self.events(Some(object)).await?,
                })
            }
        }
    }

    async fn rollout_history(&self, service: Service) -> Result<Vec<Revision>, ClusterError> {
        let deployment = self.deployment(service).await?;
        let replica_sets = self
            .replica_sets(&deployment)
            .await?
            .into_iter()
            .map(DynamicObject::try_parse::<ReplicaSet>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| ClusterError::Malformed(format!("replica set: {error}")))?;

        Ok(convert::revisions(&deployment, &replica_sets))
    }

    async fn scale(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
        let replicas = replica_count(replicas)?;

        self.patch_deployment(service, &Patch::Merge(scale_patch(replicas)))
            .await
    }

    async fn scale_spare(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
        let replicas = replica_count(replicas)?;
        let name = spare_name(service);
        self.api::<KubeDeployment>()
            .patch(
                &name,
                &PatchParams::default(),
                &Patch::Merge(scale_patch(replicas)),
            )
            .await
            .map(drop)
            .map_err(|error| api_error(&error, Some(("Deployment", name.as_str()))))
    }

    async fn restart(&self, service: Service) -> Result<(), ClusterError> {
        let patch = restart_patch((self.clock)());

        self.patch_deployment(service, &Patch::Merge(patch)).await
    }

    async fn rollback(&self, service: Service) -> Result<Rollback, ClusterError> {
        let deployment = self.deployment(service).await?;
        let replica_sets = self.replica_sets(&deployment).await?;
        let (rollback, patch) = convert::rollback_plan(service, &deployment, &replica_sets)?;
        let patch = serde_json::from_value(patch)
            .map_err(|error| ClusterError::Malformed(format!("rollback patch: {error}")))?;

        self.patch_deployment(service, &Patch::Json::<()>(patch))
            .await?;
        Ok(rollback)
    }

    async fn set_memory_limit(
        &self,
        service: Service,
        limit: MemoryLimit,
    ) -> Result<(), ClusterError> {
        let deployment = self.deployment(service).await?;
        let template = convert::deployment(service, &deployment).template;
        let container = template.container_of(service)?;
        let patch = memory_limit_patch(&container.name, limit);

        self.patch_deployment(service, &Patch::Strategic(patch))
            .await
    }

    async fn set_env_var(
        &self,
        service: Service,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), ClusterError> {
        validate_env_name(name)?;
        let deployment = self.deployment(service).await?;
        let template = convert::deployment(service, &deployment).template;
        let container = template.container_of(service)?;
        if value.is_none() && !container.env.iter().any(|variable| variable.name == name) {
            // Nothing to remove: no request, and no dependence on what the
            // API server does with a delete directive that matches nothing.
            return Ok(());
        }
        let patch = env_var_patch(&container.name, name, value);

        self.patch_deployment(service, &Patch::Strategic(patch))
            .await
    }

    async fn create_object(&self, object: &CustomObject) -> Result<(), ClusterError> {
        validate_name(&object.kind.kind, &object.name)?;
        let manifest = custom_object_manifest(&self.namespace, object);
        let manifest: DynamicObject = serde_json::from_value(manifest)
            .map_err(|error| ClusterError::Malformed(format!("custom object: {error}")))?;

        self.objects(&object.kind)
            .create(&PostParams::default(), &manifest)
            .await
            .map(drop)
            .map_err(|error| api_error(&error, Some((&object.kind.kind, &object.name))))
    }

    async fn delete_object(&self, kind: &CustomKind, name: &str) -> Result<(), ClusterError> {
        validate_name(&kind.kind, name)?;

        self.objects(kind)
            .delete(name, &DeleteParams::default())
            .await
            .map(drop)
            .map_err(|error| api_error(&error, Some((&kind.kind, name))))
    }

    async fn list_objects(
        &self,
        kind: &CustomKind,
        labels: &BTreeMap<String, String>,
    ) -> Result<Vec<CustomObject>, ClusterError> {
        let params = if labels.is_empty() {
            ListParams::default()
        } else {
            ListParams::default().labels(&label_selector(labels))
        };
        let list = self
            .objects(kind)
            .list(&params)
            .await
            .map_err(|error| api_error(&error, None))?;

        let mut objects: Vec<CustomObject> = list
            .items
            .iter()
            .map(|object| convert::custom_object(kind, object))
            .collect();
        objects.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(objects)
    }
}

fn now() -> Timestamp {
    Timestamp::from(SystemTime::now())
}

/// Bounds the time the client waits for an answer.
pub(crate) fn with_request_timeout(mut config: Config) -> Config {
    config.read_timeout = Some(REQUEST_TIMEOUT);
    config
}

/// Translates an error of the Kubernetes client.
///
/// `target` is the object a request was about, as `(kind, name)`: with it, a
/// 404 becomes [`ClusterError::NotFound`]. Requests on a collection pass
/// `None`; a 404 then means that the resource type itself is unknown to the
/// API server (a custom resource that is not installed) and stays a
/// [`ClusterError::Api`].
pub(crate) fn api_error(error: &kube::Error, target: Option<(&str, &str)>) -> ClusterError {
    match error {
        kube::Error::Api(status) => match (status.code, target) {
            (404, Some((kind, name))) => ClusterError::not_found(kind, name),
            (401 | 403, _) => ClusterError::Forbidden(status.message.clone()),
            (409, _) => ClusterError::Conflict(status.message.clone()),
            (400 | 422, _) => ClusterError::Invalid(status.message.clone()),
            _ => ClusterError::Api {
                code: status.code,
                reason: status.reason.clone(),
                message: status.message.clone(),
            },
        },
        kube::Error::BuildRequest(_)
        | kube::Error::SerdeError(_)
        | kube::Error::FromUtf8(_)
        | kube::Error::HttpError(_) => ClusterError::Malformed(error.to_string()),
        _ => ClusterError::Unreachable(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, VecDeque};
    use std::convert::Infallible;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use common::{Service, Timestamp};
    use kube::client::Body;
    use kube::core::Status;
    use kube::{Client, Config};
    use serde_json::{json, Value};

    use super::{api_error, with_request_timeout, KubeCluster};
    use crate::cluster::convert::fixtures;
    use crate::cluster::{
        Cluster, ClusterError, CustomKind, CustomObject, Description, EventKind, LogQuery,
        MemoryLimit, ObjectRef, Rollback, ARENA_NAMESPACE,
    };

    /// A request as the API server would receive it.
    #[derive(Debug, Clone, PartialEq)]
    struct Sent {
        method: String,
        uri: String,
        content_type: Option<String>,
        /// The body parsed as JSON, `null` when there is none.
        body: Value,
    }

    impl Sent {
        fn get(uri: &str) -> Self {
            Self {
                method: "GET".to_owned(),
                uri: uri.to_owned(),
                content_type: None,
                body: Value::Null,
            }
        }

        fn patch(uri: &str, content_type: &str, body: Value) -> Self {
            Self {
                method: "PATCH".to_owned(),
                uri: uri.to_owned(),
                content_type: Some(content_type.to_owned()),
                body,
            }
        }
    }

    type Requests = Arc<Mutex<Vec<Sent>>>;

    /// A [`KubeCluster`] wired to an in-process service instead of an API
    /// server: the service records each request and answers with the next
    /// scripted `(status, body)`.
    fn cluster(answers: Vec<(u16, String)>) -> (KubeCluster, Requests) {
        let requests = Requests::default();
        let answers = Arc::new(Mutex::new(VecDeque::from(answers)));

        let recorded = Arc::clone(&requests);
        let service = tower::service_fn(move |request: http::Request<Body>| {
            let recorded = Arc::clone(&recorded);
            let answers = Arc::clone(&answers);
            async move {
                let (parts, body) = request.into_parts();
                let body = body.collect_bytes().await.unwrap();
                recorded.lock().unwrap().push(Sent {
                    method: parts.method.to_string(),
                    uri: parts.uri.to_string(),
                    content_type: parts
                        .headers
                        .get(http::header::CONTENT_TYPE)
                        .map(|value| value.to_str().unwrap().to_owned()),
                    body: serde_json::from_slice(&body).unwrap_or(Value::Null),
                });

                let (status, body) = answers
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or_else(|| failure(500, "InternalError", "no answer scripted"));
                let response = http::Response::builder()
                    .status(status)
                    .body(Body::from(body.into_bytes()))
                    .unwrap();
                Ok::<_, Infallible>(response)
            }
        });

        let client = Client::new(service, "default");
        let cluster = KubeCluster::new(client, ARENA_NAMESPACE).with_clock(fixed_clock);
        (cluster, requests)
    }

    fn fixed_clock() -> Timestamp {
        "2026-12-07T14:45:08Z".parse().unwrap()
    }

    fn sent(requests: &Requests) -> Vec<Sent> {
        requests.lock().unwrap().clone()
    }

    fn ok(body: Value) -> (u16, String) {
        (200, body.to_string())
    }

    fn list(items: Vec<Value>) -> (u16, String) {
        ok(json!({ "apiVersion": "v1", "kind": "List", "metadata": {}, "items": items }))
    }

    fn failure(code: u16, reason: &str, message: &str) -> (u16, String) {
        let status = json!({
            "kind": "Status",
            "apiVersion": "v1",
            "metadata": {},
            "status": "Failure",
            "message": message,
            "reason": reason,
            "code": code
        });
        (code, status.to_string())
    }

    fn chaos_kind() -> CustomKind {
        CustomKind::new("chaos-mesh.org", "v1alpha1", "NetworkChaos", "networkchaos")
    }

    fn chaos_object() -> CustomObject {
        CustomObject {
            kind: chaos_kind(),
            name: "round-12".to_owned(),
            labels: BTreeMap::from([("arena/round".to_owned(), "12".to_owned())]),
            spec: json!({ "action": "delay" }),
        }
    }

    fn invalid<T>(kind: &str, name: &str) -> Result<T, ClusterError> {
        Err(ClusterError::Invalid(format!(
            "`{name}` is not a valid {kind} name"
        )))
    }

    const DEPLOYMENT: &str = "/apis/apps/v1/namespaces/arena/deployments/tasks";
    const REPLICA_SETS: &str =
        "/apis/apps/v1/namespaces/arena/replicasets?&labelSelector=app%3Dtasks";
    const CHAOS: &str = "/apis/chaos-mesh.org/v1alpha1/namespaces/arena/networkchaos";

    #[tokio::test]
    async fn namespace_is_the_one_given_at_construction() {
        let (cluster, _) = cluster(vec![]);

        assert_eq!(cluster.namespace(), "arena");
    }

    #[tokio::test]
    async fn list_pods_of_the_namespace() {
        let (cluster, requests) = cluster(vec![list(vec![
            fixtures::running_pod(),
            fixtures::crashing_pod(),
        ])]);

        let pods = cluster.list_pods(None).await.unwrap();

        assert_eq!(
            sent(&requests),
            [Sent::get("/api/v1/namespaces/arena/pods?")]
        );
        let names: Vec<&str> = pods.iter().map(|pod| pod.name.as_str()).collect();
        assert_eq!(names, ["tasks-7d9f-abcde", "tasks-7d9f-fghij"]);
        assert_eq!(pods[0].status, "CrashLoopBackOff");
        assert!(pods[1].is_ready());
    }

    #[tokio::test]
    async fn list_pods_of_a_service_uses_the_selector_of_its_deployment() {
        let (cluster, requests) = cluster(vec![
            ok(fixtures::deployment()),
            list(vec![fixtures::running_pod()]),
        ]);

        let pods = cluster.list_pods(Some(Service::Tasks)).await.unwrap();

        assert_eq!(
            sent(&requests),
            [
                Sent::get(DEPLOYMENT),
                Sent::get("/api/v1/namespaces/arena/pods?&labelSelector=app%3Dtasks"),
            ]
        );
        assert_eq!(pods.len(), 1);
    }

    #[tokio::test]
    async fn list_pods_of_a_missing_deployment() {
        let (cluster, requests) = cluster(vec![failure(
            404,
            "NotFound",
            "deployments.apps \"tasks\" not found",
        )]);

        let error = cluster.list_pods(Some(Service::Tasks)).await.unwrap_err();

        assert_eq!(error, ClusterError::not_found("Deployment", "tasks"));
        assert_eq!(sent(&requests).len(), 1);
    }

    #[tokio::test]
    async fn logs_asks_for_the_tail_of_a_container() {
        let (cluster, requests) = cluster(vec![(200, "line 1\nline 2\n".to_owned())]);
        let query = LogQuery {
            pod: "tasks-7d9f-abcde".to_owned(),
            container: Some("tasks".to_owned()),
            tail_lines: Some(50),
            previous: true,
        };

        let logs = cluster.logs(&query).await.unwrap();

        assert_eq!(logs, "line 1\nline 2\n");
        assert_eq!(
            sent(&requests),
            [Sent::get(
                "/api/v1/namespaces/arena/pods/tasks-7d9f-abcde/log?&container=tasks&previous=true&tailLines=50"
            )]
        );
    }

    #[tokio::test]
    async fn logs_with_default_options() {
        let (cluster, requests) = cluster(vec![(200, String::new())]);
        let query = LogQuery {
            pod: "tasks-7d9f-abcde".to_owned(),
            container: None,
            tail_lines: None,
            previous: false,
        };

        assert_eq!(cluster.logs(&query).await.unwrap(), "");
        assert_eq!(
            sent(&requests),
            [Sent::get(
                "/api/v1/namespaces/arena/pods/tasks-7d9f-abcde/log?"
            )]
        );
    }

    #[tokio::test]
    async fn logs_errors() {
        let (cluster, _) = cluster(vec![
            failure(404, "NotFound", "pods \"gone\" not found"),
            failure(
                400,
                "BadRequest",
                "previous terminated container \"tasks\" in pod \"p\" not found",
            ),
        ]);

        assert_eq!(
            cluster.logs(&LogQuery::tail("gone", 10)).await,
            Err(ClusterError::not_found("Pod", "gone"))
        );
        assert_eq!(
            cluster.logs(&LogQuery::tail("p", 10)).await,
            Err(ClusterError::Invalid(
                "previous terminated container \"tasks\" in pod \"p\" not found".to_owned()
            ))
        );
    }

    #[tokio::test]
    async fn names_from_callers_are_checked_before_any_request() {
        let (cluster, requests) = cluster(vec![]);
        let crafted = "a,involvedObject.kind=Node";
        let pod = ObjectRef::Pod(crafted.to_owned());
        let mut object = chaos_object();
        object.name = "Round 12".to_owned();
        let query = LogQuery {
            pod: "tasks-7d9f-abcde".to_owned(),
            container: Some("../exec".to_owned()),
            tail_lines: None,
            previous: false,
        };

        assert_eq!(
            cluster.logs(&LogQuery::tail("../secrets", 1)).await,
            invalid("Pod", "../secrets")
        );
        assert_eq!(cluster.logs(&query).await, invalid("container", "../exec"));
        assert_eq!(cluster.describe(&pod).await, invalid("Pod", crafted));
        assert_eq!(
            cluster.list_events(Some(&pod)).await,
            invalid("Pod", crafted)
        );
        assert_eq!(
            cluster.create_object(&object).await,
            invalid("NetworkChaos", "Round 12")
        );
        assert_eq!(
            cluster.delete_object(&chaos_kind(), "a/b").await,
            invalid("NetworkChaos", "a/b")
        );
        assert_eq!(sent(&requests), []);
    }

    #[tokio::test]
    async fn list_events_of_the_namespace_sorts_them() {
        let (cluster, requests) = cluster(vec![list(vec![
            fixtures::back_off_event(),
            fixtures::pulled_event(),
        ])]);

        let events = cluster.list_events(None).await.unwrap();

        assert_eq!(
            sent(&requests),
            [Sent::get("/api/v1/namespaces/arena/events?")]
        );
        let reasons: Vec<&str> = events.iter().map(|event| event.reason.as_str()).collect();
        assert_eq!(reasons, ["Pulled", "BackOff"]);
        assert_eq!(events[1].kind, EventKind::Warning);
    }

    #[tokio::test]
    async fn list_events_about_an_object_filters_on_the_server() {
        let (cluster, requests) = cluster(vec![list(vec![]), list(vec![])]);

        let about_pod = ObjectRef::Pod("tasks-7d9f-abcde".to_owned());
        let about_deployment = ObjectRef::Deployment(Service::Gateway);
        assert_eq!(cluster.list_events(Some(&about_pod)).await, Ok(vec![]));
        assert_eq!(
            cluster.list_events(Some(&about_deployment)).await,
            Ok(vec![])
        );

        assert_eq!(
            sent(&requests),
            [
                Sent::get(
                    "/api/v1/namespaces/arena/events?&fieldSelector=involvedObject.kind%3DPod%2CinvolvedObject.name%3Dtasks-7d9f-abcde"
                ),
                Sent::get(
                    "/api/v1/namespaces/arena/events?&fieldSelector=involvedObject.kind%3DDeployment%2CinvolvedObject.name%3Dgateway"
                ),
            ]
        );
    }

    #[tokio::test]
    async fn describe_a_deployment() {
        let (cluster, requests) = cluster(vec![ok(fixtures::deployment()), list(vec![])]);

        let description = cluster
            .describe(&ObjectRef::Deployment(Service::Tasks))
            .await
            .unwrap();

        assert_eq!(
            sent(&requests),
            [
                Sent::get(DEPLOYMENT),
                Sent::get(
                    "/api/v1/namespaces/arena/events?&fieldSelector=involvedObject.kind%3DDeployment%2CinvolvedObject.name%3Dtasks"
                ),
            ]
        );
        let Description::Deployment { deployment, events } = description else {
            panic!("expected a deployment, got {description:?}");
        };
        assert_eq!(deployment.service, Service::Tasks);
        assert_eq!(deployment.revision, Some(3));
        assert_eq!(deployment.replicas.ready, 1);
        assert_eq!(events, []);
    }

    #[tokio::test]
    async fn describe_a_pod() {
        let (cluster, requests) = cluster(vec![
            ok(fixtures::crashing_pod()),
            list(vec![fixtures::back_off_event()]),
        ]);

        let description = cluster
            .describe(&ObjectRef::Pod("tasks-7d9f-abcde".to_owned()))
            .await
            .unwrap();

        assert_eq!(
            sent(&requests),
            [
                Sent::get("/api/v1/namespaces/arena/pods/tasks-7d9f-abcde"),
                Sent::get(
                    "/api/v1/namespaces/arena/events?&fieldSelector=involvedObject.kind%3DPod%2CinvolvedObject.name%3Dtasks-7d9f-abcde"
                ),
            ]
        );
        let Description::Pod { pod, events } = description else {
            panic!("expected a pod, got {description:?}");
        };
        assert_eq!(pod.status, "CrashLoopBackOff");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].reason, "BackOff");
    }

    #[tokio::test]
    async fn describe_a_missing_pod() {
        let (cluster, _) = cluster(vec![failure(404, "NotFound", "pods \"gone\" not found")]);

        assert_eq!(
            cluster.describe(&ObjectRef::Pod("gone".to_owned())).await,
            Err(ClusterError::not_found("Pod", "gone"))
        );
    }

    #[tokio::test]
    async fn rollout_history_reads_the_replica_sets_of_the_deployment() {
        let (cluster, requests) = cluster(vec![
            ok(fixtures::deployment()),
            list(vec![
                fixtures::replica_set("tasks-ccc", 3, "tasks:1.1.0", 2),
                fixtures::replica_set("tasks-bbb", 2, "tasks:1.0.0", 0),
            ]),
        ]);

        let history = cluster.rollout_history(Service::Tasks).await.unwrap();

        assert_eq!(
            sent(&requests),
            [Sent::get(DEPLOYMENT), Sent::get(REPLICA_SETS)]
        );
        let revisions: Vec<(u64, bool)> = history
            .iter()
            .map(|revision| (revision.revision, revision.current))
            .collect();
        assert_eq!(revisions, [(2, false), (3, true)]);
    }

    #[tokio::test]
    async fn scale_spare_patches_the_replicas_of_the_spare_deployment() {
        let (cluster, requests) = cluster(vec![ok(fixtures::deployment())]);

        cluster.scale_spare(Service::Tasks, 1).await.unwrap();

        assert_eq!(
            sent(&requests),
            [Sent::patch(
                "/apis/apps/v1/namespaces/arena/deployments/tasks-spare?",
                "application/merge-patch+json",
                json!({ "spec": { "replicas": 1 } }),
            )]
        );
    }

    #[tokio::test]
    async fn scale_patches_the_replicas_of_the_deployment() {
        let (cluster, requests) = cluster(vec![ok(fixtures::deployment())]);

        cluster.scale(Service::Tasks, 4).await.unwrap();

        assert_eq!(
            sent(&requests),
            [Sent::patch(
                "/apis/apps/v1/namespaces/arena/deployments/tasks?",
                "application/merge-patch+json",
                json!({ "spec": { "replicas": 4 } }),
            )]
        );
    }

    #[tokio::test]
    async fn scale_refuses_a_count_kubernetes_cannot_hold() {
        let (cluster, requests) = cluster(vec![]);

        assert_eq!(
            cluster.scale(Service::Tasks, u32::MAX).await,
            Err(ClusterError::Invalid(
                "4294967295 replicas is more than Kubernetes accepts".to_owned()
            ))
        );
        assert_eq!(sent(&requests), []);
    }

    #[tokio::test]
    async fn restart_stamps_the_pod_template_with_the_clock() {
        let (cluster, requests) = cluster(vec![ok(fixtures::deployment())]);

        cluster.restart(Service::Notifier).await.unwrap();

        assert_eq!(
            sent(&requests),
            [Sent::patch(
                "/apis/apps/v1/namespaces/arena/deployments/notifier?",
                "application/merge-patch+json",
                json!({
                    "spec": { "template": { "metadata": { "annotations": {
                        "kubectl.kubernetes.io/restartedAt": "2026-12-07T14:45:08Z"
                    } } } }
                }),
            )]
        );
    }

    #[tokio::test]
    async fn rollback_restores_the_previous_template_with_a_json_patch() {
        let (cluster, requests) = cluster(vec![
            ok(fixtures::deployment()),
            list(vec![
                fixtures::replica_set("tasks-aaa", 1, "tasks:0.9.0", 0),
                fixtures::replica_set("tasks-ccc", 3, "tasks:1.1.0", 2),
                fixtures::replica_set("tasks-bbb", 2, "tasks:1.0.0", 0),
            ]),
            ok(fixtures::deployment()),
        ]);

        let rollback = cluster.rollback(Service::Tasks).await.unwrap();

        assert_eq!(rollback, Rollback { from: 3, to: 2 });
        assert_eq!(
            sent(&requests),
            [
                Sent::get(DEPLOYMENT),
                Sent::get(REPLICA_SETS),
                Sent::patch(
                    "/apis/apps/v1/namespaces/arena/deployments/tasks?",
                    "application/json-patch+json",
                    json!([{
                        "op": "replace",
                        "path": "/spec/template",
                        "value": {
                            "metadata": { "labels": { "app": "tasks" } },
                            "spec": {
                                "containers": [{ "name": "tasks", "image": "tasks:1.0.0" }]
                            }
                        }
                    }]),
                ),
            ]
        );
    }

    #[tokio::test]
    async fn rollback_sends_back_fields_the_client_does_not_know() {
        let mut previous = fixtures::replica_set("tasks-bbb", 2, "tasks:1.0.0", 0);
        previous["spec"]["template"]["spec"]["fieldFromTheFuture"] = json!({ "enabled": true });
        let (cluster, requests) = cluster(vec![
            ok(fixtures::deployment()),
            list(vec![
                previous,
                fixtures::replica_set("tasks-ccc", 3, "tasks:1.1.0", 2),
            ]),
            ok(fixtures::deployment()),
        ]);

        cluster.rollback(Service::Tasks).await.unwrap();

        assert_eq!(
            sent(&requests)[2].body[0]["value"]["spec"],
            json!({
                "containers": [{ "name": "tasks", "image": "tasks:1.0.0" }],
                "fieldFromTheFuture": { "enabled": true }
            })
        );
    }

    #[tokio::test]
    async fn rollout_history_reports_an_unreadable_replica_set() {
        let mut broken = fixtures::replica_set("tasks-bbb", 2, "tasks:1.0.0", 0);
        broken["spec"]["replicas"] = json!("two");
        let (cluster, _) = cluster(vec![ok(fixtures::deployment()), list(vec![broken])]);

        let error = cluster.rollout_history(Service::Tasks).await.unwrap_err();

        assert!(
            matches!(&error, ClusterError::Malformed(message) if message.starts_with("replica set: ")),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn rollback_without_a_previous_revision_changes_nothing() {
        let (cluster, requests) = cluster(vec![
            ok(fixtures::deployment()),
            list(vec![fixtures::replica_set(
                "tasks-ccc",
                3,
                "tasks:1.1.0",
                2,
            )]),
        ]);

        assert_eq!(
            cluster.rollback(Service::Tasks).await,
            Err(ClusterError::NoPreviousRevision(Service::Tasks))
        );
        assert_eq!(sent(&requests).len(), 2);
    }

    #[tokio::test]
    async fn rollback_of_a_paused_deployment_changes_nothing() {
        let mut deployment = fixtures::deployment();
        deployment["spec"]["paused"] = json!(true);
        let (cluster, requests) = cluster(vec![ok(deployment), list(vec![])]);

        assert_eq!(
            cluster.rollback(Service::Tasks).await,
            Err(ClusterError::Paused(Service::Tasks))
        );
        assert!(sent(&requests).iter().all(|sent| sent.method == "GET"));
    }

    #[tokio::test]
    async fn set_memory_limit_patches_the_container_of_the_service() {
        let (cluster, requests) =
            cluster(vec![ok(fixtures::deployment()), ok(fixtures::deployment())]);

        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(512))
            .await
            .unwrap();

        assert_eq!(
            sent(&requests),
            [
                Sent::get(DEPLOYMENT),
                Sent::patch(
                    "/apis/apps/v1/namespaces/arena/deployments/tasks?",
                    "application/strategic-merge-patch+json",
                    json!({
                        "spec": { "template": { "spec": { "containers": [{
                            "name": "tasks",
                            "resources": { "limits": { "memory": "512Mi" } }
                        }] } } }
                    }),
                ),
            ]
        );
    }

    #[tokio::test]
    async fn set_memory_limit_does_not_guess_between_containers() {
        let mut deployment = fixtures::deployment();
        deployment["spec"]["template"]["spec"]["containers"] = json!([
            { "name": "app", "image": "tasks:1" },
            { "name": "proxy", "image": "envoy:1" }
        ]);
        let (cluster, requests) = cluster(vec![ok(deployment)]);

        assert_eq!(
            cluster
                .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(512))
                .await,
            Err(ClusterError::AmbiguousContainer {
                service: Service::Tasks,
                containers: vec!["app".to_owned(), "proxy".to_owned()],
            })
        );
        assert_eq!(sent(&requests), [Sent::get(DEPLOYMENT)]);
    }

    #[tokio::test]
    async fn set_memory_limit_reports_a_limit_below_the_request() {
        let message = "Deployment.apps \"tasks\" is invalid: spec.template.spec.containers[0].resources.requests: Invalid value: \"128Mi\": must be less than or equal to memory limit of 64Mi";
        let (cluster, _) = cluster(vec![
            ok(fixtures::deployment()),
            failure(422, "Invalid", message),
        ]);

        assert_eq!(
            cluster
                .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(64))
                .await,
            Err(ClusterError::Invalid(message.to_owned()))
        );
    }

    #[tokio::test]
    async fn set_env_var_patches_the_container_of_the_service() {
        let (cluster, requests) =
            cluster(vec![ok(fixtures::deployment()), ok(fixtures::deployment())]);

        cluster
            .set_env_var(Service::Tasks, "NOTIFIER_TIMEOUT_MS", Some("1"))
            .await
            .unwrap();

        assert_eq!(
            sent(&requests),
            [
                Sent::get(DEPLOYMENT),
                Sent::patch(
                    "/apis/apps/v1/namespaces/arena/deployments/tasks?",
                    "application/strategic-merge-patch+json",
                    json!({
                        "spec": { "template": { "spec": { "containers": [{
                            "name": "tasks",
                            "env": [{ "name": "NOTIFIER_TIMEOUT_MS", "value": "1" }]
                        }] } } }
                    }),
                ),
            ]
        );
    }

    #[tokio::test]
    async fn set_env_var_removes_a_variable_of_the_template() {
        let (cluster, requests) =
            cluster(vec![ok(fixtures::deployment()), ok(fixtures::deployment())]);

        cluster
            .set_env_var(Service::Tasks, "NOTIFIER_URL", None)
            .await
            .unwrap();

        assert_eq!(
            sent(&requests),
            [
                Sent::get(DEPLOYMENT),
                Sent::patch(
                    "/apis/apps/v1/namespaces/arena/deployments/tasks?",
                    "application/strategic-merge-patch+json",
                    json!({
                        "spec": { "template": { "spec": { "containers": [{
                            "name": "tasks",
                            "env": [{ "name": "NOTIFIER_URL", "$patch": "delete" }]
                        }] } } }
                    }),
                ),
            ]
        );
    }

    #[tokio::test]
    async fn set_env_var_does_not_remove_a_variable_that_is_not_set() {
        let (cluster, requests) = cluster(vec![ok(fixtures::deployment())]);

        assert_eq!(
            cluster
                .set_env_var(Service::Tasks, "NOTIFIER_TIMEOUT_MS", None)
                .await,
            Ok(())
        );
        assert_eq!(sent(&requests), [Sent::get(DEPLOYMENT)]);
    }

    #[tokio::test]
    async fn set_env_var_checks_the_name_before_any_request() {
        let (cluster, requests) = cluster(vec![]);

        assert_eq!(
            cluster.set_env_var(Service::Tasks, "A=B", Some("1")).await,
            Err(ClusterError::Invalid(
                "`A=B` is not a valid environment variable name".to_owned()
            ))
        );
        assert_eq!(sent(&requests), []);
    }

    #[tokio::test]
    async fn set_env_var_does_not_guess_between_containers() {
        let mut deployment = fixtures::deployment();
        deployment["spec"]["template"]["spec"]["containers"] = json!([
            { "name": "app", "image": "tasks:1" },
            { "name": "proxy", "image": "envoy:1" }
        ]);
        let (cluster, requests) = cluster(vec![ok(deployment)]);

        assert_eq!(
            cluster
                .set_env_var(Service::Tasks, "NOTIFIER_TIMEOUT_MS", Some("1"))
                .await,
            Err(ClusterError::AmbiguousContainer {
                service: Service::Tasks,
                containers: vec!["app".to_owned(), "proxy".to_owned()],
            })
        );
        assert_eq!(sent(&requests), [Sent::get(DEPLOYMENT)]);
    }

    #[tokio::test]
    async fn set_env_var_errors() {
        let message = "Deployment.apps \"tasks\" is invalid: spec.template.spec.containers[0].env[1].valueFrom: Invalid value: \"\": may not be specified when `value` is not empty";
        let (cluster, _) = cluster(vec![
            failure(404, "NotFound", "deployments.apps \"tasks\" not found"),
            ok(fixtures::deployment()),
            failure(422, "Invalid", message),
            ok(fixtures::deployment()),
            failure(403, "Forbidden", "deployments.apps \"tasks\" is forbidden"),
        ]);
        let set = |name: &'static str| cluster.set_env_var(Service::Tasks, name, Some("1"));

        assert_eq!(
            set("NOTIFIER_TIMEOUT_MS").await,
            Err(ClusterError::not_found("Deployment", "tasks"))
        );
        // The value of this variable comes from a secret.
        assert_eq!(
            set("DATABASE_URL").await,
            Err(ClusterError::Invalid(message.to_owned()))
        );
        assert_eq!(
            set("NOTIFIER_TIMEOUT_MS").await,
            Err(ClusterError::Forbidden(
                "deployments.apps \"tasks\" is forbidden".to_owned()
            ))
        );
    }

    #[tokio::test]
    async fn create_object_posts_the_manifest_in_the_namespace() {
        let (cluster, requests) = cluster(vec![(201, json!({ "metadata": {} }).to_string())]);

        cluster.create_object(&chaos_object()).await.unwrap();

        assert_eq!(
            sent(&requests),
            [Sent {
                method: "POST".to_owned(),
                uri: format!("{CHAOS}?"),
                content_type: Some("application/json".to_owned()),
                body: json!({
                    "apiVersion": "chaos-mesh.org/v1alpha1",
                    "kind": "NetworkChaos",
                    "metadata": {
                        "name": "round-12",
                        "namespace": "arena",
                        "labels": { "arena/round": "12" }
                    },
                    "spec": { "action": "delay" }
                }),
            }]
        );
    }

    #[tokio::test]
    async fn create_object_errors() {
        let (cluster, _) = cluster(vec![
            failure(
                409,
                "AlreadyExists",
                "networkchaos \"round-12\" already exists",
            ),
            (404, "404 page not found".to_owned()),
        ]);

        assert_eq!(
            cluster.create_object(&chaos_object()).await,
            Err(ClusterError::Conflict(
                "networkchaos \"round-12\" already exists".to_owned()
            ))
        );
        // The custom resource is not installed: the API path does not exist.
        assert_eq!(
            cluster.list_objects(&chaos_kind(), &BTreeMap::new()).await,
            Err(ClusterError::Api {
                code: 404,
                reason: "Failed to parse error data".to_owned(),
                message: "404 page not found".to_owned(),
            })
        );
    }

    #[tokio::test]
    async fn delete_object_by_name() {
        let (cluster, requests) = cluster(vec![
            ok(json!({ "kind": "Status", "apiVersion": "v1", "status": "Success" })),
            failure(404, "NotFound", "networkchaos \"round-12\" not found"),
        ]);

        assert_eq!(
            cluster.delete_object(&chaos_kind(), "round-12").await,
            Ok(())
        );
        assert_eq!(
            cluster.delete_object(&chaos_kind(), "round-12").await,
            Err(ClusterError::not_found("NetworkChaos", "round-12"))
        );
        assert_eq!(sent(&requests)[0].method, "DELETE");
        assert_eq!(sent(&requests)[0].uri, format!("{CHAOS}/round-12?"));
    }

    #[tokio::test]
    async fn list_objects_by_label() {
        let object = |name: &str| {
            json!({
                "apiVersion": "chaos-mesh.org/v1alpha1",
                "kind": "NetworkChaos",
                "metadata": { "name": name, "labels": { "arena/round": "12" } },
                "spec": { "action": "delay" }
            })
        };
        let (cluster, requests) = cluster(vec![
            list(vec![object("round-12-b"), object("round-12-a")]),
            list(vec![]),
        ]);
        let labels = BTreeMap::from([("arena/round".to_owned(), "12".to_owned())]);

        let objects = cluster.list_objects(&chaos_kind(), &labels).await.unwrap();
        let all = cluster
            .list_objects(&chaos_kind(), &BTreeMap::new())
            .await
            .unwrap();

        assert_eq!(
            sent(&requests),
            [
                Sent::get(&format!("{CHAOS}?&labelSelector=arena%2Fround%3D12")),
                Sent::get(&format!("{CHAOS}?")),
            ]
        );
        let names: Vec<&str> = objects.iter().map(|object| object.name.as_str()).collect();
        assert_eq!(names, ["round-12-a", "round-12-b"]);
        assert_eq!(objects[0].kind, chaos_kind());
        assert_eq!(objects[0].labels, labels);
        assert_eq!(objects[0].spec, json!({ "action": "delay" }));
        assert_eq!(all, []);
    }

    #[tokio::test]
    async fn forbidden_and_server_errors_are_reported() {
        let (cluster, _) = cluster(vec![
            failure(403, "Forbidden", "pods is forbidden: User \"system:serviceaccount:arena-system:referee\" cannot list resource \"pods\""),
            failure(500, "InternalError", "etcd is down"),
            ok(json!({ "items": "not a list" })),
        ]);

        assert_eq!(
            cluster.list_pods(None).await,
            Err(ClusterError::Forbidden(
                "pods is forbidden: User \"system:serviceaccount:arena-system:referee\" cannot list resource \"pods\"".to_owned()
            ))
        );
        assert_eq!(
            cluster.scale(Service::Tasks, 2).await,
            Err(ClusterError::Api {
                code: 500,
                reason: "InternalError".to_owned(),
                message: "etcd is down".to_owned(),
            })
        );
        assert!(matches!(
            cluster.list_pods(None).await,
            Err(ClusterError::Malformed(_))
        ));
    }

    #[test]
    fn api_error_maps_status_codes() {
        let api = |code: u16| {
            kube::Error::Api(
                Status::failure("the message", "TheReason")
                    .with_code(code)
                    .boxed(),
            )
        };
        let target = Some(("Pod", "p"));
        let message = || "the message".to_owned();

        assert_eq!(
            api_error(&api(404), target),
            ClusterError::not_found("Pod", "p")
        );
        assert_eq!(
            api_error(&api(404), None),
            ClusterError::Api {
                code: 404,
                reason: "TheReason".to_owned(),
                message: message(),
            }
        );
        assert_eq!(
            api_error(&api(401), target),
            ClusterError::Forbidden(message())
        );
        assert_eq!(
            api_error(&api(403), None),
            ClusterError::Forbidden(message())
        );
        assert_eq!(
            api_error(&api(409), target),
            ClusterError::Conflict(message())
        );
        assert_eq!(
            api_error(&api(400), target),
            ClusterError::Invalid(message())
        );
        assert_eq!(
            api_error(&api(422), target),
            ClusterError::Invalid(message())
        );
        assert_eq!(
            api_error(&api(503), target),
            ClusterError::Api {
                code: 503,
                reason: "TheReason".to_owned(),
                message: message(),
            }
        );
    }

    #[test]
    fn api_error_tells_transport_failures_from_bad_exchanges() {
        let transport = kube::Error::Service("connection refused".into());
        let decoding = kube::Error::SerdeError(serde_json::from_str::<Value>("{").unwrap_err());

        assert_eq!(
            api_error(&transport, None),
            ClusterError::Unreachable("ServiceError: connection refused".to_owned())
        );
        assert!(matches!(
            api_error(&decoding, None),
            ClusterError::Malformed(message) if message.starts_with("Error deserializing response")
        ));
    }

    #[test]
    fn requests_are_given_a_timeout() {
        let config = Config::new("https://kubernetes.default.svc".parse().unwrap());
        assert_eq!(config.read_timeout, None);

        let config = with_request_timeout(config);

        assert_eq!(config.read_timeout, Some(Duration::from_secs(15)));
    }

    #[tokio::test]
    async fn a_client_can_be_built_with_the_enabled_tls_stack() {
        let config = Config::new("https://kubernetes.default.svc".parse().unwrap());

        let client = Client::try_from(with_request_timeout(config));

        assert!(client.is_ok(), "{:?}", client.err());
    }

    #[test]
    fn the_default_clock_is_the_system_clock() {
        let before: Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();

        assert!(super::now() > before);
    }
}
