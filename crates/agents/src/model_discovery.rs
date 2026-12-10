//! The Claude models the API key can use, sent to the referee.
//!
//! The referee builds the model catalogue of the New match screen and checks
//! every tournament against it, but it holds no key of the Claude API: the
//! agents do. So when the process has a key ([`LlmConfig::claude_client`]),
//! it lists the models of the key (`GET /v1/models`) when it starts and then
//! every [`MODEL_REFRESH_SECS`] seconds (one hour by default), and sends
//! the Claude ones to the referee (`POST /agents/models`). A model released
//! by Anthropic then shows up in the catalogue without a release.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`ModelLister`] | Where the models come from: the Claude API ([`claude::Client`]) |
//! | [`ModelSink`] | Where they go: the referee ([`HttpReferee`]) |
//! | [`offered`] | The body sent: the models whose id starts with `claude-` |
//! | [`refresh`] | One listing, sent |
//! | [`run`] | The task: a refresh at once, then one per interval, for ever |
//! | [`refresh_interval`] | The interval, from [`MODEL_REFRESH_SECS`] |
//!
//! A refresh that fails (the API or the referee does not answer, refuses
//! the key, sends what cannot be read) is logged at WARN and tried again
//! a minute later; it never stops the agent, which plays its rounds whatever
//! the catalogue holds.
//!
//! [`LlmConfig::claude_client`]: crate::llm::LlmConfig::claude_client

use std::time::Duration;

use async_trait::async_trait;
use claude::ModelEntry;
use common::agent_api::{OfferedModel, OfferedModels};
use common::Timestamp;

use crate::referee_client::{HttpReferee, RefereeError};

/// Environment variable of the interval between two listings, in seconds.
pub const MODEL_REFRESH_SECS: &str = "MODEL_REFRESH_SECS";

/// The interval when [`MODEL_REFRESH_SECS`] is not set: one hour, so that
/// a referee that restarted, and holds no discovered model, gets them back
/// within the hour.
pub const DEFAULT_REFRESH_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// The prefix of the id of every Claude model.
const CLAUDE_PREFIX: &str = "claude-";

/// Where the models come from.
#[async_trait]
pub trait ModelLister: Send + Sync {
    /// Every model the key can use.
    async fn list_models(&self) -> Result<Vec<ModelEntry>, claude::Error>;
}

#[async_trait]
impl ModelLister for claude::Client {
    async fn list_models(&self) -> Result<Vec<ModelEntry>, claude::Error> {
        claude::Client::list_models(self).await
    }
}

/// Where the models go.
#[async_trait]
pub trait ModelSink: Send + Sync {
    /// Replaces the list of models the referee holds.
    async fn offer_models(&self, models: &OfferedModels) -> Result<(), RefereeError>;
}

#[async_trait]
impl ModelSink for HttpReferee {
    async fn offer_models(&self, models: &OfferedModels) -> Result<(), RefereeError> {
        HttpReferee::offer_models(self, models).await
    }
}

/// Why a refresh did not reach the referee.
#[derive(Debug, thiserror::Error)]
pub enum RefreshError {
    /// The Claude API did not give the list.
    #[error("cannot list the models of the Claude API")]
    List(#[source] claude::Error),
    /// The referee did not take it.
    #[error("cannot send the models to the referee")]
    Offer(#[source] RefereeError),
}

/// Why [`MODEL_REFRESH_SECS`] cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{MODEL_REFRESH_SECS} must be a whole number of seconds above zero, not `{0}`")]
pub struct RefreshIntervalError(String);

/// The interval between two listings: [`MODEL_REFRESH_SECS`] as looked up by
/// `lookup`, [`DEFAULT_REFRESH_INTERVAL`] when it is unset or blank.
///
/// # Errors
///
/// The value is not a whole number of seconds above zero.
pub fn refresh_interval(
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<Duration, RefreshIntervalError> {
    let Some(value) = lookup(MODEL_REFRESH_SECS) else {
        return Ok(DEFAULT_REFRESH_INTERVAL);
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(DEFAULT_REFRESH_INTERVAL);
    }
    match value.parse::<u64>() {
        Ok(seconds) if seconds > 0 => Ok(Duration::from_secs(seconds)),
        _ => Err(RefreshIntervalError(value.to_owned())),
    }
}

/// The body sent to the referee: the models whose id starts with `claude-`,
/// in the order of the API. A release date the agents cannot read is sent
/// as `null`.
#[must_use]
pub fn offered(models: Vec<ModelEntry>) -> OfferedModels {
    OfferedModels {
        models: models
            .into_iter()
            .filter(|model| model.id.starts_with(CLAUDE_PREFIX))
            .map(|model| OfferedModel {
                created_at: model.created_at.parse::<Timestamp>().ok(),
                id: model.id,
                display_name: model.display_name,
            })
            .collect(),
    }
}

/// Lists the models and sends the Claude ones to the referee. Returns how
/// many were sent.
///
/// # Errors
///
/// The list or the sending failed; nothing was sent, or the referee kept
/// its previous list.
pub async fn refresh(
    lister: &dyn ModelLister,
    sink: &dyn ModelSink,
) -> Result<usize, RefreshError> {
    let models = offered(lister.list_models().await.map_err(RefreshError::List)?);
    sink.offer_models(&models)
        .await
        .map_err(RefreshError::Offer)?;
    Ok(models.models.len())
}

/// How long a failed refresh waits before the next try, when that is
/// shorter than the interval: an agent that starts with the referee, as a
/// deployment does, finds it up a moment later rather than an hour later.
pub const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(60);

/// Refreshes at once, then every `every`, for ever. A failed refresh is
/// logged and tried again after [`RETRY_AFTER_FAILURE`] (or `every`, when
/// shorter). Spawn it, and abort it when the process stops.
pub async fn run(lister: impl ModelLister, sink: impl ModelSink, every: Duration) {
    let retry = RETRY_AFTER_FAILURE.min(every);
    loop {
        let next = match refresh(&lister, &sink).await {
            Ok(sent) => {
                tracing::info!(models = sent, "Claude models sent to the referee");
                every
            }
            Err(error) => {
                tracing::warn!(
                    error = %format!("{:#}", anyhow::Error::new(error)),
                    next_in_s = retry.as_secs(),
                    "Claude models not refreshed, trying again later"
                );
                retry
            }
        };
        tokio::time::sleep(next).await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use super::*;

    fn entry(id: &str, name: &str, created_at: &str) -> ModelEntry {
        ModelEntry {
            id: id.to_owned(),
            display_name: name.to_owned(),
            created_at: created_at.to_owned(),
        }
    }

    fn api_error() -> claude::Error {
        claude::Error::Config("unreachable".to_owned())
    }

    /// A scripted listing: the models, or a failure.
    type Answer = Result<Vec<ModelEntry>, ()>;

    /// Answers each listing with the next scripted answer, then with the
    /// last one again.
    #[derive(Clone, Default)]
    struct Lister {
        answers: Arc<Mutex<VecDeque<Answer>>>,
        calls: Arc<Mutex<usize>>,
    }

    impl Lister {
        fn new(answers: impl IntoIterator<Item = Answer>) -> Self {
            Self {
                answers: Arc::new(Mutex::new(answers.into_iter().collect())),
                calls: Arc::default(),
            }
        }

        fn calls(&self) -> usize {
            *self.calls.lock().unwrap()
        }
    }

    #[async_trait]
    impl ModelLister for Lister {
        async fn list_models(&self) -> Result<Vec<ModelEntry>, claude::Error> {
            *self.calls.lock().unwrap() += 1;
            let mut answers = self.answers.lock().unwrap();
            let answer = if answers.len() > 1 {
                answers.pop_front()
            } else {
                answers.front().cloned()
            };
            answer.unwrap_or(Ok(Vec::new())).map_err(|()| api_error())
        }
    }

    /// Records what it is sent; refuses everything while `down`.
    #[derive(Clone, Default)]
    struct Sink {
        sent: Arc<Mutex<Vec<OfferedModels>>>,
        down: bool,
    }

    impl Sink {
        fn sent(&self) -> Vec<OfferedModels> {
            self.sent.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl ModelSink for Sink {
        async fn offer_models(&self, models: &OfferedModels) -> Result<(), RefereeError> {
            if self.down {
                return Err(RefereeError::Config("down".to_owned()));
            }
            self.sent.lock().unwrap().push(models.clone());
            Ok(())
        }
    }

    #[test]
    fn only_claude_models_are_offered_with_their_dates() {
        let offered = offered(vec![
            entry("claude-opus-6-0", "Claude Opus 6", "2027-02-01T00:00:00Z"),
            entry("gpt-7", "Not ours", "2027-01-01T00:00:00Z"),
            entry("claude-haiku-6-0", "Claude Haiku 6", "last spring"),
        ]);

        assert_eq!(
            offered,
            OfferedModels {
                models: vec![
                    OfferedModel {
                        id: "claude-opus-6-0".to_owned(),
                        display_name: "Claude Opus 6".to_owned(),
                        created_at: Some("2027-02-01T00:00:00Z".parse().unwrap()),
                    },
                    OfferedModel {
                        id: "claude-haiku-6-0".to_owned(),
                        display_name: "Claude Haiku 6".to_owned(),
                        created_at: None,
                    },
                ]
            }
        );
    }

    #[test]
    fn the_interval_defaults_to_one_hour_and_must_be_positive() {
        let with = |value: &'static str| refresh_interval(move |_| Some(value.to_owned()));

        assert_eq!(refresh_interval(|_| None), Ok(Duration::from_secs(3_600)));
        assert_eq!(with("  "), Ok(DEFAULT_REFRESH_INTERVAL));
        assert_eq!(with(" 60 "), Ok(Duration::from_secs(60)));
        for wrong in ["0", "-5", "6h", "1.5"] {
            let error = with(wrong).unwrap_err();
            assert!(error.to_string().contains(MODEL_REFRESH_SECS), "{error}");
        }
    }

    #[tokio::test]
    async fn a_refresh_sends_what_it_listed() {
        let lister = Lister::new([Ok(vec![entry(
            "claude-opus-6-0",
            "Claude Opus 6",
            "2027-02-01T00:00:00Z",
        )])]);
        let sink = Sink::default();

        assert_eq!(refresh(&lister, &sink).await.unwrap(), 1);
        assert_eq!(sink.sent()[0].models[0].id, "claude-opus-6-0");
    }

    #[tokio::test]
    async fn a_failed_refresh_says_which_side_failed() {
        let failing = Lister::new([Err(())]);
        let error = refresh(&failing, &Sink::default()).await.unwrap_err();
        assert!(matches!(error, RefreshError::List(_)), "{error:?}");

        let down = Sink {
            down: true,
            ..Sink::default()
        };
        let error = refresh(&Lister::new([Ok(Vec::new())]), &down)
            .await
            .unwrap_err();
        assert!(matches!(error, RefreshError::Offer(_)), "{error:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn the_task_refreshes_at_once_then_every_interval_and_survives_failures() {
        let every = Duration::from_secs(600);
        let lister = Lister::new([
            Ok(vec![entry("claude-opus-5-5", "Claude Opus 5.5", "")]),
            Err(()),
            Ok(vec![entry("claude-opus-6-0", "Claude Opus 6", "")]),
        ]);
        let sink = Sink::default();
        let task = tokio::spawn(run(lister.clone(), sink.clone(), every));

        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(lister.calls(), 1);
        assert_eq!(sink.sent().len(), 1);

        // The second listing fails: nothing is sent, the task goes on and
        // tries again a minute later, not a whole interval later.
        tokio::time::sleep(every).await;
        assert_eq!(lister.calls(), 2);
        assert_eq!(sink.sent().len(), 1);

        tokio::time::sleep(RETRY_AFTER_FAILURE).await;
        assert_eq!(lister.calls(), 3);
        let sent = sink.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1].models[0].id, "claude-opus-6-0");
        assert!(!task.is_finished());
        task.abort();
    }
}
