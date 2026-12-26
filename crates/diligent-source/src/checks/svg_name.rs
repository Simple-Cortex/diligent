//! `SRC-SVG-NAME` (ACT 7d6734, informs A11Y-1.1.1, A11Y-4.1.2).
//!
//! Decides: every visible `<svg>` that has an explicit graphics role
//! (`img`, `graphics-document` or `graphics-symbol`) has an accessible name from
//! `aria-labelledby`, `aria-label` or a direct child `<title>` with text. One
//! with a name passes; one with none fails. An `<svg>` with
//! `aria-hidden="true"`, a hidden `<svg>` and an `<svg>` without an explicit
//! graphics role are skipped (ACT 7d6734 does not apply to them), so an
//! unlabelled `<svg>` with no role is not reported.
//!
//! Does not decide: whether the name describes the graphic, inline SVG added
//! by script, or SVG referenced from `img` or CSS.

use serde_json::json;

use crate::dom;
use crate::emit::{Emitter, Outcome};
use crate::model::{CheckBasis, CheckInfo, State};

/// Check description.
pub static INFO: CheckInfo = CheckInfo {
    id: "SRC-SVG-NAME",
    act: &["7d6734"],
    informs: &["A11Y-1.1.1", "A11Y-4.1.2"],
    summary: "SVGs are either hidden from assistive tech or have an accessible name",
    absent_reason: "The document has no <svg> elements.",
    basis: CheckBasis::Normative,
};

const EXPECTED: &str =
    "every visible SVG is aria-hidden or has an accessible name via aria-label, aria-labelledby, or <title>";

/// Runs the check.
pub fn run<'a>(em: &mut Emitter<'a>) {
    let ctx = em.ctx;
    let svgs: Vec<_> = ctx
        .elements
        .iter()
        .copied()
        .filter(|el| dom::is_svg(*el))
        .collect();
    if svgs.is_empty() {
        return;
    }
    for el in svgs {
        // aria-hidden="true" makes the SVG invisible to the accessibility tree.
        // Per ACT rule 7d6734, such elements are inapplicable (skip).
        if dom::attr(el, "aria-hidden").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")) {
            continue;
        }
        if dom::is_hidden(el) {
            continue;
        }
        let role = dom::explicit_role(el);
        let has_graphics_role = matches!(
            role.as_deref(),
            Some("img" | "graphics-document" | "graphics-symbol")
        );
        // If no graphics role, skip (ACT behavior: only check graphics-role SVGs).
        if !has_graphics_role {
            continue;
        }
        let labelledby = dom::labelledby_text(ctx, el).filter(|t| !t.is_empty());
        let aria_label = dom::attr_trim(el, "aria-label");
        let title_child = el
            .child_elements()
            .find(|c| dom::is_svg(*c) && dom::tag(*c) == "title")
            .map(|t| dom::content_text(ctx, t, false))
            .filter(|t| !t.is_empty());
        // Per ACT rule 7d6734, a <title> child is a valid name source.
        let source = if labelledby.is_some() {
            Some("aria-labelledby")
        } else if aria_label.is_some() {
            Some("aria-label")
        } else if title_child.is_some() {
            Some("title")
        } else {
            None
        };
        let observed = json!({
            "tag": "svg",
            "role": role,
            "name_source": source,
            "aria_label": aria_label,
            "aria_labelledby_text": labelledby,
            "title": title_child,
        });
        let state = if source.is_some() {
            State::Pass
        } else {
            State::Fail
        };
        em.emit(&INFO, el, Outcome::new(state, EXPECTED, observed));
    }
}
