//! The models of `GET /v1/models`.

use serde::{Deserialize, Serialize};

/// The number of models asked for in each page of `GET /v1/models`.
pub const MODELS_PAGE_LIMIT: u32 = 100;

/// A model the API key can use, as `GET /v1/models` describes it.
///
/// ```json
/// { "type": "model", "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "created_at": "2026-11-24T00:00:00Z" }
/// ```
///
/// Fields the API adds later are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEntry {
    /// The identifier requests name the model by.
    pub id: String,
    /// The name of the model for people.
    pub display_name: String,
    /// When the model was released, as the API writes it: an RFC 3339
    /// string. Kept as text so that a format the API changes never fails the
    /// whole list.
    pub created_at: String,
}

/// One page of `GET /v1/models`.
#[derive(Debug, Deserialize)]
pub(crate) struct ModelsPage {
    /// The models of the page.
    pub(crate) data: Vec<ModelEntry>,
    /// Whether more models follow the page.
    #[serde(default)]
    pub(crate) has_more: bool,
    /// The id of the last model of the page: the cursor of the next one.
    #[serde(default)]
    pub(crate) last_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{ModelEntry, ModelsPage};

    #[test]
    fn a_page_of_the_documented_shape_is_read() {
        let page: ModelsPage = serde_json::from_str(
            r#"{
                "data": [
                    {
                        "type": "model",
                        "id": "claude-opus-5-5",
                        "display_name": "Claude Opus 5.5",
                        "created_at": "2026-11-24T00:00:00Z",
                        "max_input_tokens": 1000000
                    }
                ],
                "has_more": true,
                "first_id": "claude-opus-5-5",
                "last_id": "claude-opus-5-5"
            }"#,
        )
        .unwrap();

        assert_eq!(
            page.data,
            [ModelEntry {
                id: "claude-opus-5-5".to_owned(),
                display_name: "Claude Opus 5.5".to_owned(),
                created_at: "2026-11-24T00:00:00Z".to_owned(),
            }]
        );
        assert!(page.has_more);
        assert_eq!(page.last_id.as_deref(), Some("claude-opus-5-5"));
    }

    #[test]
    fn a_page_without_cursor_fields_is_the_last_one() {
        let page: ModelsPage = serde_json::from_str(r#"{ "data": [] }"#).unwrap();

        assert!(page.data.is_empty());
        assert!(!page.has_more);
        assert_eq!(page.last_id, None);
    }
}
