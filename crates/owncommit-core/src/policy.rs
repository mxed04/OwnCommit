use crate::message::process_commit_message;
use crate::model::{
    CheckReport, DecisionAction, EntryVector, Finding, FindingLocation, PolicyMode,
};
use crate::rules::RuleSet;

/// Evaluates `Author`, `Committer`, and commit message text against `policy` and `rules`.
///
/// If an AI identity is present in `Author` or `Committer` (`R2`), pre-commit/commit-msg hooks
/// cannot silently rewrite it before cryptographic signing (`GPG`/`SSH`). Therefore any `R2`
/// violation results in `DecisionAction::Blocked` under enforcing policies (`clean-disclose`,
/// `clean`, `block`) and `DecisionAction::Warned` under `warn`.
pub fn evaluate_commit(
    author_ident: Option<&str>,
    committer_ident: Option<&str>,
    raw_message: &str,
    policy: PolicyMode,
    rules: &RuleSet,
) -> CheckReport {
    let mut findings = Vec::new();
    let mut r2_author_violation = false;

    for (ident, location) in [
        (author_ident, FindingLocation::Author),
        (committer_ident, FindingLocation::Committer),
    ] {
        if let Some(value) = ident
            && let Some(rule) = rules.match_author(value)
        {
            r2_author_violation = true;
            findings.push(Finding {
                vector: EntryVector::R2,
                tool: rule.tool.clone(),
                rule_id: rule.id.clone(),
                location,
                matched_text: value.to_string(),
            });
        }
    }

    let msg_result = process_commit_message(raw_message, policy, rules);
    findings.extend(msg_result.findings);

    let action = if findings.is_empty() {
        DecisionAction::Unchanged
    } else if r2_author_violation {
        match policy {
            PolicyMode::Warn => DecisionAction::Warned,
            PolicyMode::CleanDisclose | PolicyMode::Clean | PolicyMode::Block => {
                DecisionAction::Blocked
            }
        }
    } else {
        match policy {
            PolicyMode::Block => DecisionAction::Blocked,
            PolicyMode::Warn => DecisionAction::Warned,
            PolicyMode::Clean | PolicyMode::CleanDisclose => {
                if msg_result.rewritten.is_some() {
                    DecisionAction::Modified
                } else {
                    DecisionAction::Unchanged
                }
            }
        }
    };

    CheckReport {
        policy,
        action,
        findings,
        preserved_human_coauthors: msg_result.preserved_human_coauthors,
        r2_author_violation,
        rewritten_message: if action == DecisionAction::Modified {
            msg_result.rewritten
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2_author_violation_blocks_enforcing_policies_before_signing() {
        let rules = RuleSet::builtin();
        let report = evaluate_commit(
            Some("Ali Developer (aider) <ali@example.com>"),
            Some("Ali Developer <ali@example.com>"),
            "feat: something\n",
            PolicyMode::CleanDisclose,
            &rules,
        );

        assert!(report.r2_author_violation);
        assert_eq!(report.action, DecisionAction::Blocked);
        assert!(report.rewritten_message.is_none());
        assert_eq!(report.findings[0].vector, EntryVector::R2);
        assert_eq!(report.findings[0].location, FindingLocation::Author);
    }

    #[test]
    fn r2_author_violation_warns_under_warn_policy() {
        let rules = RuleSet::builtin();
        let report = evaluate_commit(
            Some("Codex <codex@openai.com>"),
            None,
            "feat: something\n",
            PolicyMode::Warn,
            &rules,
        );

        assert!(report.r2_author_violation);
        assert_eq!(report.action, DecisionAction::Warned);
    }

    #[test]
    fn clean_commit_returns_unchanged() {
        let rules = RuleSet::builtin();
        let report = evaluate_commit(
            Some("Ali Developer <ali@example.com>"),
            Some("Ali Developer <ali@example.com>"),
            "feat: clean commit\n\nCo-authored-by: Sara Human <sara@example.com>\n",
            PolicyMode::CleanDisclose,
            &rules,
        );

        assert!(!report.r2_author_violation);
        assert_eq!(report.action, DecisionAction::Unchanged);
        assert!(report.findings.is_empty());
        assert_eq!(report.preserved_human_coauthors.len(), 1);
    }
}
