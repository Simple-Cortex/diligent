//! `BRW-FOCUS-TRAP` (WCAG 2.4.3).
//!
//! Decides: when a visible modal dialog (`[role="dialog"]` or
//! `[role="alertdialog"]` with `aria-modal="true"`) is present in the capture, every stop in the
//! focus walk is a descendant of the dialog's DOM subtree. If focus
//! escapes to an element outside the dialog → fail.
//!
//! A native `<dialog open>` is ignored: a capture cannot tell `showModal()`
//! from a non-modal open dialog. Focus leaving a modal is a focus-order
//! problem (2.4.3), not a keyboard trap (2.1.2), so 2.1.2 is not informed.
//!
//! Does not decide: whether the dialog returns focus to the trigger on
//! close, or whether Escape closes the dialog.

use serde_json::json;
use std::collections::HashSet;

use super::{finding, Ctx};
use crate::capture_view::CaptureView;
use crate::model::{CheckBasis, CheckInfo, Finding, State};

/// Check description.
pub const INFO: CheckInfo = CheckInfo {
    id: "BRW-FOCUS-TRAP",
    act: &[],
    informs: &["A11Y-2.4.3"],
    summary: "Focus stays within modal dialogs when one is present",
    channel: "browser",
    basis: CheckBasis::Normative,
    absent_reason: "No modal dialog is present in the capture.",
};

/// Runs the check.
pub fn run(ctx: &Ctx<'_>) -> Vec<Finding> {
    let Some(v) = ctx.primary.as_ref() else {
        return Vec::new();
    };
    let dom = v.dom;
    let Some(focus_walk) = v.focus else {
        return Vec::new();
    };
    // Find modal dialogs.
    let modal_dialogs: Vec<usize> = dom
        .nodes
        .iter()
        .filter(|n| n.node_type == 1 && is_modal_dialog(n) && v.visible(n.index))
        .map(|n| n.index)
        .collect();
    if modal_dialogs.is_empty() {
        return Vec::new();
    }
    // Build set of descendant indices for each modal dialog iteratively.
    let mut dialog_descendants: HashSet<usize> = HashSet::new();
    for &dialog_idx in &modal_dialogs {
        dialog_descendants.insert(dialog_idx);
        collect_descendants_iterative(v, dialog_idx, &mut dialog_descendants);
    }
    let mut out = Vec::new();
    // Check each focus stop.
    for stop in &focus_walk.stops {
        let backend_id = stop.backend_node_id;
        let Some(dom_idx) = v.dom_index(backend_id) else {
            continue;
        };
        if !dialog_descendants.contains(&dom_idx) {
            let instance = v.selector(dom_idx);
            let expected = "focus stays within modal dialog";
            let observed = json!({
                "tag": dom.nodes.get(dom_idx).map(|n| n.tag.as_str()).unwrap_or("?"),
                "name": &stop.name,
                "issue": "focus_escapes_modal",
            });
            out.push(finding(&INFO, v, instance, State::Fail, expected, observed));
        }
    }
    // If no fails and we had at least one focus walk to verify → Pass.
    if out.is_empty() {
        let dialog_selector = v.selector(modal_dialogs[0]);
        let expected = "focus stays within modal dialog";
        let observed = json!({
            "tags_inside_focus_walk": focus_walk.stops.len(),
            "state": "all_stops_contained",
        });
        out.push(finding(
            &INFO,
            v,
            dialog_selector,
            State::Pass,
            expected,
            observed,
        ));
    }
    out
}

/// Returns true if the node is a modal dialog.
fn is_modal_dialog(node: &diligent_capture::DomNode) -> bool {
    let role = node
        .attributes
        .iter()
        .find(|(k, _)| k == "role")
        .map(|(_, v)| v.as_str());
    let aria_modal = node
        .attributes
        .iter()
        .find(|(k, _)| k == "aria-modal")
        .map(|(_, v)| v.as_str());
    matches!(role, Some("dialog" | "alertdialog")) && aria_modal == Some("true")
}

/// Collects all descendant indices of a node into the set without recursion.
/// Uses the CaptureView children API to avoid full DOM scans per level.
/// Guards against parent cycles by only pushing nodes not already visited.
fn collect_descendants_iterative(
    view: &CaptureView<'_>,
    root_idx: usize,
    set: &mut HashSet<usize>,
) {
    let mut stack = view.children(root_idx).to_vec();
    while let Some(next) = stack.pop() {
        if !set.insert(next) {
            continue; // already seen — potential cycle, skip further expansion
        }
        stack.extend(view.children(next).iter().copied().rev());
    }
}
