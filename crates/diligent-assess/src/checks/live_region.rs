//! `BRW-LIVE-REGION` (WCAG 4.1.3).
//!
//! Decides, for each top-level live region (`role="alert"`, `role="status"`,
//! `aria-live="assertive"` or `"polite"`) that holds visible text, whether its
//! role/`aria-live` pairing is consistent and whether its wording fits its
//! politeness. Keywords are matched as whole words ("incomplete" is not
//! "complete", "consent" is not "sent"). Empty regions are skipped, and live
//! regions nested inside another live region are skipped because the outer one
//! is what a screen reader announces.
//!
//! A pass means only that the pairing is valid, the region has text and the
//! wording shows no mismatch. A neutral assertive region, a conflicting
//! role/`aria-live` pair, an assertive region with success wording or a polite
//! region carrying error wording is needs review.
//!
//! Does not decide: whether dynamically inserted regions are announced, when
//! they are announced, or whether the content is correct.

use serde_json::json;

use super::{finding, Ctx};
use crate::model::{CheckBasis, CheckInfo, Finding, State};

/// Check description.
pub const INFO: CheckInfo = CheckInfo {
    id: "BRW-LIVE-REGION",
    act: &[],
    informs: &["A11Y-4.1.3"],
    summary: "Live regions use the correct politeness for their content",
    channel: "browser",
    basis: CheckBasis::Heuristic,
    absent_reason: "No live regions (role=alert, aria-live, role=status) found.",
};

const SUCCESS_KEYWORDS: &[&str] = &[
    "saved",
    "complete",
    "completed",
    "success",
    "successful",
    "successfully",
    "done",
    "added",
    "updated",
    "confirmed",
    "sent",
    "loaded",
    "ready",
];

const ERROR_KEYWORDS: &[&str] = &[
    "error",
    "errors",
    "fail",
    "failed",
    "denied",
    "rejected",
    "unavailable",
    "invalid",
    "unable",
    "failure",
];

const TIMING_LIMIT: &str =
    "The capture is static: whether and when the region is announced is not observed.";

/// True when `text` contains `word` as a whole word (ASCII, case-insensitive).
fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case(word))
}

fn has_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| has_word(text, w))
}

/// How a node behaves as a live region: `Some(assertive)`, or `None` if it is not one.
fn live_kind(role: Option<&str>, aria_live: Option<&str>) -> Option<bool> {
    let live = aria_live.map(str::trim);
    let role = role.map(str::trim);
    if role == Some("alert") || live == Some("assertive") {
        return Some(true);
    }
    if role == Some("status") || live == Some("polite") {
        return Some(false);
    }
    None
}

/// True when the role and an explicit `aria-live` disagree.
fn pairing_conflict(role: Option<&str>, aria_live: Option<&str>) -> bool {
    match (role.map(str::trim), aria_live.map(str::trim)) {
        (Some("alert"), Some(l)) => l != "assertive",
        (Some("status"), Some(l)) => l != "polite",
        _ => false,
    }
}

/// Runs the check.
pub fn run(ctx: &Ctx<'_>) -> Vec<Finding> {
    let Some(v) = ctx.primary.as_ref() else {
        return Vec::new();
    };
    let dom = v.dom;
    let attr = |node: &diligent_capture::DomNode, name: &str| -> Option<String> {
        node.attributes
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, val)| val.clone())
    };
    let is_live: Vec<Option<bool>> = dom
        .nodes
        .iter()
        .map(|n| {
            if n.node_type != 1 {
                return None;
            }
            live_kind(attr(n, "role").as_deref(), attr(n, "aria-live").as_deref())
        })
        .collect();

    // Walk down from every root once, tracking whether an ancestor is live.
    let mut top_level: Vec<usize> = Vec::new();
    let mut stack: Vec<(usize, bool)> = dom
        .nodes
        .iter()
        .filter(|n| v.parent(n.index).is_none())
        .map(|n| (n.index, false))
        .collect();
    let mut seen = vec![false; dom.nodes.len()];
    while let Some((idx, inside_live)) = stack.pop() {
        if idx >= seen.len() || std::mem::replace(&mut seen[idx], true) {
            continue;
        }
        let live = is_live.get(idx).copied().flatten().is_some();
        if live && !inside_live {
            top_level.push(idx);
        }
        for &c in v.children(idx) {
            stack.push((c, inside_live || live));
        }
    }
    top_level.sort_unstable();

    let mut out = Vec::new();
    for idx in top_level {
        let Some(node) = dom.nodes.get(idx) else {
            continue;
        };
        let Some(assertive) = is_live[idx] else {
            continue;
        };
        let role = attr(node, "role");
        let aria_live = attr(node, "aria-live");
        let text = v.visible_text(idx);
        if text.is_empty() {
            continue;
        }
        let has_error = has_any(&text, ERROR_KEYWORDS);
        let has_success = has_any(&text, SUCCESS_KEYWORDS);
        let conflict = pairing_conflict(role.as_deref(), aria_live.as_deref());
        let (state, issue, expected) = if conflict {
            (
                State::NeedsReview,
                "role_and_aria_live_disagree",
                "role and aria-live agree about politeness",
            )
        } else if assertive && !has_error && has_success {
            (
                State::NeedsReview,
                "assertive_with_success_keyword",
                "assertive live region is justified by urgent content",
            )
        } else if assertive && !has_error {
            (
                State::NeedsReview,
                "assertive_without_error_wording",
                "assertive live region is justified by urgent content",
            )
        } else if !assertive && has_error {
            (
                State::NeedsReview,
                "polite_with_error_keyword",
                "live region politeness matches its purpose",
            )
        } else {
            (
                State::Pass,
                "none",
                "live region politeness matches its purpose",
            )
        };
        let observed = json!({
            "role": role,
            "aria_live": aria_live,
            "text": super::clip(&text, 200),
            "issue": issue,
        });
        let f = finding(&INFO, v, v.selector(idx), state, expected, observed).limit(TIMING_LIMIT);
        out.push(if state == State::NeedsReview {
            f.limit("The wording is judged by keywords only; a person decides whether the politeness fits.")
        } else {
            f
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_match_whole_words_only() {
        assert!(!has_word("Your form is incomplete", "complete"));
        assert!(!has_word("Consent required", "sent"));
        assert!(!has_word("Already registered", "ready"));
        assert!(has_word("Upload complete.", "complete"));
        assert!(has_word("Error: name required", "error"));
    }

    #[test]
    fn pairing_conflicts_are_found() {
        assert!(pairing_conflict(Some("alert"), Some("polite")));
        assert!(pairing_conflict(Some("status"), Some("off")));
        assert!(!pairing_conflict(Some("alert"), Some("assertive")));
        assert!(!pairing_conflict(Some("status"), None));
    }
}
