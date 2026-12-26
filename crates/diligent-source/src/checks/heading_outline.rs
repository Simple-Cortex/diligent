//! `SRC-HEADING-OUTLINE` (informs A11Y-2.4.6).
//!
//! Decides: every heading (`h1`–`h6`) has a non-empty name: its text content,
//! its own `aria-label`, or its own `aria-labelledby` text. A heading with none
//! of these is a structural defect and fails.
//!
//! WCAG 2.4.6 asks for headings that describe their topic, which this check
//! does not judge. When every heading is non-empty the check therefore records
//! `not_tested` at the document root with that limit, never a pass.
//!
//! Does not decide: whether heading text is descriptive, whether the heading
//! hierarchy is correct (that is `SRC-HEADING-ORDER`), or whether ARIA
//! `role=heading` with `aria-level` is used correctly.

use scraper::ElementRef;
use serde_json::json;

use crate::dom;
use crate::emit::{Emitter, Outcome};
use crate::model::{CheckBasis, CheckInfo, State};

/// Check description.
pub static INFO: CheckInfo = CheckInfo {
    id: "SRC-HEADING-OUTLINE",
    act: &[],
    informs: &["A11Y-2.4.6"],
    summary: "Headings have a non-empty name",
    absent_reason: "The document has no headings.",
    basis: CheckBasis::Normative,
};

const EXPECTED: &str = "every heading element has a non-empty name";

fn heading_level(el: ElementRef<'_>) -> Option<u8> {
    if !dom::is_html(el) {
        return None;
    }
    match dom::tag(el) {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

/// Runs the check.
pub fn run<'a>(em: &mut Emitter<'a>) {
    let ctx = em.ctx;
    let headings: Vec<(ElementRef<'a>, u8)> = ctx
        .elements
        .iter()
        .copied()
        .filter_map(|e| heading_level(e).map(|l| (e, l)))
        .filter(|(e, _)| !dom::is_hidden(*e))
        .collect();
    if headings.is_empty() {
        return;
    }
    let mut problems = 0usize;
    for (el, lvl) in &headings {
        let text = dom::content_text(ctx, *el, false);
        let named = !text.trim().is_empty()
            || dom::attr(*el, "aria-label").is_some_and(|l| !l.trim().is_empty())
            || dom::labelledby_text(ctx, *el).is_some_and(|t| !t.trim().is_empty());
        if !named {
            problems += 1;
            em.emit(
                &INFO,
                *el,
                Outcome::new(
                    State::Fail,
                    EXPECTED,
                    json!({
                        "issue": "empty_heading",
                        "tag": dom::tag(*el),
                        "level": lvl,
                    }),
                ),
            );
        }
    }
    if problems == 0 {
        em.emit_root(
            &INFO,
            Outcome::new(
                State::NotTested,
                EXPECTED,
                json!({ "headings": headings.len(), "all_named": true }),
            )
            .limit("Every heading has a name, but whether the headings describe their topic (2.4.6) is not judged."),
        );
    }
}
