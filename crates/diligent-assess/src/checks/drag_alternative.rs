//! `BRW-DRAG-ALTERNATIVE` (WCAG 2.5.7).
//!
//! Decides: every element with `draggable="true"` has at least one
//! associated single-pointer alternative nearby in the DOM: a sibling
//! `<button>` whose label or text names a move as a whole word ("move",
//! "reorder", "move up", "move down") or is an arrow glyph. Only such a button
//! is a pass. A button with just "up", "down", "left", "right", "shift" or
//! "drag" as a whole word is needs review, and nothing matching is needs review
//! too (never a fail). Substrings do not count: "Sign up", "Download" and
//! "Copyright" are not move buttons.
//!
//! Does not decide: whether the alternative button actually moves the item,
//! or whether multipoint gestures have alternatives.

use serde_json::json;
use std::collections::HashMap;

use super::{finding, Ctx};
use crate::capture_view::CaptureView;
use crate::model::{CheckBasis, CheckInfo, Finding, State};

/// Check description.
pub const INFO: CheckInfo = CheckInfo {
    id: "BRW-DRAG-ALTERNATIVE",
    act: &[],
    informs: &["A11Y-2.5.7"],
    summary: "Draggable elements have single-pointer alternatives",
    channel: "browser",
    basis: CheckBasis::Heuristic,
    absent_reason: "No draggable elements found.",
};

/// Whole words that name a move.
const STRONG_WORDS: &[&str] = &["move", "moves", "reorder", "reordering"];

/// Whole words that only hint at a move.
const WEAK_WORDS: &[&str] = &["up", "down", "left", "right", "shift", "drag"];

/// Arrow glyphs used as move buttons.
const ARROWS: &[char] = &[
    '\u{2191}', '\u{2193}', '\u{2190}', '\u{2192}', '\u{25B2}', '\u{25BC}',
];

/// How well a button's label names a move.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Alt {
    None,
    Weak,
    Strong,
}

fn classify(label: &str) -> Alt {
    let lower = label.to_ascii_lowercase();
    let mut best = if label.contains(ARROWS) {
        Alt::Strong
    } else {
        Alt::None
    };
    for w in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
        if STRONG_WORDS.contains(&w) {
            return Alt::Strong;
        }
        if WEAK_WORDS.contains(&w) {
            best = best.max(Alt::Weak);
        }
    }
    best
}

/// Runs the check.
pub fn run(ctx: &Ctx<'_>) -> Vec<Finding> {
    let Some(v) = ctx.primary.as_ref() else {
        return Vec::new();
    };
    let dom = v.dom;
    // Collect draggable nodes with their parents.
    // Only elements whose draggable attribute equals "true" (trim, ASCII case-insensitive) are candidates.
    let draggables: Vec<(usize, Option<usize>)> = dom
        .nodes
        .iter()
        .filter(|n| n.node_type == 1)
        .filter_map(|n| {
            let draggable = n
                .attributes
                .iter()
                .find(|(k, _)| k == "draggable")
                .and_then(|(_, v)| {
                    let trimmed = v.trim().to_ascii_lowercase();
                    if trimmed == "true" {
                        Some(())
                    } else {
                        None
                    }
                });
            draggable.map(|_| (n.index, n.parent))
        })
        .collect();
    if draggables.is_empty() {
        return Vec::new();
    }
    // Cache has_move_button_per_parent: each unique parent is scanned once.
    let mut move_buttons_per_parent: HashMap<usize, Alt> = HashMap::new();
    for (_, parent) in &draggables {
        if let Some(p) = parent {
            move_buttons_per_parent
                .entry(*p)
                .or_insert_with(|| has_move_button_nearby_parent(v, *p));
        }
    }
    let mut out = Vec::new();
    for &(node_idx, parent_idx) in &draggables {
        let alt = match parent_idx {
            Some(p) => *move_buttons_per_parent.get(&p).unwrap_or(&Alt::None),
            None => Alt::None,
        };
        if alt == Alt::Strong {
            let instance = v.selector(node_idx);
            let expected = "draggable element has a single-pointer alternative";
            let observed = json!({
                "tag": dom.nodes.get(node_idx).map(|n| n.tag.as_str()).unwrap_or("?"),
                "draggable": true,
                "alternative": "move_button",
            });
            out.push(finding(&INFO, v, instance, State::Pass, expected, observed));
        } else {
            let instance = v.selector(node_idx);
            let expected = "draggable element has a single-pointer alternative";
            let observed = json!({
                "tag": dom.nodes.get(node_idx).map(|n| n.tag.as_str()).unwrap_or("?"),
                "draggable": true,
                "issue": if alt == Alt::Weak { "weak_alternative_button" } else { "no_alternative_button" },
            });
            let note = if alt == Alt::Weak {
                "a sibling button hints at a move (up, down, left, right) but does not name it; a person must confirm it moves the item"
            } else {
                "draggable element has no obvious single-pointer alternative"
            };
            out.push(
                finding(&INFO, v, instance, State::NeedsReview, expected, observed).limit(note),
            );
        }
    }
    out
}

/// Best move-button classification among a parent's direct children.
/// Used once per unique parent to avoid recomputation.
fn has_move_button_nearby_parent(v: &CaptureView<'_>, parent_idx: usize) -> Alt {
    let dom = v.dom;
    let mut best = Alt::None;
    for &child_idx in v.children(parent_idx) {
        let Some(child) = dom.nodes.get(child_idx) else {
            continue;
        };
        if child.tag != "button" {
            continue;
        }
        if let Some((_, label)) = child.attributes.iter().find(|(k, _)| k == "aria-label") {
            best = best.max(classify(label));
        }
        best = best.max(classify(&v.visible_text(child_idx)));
        if best == Alt::Strong {
            break;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_words_count() {
        assert!(classify("Sign up") == Alt::Weak);
        assert!(classify("Download") == Alt::None);
        assert!(classify("Copyright") == Alt::None);
        assert!(classify("Move up") == Alt::Strong);
        assert!(classify("Reorder item") == Alt::Strong);
        assert!(classify("\u{2191}") == Alt::Strong);
    }
}
