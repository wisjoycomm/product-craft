//! The cost meter: USD per million tokens by model, overridable in settings.

use crate::config::Price;
use crate::model::Usage;
use std::collections::BTreeMap;

const fn p(input: f64, output: f64, cache_read: f64) -> Price {
    Price { input_per_mtok: input, output_per_mtok: output, cache_read_per_mtok: Some(cache_read), cache_write_per_mtok: None }
}

/// The longest prompt, in tokens, that Claude Haiku 5.5 takes at its lower price.
const HAIKU_SHORT_PROMPT: u64 = 100_000;

/// Built-in list prices (USD per million tokens) for a request whose prompt, cached parts
/// included, is `prompt_tokens` long. Claude's are the first-party API rates in
/// <https://platform.claude.com/docs/en/about-claude/pricing>, checked 2026-12-23.
pub fn builtin(model: &str, prompt_tokens: u64) -> Option<Price> {
    let m = model.rsplit('/').next().unwrap_or(model);
    if let Some(claude) = m.strip_prefix("claude-") {
        // OpenRouter writes `opus-5.6`, and an older model's id ends in its date.
        let name = claude.replace('.', "-");
        let name = name.rsplit_once('-').filter(|(_, date)| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit())).map_or(name.as_str(), |(n, _)| n);
        return Some(match name {
            "fable-5-2" | "mythos-5-2" => p(8.0, 40.0, 0.20),
            "fable-5-1" | "mythos-5-1" => p(10.0, 50.0, 0.25),
            "fable-5" | "mythos-5" => p(10.0, 50.0, 1.0),
            "opus-5-6" | "opus-5-5" => p(4.0, 20.0, 0.20),
            "opus-5" | "opus-4-8" | "opus-4-7" | "opus-4-6" | "opus-4-5" => p(5.0, 25.0, 0.50),
            "sonnet-5-6" | "sonnet-5-5" => p(2.0, 10.0, 0.10),
            "sonnet-5" => p(2.0, 10.0, 0.20),
            "sonnet-4-6" => p(3.0, 15.0, 0.30),
            // The higher price is for the whole request, not only what is past the threshold.
            "haiku-5-5" if prompt_tokens > HAIKU_SHORT_PROMPT => p(0.50, 2.50, 0.05),
            "haiku-5-5" => p(0.10, 0.50, 0.01),
            "haiku-4-5" => p(1.0, 5.0, 0.10),
            _ => return None,
        });
    }
    // OpenRouter's list price (checked 2026-11-03).
    (m == "kimi-k3.1-pro").then(|| p(2.0, 10.0, 0.20))
}

/// Cost of one request's usage, or `None` when the price is unknown. Local models cost nothing.
pub fn cost(model: &str, usage: &Usage, overrides: &BTreeMap<String, Price>, local: bool) -> Option<f64> {
    if local {
        return Some(0.0);
    }
    let prompt = usage.input_tokens.saturating_add(usage.cache_read_tokens).saturating_add(usage.cache_write_tokens);
    let price = overrides.get(model).copied().or_else(|| builtin(model, prompt))?;
    let per = |tokens: u64, rate: f64| tokens as f64 * rate / 1_000_000.0;
    let read = price.cache_read_per_mtok.unwrap_or(price.input_per_mtok * 0.1);
    let write = price.cache_write_per_mtok.unwrap_or(price.input_per_mtok * 1.25);
    Some(
        per(usage.input_tokens, price.input_per_mtok)
            + per(usage.output_tokens, price.output_per_mtok)
            + per(usage.cache_read_tokens, read)
            + per(usage.cache_write_tokens, write),
    )
}

/// Running totals for a conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meter {
    pub usage: Usage,
    pub cost_usd: f64,
    /// False once any turn had an unknown price.
    pub cost_known: bool,
    turns: u64,
}

impl Meter {
    pub fn add(&mut self, usage: Usage, cost: Option<f64>) {
        if self.turns == 0 {
            self.cost_known = true;
        }
        self.turns += 1;
        self.usage.add(usage);
        match cost {
            Some(c) => self.cost_usd += c,
            None => self.cost_known = false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn price_math() {
        let u = Usage { input_tokens: 1_000_000, output_tokens: 100_000, cache_read_tokens: 1_000_000, cache_write_tokens: 0 };
        let c = cost("claude-opus-5-5", &u, &BTreeMap::new(), false).unwrap();
        assert!((c - (4.0 + 2.0 + 0.2)).abs() < 1e-9, "{c}");
        assert_eq!(cost("anthropic/claude-sonnet-5-5", &Usage { output_tokens: 1_000_000, ..Default::default() }, &BTreeMap::new(), false), Some(10.0));
        assert_eq!(cost("mystery", &u, &BTreeMap::new(), false), None);
        assert_eq!(cost("claude-opus-9", &u, &BTreeMap::new(), false), None, "a model we have no price for is never guessed");
        // The names a service or an older model's id gives the same model.
        for (name, same) in [("anthropic/claude-opus-5.6", "claude-opus-5-6"), ("claude-haiku-4-5-20251001", "claude-haiku-4-5")] {
            let priced = cost(name, &u, &BTreeMap::new(), false);
            assert!(priced.is_some() && priced == cost(same, &u, &BTreeMap::new(), false), "{name}: {priced:?}");
        }
        // A long prompt puts Haiku 5.5's whole request, cached parts included, at its higher price.
        let haiku = |cached: u64| {
            let u = Usage { input_tokens: 1_000, output_tokens: 1_000, cache_read_tokens: cached, cache_write_tokens: 0 };
            cost("claude-haiku-5-5", &u, &BTreeMap::new(), false).unwrap()
        };
        assert!(haiku(200_000) > 4.0 * haiku(90_000), "{} {}", haiku(200_000), haiku(90_000));
        // Kimi K3.1 Pro through OpenRouter is priced by its model id.
        let k = cost("moonshotai/kimi-k3.1-pro", &Usage { input_tokens: 1_000_000, output_tokens: 1_000_000, ..Default::default() }, &BTreeMap::new(), false)
            .unwrap();
        assert!((k - (2.0 + 10.0)).abs() < 1e-9, "{k}");
        assert_eq!(cost("mystery", &u, &BTreeMap::new(), true), Some(0.0));
        let mut o = BTreeMap::new();
        o.insert("mystery".into(), Price { input_per_mtok: 1.0, output_per_mtok: 1.0, cache_read_per_mtok: None, cache_write_per_mtok: None });
        let w = Usage { cache_write_tokens: 1_000_000, ..Default::default() };
        assert_eq!(cost("mystery", &w, &o, false), Some(1.25));
        let mut m = Meter::default();
        m.add(u, Some(1.0));
        m.add(u, None);
        assert!(!m.cost_known);
        assert_eq!(m.usage.input_tokens, 2_000_000);
    }
}
