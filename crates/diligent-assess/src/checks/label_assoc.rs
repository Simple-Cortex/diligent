//! `BRW-LABEL-ASSOC` (WCAG 1.3.1, 3.3.2, 4.1.2).
//!
//! Decides: every focusable form control in the accessibility tree has a
//! non-empty accessible name that is not derived solely from `placeholder`
//! or `title`.
//!
//! A name that comes only from `aria-label` (no `<label>`, no resolvable
//! `aria-labelledby`) satisfies 1.3.1 and 4.1.2 but not 3.3.2, which needs a
//! visible label, so it is reported as needs review.
//!
//! Does not decide: whether the name matches visible text, or whether the
//! name is descriptive enough.

use serde_json::json;
use std::collections::HashSet;

use super::{finding, Ctx};
use crate::capture_view::CaptureView;
use crate::model::{CheckBasis, CheckInfo, Finding, State};

/// Check description.
pub const INFO: CheckInfo = CheckInfo {
    id: "BRW-LABEL-ASSOC",
    act: &[],
    informs: &["A11Y-1.3.1", "A11Y-3.3.2", "A11Y-4.1.2"],
    summary: "Every form control in the accessibility tree has an accessible name",
    channel: "browser",
    basis: CheckBasis::Normative,
    absent_reason: "The accessibility tree has no form control roles.",
};

const FORM_ROLES: &[&str] = &[
    "textbox",
    "searchbox",
    "combobox",
    "listbox",
    "spinbutton",
    "slider",
    "checkbox",
    "radio",
    "switch",
];

/// Runs the check.
pub fn run(ctx: &Ctx<'_>) -> Vec<Finding> {
    let Some(v) = ctx.primary.as_ref() else {
        return Vec::new();
    };
    let Some(tree) = v.ax else { return Vec::new() };
    // Pre-build a set of <label> `for` attribute values so we can do O(1) lookups.
    let mut label_fors: HashSet<String> = HashSet::new();
    build_label_for_set(v, &mut label_fors);
    let mut out = Vec::new();
    let mut found_any = false;
    for node in &tree.nodes {
        if node.ignored {
            continue;
        }
        let role = node.role.as_deref().unwrap_or("").to_ascii_lowercase();
        if !FORM_ROLES.contains(&role.as_str()) {
            continue;
        }
        found_any = true;
        let name = node.name.as_deref().unwrap_or("").trim();
        let Some(dom_id) = node.backend_dom_node_id else {
            continue;
        };
        let Some(el) = v.dom_index(dom_id) else {
            continue;
        };
        let placeholder = v.attr(el, "placeholder").unwrap_or("");
        let title = v.attr(el, "title").unwrap_or("");
        let aria_label = v
            .attr(el, "aria-label")
            .is_some_and(|l| !l.trim().is_empty());
        let labelledby = v
            .attr(el, "aria-labelledby")
            .is_some_and(|ids| ids.split_whitespace().any(|id| !v.by_id(id).is_empty()));
        let visible_label = labelledby
            || v.attr(el, "id")
                .is_some_and(|id| label_fors.contains(id.trim()))
            || v.self_and_ancestors(el).any(|a| v.tag(a) == "label");
        let has_label = aria_label || visible_label;
        let name_from_placeholder_only =
            !has_label && !name.is_empty() && name == placeholder.trim();
        let name_from_title_only =
            !has_label && !name.is_empty() && name == title.trim() && placeholder.is_empty();
        let state = if name.is_empty() {
            State::Fail
        } else if name_from_placeholder_only
            || name_from_title_only
            || (aria_label && !visible_label)
        {
            State::NeedsReview
        } else {
            State::Pass
        };
        let instance = v.selector(el);
        let expected =
            "form control has an accessible name not derived solely from placeholder or title";
        let observed = json!({
            "role": role,
            "name": name,
            "placeholder": placeholder,
            "title": title,
            "has_label": has_label,
            "visible_label": visible_label,
        });
        out.push(finding(&INFO, v, instance, state, expected, observed));
    }
    if !found_any {
        return Vec::new();
    }
    out
}

/// Collects all `<label for>` values in one linear pass over the DOM.
fn build_label_for_set(v: &CaptureView<'_>, fws: &mut HashSet<String>) {
    for node in &v.dom.nodes {
        if node.tag != "label" {
            continue;
        }
        if let Some((_, for_val)) = node.attributes.iter().find(|(k, _)| k == "for") {
            fws.insert(for_val.trim().to_string());
        }
    }
}
