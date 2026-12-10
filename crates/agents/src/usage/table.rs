//! The price table: the built-in prices, their correction from the
//! environment, and what a model missing from it costs.

use std::collections::BTreeMap;
use std::fmt;
use std::iter;

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::Deserialize;

use super::price::{micro_usd_rounded_up, LongPrompt, ModelPrice, Price, Rates};
use crate::llm::{ClaudeModel, TokenUsage};

/// Environment variable that corrects or extends the built-in prices: see
/// [`PriceTable::from_env`].
pub const LLM_PRICES: &str = "LLM_PRICES";

/// Where the built-in prices come from: the model pricing table of the
/// Claude API.
pub const BUILT_IN_PRICES_SOURCE: &str = "https://platform.claude.com/docs/en/about-claude/pricing";

/// The day the built-in prices were read from [`BUILT_IN_PRICES_SOURCE`].
pub const BUILT_IN_PRICES_AS_OF: &str = "2026-12-08";

/// A price of `micro_usd` micro-dollars per million tokens.
const fn micro(micro_usd: u64) -> Price {
    Price::from_micro_usd_per_mtok(micro_usd)
}

/// The four rates of a card, in micro-dollars per million tokens.
const fn rates(input: u64, output: u64, cache_write: u64, cache_read: u64) -> Rates {
    Rates {
        input: micro(input),
        output: micro(output),
        cache_write: micro(cache_write),
        cache_read: micro(cache_read),
    }
}

/// The published price of a Claude model the agents can be played with.
///
/// From [`BUILT_IN_PRICES_SOURCE`], read on [`BUILT_IN_PRICES_AS_OF`], in
/// dollars per million tokens:
///
/// | Model | Input | Cache write, 5 min | Cache write, 1 h | Cache read | Output |
/// | --- | --- | --- | --- | --- | --- |
/// | `claude-opus-5-5` | $4 | $5 | $8 | $0.20 | $20 |
/// | `claude-sonnet-5-5` | $2 | $2.50 | $4 | $0.10 | $10 |
/// | `claude-haiku-5-5`, prompt up to 100,000 tokens | $0.10 | $0.125 | $0.20 | $0.01 | $0.50 |
/// | `claude-haiku-5-5`, prompt over 100,000 tokens | $0.50 | $0.625 | $1 | $0.05 | $2.50 |
/// | `claude-fable-5-2` | $8 | $10 | $16 | $0.20 | $40 |
///
/// Cache writes cost 1.25 times the input price for the five-minute cache
/// duration and 2 times for the one-hour duration. Cache reads cost 0.05
/// times the input price on Opus 5.5 and Sonnet 5.5, 0.025 times on Fable
/// 5.2 and 0.1 times on Haiku 5.5. Haiku 5.5 is priced by the length of the
/// prompt, which counts every input token, cache writes and reads included;
/// a call over the threshold pays the second card for every kind of token.
///
/// The cards hold the five-minute write price: the agents never ask for the
/// one-hour duration, and a usage record does not tell the two apart. They
/// assume global inference (`inference_geo` set to `us` costs 1.1 times),
/// standard speed (no fast mode) and no batch.
///
/// The match is exhaustive: a model added to [`ClaudeModel`] does not build
/// until it has a price. A discovered model has none: it is priced by
/// [`LLM_PRICES`] or, without, by the rule for the models the table does not
/// list.
const fn built_in_price(model: ClaudeModel) -> Option<ModelPrice> {
    Some(match model {
        ClaudeModel::Opus55 => ModelPrice::flat(rates(4_000_000, 20_000_000, 5_000_000, 200_000)),
        ClaudeModel::Sonnet55 => ModelPrice::flat(rates(2_000_000, 10_000_000, 2_500_000, 100_000)),
        ClaudeModel::Haiku55 => ModelPrice {
            rates: rates(100_000, 500_000, 125_000, 10_000),
            long_prompt: Some(LongPrompt {
                above_tokens: 100_000,
                rates: rates(500_000, 2_500_000, 625_000, 50_000),
            }),
        },
        ClaudeModel::Fable52 => ModelPrice::flat(rates(8_000_000, 40_000_000, 10_000_000, 200_000)),
        ClaudeModel::Discovered(_) => return None,
    })
}

/// Whether `model` names a model of the Claude API: its identifier starts
/// with `claude-`, as every one of them does. A local model is named after
/// the Ollama model it runs, such as `llama3.3`.
#[must_use]
pub fn is_claude_model(model: &str) -> bool {
    model.starts_with("claude-")
}

/// How the cost of a call was obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CostBasis {
    /// The rates of the model in the table.
    Table,
    /// A model the table does not list and that is not a model of the Claude
    /// API: a local model, which costs nothing.
    Local,
    /// A Claude model the table does not list: the highest rate of each kind
    /// in the table ([`PriceTable::fallback_rates`]). An upper bound of what
    /// the known models cost, never zero, and to be corrected in
    /// [`LLM_PRICES`].
    Fallback,
}

impl CostBasis {
    /// The name logs give it: `table`, `local` or `fallback`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Local => "local",
            Self::Fallback => "fallback",
        }
    }
}

impl fmt::Display for CostBasis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The estimated cost of one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cost {
    /// In micro-dollars, rounded up.
    pub micro_usd: u64,
    /// How it was obtained.
    pub basis: CostBasis,
}

/// The price of every model the agents know, by model identifier.
///
/// [`PriceTable::built_in`] holds the four Claude models of the roadmap;
/// [`PriceTable::from_env`] corrects it from [`LLM_PRICES`], so that a price
/// can change without a release. [`PriceTable::cost`] says what a model the
/// table does not list costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceTable {
    models: BTreeMap<String, ModelPrice>,
}

impl Default for PriceTable {
    /// The built-in prices.
    fn default() -> Self {
        Self::built_in()
    }
}

impl PriceTable {
    /// The published prices of the four Claude models of the roadmap; the
    /// table of `built_in_price` in the source gives them in dollars.
    #[must_use]
    pub fn built_in() -> Self {
        let models = ClaudeModel::ALL
            .into_iter()
            .filter_map(|model| Some((model.id().to_owned(), built_in_price(model)?)))
            .collect();
        Self { models }
    }

    /// The built-in prices, corrected by [`LLM_PRICES`] when it is set.
    ///
    /// The variable holds a JSON object with one entry per model to correct
    /// or add, in US dollars per million tokens (a number, or a string such
    /// as `"0.125"`), at most six decimal places:
    ///
    /// ```json
    /// {
    ///   "claude-opus-5-5": { "input": 4, "output": 20, "cache_write": 5, "cache_read": 0.20 },
    ///   "claude-haiku-5-5": {
    ///     "input": 0.10, "output": 0.50, "cache_write": 0.125, "cache_read": 0.01,
    ///     "long_prompt": {
    ///       "above_tokens": 100000,
    ///       "input": 0.50, "output": 2.50, "cache_write": 0.625, "cache_read": 0.05
    ///     }
    ///   }
    /// }
    /// ```
    ///
    /// An entry replaces the whole price of its model: the four rates are
    /// required, and a model whose entry has no `long_prompt` has one card.
    /// The models it does not name keep their built-in price. Unset or blank,
    /// the built-in prices are used as they are.
    ///
    /// # Errors
    ///
    /// When the variable is set to something that is not such a table: a
    /// price that is negative, not a decimal number or more precise than a
    /// micro-dollar, an unknown or missing field, a model named twice or
    /// with a blank name. The process should refuse to start: a price it
    /// cannot read must not silently become the built-in one.
    pub fn from_env() -> Result<Self, PriceTableError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// [`PriceTable::from_env`] with the variable looked up by `lookup`.
    ///
    /// # Errors
    ///
    /// See [`PriceTable::from_env`].
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, PriceTableError> {
        let mut table = Self::built_in();
        let Some(overrides) = lookup(LLM_PRICES).filter(|value| !value.trim().is_empty()) else {
            return Ok(table);
        };
        let corrected = table.apply_overrides(&overrides)?;
        tracing::info!(
            models = ?corrected,
            built_in_as_of = BUILT_IN_PRICES_AS_OF,
            "prices of {} model(s) set by {LLM_PRICES}",
            corrected.len()
        );
        Ok(table)
    }

    /// Sets the prices written in `json`, in the format of
    /// [`PriceTable::from_env`]. Returns the models it set, in order.
    ///
    /// Nothing changes when an entry is invalid.
    ///
    /// # Errors
    ///
    /// See [`PriceTable::from_env`].
    pub fn apply_overrides(&mut self, json: &str) -> Result<Vec<String>, PriceTableError> {
        let Overrides(entries) = serde_json::from_str(json).map_err(PriceTableError::Json)?;
        for (model, _) in &entries {
            if model.trim().is_empty() || model.trim() != model {
                return Err(PriceTableError::BadModel(model.clone()));
            }
        }

        let mut set = Vec::with_capacity(entries.len());
        for (model, entry) in entries {
            self.models.insert(model.clone(), entry.into_price());
            set.push(model);
        }
        Ok(set)
    }

    /// Sets the price of `model`.
    pub fn set(&mut self, model: impl Into<String>, price: ModelPrice) {
        self.models.insert(model.into(), price);
    }

    /// The price of `model`, if the table lists it. The identifier must
    /// match exactly.
    #[must_use]
    pub fn get(&self, model: &str) -> Option<&ModelPrice> {
        self.models.get(model)
    }

    /// Every model of the table and its price, by identifier.
    pub fn models(&self) -> impl Iterator<Item = (&str, &ModelPrice)> {
        self.models
            .iter()
            .map(|(model, price)| (model.as_str(), price))
    }

    /// The rates of a Claude model the table does not list: the highest
    /// rate of each kind among every card of the table. With the built-in
    /// prices, those of `claude-fable-5-2`.
    #[must_use]
    pub fn fallback_rates(&self) -> Rates {
        self.models
            .values()
            .flat_map(|price| {
                iter::once(price.rates).chain(price.long_prompt.map(|long| long.rates))
            })
            .fold(Rates::FREE, Rates::highest)
    }

    /// The cost of one call of `model` with these counts.
    ///
    /// | `model` | Cost | Basis |
    /// | --- | --- | --- |
    /// | listed in the table | its rates | [`CostBasis::Table`] |
    /// | not listed, a Claude model ([`is_claude_model`]) | [`PriceTable::fallback_rates`] | [`CostBasis::Fallback`] |
    /// | not listed, any other name | zero | [`CostBasis::Local`] |
    #[must_use]
    pub fn cost(&self, model: &str, tokens: &TokenUsage) -> Cost {
        if let Some(price) = self.models.get(model) {
            return Cost {
                micro_usd: price.cost_micro_usd(tokens),
                basis: CostBasis::Table,
            };
        }
        if is_claude_model(model) {
            Cost {
                micro_usd: micro_usd_rounded_up(self.fallback_rates().pico_usd(tokens)),
                basis: CostBasis::Fallback,
            }
        } else {
            Cost {
                micro_usd: 0,
                basis: CostBasis::Local,
            }
        }
    }
}

/// Why [`LLM_PRICES`] could not be read.
#[derive(Debug, thiserror::Error)]
pub enum PriceTableError {
    /// Not a table of prices: malformed JSON, a missing or unknown field, a
    /// price that cannot be read, a model named twice.
    #[error("{LLM_PRICES} is not a valid price table")]
    Json(#[source] serde_json::Error),

    /// A model identifier that is empty or surrounded by spaces.
    #[error("{LLM_PRICES} has an entry for `{0}`, which is not a model identifier")]
    BadModel(String),
}

/// The entries of [`LLM_PRICES`], in order. A model named twice is an
/// error rather than one entry silently replacing the other.
struct Overrides(Vec<(String, Entry)>);

impl<'de> Deserialize<'de> for Overrides {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OverridesVisitor;

        impl<'de> Visitor<'de> for OverridesVisitor {
            type Value = Overrides;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object with the price of each model")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Overrides, A::Error> {
                let mut entries: Vec<(String, Entry)> = Vec::new();
                while let Some((model, entry)) = map.next_entry::<String, Entry>()? {
                    if entries.iter().any(|(seen, _)| *seen == model) {
                        return Err(de::Error::custom(format!("`{model}` is listed twice")));
                    }
                    entries.push((model, entry));
                }
                Ok(Overrides(entries))
            }
        }

        deserializer.deserialize_map(OverridesVisitor)
    }
}

/// The price of one model, as [`LLM_PRICES`] writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    input: Usd,
    output: Usd,
    cache_write: Usd,
    cache_read: Usd,
    #[serde(default)]
    long_prompt: Option<LongEntry>,
}

/// The second card of a model priced by the length of the prompt.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LongEntry {
    above_tokens: u64,
    input: Usd,
    output: Usd,
    cache_write: Usd,
    cache_read: Usd,
}

impl Entry {
    fn into_price(self) -> ModelPrice {
        ModelPrice {
            rates: Rates {
                input: self.input.0,
                output: self.output.0,
                cache_write: self.cache_write.0,
                cache_read: self.cache_read.0,
            },
            long_prompt: self.long_prompt.map(|long| LongPrompt {
                above_tokens: long.above_tokens,
                rates: Rates {
                    input: long.input.0,
                    output: long.output.0,
                    cache_write: long.cache_write.0,
                    cache_read: long.cache_read.0,
                },
            }),
        }
    }
}

/// A price in US dollars per million tokens, written as a JSON number or a
/// string.
///
/// A number is read through its shortest decimal form, which is the number
/// as written for any price of up to 15 significant digits, then parsed as
/// a decimal like a string: it is never multiplied as a floating-point
/// value.
struct Usd(Price);

impl<'de> Deserialize<'de> for Usd {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UsdVisitor;

        impl UsdVisitor {
            fn parse<E: de::Error>(text: &str) -> Result<Usd, E> {
                text.parse::<Price>().map(Usd).map_err(E::custom)
            }
        }

        impl Visitor<'_> for UsdVisitor {
            type Value = Usd;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(
                    "US dollars per million tokens, as a number or a string such as \"0.125\"",
                )
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Usd, E> {
                Self::parse(&value.to_string())
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Usd, E> {
                Self::parse(&value.to_string())
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Usd, E> {
                Self::parse(&value.to_string())
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Usd, E> {
                Self::parse(value)
            }
        }

        deserializer.deserialize_any(UsdVisitor)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tokens(input: u64, output: u64, cache_write: u64, cache_read: u64) -> TokenUsage {
        TokenUsage {
            input_tokens: input,
            output_tokens: output,
            cache_creation_input_tokens: cache_write,
            cache_read_input_tokens: cache_read,
        }
    }

    /// Dollars per million tokens, written as the pricing page writes them.
    fn usd(text: &str) -> Price {
        text.parse().unwrap()
    }

    fn card(input: &str, output: &str, cache_write: &str, cache_read: &str) -> Rates {
        Rates {
            input: usd(input),
            output: usd(output),
            cache_write: usd(cache_write),
            cache_read: usd(cache_read),
        }
    }

    fn lookup(value: Option<&str>) -> impl Fn(&str) -> Option<String> + '_ {
        move |name| {
            assert_eq!(name, LLM_PRICES);
            value.map(str::to_owned)
        }
    }

    #[test]
    fn the_built_in_prices_are_those_of_the_pricing_page() {
        let table = PriceTable::built_in();

        let expected = [
            (
                "claude-opus-5-5",
                ModelPrice::flat(card("4", "20", "5", "0.20")),
            ),
            (
                "claude-sonnet-5-5",
                ModelPrice::flat(card("2", "10", "2.50", "0.10")),
            ),
            (
                "claude-haiku-5-5",
                ModelPrice {
                    rates: card("0.10", "0.50", "0.125", "0.01"),
                    long_prompt: Some(LongPrompt {
                        above_tokens: 100_000,
                        rates: card("0.50", "2.50", "0.625", "0.05"),
                    }),
                },
            ),
            (
                "claude-fable-5-2",
                ModelPrice::flat(card("8", "40", "10", "0.20")),
            ),
        ];

        assert_eq!(table.models().count(), expected.len());
        for (model, price) in expected {
            assert_eq!(table.get(model), Some(&price), "{model}");
        }
    }

    #[test]
    fn every_model_a_side_can_be_played_with_has_a_price() {
        let table = PriceTable::built_in();

        for model in ClaudeModel::ALL {
            assert!(table.get(model.id()).is_some(), "{model} has no price");
            assert!(is_claude_model(model.id()), "{model}");
        }
        assert_eq!(PriceTable::default(), table);
    }

    #[test]
    fn five_minute_cache_writes_cost_a_quarter_more_than_input() {
        let table = PriceTable::built_in();

        for (model, price) in table.models() {
            let cards = iter::once(price.rates).chain(price.long_prompt.map(|long| long.rates));
            for rates in cards {
                let input = rates.input.micro_usd_per_mtok();
                assert_eq!(
                    rates.cache_write.micro_usd_per_mtok() * 4,
                    input * 5,
                    "{model}"
                );
            }
        }
    }

    #[test]
    fn each_model_prices_each_kind_of_token() {
        let table = PriceTable::built_in();
        let million = 1_000_000;

        // In micro-dollars: input, output, cache write, cache read, for one
        // million tokens of each kind.
        let expected = [
            (
                "claude-opus-5-5",
                [4_000_000, 20_000_000, 5_000_000, 200_000],
            ),
            (
                "claude-sonnet-5-5",
                [2_000_000, 10_000_000, 2_500_000, 100_000],
            ),
            (
                "claude-fable-5-2",
                [8_000_000, 40_000_000, 10_000_000, 200_000],
            ),
        ];
        for (model, [input, output, cache_write, cache_read]) in expected {
            let cost = |counts| table.cost(model, &counts);
            assert_eq!(cost(tokens(million, 0, 0, 0)).micro_usd, input, "{model}");
            assert_eq!(cost(tokens(0, million, 0, 0)).micro_usd, output, "{model}");
            assert_eq!(
                cost(tokens(0, 0, million, 0)).micro_usd,
                cache_write,
                "{model}"
            );
            assert_eq!(
                cost(tokens(0, 0, 0, million)).micro_usd,
                cache_read,
                "{model}"
            );
            assert_eq!(cost(tokens(1, 1, 1, 1)).basis, CostBasis::Table);
        }

        // Haiku 5.5 with prompts of up to 100,000 tokens: the first card.
        let haiku = |counts| table.cost("claude-haiku-5-5", &counts).micro_usd;
        assert_eq!(haiku(tokens(50_000, 0, 0, 0)), 5_000);
        assert_eq!(haiku(tokens(0, million, 0, 0)), 500_000);
        assert_eq!(haiku(tokens(0, 0, 50_000, 0)), 6_250);
        assert_eq!(haiku(tokens(0, 0, 0, 50_000)), 500);
        // Over it, the second card for everything, the output included.
        assert_eq!(haiku(tokens(100_001, million, 0, 0)), 50_001 + 2_500_000);
        assert_eq!(haiku(tokens(1, 0, 60_000, 40_000)), 1 + 37_500 + 2_000);
    }

    #[test]
    fn the_example_record_of_the_contract_is_priced_as_published() {
        // `common::LlmUsage` documents a call of `claude-opus-5-5` with these
        // counts and a cost of 17,640 micro-dollars.
        let cost = PriceTable::built_in().cost("claude-opus-5-5", &tokens(3120, 240, 0, 1800));

        assert_eq!(
            cost,
            Cost {
                micro_usd: 3120 * 4 + 240 * 20 + 1800 / 5,
                basis: CostBasis::Table
            }
        );
        assert_eq!(cost.micro_usd, 17_640);
    }

    #[test]
    fn a_local_model_costs_nothing() {
        let table = PriceTable::built_in();

        for model in ["llama3.3", "qwen3:8b", "ollama"] {
            assert_eq!(
                table.cost(model, &tokens(10_000, 2_000, 0, 500)),
                Cost {
                    micro_usd: 0,
                    basis: CostBasis::Local
                },
                "{model}"
            );
            assert!(!is_claude_model(model));
        }
    }

    #[test]
    fn a_claude_model_without_a_price_gets_the_highest_rates_of_the_table() {
        let table = PriceTable::built_in();
        assert_eq!(table.fallback_rates(), card("8", "40", "10", "0.20"));

        let renamed = table.cost("claude-opus-5-6", &tokens(1_000, 100, 0, 0));
        assert_eq!(
            renamed,
            Cost {
                micro_usd: 8_000 + 4_000,
                basis: CostBasis::Fallback
            }
        );
        // A dated or otherwise altered identifier is not the listed model.
        assert_eq!(
            table
                .cost("claude-haiku-5-5-20261001", &tokens(1, 0, 0, 0))
                .basis,
            CostBasis::Fallback
        );
    }

    #[test]
    fn the_fallback_follows_the_table_it_belongs_to() {
        let mut table = PriceTable::built_in();
        table.set(
            "claude-future-9",
            ModelPrice::flat(card("15", "75", "18.75", "1.50")),
        );

        assert_eq!(table.fallback_rates(), card("15", "75", "18.75", "1.50"));
        assert_eq!(
            table.cost("claude-future-9", &tokens(1, 0, 0, 0)).basis,
            CostBasis::Table
        );
    }

    #[test]
    fn an_unset_or_blank_variable_keeps_the_built_in_prices() {
        for value in [None, Some(""), Some("  \n")] {
            assert_eq!(
                PriceTable::from_lookup(lookup(value)).unwrap(),
                PriceTable::built_in()
            );
        }
    }

    #[test]
    fn the_variable_replaces_the_entries_it_names_and_adds_new_models() {
        let overrides = json!({
            "claude-opus-5-5": { "input": 3, "output": "15", "cache_write": 3.75, "cache_read": "0.30" },
            "claude-haiku-5-5": { "input": 0.2, "output": 1, "cache_write": 0.25, "cache_read": 0.02 },
            "llama3.3": { "input": 0, "output": 0, "cache_write": 0, "cache_read": 0 },
            "claude-sonnet-5-5": {
                "input": 2, "output": 10, "cache_write": 2.5, "cache_read": 0.1,
                "long_prompt": {
                    "above_tokens": 200000,
                    "input": 4, "output": 20, "cache_write": 5, "cache_read": 0.2
                }
            }
        })
        .to_string();

        let table = PriceTable::from_lookup(lookup(Some(&overrides))).unwrap();

        assert_eq!(
            table.get("claude-opus-5-5"),
            Some(&ModelPrice::flat(card("3", "15", "3.75", "0.30")))
        );
        // The entry is the whole price: no second card unless it says so.
        assert_eq!(
            table.get("claude-haiku-5-5"),
            Some(&ModelPrice::flat(card("0.2", "1", "0.25", "0.02")))
        );
        assert_eq!(
            table.get("claude-sonnet-5-5"),
            Some(&ModelPrice {
                rates: card("2", "10", "2.5", "0.1"),
                long_prompt: Some(LongPrompt {
                    above_tokens: 200_000,
                    rates: card("4", "20", "5", "0.2"),
                }),
            })
        );
        assert_eq!(
            table.cost("llama3.3", &tokens(1_000, 1_000, 0, 0)),
            Cost {
                micro_usd: 0,
                basis: CostBasis::Table
            }
        );
        // Models it does not name keep their built-in price.
        assert_eq!(
            table.get("claude-fable-5-2"),
            PriceTable::built_in().get("claude-fable-5-2")
        );
        assert_eq!(table.models().count(), 5);
    }

    #[test]
    fn json_numbers_are_read_as_the_decimals_they_are_written_as() {
        let mut table = PriceTable::built_in();
        let set = table
            .apply_overrides(
                r#"{"claude-x": {"input": 0.1, "output": 2.675, "cache_write": 1e-6, "cache_read": 0.000003}}"#,
            )
            .unwrap();

        assert_eq!(set, ["claude-x"]);
        assert_eq!(
            table.get("claude-x").map(|price| price.rates),
            Some(Rates {
                input: Price::from_micro_usd_per_mtok(100_000),
                output: Price::from_micro_usd_per_mtok(2_675_000),
                cache_write: Price::from_micro_usd_per_mtok(1),
                cache_read: Price::from_micro_usd_per_mtok(3),
            })
        );
    }

    #[test]
    fn an_invalid_variable_is_an_error_and_changes_nothing() {
        let entry = |field: &str, value: &str| {
            let mut fields = vec![
                ("input", "4".to_owned()),
                ("output", "20".to_owned()),
                ("cache_write", "5".to_owned()),
                ("cache_read", "0.2".to_owned()),
            ];
            fields.retain(|(name, _)| *name != field);
            if !value.is_empty() {
                fields.push((field, value.to_owned()));
            }
            let body: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("\"{name}\": {value}"))
                .collect();
            format!("{{\"claude-opus-5-5\": {{{}}}}}", body.join(", "))
        };

        let invalid = [
            "not json".to_owned(),
            "[]".to_owned(),
            r#"{"claude-opus-5-5": 4}"#.to_owned(),
            entry("input", "-4"),
            entry("input", "\"-4\""),
            entry("input", "\"4 dollars\""),
            entry("input", "0.0000001"),
            entry("input", "\"0.0000001\""),
            entry("input", "true"),
            entry("input", "null"),
            entry("cache_read", ""),
            entry("ouptut", "20"),
            r#"{"llama3.3": {"input": 0, "output": 0, "cache_write": 0, "cache_read": 0},
                "llama3.3": {"input": 1, "output": 1, "cache_write": 1, "cache_read": 1}}"#
                .to_owned(),
            r#"{"claude-haiku-5-5": {"input": 1, "output": 1, "cache_write": 1, "cache_read": 1,
                "long_prompt": {"input": 1, "output": 1, "cache_write": 1, "cache_read": 1}}}"#
                .to_owned(),
        ];

        for overrides in invalid {
            let mut table = PriceTable::built_in();
            let error = table.apply_overrides(&overrides).unwrap_err();
            assert!(
                matches!(error, PriceTableError::Json(_)),
                "{overrides}: {error:?}"
            );
            assert_eq!(table, PriceTable::built_in(), "{overrides}");
            assert!(PriceTable::from_lookup(lookup(Some(&overrides))).is_err());
        }

        for model in ["", " claude-opus-5-5", "llama3.3 "] {
            let overrides = json!({
                model: { "input": 1, "output": 1, "cache_write": 1, "cache_read": 1 },
                "claude-opus-5-5": { "input": 1, "output": 1, "cache_write": 1, "cache_read": 1 }
            })
            .to_string();
            let mut table = PriceTable::built_in();
            let error = table.apply_overrides(&overrides).unwrap_err();
            assert!(
                matches!(&error, PriceTableError::BadModel(bad) if bad == model),
                "{error:?}"
            );
            assert_eq!(table, PriceTable::built_in(), "{model:?}");
        }
    }

    #[test]
    fn errors_name_the_variable_and_the_problem() {
        let error = PriceTable::from_lookup(lookup(Some(
            r#"{"claude-opus-5-5": {"input": 0.0000001, "output": 1, "cache_write": 1, "cache_read": 1}}"#,
        )))
        .unwrap_err();

        assert_eq!(error.to_string(), "LLM_PRICES is not a valid price table");
        let cause = std::error::Error::source(&error).map(ToString::to_string);
        assert!(
            cause
                .as_deref()
                .is_some_and(|cause| cause.contains("more than 6 decimal places")),
            "{cause:?}"
        );

        assert_eq!(
            PriceTableError::BadModel(String::new()).to_string(),
            "LLM_PRICES has an entry for ``, which is not a model identifier"
        );
    }

    #[test]
    fn cost_bases_have_stable_names() {
        assert_eq!(CostBasis::Table.to_string(), "table");
        assert_eq!(CostBasis::Local.to_string(), "local");
        assert_eq!(CostBasis::Fallback.to_string(), "fallback");
    }

    #[test]
    fn the_documented_examples_restate_the_built_in_prices() {
        // The example of `PriceTable::from_env`, and the one of `.env.example`.
        let documented = r#"{
          "claude-opus-5-5": { "input": 4, "output": 20, "cache_write": 5, "cache_read": 0.20 },
          "claude-haiku-5-5": {
            "input": 0.10, "output": 0.50, "cache_write": 0.125, "cache_read": 0.01,
            "long_prompt": {
              "above_tokens": 100000,
              "input": 0.50, "output": 2.50, "cache_write": 0.625, "cache_read": 0.05
            }
          }
        }"#;
        let env_example =
            r#"{"claude-opus-5-5":{"input":4,"output":20,"cache_write":5,"cache_read":0.20}}"#;

        for example in [documented, env_example] {
            let table = PriceTable::from_lookup(lookup(Some(example))).unwrap();
            assert_eq!(table, PriceTable::built_in(), "{example}");
        }
    }
}
