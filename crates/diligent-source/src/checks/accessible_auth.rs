//! `SRC-ACCESSIBLE-AUTH` (informs A11Y-3.3.8).
//!
//! Decides: every login password field (`input type=password` that is not a
//! `new-password` signup field) keeps a mechanical accommodation: `autocomplete`
//! carries `current-password`, or the same form offers a passwordless
//! alternative (a link or button naming a passkey, biometrics, a magic link or
//! a code). Either one is a `pass`. A field with neither is `needs_review`,
//! whether or not an inline `onpaste` handler blocks paste: the mere absence of
//! an inline handler says nothing about script-based blocking or about whether
//! a password manager fills the field. An inline `onpaste` that calls
//! `preventDefault`, returns false, or calls a function this check cannot read
//! is recorded in the observation. This check never fails.
//!
//! Does not decide: whether a password manager really fills the field, whether
//! paste is blocked by script (only inline `onpaste` is read), whether the
//! passwordless alternative works, or whether the flow asks for another
//! cognitive function test.

use std::collections::{HashMap, HashSet};

use scraper::ElementRef;
use serde_json::json;

use crate::dom;
use crate::emit::{Emitter, Outcome};
use crate::model::{CheckBasis, CheckInfo, State};

/// Check description.
pub static INFO: CheckInfo = CheckInfo {
    id: "SRC-ACCESSIBLE-AUTH",
    act: &[],
    informs: &["A11Y-3.3.8"],
    summary: "Login forms allow password managers or offer passwordless alternatives",
    absent_reason: "No login form (input type=password) found.",
    basis: CheckBasis::Heuristic,
};

const EXPECTED: &str = "login password field allows password-manager fill or paste, or the form offers a passwordless alternative";

/// Text (lowercase) that marks a control as a passwordless alternative.
const ALTERNATIVE_PHRASES: &[&str] = &[
    "passkey",
    "biometric",
    "magic link",
    "email me a link",
    "sign in without password",
    "sign in without a password",
    "use a code",
];

/// Upper bound on characters read from one control when looking for a phrase.
const MAX_CONTROL_TEXT: usize = 400;

fn key(el: ElementRef<'_>) -> usize {
    std::ptr::from_ref(el.value()) as usize
}

fn has_token(value: Option<&str>, token: &str) -> bool {
    value.is_some_and(|v| {
        v.split_ascii_whitespace()
            .any(|t| t.eq_ignore_ascii_case(token))
    })
}

/// What an inline `onpaste` handler does, as far as its text shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InlinePaste {
    /// No handler, or one that neither blocks nor calls anything.
    None,
    /// The handler calls `preventDefault` or returns false.
    Blocks,
    /// The handler calls a function whose body is not visible here.
    Unknown,
}

impl InlinePaste {
    fn label(self) -> &'static str {
        match self {
            InlinePaste::None => "none",
            InlinePaste::Blocks => "blocks",
            InlinePaste::Unknown => "unknown",
        }
    }
}

fn inline_paste(el: ElementRef<'_>) -> InlinePaste {
    let Some(v) = dom::attr(el, "onpaste") else {
        return InlinePaste::None;
    };
    let lower = v.to_ascii_lowercase();
    if lower.contains("return false") || lower.contains("preventdefault") {
        InlinePaste::Blocks
    } else if lower.contains('(') {
        InlinePaste::Unknown
    } else {
        InlinePaste::None
    }
}

fn is_alternative(el: ElementRef<'_>) -> bool {
    if !dom::is_html(el) || !matches!(dom::tag(el), "a" | "button") || dom::is_hidden(el) {
        return false;
    }
    let mut text = String::new();
    for chunk in el.text() {
        if text.len() >= MAX_CONTROL_TEXT {
            break;
        }
        text.push_str(chunk);
        text.push(' ');
    }
    for name in ["aria-label", "title"] {
        if let Some(v) = dom::attr(el, name) {
            text.push_str(v);
            text.push(' ');
        }
    }
    let lower = dom::normalize_ws(&text).to_ascii_lowercase();
    ALTERNATIVE_PHRASES.iter().any(|p| lower.contains(p))
}

/// Runs the check.
pub fn run<'a>(em: &mut Emitter<'a>) {
    let ctx = em.ctx;

    // One linear pass in document order. A parent always precedes its
    // children, so each element's nearest form is its parent's, looked up in
    // the map filled so far. No recursion and no per-element ancestor walk.
    let mut form_of: HashMap<usize, Option<usize>> = HashMap::with_capacity(ctx.elements.len());
    let mut forms_with_alternative: HashSet<usize> = HashSet::new();
    let mut loose_alternative = false;
    let mut password_fields: Vec<(ElementRef<'a>, Option<usize>)> = Vec::new();
    let mut signup_fields = 0usize;

    for el in ctx.elements.iter().copied() {
        let enclosing = if dom::is_html(el) && dom::tag(el) == "form" {
            Some(key(el))
        } else {
            dom::parent_el(el).and_then(|p| form_of.get(&key(p)).copied().flatten())
        };
        form_of.insert(key(el), enclosing);

        if !dom::is_html(el) {
            continue;
        }
        if dom::tag(el) == "input" && dom::input_type(el) == "password" {
            if dom::is_hidden(el) || dom::is_disabled(el) {
                continue;
            }
            let autocomplete = dom::attr(el, "autocomplete");
            if has_token(autocomplete, "new-password")
                && !has_token(autocomplete, "current-password")
            {
                signup_fields += 1;
                continue;
            }
            password_fields.push((el, enclosing));
        } else if is_alternative(el) {
            match enclosing {
                Some(f) => {
                    forms_with_alternative.insert(f);
                }
                None => loose_alternative = true,
            }
        }
    }

    if password_fields.is_empty() {
        em.emit_root(
            &INFO,
            Outcome::new(
                State::NotTested,
                EXPECTED,
                json!({ "signup_password_fields": signup_fields }),
            ),
        );
        return;
    }

    for (el, form) in password_fields {
        let autocomplete = dom::attr(el, "autocomplete");
        let autocomplete_current = has_token(autocomplete, "current-password");
        let paste = inline_paste(el);
        let alternative = match form {
            Some(f) => forms_with_alternative.contains(&f),
            None => loose_alternative,
        };
        let ok = autocomplete_current || alternative;
        let observed = json!({
            "tag": "input",
            "type": "password",
            "autocomplete": autocomplete,
            "autocomplete_current_password": autocomplete_current,
            "inline_onpaste": paste.label(),
            "passwordless_alternative": alternative,
            "in_form": form.is_some(),
        });
        // Source review cannot see script-based paste blocking, so every result carries the same limit.
        let state = if ok { State::Pass } else { State::NeedsReview };
        let outcome = Outcome::new(state, EXPECTED, observed).limit(
            "Only inline onpaste handlers and control text are read; script-based paste blocking and the real sign-in flow need a person.",
        );
        em.emit(&INFO, el, outcome);
    }
}
