//! Red and Blue agents that play rounds through the referee.
//!
//! | Module | What it holds |
//! | --- | --- |
//! | [`blue_prompt`] | Blue's system prompt: its versions, its placeholders and their rendering |
//! | [`process`] | The process of the binary: its configuration, the agent of its side, and how it keeps it running |
//! | [`runbook`] | The runbook Blue baseline: fixed rules, no model |
//! | [`referee_client`] | The agents' access to the referee: the trait, its HTTP client and a fake referee for tests |
//! | [`model_discovery`] | Lists the Claude models the API key can use and sends them to the referee's model catalogue |

pub mod blue_loop;
pub mod blue_prompt;
pub mod llm;
pub mod model_discovery;
pub mod process;
pub mod random_red;
pub mod red;
pub mod referee_client;
pub mod runbook;
pub mod usage;
