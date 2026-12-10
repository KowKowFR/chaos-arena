//! The Claude models an agent can play with.

use serde::{Deserialize, Serialize};

use crate::Timestamp;

/// The Claude models the agents' API key can use, the body of
/// `POST /agents/models`.
///
/// The agents hold the key of the Claude API and the referee does not, so
/// the agents list the models (`GET /v1/models` of the Claude API) and send
/// them here; the referee adds those it does not know to its model
/// catalogue. Each request replaces the previous list.
///
/// ```json
/// {
///   "models": [
///     { "id": "claude-opus-6-0", "display_name": "Claude Opus 6", "created_at": "2027-02-01T00:00:00Z" }
///   ]
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OfferedModels {
    /// The models, in the order of the Claude API (the most recent first).
    pub models: Vec<OfferedModel>,
}

/// One model of [`OfferedModels`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OfferedModel {
    /// The identifier requests name the model by, `claude-` and more.
    pub id: String,
    /// The name of the model for people, as the Claude API gives it.
    pub display_name: String,
    /// When the model was released; `null` when the Claude API gave a date
    /// the agents could not read.
    #[serde(default)]
    pub created_at: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{OfferedModel, OfferedModels};
    use crate::testing::{assert_json, timestamp};

    #[test]
    fn offered_models_json() {
        let models = OfferedModels {
            models: vec![
                OfferedModel {
                    id: "claude-opus-6-0".to_owned(),
                    display_name: "Claude Opus 6".to_owned(),
                    created_at: Some(timestamp("2027-02-01T00:00:00Z")),
                },
                OfferedModel {
                    id: "claude-sonnet-6-0".to_owned(),
                    display_name: "Claude Sonnet 6".to_owned(),
                    created_at: None,
                },
            ],
        };

        assert_json(
            &models,
            json!({
                "models": [
                    {
                        "id": "claude-opus-6-0",
                        "display_name": "Claude Opus 6",
                        "created_at": "2027-02-01T00:00:00Z"
                    },
                    {
                        "id": "claude-sonnet-6-0",
                        "display_name": "Claude Sonnet 6",
                        "created_at": null
                    }
                ]
            }),
        );
    }

    #[test]
    fn the_release_date_may_be_left_out() {
        let model: OfferedModel = serde_json::from_value(json!({
            "id": "claude-opus-6-0",
            "display_name": "Claude Opus 6"
        }))
        .unwrap();

        assert_eq!(model.created_at, None);
    }
}
