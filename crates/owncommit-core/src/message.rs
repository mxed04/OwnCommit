use crate::model::{EntryVector, Finding, FindingLocation, PolicyMode};
use crate::rules::RuleSet;

const SCISSORS_LINE: &str = "# ------------------------ >8 ------------------------";

/// Result of analyzing and optionally rewriting a commit message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMessageResult {
    pub findings: Vec<Finding>,
    pub preserved_human_coauthors: Vec<String>,
    pub rewritten: Option<String>,
}

#[derive(Debug, Clone)]
struct TrailerLine {
    key: String,
    value: String,
    raw: String,
}

/// Inspects a commit message for R1/R5 AI footprints and produces a rewritten version
/// according to `policy`, preserving human co-authors, Persian/UTF-8 text,
/// Conventional Commits structure, line endings, and trailing Git comments.
pub fn process_commit_message(
    raw_msg: &str,
    policy: PolicyMode,
    rules: &RuleSet,
) -> ParsedMessageResult {
    let uses_crlf = raw_msg.contains("\r\n");
    let normalized = raw_msg.replace("\r\n", "\n");
    let had_trailing_newline = normalized.ends_with('\n');

    let (active_part, comment_suffix) = split_trailing_git_comments(&normalized);
    let active_lines: Vec<&str> = active_part.lines().collect();

    // Split active lines into body section and trailing trailer block.
    let trailer_start = find_trailer_block_start(&active_lines);
    let body_lines = &active_lines[..trailer_start];
    let trailer_lines = &active_lines[trailer_start..];

    let mut findings = Vec::new();
    let mut detected_tools: Vec<String> = Vec::new();
    let mut preserved_human_coauthors = Vec::new();

    // 1. Scan body lines for R5 footers or misplaced R1 Co-authored-by lines.
    let mut cleaned_body: Vec<String> = Vec::with_capacity(body_lines.len());
    for &line in body_lines {
        if let Some((key, val)) = parse_trailer_kv(line)
            && key.eq_ignore_ascii_case("co-authored-by")
        {
            if let Some(rule) = rules.match_trailer_value(val) {
                findings.push(Finding {
                    vector: EntryVector::R1,
                    tool: rule.tool.clone(),
                    rule_id: rule.id.clone(),
                    location: FindingLocation::Trailer,
                    matched_text: line.to_string(),
                });
                push_unique_tool(&mut detected_tools, &rule.display_name);
                if matches!(policy, PolicyMode::Warn | PolicyMode::Block) {
                    cleaned_body.push(line.to_string());
                }
                continue;
            }
            preserved_human_coauthors.push(line.to_string());
        }

        if let Some(rule) = rules.match_body_line(line) {
            findings.push(Finding {
                vector: EntryVector::R5,
                tool: rule.tool.clone(),
                rule_id: rule.id.clone(),
                location: FindingLocation::Body,
                matched_text: line.to_string(),
            });
            push_unique_tool(&mut detected_tools, &rule.display_name);
            if matches!(policy, PolicyMode::Warn | PolicyMode::Block) {
                cleaned_body.push(line.to_string());
            }
            continue;
        }

        cleaned_body.push(line.to_string());
    }

    // Collapse trailing blank lines in cleaned_body.
    while cleaned_body.last().is_some_and(|l| l.trim().is_empty()) {
        cleaned_body.pop();
    }

    // 2. Parse and filter trailer block.
    let mut kept_trailers: Vec<TrailerLine> = Vec::new();
    for &line in trailer_lines {
        if line.trim().is_empty() {
            continue;
        }
        if let Some((key, val)) = parse_trailer_kv(line) {
            if key.eq_ignore_ascii_case("co-authored-by") {
                if let Some(rule) = rules.match_trailer_value(val) {
                    findings.push(Finding {
                        vector: EntryVector::R1,
                        tool: rule.tool.clone(),
                        rule_id: rule.id.clone(),
                        location: FindingLocation::Trailer,
                        matched_text: line.to_string(),
                    });
                    push_unique_tool(&mut detected_tools, &rule.display_name);
                    if matches!(policy, PolicyMode::Warn | PolicyMode::Block) {
                        kept_trailers.push(TrailerLine {
                            key: key.to_string(),
                            value: val.to_string(),
                            raw: line.to_string(),
                        });
                    }
                    continue;
                }
                preserved_human_coauthors.push(line.to_string());
            }
            kept_trailers.push(TrailerLine {
                key: key.to_string(),
                value: val.to_string(),
                raw: line.to_string(),
            });
        } else {
            kept_trailers.push(TrailerLine {
                key: String::new(),
                value: String::new(),
                raw: line.to_string(),
            });
        }
    }

    // 3. In CleanDisclose mode, append non-contributor `Assisted-by:` trailers idempotently.
    if policy == PolicyMode::CleanDisclose && !detected_tools.is_empty() {
        for tool_name in &detected_tools {
            let already_present = kept_trailers.iter().any(|t| {
                t.key.eq_ignore_ascii_case("assisted-by")
                    && t.value.trim().eq_ignore_ascii_case(tool_name)
            });
            if !already_present {
                kept_trailers.push(TrailerLine {
                    key: "Assisted-by".to_string(),
                    value: tool_name.clone(),
                    raw: format!("Assisted-by: {tool_name}"),
                });
            }
        }
    }

    // 4. Reassemble active message if modified by Clean or CleanDisclose.
    let rewritten = if matches!(policy, PolicyMode::Clean | PolicyMode::CleanDisclose)
        && !findings.is_empty()
    {
        let mut out_lines: Vec<String> = cleaned_body;
        if !kept_trailers.is_empty() {
            if !out_lines.is_empty() {
                out_lines.push(String::new());
            }
            for t in kept_trailers {
                out_lines.push(t.raw);
            }
        }
        let mut assembled = out_lines.join("\n");
        if (had_trailing_newline || !comment_suffix.is_empty()) && !assembled.is_empty() {
            assembled.push('\n');
        }
        if !comment_suffix.is_empty() {
            assembled.push_str(&comment_suffix);
        }

        if assembled == normalized {
            None
        } else if uses_crlf {
            Some(assembled.replace('\n', "\r\n"))
        } else {
            Some(assembled)
        }
    } else {
        None
    };

    ParsedMessageResult {
        findings,
        preserved_human_coauthors,
        rewritten,
    }
}

fn push_unique_tool(tools: &mut Vec<String>, display_name: &str) {
    if !tools
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(display_name))
    {
        tools.push(display_name.to_string());
    }
}

fn split_trailing_git_comments(msg: &str) -> (&str, String) {
    if let Some(idx) = msg.find(SCISSORS_LINE) {
        let prefix = &msg[..idx];
        let suffix = &msg[idx..];
        return (prefix, suffix.to_string());
    }

    // Also preserve contiguous `#` comment lines at the end of `COMMIT_EDITMSG`.
    let lines: Vec<&str> = msg.split_inclusive('\n').collect();
    let mut split_idx = lines.len();
    while split_idx > 0 {
        let line = lines[split_idx - 1];
        let trimmed = line.trim_end_matches('\n');
        if trimmed.starts_with('#') || (split_idx < lines.len() && trimmed.is_empty()) {
            // Keep leading blank lines right before comment block attached to comments
            // only if all remaining lines down to EOF are comments/blanks.
            if trimmed.starts_with('#') {
                split_idx -= 1;
                continue;
            }
            break;
        }
        break;
    }

    if split_idx == lines.len() {
        (msg, String::new())
    } else {
        let byte_offset: usize = lines[..split_idx].iter().map(|l| l.len()).sum();
        (&msg[..byte_offset], msg[byte_offset..].to_string())
    }
}

fn find_trailer_block_start(lines: &[&str]) -> usize {
    let mut end = lines.len();
    while end > 0 && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    if end == 0 {
        return lines.len();
    }

    let mut start = end;
    while start > 0 && !lines[start - 1].trim().is_empty() {
        start -= 1;
    }

    let block = &lines[start..end];
    let has_blank_before = start > 0 && lines[start - 1].trim().is_empty();
    let all_trailers = block.iter().all(|l| parse_trailer_kv(l).is_some());
    let has_known_person_trailer = block.iter().any(|l| {
        parse_trailer_kv(l).is_some_and(|(k, _)| {
            k.eq_ignore_ascii_case("co-authored-by")
                || k.eq_ignore_ascii_case("assisted-by")
                || k.eq_ignore_ascii_case("signed-off-by")
        })
    });

    if all_trailers && (has_blank_before || has_known_person_trailer) {
        start
    } else {
        lines.len()
    }
}

fn parse_trailer_kv(line: &str) -> Option<(&str, &str)> {
    let colon_idx = line.find(':')?;
    let key = line[..colon_idx].trim();
    if key.is_empty()
        || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        || !key.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let val = line[colon_idx + 1..].trim();
    if val.is_empty() {
        return None;
    }
    Some((key, val))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_disclose_preserves_persian_human_coauthor_and_is_idempotent() {
        let rules = RuleSet::builtin();
        let raw = "feat(auth): افزودن ورود دومرحله‌ای\n\n\
                   این تغییر قابلیت ورود با کد تایید را اضافه می‌کند.\n\
                   Generated with Claude Code\n\n\
                   Co-authored-by: Sara Human <sara@example.com>\n\
                   Co-authored-by: Claude <noreply@anthropic.com>\n";

        let first = process_commit_message(raw, PolicyMode::CleanDisclose, &rules);
        assert_eq!(first.findings.len(), 2);
        assert_eq!(
            first.preserved_human_coauthors,
            vec!["Co-authored-by: Sara Human <sara@example.com>".to_string()]
        );

        let rewritten = first.rewritten.expect("message should be rewritten");
        let expected = "feat(auth): افزودن ورود دومرحله‌ای\n\n\
                        این تغییر قابلیت ورود با کد تایید را اضافه می‌کند.\n\n\
                        Co-authored-by: Sara Human <sara@example.com>\n\
                        Assisted-by: Claude Code\n";
        assert_eq!(rewritten, expected);

        // Idempotency check (NFR-07)
        let second = process_commit_message(&rewritten, PolicyMode::CleanDisclose, &rules);
        assert!(second.findings.is_empty());
        assert!(second.rewritten.is_none());
    }

    #[test]
    fn clean_mode_removes_all_ai_traces() {
        let rules = RuleSet::builtin();
        let raw = "fix: resolve panic\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n";
        let res = process_commit_message(raw, PolicyMode::Clean, &rules);
        assert_eq!(res.rewritten.as_deref(), Some("fix: resolve panic\n"));
    }

    #[test]
    fn warn_and_block_detect_without_rewriting_message() {
        let rules = RuleSet::builtin();
        let raw = "feat: ui update\n\nCo-authored-by: Claude <noreply@anthropic.com>\n";

        let warned = process_commit_message(raw, PolicyMode::Warn, &rules);
        assert_eq!(warned.findings.len(), 1);
        assert!(warned.rewritten.is_none());

        let blocked = process_commit_message(raw, PolicyMode::Block, &rules);
        assert_eq!(blocked.findings.len(), 1);
        assert!(blocked.rewritten.is_none());
    }

    #[test]
    fn preserves_git_commit_verbose_comments_and_crlf() {
        let rules = RuleSet::builtin();
        let raw = "feat: test\r\n\r\nCo-authored-by: Claude <noreply@anthropic.com>\r\n\
                   # Please enter the commit message for your changes.\r\n";

        let res = process_commit_message(raw, PolicyMode::CleanDisclose, &rules);
        let rewritten = res.rewritten.expect("should rewrite");
        assert!(rewritten.contains("\r\n"));
        assert!(rewritten.contains("Assisted-by: Claude Code\r\n"));
        assert!(rewritten.ends_with("# Please enter the commit message for your changes.\r\n"));
        assert!(!rewritten.contains("noreply@anthropic.com"));
    }
}
