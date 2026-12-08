//! Prices of tokens and the cost of one call, in integers.

use std::fmt;
use std::str::FromStr;

use crate::llm::TokenUsage;

/// Micro-dollars in one dollar.
const MICRO_PER_USD: u64 = 1_000_000;

/// Decimal places of a price written in dollars: one micro-dollar.
const DECIMALS: usize = 6;

/// Pico-dollars in one micro-dollar.
const PICO_PER_MICRO: u128 = 1_000_000;

/// A price of tokens, in micro-dollars per million tokens.
///
/// `4_000_000` is $4 per million tokens. The same integer is the price of
/// one token in pico-dollars (10⁻¹² dollar), so the cost of any number of
/// tokens is an exact integer: a price down to one micro-dollar per million
/// tokens is held without rounding, and nothing is rounded before the cost
/// of a whole call is known ([`micro_usd_rounded_up`]).
///
/// Parsed from dollars per million tokens written as a decimal number
/// (`"4"`, `"0.125"`), and displayed the same way (`$0.125/MTok`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Price(u64);

impl Price {
    /// Nothing per token.
    pub const FREE: Self = Self(0);

    /// The price of `micro_usd` micro-dollars per million tokens.
    #[must_use]
    pub const fn from_micro_usd_per_mtok(micro_usd: u64) -> Self {
        Self(micro_usd)
    }

    /// The price in micro-dollars per million tokens, which is also the
    /// price of one token in pico-dollars.
    #[must_use]
    pub const fn micro_usd_per_mtok(self) -> u64 {
        self.0
    }

    /// What `tokens` tokens cost at this price, in pico-dollars. Exact: the
    /// product of two `u64` always fits in a `u128`.
    #[must_use]
    pub fn pico_usd(self, tokens: u64) -> u128 {
        u128::from(tokens) * u128::from(self.0)
    }
}

/// Why a text is not a price.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PriceError {
    /// Not a decimal number.
    #[error(
        "`{0}` is not a price: write US dollars per million tokens as a decimal number, \
         such as 4 or 0.125"
    )]
    Invalid(String),
    /// A price below zero.
    #[error("`{0}` is negative: a price cannot be")]
    Negative(String),
    /// More decimal places than a micro-dollar.
    #[error("`{0}` has more than 6 decimal places: prices are kept to the micro-dollar per million tokens")]
    TooPrecise(String),
    /// More than a `u64` of micro-dollars.
    #[error("`{0}` is too large to be a price")]
    TooLarge(String),
}

impl FromStr for Price {
    type Err = PriceError;

    /// Reads US dollars per million tokens written as a decimal number:
    /// `4`, `2.50`, `0.125`. Digits only, with an optional decimal point
    /// followed by at most six significant decimal places; no sign, no
    /// exponent. Surrounding whitespace is ignored.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let trimmed = text.trim();
        if trimmed.starts_with('-') {
            return Err(PriceError::Negative(text.to_owned()));
        }
        let (whole, fraction) = trimmed.split_once('.').unwrap_or((trimmed, "0"));
        let digits =
            |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        if !digits(whole) || !digits(fraction) {
            return Err(PriceError::Invalid(text.to_owned()));
        }

        let fraction = fraction.trim_end_matches('0');
        if fraction.len() > DECIMALS {
            return Err(PriceError::TooPrecise(text.to_owned()));
        }
        let too_large = || PriceError::TooLarge(text.to_owned());
        let whole: u64 = whole.parse().map_err(|_| too_large())?;
        // At most six digits once padded: always a valid `u64`.
        let fraction: u64 = format!("{fraction:0<DECIMALS$}")
            .parse()
            .map_err(|_| PriceError::Invalid(text.to_owned()))?;

        whole
            .checked_mul(MICRO_PER_USD)
            .and_then(|micro| micro.checked_add(fraction))
            .map(Self)
            .ok_or_else(too_large)
    }
}

impl fmt::Display for Price {
    /// Dollars per million tokens, as the pricing page writes them:
    /// `$4/MTok`, `$0.125/MTok`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whole = self.0 / MICRO_PER_USD;
        let fraction = self.0 % MICRO_PER_USD;
        if fraction == 0 {
            write!(f, "${whole}/MTok")
        } else {
            let fraction = format!("{fraction:0>DECIMALS$}");
            write!(f, "${whole}.{}/MTok", fraction.trim_end_matches('0'))
        }
    }
}

/// What each kind of token of one call costs.
///
/// The four kinds are the four counts of a usage record, which do not
/// overlap: `input` applies to the input tokens that were neither written to
/// nor read from the prompt cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rates {
    /// Input tokens neither written to nor read from the prompt cache.
    pub input: Price,
    /// Output tokens, thinking included.
    pub output: Price,
    /// Input tokens written to the prompt cache, at the price of the
    /// five-minute cache duration: the agents never ask for another one.
    pub cache_write: Price,
    /// Input tokens read from the prompt cache.
    pub cache_read: Price,
}

impl Rates {
    /// The rates of a model that costs nothing.
    pub const FREE: Self = Self {
        input: Price::FREE,
        output: Price::FREE,
        cache_write: Price::FREE,
        cache_read: Price::FREE,
    };

    /// The exact cost of these counts, in pico-dollars. Saturates instead of
    /// overflowing, far beyond any real call.
    #[must_use]
    pub fn pico_usd(&self, tokens: &TokenUsage) -> u128 {
        self.input
            .pico_usd(tokens.input_tokens)
            .saturating_add(self.output.pico_usd(tokens.output_tokens))
            .saturating_add(
                self.cache_write
                    .pico_usd(tokens.cache_creation_input_tokens),
            )
            .saturating_add(self.cache_read.pico_usd(tokens.cache_read_input_tokens))
    }

    /// The higher of each rate of `self` and `other`.
    #[must_use]
    pub fn highest(self, other: Self) -> Self {
        Self {
            input: self.input.max(other.input),
            output: self.output.max(other.output),
            cache_write: self.cache_write.max(other.cache_write),
            cache_read: self.cache_read.max(other.cache_read),
        }
    }
}

/// The prices of one model: one rate card, or two when the price of a call
/// depends on the length of its prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModelPrice {
    /// The rates of every call, or, with `long_prompt`, of the calls whose
    /// prompt is not longer than its threshold.
    pub rates: Rates,
    /// The rates of the calls whose prompt is longer than a threshold.
    pub long_prompt: Option<LongPrompt>,
}

/// The second rate card of a model priced by the length of the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LongPrompt {
    /// A call whose prompt ([`prompt_tokens`]) has more tokens than this is
    /// billed at `rates` for every kind of token, its output and its cache
    /// reads included.
    pub above_tokens: u64,
    /// The rates of those calls.
    pub rates: Rates,
}

impl ModelPrice {
    /// One rate card for every call.
    #[must_use]
    pub const fn flat(rates: Rates) -> Self {
        Self {
            rates,
            long_prompt: None,
        }
    }

    /// The rate card a call with these counts is billed on.
    #[must_use]
    pub fn rates_for(&self, tokens: &TokenUsage) -> &Rates {
        match &self.long_prompt {
            Some(long) if prompt_tokens(tokens) > long.above_tokens => &long.rates,
            _ => &self.rates,
        }
    }

    /// The cost of a call with these counts, in micro-dollars, rounded up.
    #[must_use]
    pub fn cost_micro_usd(&self, tokens: &TokenUsage) -> u64 {
        micro_usd_rounded_up(self.rates_for(tokens).pico_usd(tokens))
    }
}

/// The length of the prompt of a call, as a price by prompt length counts
/// it: every input token, cache writes and cache reads included.
#[must_use]
pub fn prompt_tokens(tokens: &TokenUsage) -> u64 {
    tokens
        .input_tokens
        .saturating_add(tokens.cache_creation_input_tokens)
        .saturating_add(tokens.cache_read_input_tokens)
}

/// An exact cost in pico-dollars, converted to micro-dollars and rounded up
/// to the next one; `u64::MAX` when it does not fit.
///
/// Rounding up keeps every estimate at or above the exact price, by less
/// than one micro-dollar per call: less than one cent over 10,000 calls. A
/// call that used any priced token never costs zero.
#[must_use]
pub fn micro_usd_rounded_up(pico_usd: u128) -> u64 {
    u64::try_from(pico_usd.div_ceil(PICO_PER_MICRO)).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn price(text: &str) -> Price {
        text.parse().unwrap()
    }

    fn tokens(input: u64, output: u64, cache_write: u64, cache_read: u64) -> TokenUsage {
        TokenUsage {
            input_tokens: input,
            output_tokens: output,
            cache_creation_input_tokens: cache_write,
            cache_read_input_tokens: cache_read,
        }
    }

    const fn micro(value: u64) -> Price {
        Price::from_micro_usd_per_mtok(value)
    }

    #[test]
    fn prices_are_read_as_dollars_per_million_tokens_without_floating_point() {
        let cases = [
            ("4", 4_000_000),
            ("4.0", 4_000_000),
            ("2.50", 2_500_000),
            ("0.125", 125_000),
            ("0.01", 10_000),
            ("0.000001", 1),
            ("0.1000000", 100_000),
            (" 8 ", 8_000_000),
            ("0", 0),
            ("18446744073709", 18_446_744_073_709_000_000),
        ];

        for (text, expected) in cases {
            assert_eq!(price(text), micro(expected), "{text}");
        }
    }

    #[test]
    fn a_text_that_is_not_an_exact_price_is_refused() {
        let invalid = [
            "", " ", "abc", ".5", "5.", "1e3", "+4", "4,5", "$4", "0x10", "1.2.3",
        ];
        for text in invalid {
            assert_eq!(
                text.parse::<Price>(),
                Err(PriceError::Invalid(text.to_owned())),
                "{text}"
            );
        }

        assert_eq!(
            "-0.5".parse::<Price>(),
            Err(PriceError::Negative("-0.5".to_owned()))
        );
        assert_eq!(
            "0.0000001".parse::<Price>(),
            Err(PriceError::TooPrecise("0.0000001".to_owned()))
        );
        for too_large in ["18446744073710", "99999999999999999999999"] {
            assert_eq!(
                too_large.parse::<Price>(),
                Err(PriceError::TooLarge(too_large.to_owned()))
            );
        }
    }

    #[test]
    fn prices_are_displayed_as_the_pricing_page_writes_them() {
        assert_eq!(micro(4_000_000).to_string(), "$4/MTok");
        assert_eq!(micro(125_000).to_string(), "$0.125/MTok");
        assert_eq!(micro(200_000).to_string(), "$0.2/MTok");
        assert_eq!(micro(1).to_string(), "$0.000001/MTok");
        assert_eq!(Price::FREE.to_string(), "$0/MTok");

        for text in ["4", "0.125", "2.5", "0.000001", "12.345678"] {
            assert_eq!(
                price(text).to_string(),
                format!("${text}/MTok"),
                "{text} round trip"
            );
        }
    }

    #[test]
    fn each_kind_of_token_has_its_own_rate() {
        let rates = Rates {
            input: micro(4_000_000),
            output: micro(20_000_000),
            cache_write: micro(5_000_000),
            cache_read: micro(200_000),
        };
        let million = 1_000_000;

        // A million tokens of one kind cost its price, in micro-dollars.
        let alone = [
            (tokens(million, 0, 0, 0), 4_000_000),
            (tokens(0, million, 0, 0), 20_000_000),
            (tokens(0, 0, million, 0), 5_000_000),
            (tokens(0, 0, 0, million), 200_000),
        ];
        for (counts, expected) in alone {
            let flat = ModelPrice::flat(rates);
            assert_eq!(flat.cost_micro_usd(&counts), expected, "{counts:?}");
        }

        // One pico-dollar per token and per micro-dollar of price.
        assert_eq!(
            rates.pico_usd(&tokens(3120, 240, 0, 1800)),
            3120 * 4_000_000 + 240 * 20_000_000 + 1800 * 200_000
        );
    }

    #[test]
    fn the_cost_of_a_call_is_rounded_up_once_to_the_micro_dollar() {
        let haiku = ModelPrice::flat(Rates {
            input: micro(100_000),
            output: micro(500_000),
            cache_write: micro(125_000),
            cache_read: micro(10_000),
        });

        // Exact amounts are not rounded.
        assert_eq!(haiku.cost_micro_usd(&tokens(10, 0, 0, 0)), 1);
        assert_eq!(haiku.cost_micro_usd(&tokens(0, 2, 0, 0)), 1);
        // A hundredth of a micro-dollar is a micro-dollar: never zero for a
        // call that used tokens.
        assert_eq!(haiku.cost_micro_usd(&tokens(0, 0, 0, 1)), 1);
        // 0.1 + 0.5 + 0.125 + 0.01 = 0.735 micro-dollars, rounded up once,
        // not four times.
        assert_eq!(haiku.cost_micro_usd(&tokens(1, 1, 1, 1)), 1);
        assert_eq!(haiku.cost_micro_usd(&TokenUsage::default()), 0);
    }

    #[test]
    fn rounding_never_lowers_a_cost_and_adds_less_than_a_micro_dollar() {
        let rates = Rates {
            input: micro(100_000),
            output: micro(2_500_000),
            cache_write: micro(625_000),
            cache_read: micro(50_000),
        };
        let price = ModelPrice::flat(rates);

        let mut exact_total: u128 = 0;
        let mut rounded_total: u128 = 0;
        let calls = 10_000;
        for call in 0..calls {
            let counts = tokens(call * 7 + 3, call % 977, call % 13, call * 31 % 1_000_003);
            let exact = rates.pico_usd(&counts);
            let rounded = u128::from(price.cost_micro_usd(&counts)) * PICO_PER_MICRO;
            assert!(
                rounded >= exact && rounded - exact < PICO_PER_MICRO,
                "{counts:?}"
            );
            exact_total += exact;
            rounded_total += rounded;
        }

        // Over 10,000 calls the records add up to less than one cent above
        // the exact cost.
        let one_cent_in_pico = 10_000 * PICO_PER_MICRO;
        assert!(rounded_total - exact_total < one_cent_in_pico);
    }

    #[test]
    fn large_calls_are_exact_and_huge_ones_saturate() {
        let fable = ModelPrice::flat(Rates {
            input: micro(8_000_000),
            output: micro(40_000_000),
            cache_write: micro(10_000_000),
            cache_read: micro(200_000),
        });

        // A full context window and a full output: $8 + $5.12.
        assert_eq!(
            fable.cost_micro_usd(&tokens(1_000_000, 128_000, 0, 0)),
            13_120_000
        );
        // A billion of each kind: $8,000 + $40,000 + $10,000 + $200.
        let billion = 1_000_000_000;
        assert_eq!(
            fable.cost_micro_usd(&tokens(billion, billion, billion, billion)),
            58_200_000_000
        );

        let max = tokens(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
        assert_eq!(fable.cost_micro_usd(&max), u64::MAX);
        assert_eq!(micro_usd_rounded_up(u128::MAX), u64::MAX);
    }

    #[test]
    fn a_long_prompt_moves_every_kind_of_token_to_the_second_card() {
        let short = Rates {
            input: micro(100_000),
            output: micro(500_000),
            cache_write: micro(125_000),
            cache_read: micro(10_000),
        };
        let long = Rates {
            input: micro(500_000),
            output: micro(2_500_000),
            cache_write: micro(625_000),
            cache_read: micro(50_000),
        };
        let price = ModelPrice {
            rates: short,
            long_prompt: Some(LongPrompt {
                above_tokens: 100_000,
                rates: long,
            }),
        };

        // Up to the threshold: the first card.
        let at_threshold = tokens(100_000, 1_000, 0, 0);
        assert_eq!(price.rates_for(&at_threshold), &short);
        assert_eq!(price.cost_micro_usd(&at_threshold), 10_000 + 500);

        // One token more, counted with the cache writes and reads: the second
        // card, output included.
        let above = tokens(40_000, 1_000, 10_000, 50_001);
        assert_eq!(prompt_tokens(&above), 100_001);
        assert_eq!(price.rates_for(&above), &long);
        assert_eq!(
            price.cost_micro_usd(&above),
            20_000 + 2_500 + 6_250 + 2_501 // 2,500.05 for the reads, rounded up with the rest
        );

        // A flat price ignores the length.
        let flat = ModelPrice::flat(short);
        assert_eq!(flat.rates_for(&above), &short);
    }

    #[test]
    fn prompt_tokens_counts_every_input_token_and_saturates() {
        assert_eq!(prompt_tokens(&tokens(1, 1000, 20, 300)), 321);
        assert_eq!(prompt_tokens(&tokens(u64::MAX, 0, 1, 1)), u64::MAX);
    }

    #[test]
    fn highest_takes_each_rate_on_its_own() {
        let a = Rates {
            input: micro(4),
            output: micro(1),
            cache_write: micro(5),
            cache_read: micro(0),
        };
        let b = Rates {
            input: micro(2),
            output: micro(8),
            cache_write: micro(5),
            cache_read: micro(3),
        };

        assert_eq!(
            a.highest(b),
            Rates {
                input: micro(4),
                output: micro(8),
                cache_write: micro(5),
                cache_read: micro(3),
            }
        );
        assert_eq!(Rates::FREE.highest(a), a);
    }
}
