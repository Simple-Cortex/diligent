//! `BRW-REDUCED-MOTION` (advisory; informs no success criterion).
//!
//! Decides: an element that animates or transitions in the baseline capture
//! still does so in the reduced-motion capture. Durations of 0.01ms or less
//! (the usual `animation-duration: .01ms !important` reset) count as no
//! animation, and transitions limited to `color`, `background-color` or
//! `opacity` are ignored. Persisting motion is reported as needs review.
//!
//! Does not decide: whether the motion is a vestibular trigger or functional
//! feedback, whether autoplaying video stops, or any WCAG criterion. Motion
//! under reduced motion is 2.3.3 (AAA), which is out of scope, so this check
//! never fails and informs no rule.

use serde_json::json;
use std::collections::HashMap;

use super::{finding, Ctx};
use crate::capture_view::CaptureView;
use crate::model::{CheckBasis, CheckInfo, Finding, State};

/// Media mode name of the reduced-motion capture.
pub const REDUCED_MOTION: &str = "reduced-motion";

/// Check description.
pub const INFO: CheckInfo = CheckInfo {
    id: "BRW-REDUCED-MOTION",
    act: &[],
    informs: &[],
    summary: "Animations and transitions are disabled under prefers-reduced-motion",
    channel: "browser",
    basis: CheckBasis::Advisory,
    absent_reason: "No reduced-motion capture is available for comparison.",
};

/// Durations at or below this many milliseconds are treated as "no motion".
const NEGLIGIBLE_MS: f64 = 0.01;

/// Transition properties that do not move anything on screen.
const QUIET_PROPERTIES: &[&str] = &["color", "background-color", "opacity"];

/// Parses one CSS time value to milliseconds. Returns 0.0 for invalid values.
fn parse_time_ms(value: &str) -> f64 {
    let t = value.trim();
    if let Some(n) = t.strip_suffix("ms") {
        n.trim().parse::<f64>().unwrap_or(0.0)
    } else if let Some(n) = t.strip_suffix('s') {
        n.trim().parse::<f64>().map(|s| s * 1000.0).unwrap_or(0.0)
    } else {
        0.0
    }
}

/// Longest duration in a comma-separated list, in milliseconds.
fn max_duration_ms(value: &str) -> f64 {
    value.split(',').map(parse_time_ms).fold(0.0, f64::max)
}

/// True if the transition-property list contains something other than the quiet set.
fn transition_moves(props: Option<&str>) -> bool {
    match props {
        None => true,
        Some(p) => p
            .split(',')
            .map(|x| x.trim().to_ascii_lowercase())
            .any(|x| !x.is_empty() && !QUIET_PROPERTIES.contains(&x.as_str())),
    }
}

/// Returns true if the node has a perceptible animation or moving transition.
fn has_animation(styles: &std::collections::BTreeMap<String, String>) -> bool {
    let anim = styles
        .get("animation-duration")
        .map_or(0.0, |v| max_duration_ms(v));
    let trans = styles
        .get("transition-duration")
        .map_or(0.0, |v| max_duration_ms(v));
    anim > NEGLIGIBLE_MS
        || (trans > NEGLIGIBLE_MS
            && transition_moves(styles.get("transition-property").map(String::as_str)))
}

/// Runs the check.
pub fn run(ctx: &Ctx<'_>) -> Vec<Finding> {
    let Some(baseline_view) = ctx.primary.as_ref() else {
        return Vec::new();
    };
    let baseline_dom = baseline_view.dom;
    // Find reduced-motion capture at the same viewport.
    let reduced_view = CaptureView::new(ctx.set, baseline_view.viewport, REDUCED_MOTION);
    let Some(reduced_view) = reduced_view else {
        return Vec::new();
    };
    let reduced_dom = reduced_view.dom;
    // Build a backend_node_id → &node lookup so the baseline loop stays O(n).
    let mut by_backend: HashMap<i64, &diligent_capture::DomNode> = HashMap::new();
    for node in &reduced_dom.nodes {
        if let Some(id) = node.backend_node_id {
            by_backend.insert(id, node);
        }
    }
    let mut out = Vec::new();
    let mut found_any = false;
    for node in &baseline_dom.nodes {
        if node.node_type != 1 {
            continue;
        }
        if !has_animation(&node.styles) {
            continue;
        }
        found_any = true;
        // Find corresponding node in reduced-motion capture by backend_node_id.
        let Some(backend_id) = node.backend_node_id else {
            continue;
        };
        let Some(reduced_node) = by_backend.get(&backend_id) else {
            continue;
        };
        {
            let state = if has_animation(&reduced_node.styles) {
                State::NeedsReview
            } else {
                State::Pass
            };
            let instance = baseline_view.selector(node.index);
            let expected = "animation/transition duration is 0s under prefers-reduced-motion";
            let baseline_anim = node
                .styles
                .get("animation-duration")
                .map(|s| s.as_str())
                .unwrap_or("0s");
            let baseline_trans = node
                .styles
                .get("transition-duration")
                .map(|s| s.as_str())
                .unwrap_or("0s");
            let reduced_anim = reduced_node
                .styles
                .get("animation-duration")
                .map(|s| s.as_str())
                .unwrap_or("0s");
            let reduced_trans = reduced_node
                .styles
                .get("transition-duration")
                .map(|s| s.as_str())
                .unwrap_or("0s");
            let observed = json!({
                "baseline_animation_duration": baseline_anim,
                "baseline_transition_duration": baseline_trans,
                "reduced_motion_animation_duration": reduced_anim,
                "reduced_motion_transition_duration": reduced_trans,
            });
            out.push(finding(
                &INFO,
                baseline_view,
                instance,
                state,
                expected,
                observed,
            ));
        }
    }
    if !found_any {
        return Vec::new();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn styles(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn reset_duration_is_not_animation() {
        assert!(!has_animation(&styles(&[(
            "animation-duration",
            "0.00001s"
        )])));
        assert!(!has_animation(&styles(&[("animation-duration", "0.01ms")])));
        assert!(has_animation(&styles(&[("animation-duration", "2s")])));
    }

    #[test]
    fn quiet_transitions_are_ignored() {
        let quiet = styles(&[
            ("transition-duration", "0.3s"),
            ("transition-property", "color, background-color, opacity"),
        ]);
        assert!(!has_animation(&quiet));
        let moving = styles(&[
            ("transition-duration", "0.3s"),
            ("transition-property", "transform"),
        ]);
        assert!(has_animation(&moving));
    }

    #[test]
    fn longest_duration_in_list_counts() {
        assert!(has_animation(&styles(&[("animation-duration", "0s, 1s")])));
    }
}
