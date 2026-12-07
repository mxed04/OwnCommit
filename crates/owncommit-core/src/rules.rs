use std::path::Path;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::adapters::{self, AdapterSpec, LoadedAdapter};

const GENERIC_BOT_RULE_ID: &str = "generic-bot-identity";

/// Definition of a custom rule loaded from config or adapter data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRuleSpec {
    pub id: String,
    pub tool: String,
    pub display_name: String,
    pub author_pattern: Option<String>,
    pub trailer_pattern: Option<String>,
    pub body_pattern: Option<String>,
}

impl From<&AdapterSpec> for CustomRuleSpec {
    fn from(adapter: &AdapterSpec) -> Self {
        Self {
            id: adapter.id.clone(),
            tool: adapter.tool.clone(),
            display_name: adapter.display_name.clone(),
            author_pattern: adapter.author_pattern.clone(),
            trailer_pattern: adapter.trailer_pattern.clone(),
            body_pattern: adapter.body_pattern.clone(),
        }
    }
}

/// Compiled AI detection rule using Rust's linear-time `regex` engine (ReDoS-safe).
#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub id: String,
    pub tool: String,
    pub display_name: String,
    pub author_regex: Option<Regex>,
    pub trailer_regex: Option<Regex>,
    pub body_regex: Option<Regex>,
}

/// Rule registry combining data-driven adapter rules, generic bot fallback, custom rules, and allowlist.
#[derive(Debug, Clone)]
pub struct RuleSet {
    pub rules: Vec<CompiledRule>,
    pub allowlist: Vec<String>,
}

impl Default for RuleSet {
    fn default() -> Self {
        Self::builtin()
    }
}

impl RuleSet {
    /// Constructs the built-in rules from embedded adapters and default bot allowlist.
    pub fn builtin() -> Self {
        Self::from_adapters(&adapters::builtin_adapters())
            .expect("built-in adapter rules must compile cleanly")
    }

    /// Loads adapters for `cwd` (built-ins + `~/.config/owncommit/adapters` + `<repo_root>/.owncommit/adapters` + `OWNCOMMIT_ADAPTERS_DIR`) and builds a `RuleSet`.
    pub fn load_for_repo(cwd: &Path) -> Result<Self, String> {
        let loaded = adapters::load_adapters_for_repo(cwd)?;
        Self::from_loaded_adapters(&loaded)
    }

    /// Loads adapters for an already-resolved `repo_root` and builds a `RuleSet`.
    pub fn load_with_repo_root(repo_root: Option<&Path>) -> Result<Self, String> {
        let loaded = adapters::load_adapters_with_repo_root(repo_root)?;
        Self::from_loaded_adapters(&loaded)
    }

    /// Builds a `RuleSet` from adapter specifications plus the generic `[bot]` fallback and default allowlist.
    pub fn from_adapters(adapter_specs: &[AdapterSpec]) -> Result<Self, String> {
        let mut rules = Vec::with_capacity(adapter_specs.len() + 1);
        let mut has_generic_bot = false;
        for adapter in adapter_specs {
            if adapter.id == GENERIC_BOT_RULE_ID {
                has_generic_bot = true;
            }
            let spec = CustomRuleSpec::from(adapter);
            rules.push(compile_rule(&spec)?);
        }

        if !has_generic_bot {
            rules.push(compile_rule(&generic_bot_rule_spec())?);
        }

        Ok(Self {
            rules,
            allowlist: default_allowlist(),
        })
    }

    /// Builds a `RuleSet` from loaded adapters plus the generic `[bot]` fallback and default allowlist.
    pub fn from_loaded_adapters(loaded: &[LoadedAdapter]) -> Result<Self, String> {
        let specs: Vec<AdapterSpec> = loaded.iter().map(|entry| entry.spec.clone()).collect();
        Self::from_adapters(&specs)
    }

    /// Appends custom rules and allowlist entries (validated before use), keeping the generic `[bot]` fallback last.
    pub fn extend(
        &mut self,
        extra_rules: &[CustomRuleSpec],
        extra_allowlist: &[String],
    ) -> Result<(), String> {
        let insert_idx = self
            .rules
            .iter()
            .position(|r| r.id == GENERIC_BOT_RULE_ID)
            .unwrap_or(self.rules.len());
        for (offset, spec) in extra_rules.iter().enumerate() {
            let compiled = compile_rule(spec)?;
            self.rules.insert(insert_idx + offset, compiled);
        }
        for item in extra_allowlist {
            let trimmed = item.trim();
            if !trimmed.is_empty()
                && !self
                    .allowlist
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(trimmed))
            {
                self.allowlist.push(trimmed.to_string());
            }
        }
        Ok(())
    }

    /// Returns true if the given identity text is protected by the allowlist.
    pub fn is_allowlisted(&self, ident_or_value: &str) -> bool {
        let lower = ident_or_value.to_ascii_lowercase();
        self.allowlist
            .iter()
            .any(|entry| lower.contains(&entry.to_ascii_lowercase()))
    }

    /// Matches an `Author` or `Committer` string against AI rules (respecting allowlist).
    pub fn match_author(&self, ident: &str) -> Option<&CompiledRule> {
        if self.is_allowlisted(ident) {
            return None;
        }
        self.rules.iter().find(|rule| {
            rule.author_regex
                .as_ref()
                .is_some_and(|re| re.is_match(ident))
        })
    }

    /// Matches a `Co-authored-by:` trailer value against AI rules (respecting allowlist).
    pub fn match_trailer_value(&self, value: &str) -> Option<&CompiledRule> {
        if self.is_allowlisted(value) {
            return None;
        }
        self.rules.iter().find(|rule| {
            rule.trailer_regex
                .as_ref()
                .is_some_and(|re| re.is_match(value))
        })
    }

    /// Matches a body line against R5 text footprint rules.
    pub fn match_body_line(&self, line: &str) -> Option<&CompiledRule> {
        self.rules
            .iter()
            .find(|rule| rule.body_regex.as_ref().is_some_and(|re| re.is_match(line)))
    }
}

/// Returns the default non-AI automation bot allowlist (`FR-06`).
pub fn default_allowlist() -> Vec<String> {
    vec![
        "dependabot[bot]".to_string(),
        "dependabot-preview[bot]".to_string(),
        "dependabot.com".to_string(),
        "renovate[bot]".to_string(),
        "renovateapp.com".to_string(),
        "whitesourcesoftware.com".to_string(),
        "github-actions[bot]".to_string(),
        "pre-commit-ci[bot]".to_string(),
        "codecov[bot]".to_string(),
        "snyk-bot".to_string(),
    ]
}

fn generic_bot_rule_spec() -> CustomRuleSpec {
    CustomRuleSpec {
        id: GENERIC_BOT_RULE_ID.to_string(),
        tool: "ai-bot".to_string(),
        display_name: "AI Assistant".to_string(),
        author_pattern: Some(r"\[bot\]\s*<|\[bot\]$".to_string()),
        trailer_pattern: Some(r"\[bot\]\s*<|\[bot\]$".to_string()),
        body_pattern: None,
    }
}

pub(crate) fn compile_regex_pattern(pattern: Option<&str>) -> Result<Option<Regex>, String> {
    match pattern {
        Some(p) if !p.trim().is_empty() => RegexBuilder::new(p)
            .case_insensitive(true)
            .size_limit(256 * 1024)
            .build()
            .map(Some)
            .map_err(|e| format!("invalid regex '{p}': {e}")),
        _ => Ok(None),
    }
}

fn compile_rule(spec: &CustomRuleSpec) -> Result<CompiledRule, String> {
    Ok(CompiledRule {
        id: spec.id.clone(),
        tool: spec.tool.clone(),
        display_name: spec.display_name.clone(),
        author_regex: compile_regex_pattern(spec.author_pattern.as_deref())?,
        trailer_regex: compile_regex_pattern(spec.trailer_pattern.as_deref())?,
        body_regex: compile_regex_pattern(spec.body_pattern.as_deref())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_known_ai_trailers_and_preserves_humans_and_allowed_bots() {
        let rules = RuleSet::builtin();

        assert_eq!(
            rules
                .match_trailer_value("Claude <noreply@anthropic.com>")
                .map(|r| r.tool.as_str()),
            Some("claude-code")
        );
        assert_eq!(
            rules
                .match_trailer_value("Claude Opus 4.5 <noreply@anthropic.com>")
                .map(|r| r.tool.as_str()),
            Some("claude-code")
        );
        assert_eq!(
            rules
                .match_trailer_value("aider (gpt-4o) <noreply@aider.dev>")
                .map(|r| r.tool.as_str()),
            Some("aider")
        );
        assert_eq!(
            rules
                .match_trailer_value("Copilot <198982749+Copilot@users.noreply.github.com>")
                .map(|r| r.tool.as_str()),
            Some("github-copilot")
        );
        assert_eq!(
            rules
                .match_trailer_value("Cursor <cursoragent@cursor.com>")
                .map(|r| r.tool.as_str()),
            Some("cursor")
        );
        assert_eq!(
            rules
                .match_trailer_value("Codex <codex@openai.com>")
                .map(|r| r.tool.as_str()),
            Some("codex-cli")
        );
        assert_eq!(
            rules
                .match_trailer_value("Gemini CLI <gemini-cli@google.com>")
                .map(|r| r.tool.as_str()),
            Some("gemini-cli")
        );
        assert_eq!(
            rules
                .match_trailer_value("Windsurf <agent@windsurf.com>")
                .map(|r| r.tool.as_str()),
            Some("windsurf")
        );
        assert_eq!(
            rules
                .match_trailer_value("unknown-ai[bot] <bot@unknown.ai>")
                .map(|r| r.tool.as_str()),
            Some("ai-bot")
        );

        // Humans with similar names must never be touched (FR-05).
        for human in [
            "Claude Monet <claude@example.com>",
            "Sara Human <sara@example.com>",
            "Cursor Developer <dev@example.com>",
            "Gemini Person <gemini@example.com>",
            "Codex Reader <codex@example.com>",
            "Windsurf Surfer <surfer@example.com>",
            "Copilot Fan <fan@example.com>",
            "Aider Smith <aider@example.com>",
        ] {
            assert!(
                rules.match_trailer_value(human).is_none(),
                "false positive on trailer '{human}'"
            );
            assert!(
                rules.match_author(human).is_none(),
                "false positive on author '{human}'"
            );
        }

        // Allowed non-AI bots must never be touched (FR-06).
        assert!(
            rules
                .match_trailer_value(
                    "dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>"
                )
                .is_none()
        );
        assert!(
            rules
                .match_trailer_value(
                    "renovate[bot] <29139614+renovate[bot]@users.noreply.github.com>"
                )
                .is_none()
        );
        assert!(
            rules
                .match_trailer_value(
                    "github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>"
                )
                .is_none()
        );
    }

    #[test]
    fn detects_r2_aider_author_modifier() {
        let rules = RuleSet::builtin();
        assert_eq!(
            rules
                .match_author("Ali Developer (aider) <ali@example.com>")
                .map(|r| r.tool.as_str()),
            Some("aider")
        );
        assert!(
            rules
                .match_author("Ali Developer <ali@example.com>")
                .is_none()
        );
    }

    #[test]
    fn extend_places_custom_rules_before_generic_bot_fallback() {
        let mut rules = RuleSet::builtin();
        rules
            .extend(
                &[CustomRuleSpec {
                    id: "custom-bot-rule".to_string(),
                    tool: "custom-ai".to_string(),
                    display_name: "Custom AI".to_string(),
                    author_pattern: Some(r"\bcustom-ai\[bot\]".to_string()),
                    trailer_pattern: Some(r"\bcustom-ai\[bot\]".to_string()),
                    body_pattern: None,
                }],
                &[],
            )
            .unwrap();

        assert_eq!(
            rules
                .match_trailer_value("custom-ai[bot] <bot@custom.ai>")
                .map(|r| r.tool.as_str()),
            Some("custom-ai")
        );
        assert_eq!(
            rules
                .match_trailer_value("other-ai[bot] <bot@other.ai>")
                .map(|r| r.tool.as_str()),
            Some("ai-bot")
        );
    }
}
