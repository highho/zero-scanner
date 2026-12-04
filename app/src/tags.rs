//! Shared tag and search helpers for the three history stores.
//!
//! Hit logs, scan snapshots and replay recipes all accumulate over a week of
//! play. A flat newest-first list stops being usable once there are twenty of
//! them. This module gives all three the same two primitives: short tags and
//! one free-text search box.
//!
//! The rules are deliberately identical everywhere. A tag typed as
//! "  Boss, boss ,钱 " becomes ["Boss", "钱"] in every store, and search is
//! always case-insensitive. Two different behaviours would make the three
//! lists feel like three different products.

/// How many tags one record may carry. Enough to classify, too few to become
/// another place to type a novel.
pub const MAX_TAGS: usize = 8;

/// Longest single tag. Longer labels are truncated instead of rejected, so a
/// paste never loses the whole save.
pub const MAX_TAG_LEN: usize = 24;

/// Split a typed line into clean tags.
///
/// Accepts the separators people actually type: ASCII comma, full-width
/// comma, enumeration comma, semicolon and whitespace. Empty pieces are
/// dropped, case-insensitive duplicates collapse (first spelling wins), each
/// tag is trimmed and truncated, and the list is capped at MAX_TAGS.
pub fn parse(input: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input.split(|c: char| {
        c == ',' || c == '，' || c == '、' || c == ';' || c == '；' || c.is_whitespace()
    }) {
        let tag = clean(raw);
        if tag.is_empty() {
            continue;
        }
        if out.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
            continue;
        }
        out.push(tag);
        if out.len() >= MAX_TAGS {
            break;
        }
    }
    out
}

/// Trim and clamp one tag. Kept public so stores can normalise on load.
pub fn clean(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut text = trimmed.to_string();
    if text.chars().count() > MAX_TAG_LEN {
        text = text.chars().take(MAX_TAG_LEN).collect();
    }
    text
}

/// Normalise an existing tag list: clean, dedupe, cap. Used when a file
/// written by an older build (or hand-edited) is loaded.
pub fn normalize(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in tags {
        let tag = clean(&raw);
        if tag.is_empty() {
            continue;
        }
        if out.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
            continue;
        }
        out.push(tag);
        if out.len() >= MAX_TAGS {
            break;
        }
    }
    out
}

/// Add tags to an existing list, keeping order and deduping case-insensitively.
pub fn extend(existing: &mut Vec<String>, raw: &str) {
    for tag in parse(raw) {
        if !existing.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
            existing.push(tag);
        }
    }
    if existing.len() > MAX_TAGS {
        existing.truncate(MAX_TAGS);
    }
}

/// Case-insensitive tag membership.
pub fn has(tags: &[String], tag: &str) -> bool {
    let wanted = tag.trim();
    !wanted.is_empty() && tags.iter().any(|t| t.eq_ignore_ascii_case(wanted))
}

/// Free-text match. An empty query matches everything; otherwise the query
/// must appear (case-insensitively) in one of the fields or any tag.
pub fn matches(query: &str, fields: &[&str], tags: &[String]) -> bool {
    let wanted = query.trim().to_lowercase();
    if wanted.is_empty() {
        return true;
    }
    if fields.iter().any(|field| field.to_lowercase().contains(&wanted)) {
        return true;
    }
    tags.iter().any(|tag| tag.to_lowercase().contains(&wanted))
}

/// One line for the UI: "标签：Boss · 钱", or empty when untagged.
pub fn line(tags: &[String]) -> String {
    if tags.is_empty() {
        return String::new();
    }
    format!("标签：{}", tags.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators_and_case_collapse() {
        assert_eq!(parse("  Boss, boss ，钱、金币 ;"), vec!["Boss", "钱", "金币"]);
    }

    #[test]
    fn empty_pieces_are_dropped() {
        assert!(parse(" , ,，  ").is_empty());
        assert_eq!(parse("a  b").len(), 2);
    }

    #[test]
    fn tags_are_capped_and_truncated() {
        let many = parse("1 2 3 4 5 6 7 8 9 10");
        assert_eq!(many.len(), MAX_TAGS);
        let long = parse(&"x".repeat(100));
        assert_eq!(long[0].chars().count(), MAX_TAG_LEN);
    }

    #[test]
    fn normalize_cleans_a_hand_edited_file() {
        assert_eq!(normalize(vec![" a ".into(), "A".into(), "".into(), "b".into()]), vec!["a", "b"]);
    }

    #[test]
    fn extend_keeps_existing_order_and_dedupes() {
        let mut tags = vec!["Boss".to_string()];
        extend(&mut tags, "boss, 钱");
        assert_eq!(tags, vec!["Boss", "钱"]);
    }

    #[test]
    fn matching_is_case_insensitive_and_empty_matches_all() {
        let tags = vec!["Boss".to_string()];
        assert!(matches("", &["金币"], &tags));
        assert!(matches("boss", &[], &tags));
        assert!(matches("金币", &["金币排查"], &tags));
        assert!(!matches("nope", &["金币"], &tags));
    }

    #[test]
    fn has_is_case_insensitive() {
        assert!(has(&["Boss".to_string()], " boss "));
        assert!(!has(&["Boss".to_string()], ""));
    }
}
