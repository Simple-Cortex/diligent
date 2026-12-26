//! Cross-checks the findings of one assessment for contradictions in Diligent's own output.
//!
//! [`verify`] reads findings after corroboration and returns warnings. A warning says that the
//! engine contradicted itself; it never says anything about the site, and it never changes a
//! finding, a result row or an exit code. A "context" is a viewport and a media mode.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::checks::{self, clip};
use crate::model::{CheckBasis, Finding, State};

/// Most warnings listed in the summary; the count keeps the full number.
pub const MAX_LISTED: usize = 50;

const AX_NAME: &str = "BRW-AX-NAME-REQUIRED";
const LABEL_ASSOC: &str = "BRW-LABEL-ASSOC";
const INSTANCE_CHARS: usize = 200;
const MESSAGE_CHARS: usize = 400;

/// Which invariant was broken. The declaration order is the output order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Two or more findings share check, instance, rules, context, state and observed facts.
    DuplicateFinding,
    /// One check says both `pass` and `fail` for one instance, rule list and context.
    ConflictingStates,
    /// A `fail` names no rule.
    FailWithoutRule,
    /// A `fail` comes from a check whose basis is not normative.
    FailNotNormative,
    /// A `fail` rests on no capture file.
    FailWithoutEvidence,
    /// The two name checks disagree about one instance.
    NameConflict,
}

/// One contradiction found in the engine's output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    /// Which invariant was broken.
    pub kind: Kind,
    /// One line about Diligent's own output.
    pub message: String,
    /// The checks involved.
    pub check_ids: Vec<&'static str>,
    /// Instance selector, clipped and without control characters.
    pub instance: String,
}

/// Viewport (width, height, device pixel ratio bits) and media mode.
type Context<'a> = (Option<(u32, u32, u64)>, Option<&'a str>);

fn context(f: &Finding) -> Context<'_> {
    (
        f.viewport.map(|v| (v.width, v.height, v.dpr.to_bits())),
        f.media.as_deref(),
    )
}

/// Bidi controls reorder how a line reads in a terminal or log.
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Selectors and media names come from the audited page and its capture: clip them and keep
/// control and bidi characters away from terminals and logs.
fn clean(text: &str, max: usize) -> String {
    clip(text, max)
        .chars()
        .map(|c| {
            if c.is_control() || is_bidi_control(c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn warning(
    kind: Kind,
    check_ids: Vec<&'static str>,
    instance: &str,
    (viewport, media): Context<'_>,
    what: &str,
) -> Warning {
    let instance = clean(instance, INSTANCE_CHARS);
    let size = viewport.map_or_else(|| "no viewport".to_string(), |(w, h, _)| format!("{w}x{h}"));
    let message = format!(
        "Diligent {what} on {instance} ({size}, {})",
        media.unwrap_or("no media")
    );
    Warning {
        kind,
        message: clean(&message, MESSAGE_CHARS),
        check_ids,
        instance,
    }
}

#[derive(Default)]
struct Seen {
    pass: bool,
    fail: bool,
}

impl Seen {
    fn add(&mut self, state: State) {
        self.pass |= state == State::Pass;
        self.fail |= state == State::Fail;
    }
}

/// Returns every contradiction among `findings`, ordered by kind, check ids and instance.
pub fn verify(findings: &[Finding]) -> Vec<Warning> {
    let mut out = Vec::new();
    let mut identical = BTreeMap::new();
    let mut states = BTreeMap::new();
    let mut names: BTreeMap<(&str, Context<'_>), (Seen, Seen)> = BTreeMap::new();
    for f in findings {
        let instance = f.instance.as_str();
        let ctx = context(f);
        // The rules are part of both keys: a check that emits one row per rule may repeat the
        // same facts for each, or pass one rule and fail another.
        let rules = f.wcag.as_slice();
        identical
            .entry((
                f.check_id,
                instance,
                rules,
                ctx,
                f.state,
                f.observed.to_string(),
            ))
            .and_modify(|n| *n += 1)
            .or_insert(1_usize);
        states
            .entry((f.check_id, instance, rules, ctx))
            .or_insert_with(Seen::default)
            .add(f.state);
        if f.check_id == AX_NAME {
            names.entry((instance, ctx)).or_default().0.add(f.state);
        } else if f.check_id == LABEL_ASSOC {
            names.entry((instance, ctx)).or_default().1.add(f.state);
        }
        if f.state != State::Fail {
            continue;
        }
        let id = f.check_id;
        let mut broken = |kind, what: &str| {
            out.push(warning(kind, vec![id], instance, ctx, what));
        };
        if f.wcag.is_empty() {
            broken(
                Kind::FailWithoutRule,
                &format!("emitted a fail from {id} that names no rule"),
            );
        }
        if checks::basis(id) != Some(CheckBasis::Normative) {
            broken(
                Kind::FailNotNormative,
                &format!("emitted a fail from {id}, whose basis is not normative,"),
            );
        }
        if f.evidence.is_empty() {
            broken(
                Kind::FailWithoutEvidence,
                &format!("emitted a fail from {id} with no evidence"),
            );
        }
    }
    for ((id, instance, _, ctx, state, _), n) in identical {
        if n > 1 {
            let what = format!("emitted {n} identical {} results from {id}", state.as_str());
            out.push(warning(
                Kind::DuplicateFinding,
                vec![id],
                instance,
                ctx,
                &what,
            ));
        }
    }
    for ((id, instance, _, ctx), seen) in states {
        if seen.pass && seen.fail {
            let what = format!("emitted both pass and fail from {id}");
            out.push(warning(
                Kind::ConflictingStates,
                vec![id],
                instance,
                ctx,
                &what,
            ));
        }
    }
    // Either direction means one check is wrong about the name. They do not read it identically:
    // `BRW-AX-NAME-REQUIRED` does not count an image input's default name as authored, while
    // `BRW-LABEL-ASSOC` accepts any non-empty name.
    // `BRW-LABEL-ASSOC` only fails on a missing name, so every one of its fails is about that.
    for ((instance, ctx), (ax, label)) in names {
        if (ax.fail && label.pass) || (ax.pass && label.fail) {
            let what = format!("disagreed with itself: {AX_NAME} and {LABEL_ASSOC} differ");
            out.push(warning(
                Kind::NameConflict,
                vec![AX_NAME, LABEL_ASSOC],
                instance,
                ctx,
                &what,
            ));
        }
    }
    out.sort_by(|a, b| {
        (a.kind, &a.check_ids, &a.instance, &a.message).cmp(&(
            b.kind,
            &b.check_ids,
            &b.instance,
            &b.message,
        ))
    });
    out
}

#[cfg(test)]
mod tests {
    use diligent_capture::Viewport;
    use serde_json::json;

    use super::*;
    use crate::model::EvidenceKey;

    const HEURISTIC_ID: &str = "BRW-NOT-A-CHECK";

    fn finding(check_id: &'static str, state: State) -> Finding {
        let viewport = Viewport {
            width: 1280,
            height: 800,
            dpr: 1.0,
        };
        Finding {
            check_id,
            state,
            instance: "input#a".to_string(),
            expected: json!("x"),
            observed: json!({ "name": "" }),
            limitations: Vec::new(),
            evidence: vec![EvidenceKey {
                kind: "dom_snapshot",
                viewport,
                media: Some("screen".to_string()),
            }],
            wcag: vec!["A11Y-4.1.2"],
            viewport: Some(viewport),
            media: Some("screen".to_string()),
            corroboration: None,
            corroboration_scope: None,
        }
    }

    fn kinds(findings: &[Finding]) -> Vec<Kind> {
        verify(findings).iter().map(|w| w.kind).collect()
    }

    fn in_print(mut f: Finding) -> Finding {
        f.media = Some("print".to_string());
        f
    }

    #[test]
    fn identical_findings_are_one_duplicate_warning_per_group() {
        let f = finding(AX_NAME, State::Pass);
        assert_eq!(kinds(&[f.clone(), f.clone(), f]), [Kind::DuplicateFinding]);
    }

    #[test]
    fn findings_differing_in_observed_or_context_are_not_duplicates() {
        let f = finding(AX_NAME, State::Pass);
        let mut other = f.clone();
        other.observed = json!({ "name": "b" });
        assert!(kinds(&[f.clone(), other, in_print(f)]).is_empty());
    }

    #[test]
    fn pass_and_fail_from_one_check_conflict() {
        let pair = [finding(AX_NAME, State::Pass), finding(AX_NAME, State::Fail)];
        assert_eq!(kinds(&pair), [Kind::ConflictingStates]);
    }

    #[test]
    fn needs_review_beside_fail_or_another_context_is_not_a_conflict() {
        let fail = finding(AX_NAME, State::Fail);
        let mut review = finding(AX_NAME, State::NeedsReview);
        review.observed = json!(1);
        let pass = in_print(finding(AX_NAME, State::Pass));
        assert!(kinds(&[fail, review, pass]).is_empty());
    }

    #[test]
    fn one_row_per_rule_is_neither_a_duplicate_nor_a_conflict() {
        // The shape of `BRW-FED-IDENTIFIER`: the same facts repeated for FED-03 to FED-10.
        let with = |state, rule| {
            let mut f = finding(AX_NAME, state);
            f.wcag = vec![rule];
            f
        };
        let rows = [
            with(State::NotTested, "FED-03"),
            with(State::NotTested, "FED-04"),
            with(State::Pass, "FED-05"),
            with(State::Fail, "FED-06"),
        ];
        assert!(kinds(&rows).is_empty());
    }

    #[test]
    fn fail_with_no_rule_warns_and_pass_does_not() {
        let mut f = finding(AX_NAME, State::Fail);
        f.wcag.clear();
        assert_eq!(kinds(&[f.clone()]), [Kind::FailWithoutRule]);
        f.state = State::Pass;
        assert!(kinds(&[f]).is_empty());
    }

    #[test]
    fn fail_from_a_non_normative_check_warns_and_needs_review_does_not() {
        assert_eq!(
            kinds(&[finding(HEURISTIC_ID, State::Fail)]),
            [Kind::FailNotNormative]
        );
        assert!(kinds(&[finding(HEURISTIC_ID, State::NeedsReview)]).is_empty());
        let real = checks::all()
            .iter()
            .find(|i| !i.basis.can_fail())
            .expect("a check that cannot fail");
        assert_eq!(
            kinds(&[finding(real.id, State::Fail)]),
            [Kind::FailNotNormative]
        );
    }

    #[test]
    fn fail_with_no_evidence_warns_and_not_tested_does_not() {
        let mut f = finding(AX_NAME, State::Fail);
        f.evidence.clear();
        assert_eq!(kinds(&[f.clone()]), [Kind::FailWithoutEvidence]);
        f.state = State::NotTested;
        assert!(kinds(&[f]).is_empty());
    }

    #[test]
    fn name_checks_disagreeing_either_way_conflict() {
        for (ax, label) in [(State::Fail, State::Pass), (State::Pass, State::Fail)] {
            let got = verify(&[finding(AX_NAME, ax), finding(LABEL_ASSOC, label)]);
            assert_eq!(got.len(), 1, "{ax:?} {label:?}");
            assert_eq!(got[0].kind, Kind::NameConflict);
            assert_eq!(got[0].check_ids, [AX_NAME, LABEL_ASSOC]);
        }
    }

    #[test]
    fn name_checks_agreeing_or_under_review_do_not_conflict() {
        for (ax, label) in [
            (State::Fail, State::Fail),
            (State::Fail, State::NeedsReview),
            (State::Pass, State::Pass),
        ] {
            assert!(kinds(&[finding(AX_NAME, ax), finding(LABEL_ASSOC, label)]).is_empty());
        }
        let other_context = in_print(finding(LABEL_ASSOC, State::Pass));
        assert!(kinds(&[finding(AX_NAME, State::Fail), other_context]).is_empty());
    }

    #[test]
    fn page_text_is_clipped_and_stripped_of_control_characters() {
        let mut f = finding(AX_NAME, State::Fail);
        f.instance = format!("a[id=\"\u{1b}[31m\n{}\"]", "x".repeat(1000));
        f.media = Some("screen\r\u{7}".to_string());
        f.evidence.clear();
        let got = verify(&[f]);
        let w = &got[0];
        assert!(!w.instance.chars().any(char::is_control));
        assert!(!w.message.chars().any(char::is_control));
        assert!(w.instance.chars().count() <= INSTANCE_CHARS + 1);
        assert!(w.message.chars().count() <= MESSAGE_CHARS + 1);
    }

    #[test]
    fn bidi_controls_are_stripped() {
        let bidi = "\u{061C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}";
        let mut f = finding(AX_NAME, State::Fail);
        f.instance = format!("a{bidi}b");
        f.evidence.clear();
        let w = &verify(&[f])[0];
        assert!(!w.instance.chars().any(is_bidi_control));
        assert!(!w.message.chars().any(is_bidi_control));
        assert!(w.instance.starts_with('a') && w.instance.ends_with('b'));
    }

    #[test]
    fn order_does_not_depend_on_input_order_and_findings_are_untouched() {
        let mut findings = vec![finding(LABEL_ASSOC, State::Pass)];
        let mut bad = finding(AX_NAME, State::Fail);
        bad.wcag.clear();
        bad.evidence.clear();
        findings.extend([bad.clone(), bad]);
        let before = format!("{findings:?}");
        let first = verify(&findings);
        assert_eq!(before, format!("{findings:?}"));
        findings.reverse();
        assert_eq!(verify(&findings), first);
        let order: Vec<Kind> = first.iter().map(|w| w.kind).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
        assert_eq!(order.first(), Some(&Kind::DuplicateFinding));
        assert_eq!(order.last(), Some(&Kind::NameConflict));
    }
}
