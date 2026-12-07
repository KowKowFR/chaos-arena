//! The bodies and selectors the client sends to the API server.
//!
//! Everything here is a pure function of its arguments, so the exact JSON
//! that reaches Kubernetes is pinned by unit tests even though no test can
//! talk to a real API server.

use std::collections::BTreeMap;

use common::Timestamp;
use serde_json::{json, Value};

use super::{ClusterError, CustomObject, MemoryLimit, ObjectRef};

/// Pod template annotation written by a restart, the one `kubectl rollout
/// restart` uses: changing it makes the deployment replace its pods.
pub(crate) const RESTARTED_AT: &str = "kubectl.kubernetes.io/restartedAt";

/// Label a ReplicaSet adds to the pod template it was created from. It is
/// not part of the deployment's own template.
pub(crate) const POD_TEMPLATE_HASH: &str = "pod-template-hash";

/// Longest name Kubernetes accepts for an object.
const MAX_NAME_LENGTH: usize = 253;

/// Converts a replica count to the signed integer Kubernetes stores.
pub(crate) fn replica_count(replicas: u32) -> Result<i32, ClusterError> {
    i32::try_from(replicas).map_err(|_| {
        ClusterError::Invalid(format!(
            "{replicas} replicas is more than Kubernetes accepts"
        ))
    })
}

/// JSON merge patch that sets the number of replicas of a deployment.
///
/// It is applied to the deployment itself rather than to its `scale`
/// subresource, so the referee only needs `patch` on `deployments`.
pub(crate) fn scale_patch(replicas: i32) -> Value {
    json!({ "spec": { "replicas": replicas } })
}

/// JSON merge patch that restarts a deployment by stamping its pod template,
/// like `kubectl rollout restart`.
pub(crate) fn restart_patch(at: Timestamp) -> Value {
    json!({
        "spec": {
            "template": {
                "metadata": {
                    "annotations": { RESTARTED_AT: restart_stamp(at) }
                }
            }
        }
    })
}

/// The value of the restart annotation: RFC 3339, UTC, whole seconds.
pub(crate) fn restart_stamp(at: Timestamp) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Strategic merge patch that sets the memory limit of one container of a
/// deployment. Containers are merged by name, so the other containers and
/// the other fields of this one are left alone.
pub(crate) fn memory_limit_patch(container: &str, limit: MemoryLimit) -> Value {
    json!({
        "spec": {
            "template": {
                "spec": {
                    "containers": [{
                        "name": container,
                        "resources": { "limits": { "memory": limit.quantity() } }
                    }]
                }
            }
        }
    })
}

/// Strategic merge patch that sets one environment variable of one container
/// of a deployment, or removes it when `value` is `None`.
///
/// Containers are merged by name and so are the variables of a container:
/// the other containers, the other variables and the other fields of this
/// variable are left alone. A variable that does not exist yet is added.
/// Removing uses the `$patch: delete` directive of strategic merge patches.
///
/// Only `value` is written. A variable whose value comes from a secret or a
/// config map (`valueFrom`) would end up with both, which Kubernetes rejects:
/// such a variable cannot be overridden with this patch.
pub(crate) fn env_var_patch(container: &str, name: &str, value: Option<&str>) -> Value {
    let variable = match value {
        Some(value) => json!({ "name": name, "value": value }),
        None => json!({ "name": name, "$patch": "delete" }),
    };

    json!({
        "spec": {
            "template": {
                "spec": {
                    "containers": [{ "name": container, "env": [variable] }]
                }
            }
        }
    })
}

/// JSON patch (RFC 6902) that replaces the pod template of a deployment with
/// the template kept by one of its ReplicaSets, like `kubectl rollout undo`.
///
/// `template` is the `spec.template` of the ReplicaSet exactly as the API
/// server returned it. It is passed through as raw JSON, minus the hash label
/// the ReplicaSet added, so a field this client does not know about is
/// restored too.
///
/// The template is replaced as a whole: a merge patch would keep the keys
/// that the newer template added (an extra label, the restart annotation)
/// and Kubernetes would then create a new ReplicaSet instead of reusing the
/// old one.
pub(crate) fn rollback_patch(template: &Value) -> Value {
    let mut template = template.clone();
    if let Some(labels) = template
        .pointer_mut("/metadata/labels")
        .and_then(Value::as_object_mut)
    {
        labels.remove(POD_TEMPLATE_HASH);
    }

    json!([
        { "op": "replace", "path": "/spec/template", "value": template }
    ])
}

/// The manifest posted to create a custom object. The namespace is always
/// the one of the client.
pub(crate) fn custom_object_manifest(namespace: &str, object: &CustomObject) -> Value {
    json!({
        "apiVersion": object.kind.api_version(),
        "kind": object.kind.kind,
        "metadata": {
            "name": object.name,
            "namespace": namespace,
            "labels": object.labels,
        },
        "spec": object.spec,
    })
}

/// Label selector matching the objects that carry every given label:
/// `key=value,key=value`. Empty when there are no labels, which selects
/// everything.
pub(crate) fn label_selector(labels: &BTreeMap<String, String>) -> String {
    labels
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Field selector matching the events about one object.
pub(crate) fn event_field_selector(object: &ObjectRef) -> String {
    format!(
        "involvedObject.kind={},involvedObject.name={}",
        object.kind(),
        object.name()
    )
}

/// Checks that `name` can be the name of a Kubernetes object: lowercase
/// letters, digits, `-` and `.`, starting and ending with a letter or a
/// digit, at most 253 characters.
///
/// Pod names come from an agent. Checking them before they are put in a URL
/// or in a field selector keeps a crafted name (`a,involvedObject.kind=Node`)
/// from changing the request.
pub(crate) fn validate_name(kind: &str, name: &str) -> Result<(), ClusterError> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    let edge = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();

    let valid = !name.is_empty()
        && name.len() <= MAX_NAME_LENGTH
        && name.chars().all(allowed)
        && name.starts_with(edge)
        && name.ends_with(edge);

    if valid {
        Ok(())
    } else {
        Err(ClusterError::Invalid(format!(
            "`{name}` is not a valid {kind} name"
        )))
    }
}

/// Checks that `name` can be the name of an environment variable: letters,
/// digits, `_`, `-` and `.`, not starting with a digit.
///
/// This is the set every Kubernetes version accepts. It also keeps `=` out,
/// which no process environment can hold in a name.
pub(crate) fn validate_env_name(name: &str) -> Result<(), ClusterError> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.';

    let valid = !name.is_empty()
        && name.chars().all(allowed)
        && !name.starts_with(|c: char| c.is_ascii_digit());

    if valid {
        Ok(())
    } else {
        Err(ClusterError::Invalid(format!(
            "`{name}` is not a valid environment variable name"
        )))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use common::Service;
    use serde_json::json;

    use super::{
        custom_object_manifest, env_var_patch, event_field_selector, label_selector,
        memory_limit_patch, replica_count, restart_patch, restart_stamp, rollback_patch,
        scale_patch, validate_env_name, validate_name,
    };
    use crate::cluster::{ClusterError, CustomKind, CustomObject, MemoryLimit, ObjectRef};

    #[test]
    fn replica_count_fits_in_a_kubernetes_integer() {
        assert_eq!(replica_count(0), Ok(0));
        assert_eq!(replica_count(5), Ok(5));
        assert_eq!(replica_count(2_147_483_647), Ok(i32::MAX));
        assert_eq!(
            replica_count(2_147_483_648),
            Err(ClusterError::Invalid(
                "2147483648 replicas is more than Kubernetes accepts".to_owned()
            ))
        );
    }

    #[test]
    fn scale_patch_sets_spec_replicas() {
        assert_eq!(scale_patch(3), json!({ "spec": { "replicas": 3 } }));
        assert_eq!(scale_patch(0), json!({ "spec": { "replicas": 0 } }));
    }

    #[test]
    fn restart_patch_stamps_the_pod_template() {
        let at = "2026-12-07T14:45:08.250Z".parse().unwrap();

        assert_eq!(
            restart_patch(at),
            json!({
                "spec": {
                    "template": {
                        "metadata": {
                            "annotations": {
                                "kubectl.kubernetes.io/restartedAt": "2026-12-07T14:45:08Z"
                            }
                        }
                    }
                }
            })
        );
    }

    #[test]
    fn restart_stamp_is_rfc_3339_utc_in_whole_seconds() {
        let at = "2026-12-07T15:45:08.999+01:00".parse().unwrap();

        assert_eq!(restart_stamp(at), "2026-12-07T14:45:08Z");
    }

    #[test]
    fn memory_limit_patch_targets_one_container_by_name() {
        assert_eq!(
            memory_limit_patch("tasks", MemoryLimit::from_mebibytes(512)),
            json!({
                "spec": {
                    "template": {
                        "spec": {
                            "containers": [{
                                "name": "tasks",
                                "resources": { "limits": { "memory": "512Mi" } }
                            }]
                        }
                    }
                }
            })
        );
    }

    #[test]
    fn env_var_patch_sets_one_variable_of_one_container() {
        assert_eq!(
            env_var_patch("gateway", "UPSTREAM_TIMEOUT_MS", Some("1")),
            json!({
                "spec": {
                    "template": {
                        "spec": {
                            "containers": [{
                                "name": "gateway",
                                "env": [{ "name": "UPSTREAM_TIMEOUT_MS", "value": "1" }]
                            }]
                        }
                    }
                }
            })
        );
    }

    #[test]
    fn env_var_patch_can_set_an_empty_value() {
        assert_eq!(
            env_var_patch("tasks", "NOTIFIER_URL", Some(""))["spec"]["template"]["spec"]
                ["containers"][0]["env"],
            json!([{ "name": "NOTIFIER_URL", "value": "" }])
        );
    }

    #[test]
    fn env_var_patch_removes_a_variable_with_the_delete_directive() {
        assert_eq!(
            env_var_patch("gateway", "UPSTREAM_TIMEOUT_MS", None),
            json!({
                "spec": {
                    "template": {
                        "spec": {
                            "containers": [{
                                "name": "gateway",
                                "env": [{ "name": "UPSTREAM_TIMEOUT_MS", "$patch": "delete" }]
                            }]
                        }
                    }
                }
            })
        );
    }

    #[test]
    fn rollback_patch_replaces_the_whole_template_without_the_hash_label() {
        let template = json!({
            "metadata": {
                "labels": { "app": "tasks", "pod-template-hash": "7d9f8c6b5" },
                "annotations": { "prometheus.io/scrape": "true" }
            },
            "spec": {
                "containers": [{
                    "name": "tasks",
                    "image": "ghcr.io/kowkowfr/tasks:1.0.0",
                    "env": [{ "name": "NOTIFIER_URL", "value": "http://notifier:8080" }]
                }]
            }
        });

        assert_eq!(
            rollback_patch(&template),
            json!([{
                "op": "replace",
                "path": "/spec/template",
                "value": {
                    "metadata": {
                        "labels": { "app": "tasks" },
                        "annotations": { "prometheus.io/scrape": "true" }
                    },
                    "spec": {
                        "containers": [{
                            "name": "tasks",
                            "image": "ghcr.io/kowkowfr/tasks:1.0.0",
                            "env": [{ "name": "NOTIFIER_URL", "value": "http://notifier:8080" }]
                        }]
                    }
                }
            }])
        );
    }

    #[test]
    fn rollback_patch_keeps_fields_the_client_does_not_know() {
        let template = json!({
            "metadata": { "labels": { "pod-template-hash": "7d9f8c6b5" } },
            "spec": {
                "containers": [{ "name": "tasks", "image": "tasks:1", "fieldFromTheFuture": 1 }],
                "anotherNewField": { "enabled": true }
            }
        });

        assert_eq!(
            rollback_patch(&template),
            json!([{
                "op": "replace",
                "path": "/spec/template",
                "value": {
                    "metadata": { "labels": {} },
                    "spec": {
                        "containers": [{ "name": "tasks", "image": "tasks:1", "fieldFromTheFuture": 1 }],
                        "anotherNewField": { "enabled": true }
                    }
                }
            }])
        );
    }

    #[test]
    fn rollback_patch_accepts_a_template_without_metadata() {
        let template = json!({
            "spec": { "containers": [{ "name": "tasks", "image": "tasks:1" }] }
        });

        assert_eq!(
            rollback_patch(&template),
            json!([{
                "op": "replace",
                "path": "/spec/template",
                "value": {
                    "spec": { "containers": [{ "name": "tasks", "image": "tasks:1" }] }
                }
            }])
        );
    }

    #[test]
    fn custom_object_manifest_is_placed_in_the_namespace_of_the_client() {
        let object = CustomObject {
            kind: CustomKind::new("chaos-mesh.org", "v1alpha1", "NetworkChaos", "networkchaos"),
            name: "round-12".to_owned(),
            labels: BTreeMap::from([("arena/round".to_owned(), "12".to_owned())]),
            spec: json!({ "action": "delay", "delay": { "latency": "600ms" } }),
        };

        assert_eq!(
            custom_object_manifest("arena", &object),
            json!({
                "apiVersion": "chaos-mesh.org/v1alpha1",
                "kind": "NetworkChaos",
                "metadata": {
                    "name": "round-12",
                    "namespace": "arena",
                    "labels": { "arena/round": "12" }
                },
                "spec": { "action": "delay", "delay": { "latency": "600ms" } }
            })
        );
    }

    #[test]
    fn label_selector_joins_the_labels_in_key_order() {
        let labels = BTreeMap::from([
            ("arena/round".to_owned(), "12".to_owned()),
            ("app".to_owned(), "tasks".to_owned()),
        ]);

        assert_eq!(label_selector(&labels), "app=tasks,arena/round=12");
        assert_eq!(label_selector(&BTreeMap::new()), "");
    }

    #[test]
    fn event_field_selector_names_the_involved_object() {
        assert_eq!(
            event_field_selector(&ObjectRef::Pod("tasks-7d9f-abcde".to_owned())),
            "involvedObject.kind=Pod,involvedObject.name=tasks-7d9f-abcde"
        );
        assert_eq!(
            event_field_selector(&ObjectRef::Deployment(Service::Gateway)),
            "involvedObject.kind=Deployment,involvedObject.name=gateway"
        );
    }

    #[test]
    fn validate_name_accepts_kubernetes_names() {
        for name in ["tasks", "tasks-7d9f8c6b5-abcde", "round-12.attack", "0a"] {
            assert_eq!(validate_name("Pod", name), Ok(()));
        }
        assert_eq!(validate_name("Pod", &"a".repeat(253)), Ok(()));
    }

    #[test]
    fn validate_name_rejects_anything_else() {
        let too_long = "a".repeat(254);
        let names = [
            "",
            "Tasks",
            "tasks_1",
            "-tasks",
            "tasks-",
            ".tasks",
            "tasks/log",
            "tasks pod",
            "a,involvedObject.kind=Node",
            "a=b",
            "tâches",
            too_long.as_str(),
        ];

        for name in names {
            assert_eq!(
                validate_name("Pod", name),
                Err(ClusterError::Invalid(format!(
                    "`{name}` is not a valid Pod name"
                ))),
                "{name}"
            );
        }
    }

    #[test]
    fn validate_env_name_accepts_environment_variable_names() {
        for name in [
            "TASKS_URL",
            "upstream_timeout_ms",
            "_PRIVATE",
            "A1",
            "a.b-c",
        ] {
            assert_eq!(validate_env_name(name), Ok(()));
        }
    }

    #[test]
    fn validate_env_name_rejects_anything_else() {
        for name in ["", "1ST", "A=B", "WITH SPACE", "TÂCHE", "A$B", "A\nB"] {
            assert_eq!(
                validate_env_name(name),
                Err(ClusterError::Invalid(format!(
                    "`{name}` is not a valid environment variable name"
                ))),
                "{name}"
            );
        }
    }
}
