//! The tools Blue's model is given: one definition per tool of the
//! catalogue.
//!
//! A definition is what the model reads before it calls a tool: its name,
//! what it is for, and the JSON schema of its arguments. The referee reads
//! the same arguments with the structs of `common::agent_api` (`ToolArgs`),
//! so the two must say the same thing. The schemas are written here, with
//! the names of services, fault kinds and object kinds taken from `common`
//! rather than typed again, and the tests of this module check each schema
//! against its struct in both directions: what the schema describes parses,
//! what it marks as required is required, every field the struct writes is
//! a property of the schema, every type is the struct's. A field added to,
//! renamed in or removed from a struct fails them.
//!
//! The descriptions use the words of Blue's prompt (`blue-v1`): the same
//! tool names, the same bounds, the same names of services and fault kinds.
//!
//! The definitions are built in a fixed order with deterministic JSON, so
//! that every request of every round sends the same bytes: the tools come
//! first in what a provider caches (M4-15).

use common::agent_api::ObjectKind;
use common::{FaultKind, Service, ToolKind, ToolName};
use serde_json::{json, Map, Value};

use crate::llm::ToolDefinition;

/// One argument of a tool.
struct Param {
    name: &'static str,
    schema: Value,
    required: bool,
}

impl Param {
    fn required(name: &'static str, schema: Value) -> Self {
        Self {
            name,
            schema,
            required: true,
        }
    }

    fn optional(name: &'static str, schema: Value) -> Self {
        Self {
            name,
            schema,
            required: false,
        }
    }
}

/// The definitions of the eleven tools of the catalogue, in the order of
/// [`ToolName::KNOWN`]: the six observation tools, the four actions, then
/// `declare`.
///
/// The model calls a tool by the name the referee knows it by, and its
/// arguments are those of the tool's struct in `common::agent_api`. The
/// result is the same on every call.
#[must_use]
pub fn blue_tools() -> Vec<ToolDefinition> {
    vec![
        tool(
            ToolName::Promql,
            "Runs a PromQL query against Prometheus, evaluated now, and returns its result as \
             text. Use it to read the two SLO series, to compare the three services on the \
             per-service latency series, and to look at request rates, error rates and \
             resource usage. Ask narrow, aggregated questions: like every result, this one is \
             cut off at 2,000 characters.",
            &[Param::required(
                "query",
                string("The PromQL expression, for example `slo:gateway_error_rate:30s`."),
            )],
        ),
        tool(
            ToolName::Pods,
            "Lists the pods of the `arena` namespace and their state: what is running, ready, \
             restarting or missing. Leave out `service` to list the pods of all three services.",
            &[Param::optional(
                "service",
                service("Keep only the pods of this service."),
            )],
        ),
        tool(
            ToolName::Logs,
            "Returns the most recent log lines of a service, which writes JSON logs. Ask for a \
             few lines, or one pod, when that is enough: the result is cut off at 2,000 \
             characters. Set `previous` to read the run of a container before its last restart, \
             which is where a crash is explained.",
            &[
                Param::required("service", service("The service whose logs are read.")),
                Param::optional(
                    "pod",
                    string(
                        "Read this pod only, by the name `pods` lists it under. Leave it out to \
                         let the referee choose a pod of the service.",
                    ),
                ),
                Param::optional(
                    "lines",
                    integer(
                        1,
                        None,
                        "How many lines to read, counted from the end, at least 1. Leave it \
                         out for the referee's default.",
                    ),
                ),
                Param::optional(
                    "previous",
                    boolean(
                        "Read the previous run of the container instead of the current one. \
                         False when left out.",
                    ),
                ),
            ],
        ),
        tool(
            ToolName::Events,
            "Lists the recent Kubernetes events of the `arena` namespace: pods killed, created \
             or failing their probes, containers restarted, deployments scaled or changed. Set \
             `service` to keep only the events about that service.",
            &[Param::optional(
                "service",
                service("Keep only the events about the deployment and the pods of this service."),
            )],
        ),
        tool(
            ToolName::Describe,
            "Shows one Kubernetes object in detail: a deployment, with its replicas, its \
             containers, their environment and their memory limit, or a pod, with its \
             containers, their state and why each one last stopped. Only deployments and pods \
             can be described.",
            &[
                Param::required("kind", object_kind("The kind of object.")),
                Param::required(
                    "name",
                    string(
                        "The name of the object: a deployment is named after its service, a pod \
                         is named as `pods` lists it.",
                    ),
                ),
            ],
        ),
        tool(
            ToolName::RolloutHistory,
            "Shows the revisions of a service's deployment. A revision that appeared during the \
             round means that the deployment was changed.",
            &[Param::required(
                "service",
                service("The service whose deployment is inspected."),
            )],
        ),
        tool(
            ToolName::Restart,
            "Action: replaces the pods of a service's deployment. The requests in flight are \
             dropped, and the evidence the current pods hold (their state, their logs, why they \
             restarted) is lost. Uses one of your actions.",
            &[Param::required(
                "service",
                service("The service whose deployment is restarted."),
            )],
        ),
        tool(
            ToolName::Scale,
            "Action: sets the number of replicas of a service's deployment, from 1 to 5. Uses \
             one of your actions.",
            &[
                Param::required(
                    "service",
                    service("The service whose deployment is scaled."),
                ),
                Param::required(
                    "replicas",
                    integer(1, Some(5), "The number of replicas wanted, from 1 to 5."),
                ),
            ],
        ),
        tool(
            ToolName::Rollback,
            "Action: returns a service's deployment to its previous revision. Uses one of your \
             actions.",
            &[Param::required(
                "service",
                service("The service whose deployment is rolled back."),
            )],
        ),
        tool(
            ToolName::SetMemoryLimit,
            "Action: changes the memory limit of a service's deployment, up to 1024 MiB \
             (1 GiB). Uses one of your actions.",
            &[
                Param::required(
                    "service",
                    service("The service whose deployment is changed."),
                ),
                Param::required(
                    "limit_mib",
                    integer(
                        1,
                        Some(1024),
                        "The new memory limit, in mebibytes, from 1 to 1024.",
                    ),
                ),
            ],
        ),
        tool(
            ToolName::Declare,
            "Submits your diagnosis: the service the fault is on and the kind of fault, spelled \
             exactly as in your brief. The referee grades it `correct`, `partial` or `wrong`. A \
             `correct` declaration lifts the fault and ends the round for you. Uses one of your \
             declarations.",
            &[
                Param::required("service", service("The service the fault is on.")),
                Param::required("kind", fault_kind("The kind of fault.")),
            ],
        ),
    ]
}

/// The definitions of the six observation tools, as [`blue_tools`] writes
/// them and in its order: what Red's model is given to look at the cluster
/// before it attacks. Red has the same tools on the same application, so
/// the same words describe them.
#[must_use]
pub fn observation_tools() -> Vec<ToolDefinition> {
    blue_tools()
        .into_iter()
        .filter(|definition| {
            ToolName::from(definition.name.as_str()).kind() == Some(ToolKind::Observation)
        })
        .collect()
}

/// A definition: the tool's wire name, its description and the object
/// schema of its parameters.
fn tool(name: ToolName, description: &str, params: &[Param]) -> ToolDefinition {
    let properties: Map<String, Value> = params
        .iter()
        .map(|param| (param.name.to_owned(), param.schema.clone()))
        .collect();
    let required: Vec<&str> = params
        .iter()
        .filter(|param| param.required)
        .map(|param| param.name)
        .collect();

    let mut schema = Map::new();
    schema.insert("type".to_owned(), json!("object"));
    schema.insert("properties".to_owned(), Value::Object(properties));
    if !required.is_empty() {
        schema.insert("required".to_owned(), json!(required));
    }
    ToolDefinition::new(name.as_str(), description, Value::Object(schema))
}

fn string(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

fn boolean(description: &str) -> Value {
    json!({"type": "boolean", "description": description})
}

fn integer(minimum: u32, maximum: Option<u32>, description: &str) -> Value {
    let mut schema = json!({"type": "integer", "minimum": minimum, "description": description});
    if let (Some(maximum), Value::Object(fields)) = (maximum, &mut schema) {
        fields.insert("maximum".to_owned(), json!(maximum));
    }
    schema
}

fn enumeration(names: &[&str], description: &str) -> Value {
    json!({"type": "string", "enum": names, "description": description})
}

fn service(description: &str) -> Value {
    enumeration(&Service::ALL.map(Service::as_str), description)
}

fn fault_kind(description: &str) -> Value {
    enumeration(&FaultKind::ALL.map(FaultKind::as_str), description)
}

fn object_kind(description: &str) -> Value {
    enumeration(&ObjectKind::ALL.map(ObjectKind::as_str), description)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use common::agent_api::{ToolArgs, ToolArgsError};
    use common::{DiagnosisOutcome, RefusalReason};
    use serde_json::{json, Map, Value};

    use super::*;

    /// Code terms a description may use besides the wire names of `common`
    /// and the names of the tool's own arguments: the ones Blue's prompt
    /// uses too.
    const OTHER_CODE_TERMS: [&str; 3] = [
        "arena",
        "slo:gateway_error_rate:30s",
        "slo:gateway_latency_p95:30s",
    ];

    fn schema_of(definition: &ToolDefinition) -> &Map<String, Value> {
        definition.input_schema.as_object().unwrap()
    }

    fn properties(definition: &ToolDefinition) -> &Map<String, Value> {
        schema_of(definition)["properties"].as_object().unwrap()
    }

    fn required(definition: &ToolDefinition) -> Vec<&str> {
        schema_of(definition)
            .get("required")
            .map(|names| {
                names
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|name| name.as_str().unwrap())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A value the schema of one property accepts.
    fn sample(property: &Value) -> Value {
        if let Some(names) = property.get("enum") {
            return names[0].clone();
        }
        match property["type"].as_str().unwrap() {
            "string" => json!("tasks-5d4f7-abcde"),
            "integer" => property.get("minimum").cloned().unwrap_or(json!(1)),
            "boolean" => json!(true),
            other => panic!("no sample for the type {other}"),
        }
    }

    /// A value of another type than the property's.
    fn wrong_type(property: &Value) -> Value {
        match property["type"].as_str().unwrap() {
            "string" => json!(3),
            "integer" => json!("three"),
            "boolean" => json!("yes"),
            other => panic!("no wrong value for the type {other}"),
        }
    }

    /// Arguments that set every property of the schema.
    fn full(definition: &ToolDefinition) -> Map<String, Value> {
        properties(definition)
            .iter()
            .map(|(name, property)| (name.clone(), sample(property)))
            .collect()
    }

    fn parse(
        definition: &ToolDefinition,
        args: &Map<String, Value>,
    ) -> Result<ToolArgs, ToolArgsError> {
        ToolArgs::parse(&ToolName::from(definition.name.as_str()), args)
    }

    fn code_spans(text: &str) -> Vec<&str> {
        text.split('`').skip(1).step_by(2).collect()
    }

    /// The wire names of `common` a description may write between
    /// backticks, and the other terms of the prompt.
    fn vocabulary() -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        names.extend(Service::ALL.map(|service| service.as_str().to_owned()));
        names.extend(FaultKind::ALL.map(|kind| kind.as_str().to_owned()));
        names.extend(ToolName::KNOWN.map(|tool| tool.as_str().to_owned()));
        names.extend(RefusalReason::ALL.map(|reason| reason.as_str().to_owned()));
        names.extend(DiagnosisOutcome::ALL.map(|outcome| outcome.as_str().to_owned()));
        names.extend(OTHER_CODE_TERMS.map(str::to_owned));
        names
    }

    #[test]
    fn the_observation_tools_are_the_six_that_change_nothing() {
        let names: Vec<ToolName> = observation_tools()
            .iter()
            .map(|definition| ToolName::from(definition.name.as_str()))
            .collect();

        assert_eq!(
            names,
            [
                ToolName::Promql,
                ToolName::Pods,
                ToolName::Logs,
                ToolName::Events,
                ToolName::Describe,
                ToolName::RolloutHistory,
            ]
        );
        for definition in observation_tools() {
            assert!(blue_tools().contains(&definition), "{}", definition.name);
        }
    }

    #[test]
    fn there_is_one_definition_per_tool_of_the_catalogue_in_its_order() {
        let names: Vec<ToolName> = blue_tools()
            .iter()
            .map(|definition| ToolName::from(definition.name.as_str()))
            .collect();

        assert_eq!(names, ToolName::KNOWN);
    }

    #[test]
    fn every_definition_is_an_object_schema_with_described_properties() {
        for definition in blue_tools() {
            let name = &definition.name;
            assert!(!definition.description.trim().is_empty(), "{name}");
            assert_eq!(definition.strict, None, "{name}");
            assert_eq!(schema_of(&definition)["type"], json!("object"), "{name}");

            for (property, schema) in properties(&definition) {
                let description = schema["description"].as_str().unwrap_or_default();
                assert!(
                    !description.is_empty(),
                    "{name}.{property} has no description"
                );
                assert!(schema["type"].is_string(), "{name}.{property} has no type");
            }
            for property in required(&definition) {
                assert!(
                    properties(&definition).contains_key(property),
                    "{name} requires `{property}`, which it does not describe"
                );
            }
        }
    }

    #[test]
    fn arguments_that_follow_a_schema_are_the_arguments_of_its_struct() {
        for definition in blue_tools() {
            let name = &definition.name;
            let args = full(&definition);

            let parsed =
                parse(&definition, &args).unwrap_or_else(|error| panic!("{name}: {error}"));

            // The struct writes back exactly the properties of the schema,
            // with the values it was given: no field the schema leaves out,
            // no property the struct ignores.
            assert_eq!(parsed.to_args(), args, "{name}");
        }
    }

    #[test]
    fn what_a_schema_requires_is_exactly_what_its_struct_requires() {
        for definition in blue_tools() {
            let name = &definition.name;
            let required = required(&definition);

            let minimal: Map<String, Value> = full(&definition)
                .into_iter()
                .filter(|(property, _)| required.contains(&property.as_str()))
                .collect();
            assert!(parse(&definition, &minimal).is_ok(), "{name}: {minimal:?}");

            for property in properties(&definition).keys() {
                let mut without = full(&definition);
                without.remove(property);
                let parsed = parse(&definition, &without);
                if required.contains(&property.as_str()) {
                    assert!(
                        matches!(parsed, Err(ToolArgsError::Invalid { .. })),
                        "{name}: `{property}` is required by the schema, not by the struct"
                    );
                } else {
                    assert!(
                        parsed.is_ok(),
                        "{name}: `{property}` is optional in the schema, required by the struct"
                    );
                }
            }
        }
    }

    #[test]
    fn every_property_has_the_type_of_its_field() {
        for definition in blue_tools() {
            let name = &definition.name;
            for (property, schema) in properties(&definition) {
                let mut args = full(&definition);
                args.insert(property.clone(), wrong_type(schema));

                assert!(
                    parse(&definition, &args).is_err(),
                    "{name}: `{property}` accepts a value of another type than {}",
                    schema["type"]
                );
            }
        }
    }

    #[test]
    fn an_enumeration_lists_every_value_its_field_accepts_and_no_other() {
        let mut seen = 0;
        for definition in blue_tools() {
            let name = &definition.name;
            for (property, schema) in properties(&definition) {
                let Some(values) = schema.get("enum").and_then(Value::as_array) else {
                    continue;
                };
                seen += 1;
                for value in values {
                    let mut args = full(&definition);
                    args.insert(property.clone(), value.clone());
                    assert!(
                        parse(&definition, &args).is_ok(),
                        "{name}.{property} = {value}"
                    );
                }
                let mut args = full(&definition);
                args.insert(property.clone(), json!("postgres"));
                assert!(parse(&definition, &args).is_err(), "{name}.{property}");
            }
        }
        // The service of nine tools, the kind of `describe` and of `declare`.
        assert_eq!(seen, 11);
    }

    #[test]
    fn the_enumerations_are_the_vocabularies_of_common() {
        let tools = blue_tools();
        let names = |tool: usize, property: &str| -> Vec<String> {
            properties(&tools[tool])[property]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect()
        };

        assert_eq!(names(10, "service"), ["gateway", "tasks", "notifier"]);
        assert_eq!(
            names(10, "kind"),
            FaultKind::ALL.map(|kind| kind.as_str().to_owned())
        );
        assert_eq!(names(4, "kind"), ["deployment", "pod"]);
    }

    #[test]
    fn integer_properties_reject_what_their_field_cannot_hold() {
        for definition in blue_tools() {
            for (property, schema) in properties(&definition) {
                if schema["type"] != json!("integer") {
                    continue;
                }
                assert!(schema["minimum"].as_u64().is_some(), "{}", definition.name);
                let mut args = full(&definition);
                args.insert(property.clone(), json!(-1));
                assert!(parse(&definition, &args).is_err(), "{}", definition.name);
            }
        }
    }

    #[test]
    fn the_bounds_are_those_the_referee_enforces() {
        let tools = blue_tools();
        let lines = &properties(&tools[2])["lines"];
        let scale = &properties(&tools[7])["replicas"];
        let memory = &properties(&tools[9])["limit_mib"];

        // `logs` refuses zero lines with `out_of_bounds`.
        assert_eq!((&lines["minimum"], lines.get("maximum")), (&json!(1), None));
        assert_eq!(
            (&scale["minimum"], &scale["maximum"]),
            (&json!(1), &json!(5))
        );
        assert_eq!(
            (&memory["minimum"], &memory["maximum"]),
            (&json!(1), &json!(1024))
        );
    }

    #[test]
    fn descriptions_use_only_the_names_of_the_game() {
        let vocabulary = vocabulary();
        for definition in blue_tools() {
            let own: Vec<&str> = properties(&definition).keys().map(String::as_str).collect();
            let mut texts = vec![definition.description.clone()];
            texts.extend(
                properties(&definition)
                    .values()
                    .map(|schema| schema["description"].as_str().unwrap().to_owned()),
            );

            for text in &texts {
                assert_eq!(
                    text.matches('`').count() % 2,
                    0,
                    "{}: {text}",
                    definition.name
                );
                for span in code_spans(text) {
                    assert!(
                        vocabulary.contains(span) || own.contains(&span),
                        "{} writes `{span}`, which is not a name of the game",
                        definition.name
                    );
                }
            }
        }
    }

    #[test]
    fn the_definitions_are_the_same_bytes_every_time() {
        let first = serde_json::to_string(&blue_tools()).unwrap();
        let second = serde_json::to_string(&blue_tools()).unwrap();

        assert_eq!(first, second);
        assert_eq!(blue_tools(), blue_tools());
    }

    #[test]
    fn a_tool_without_required_argument_sends_no_required_list() {
        let tools = blue_tools();

        assert_eq!(
            tools[1].input_schema,
            json!({
                "type": "object",
                "properties": {
                    "service": {
                        "type": "string",
                        "enum": ["gateway", "tasks", "notifier"],
                        "description": "Keep only the pods of this service."
                    }
                }
            })
        );
        assert_eq!(required(&tools[0]), ["query"]);
    }
}
