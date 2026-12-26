//! `SRC-AUTOCOMPLETE-REQUIRED` (informs A11Y-1.3.5).
//!
//! Decides: an `<input>` whose `name` or `id` contains a whole token (split on
//! `_`, `-`, spaces, brackets and camelCase) that implies personal user data
//! carries an `autocomplete` value that is a valid HTML autofill token for that
//! purpose. A valid token passes. A missing value, `on`, `off`, an empty value
//! or an unknown token is reported as needs review, never as a failure: the
//! match is a naming heuristic and cannot know the field's real purpose.
//!
//! Does not decide: whether the chosen token is the best match, whether the
//! field is inside a `<form>`, or whether the field name is well-chosen.

use serde_json::json;

use crate::dom;
use crate::emit::{Emitter, Outcome};
use crate::model::{CheckBasis, CheckInfo, State};

/// Check description.
pub static INFO: CheckInfo = CheckInfo {
    id: "SRC-AUTOCOMPLETE-REQUIRED",
    act: &[],
    informs: &["A11Y-1.3.5"],
    summary: "Inputs collecting user data have an autocomplete token",
    absent_reason: "The document has no inputs matching user-data patterns.",
    basis: CheckBasis::Heuristic,
};

const EXPECTED: &str =
    "input whose name or id implies user data has a valid autocomplete attribute";

/// Patterns that imply a field collects personal user data. Each entry is
/// `(dash_separated_whole_tokens, suggested_token)`; the tokens must appear
/// contiguously among the tokens of the field's `name` or `id`.
const USER_DATA_PATTERNS: &[(&str, &str)] = &[
    ("email", "email"),
    ("e-mail", "email"),
    ("phone", "tel"),
    ("tel", "tel"),
    ("mobile", "tel"),
    ("cell", "tel"),
    ("fullname", "name"),
    ("full-name", "name"),
    ("fname", "given-name"),
    ("firstname", "given-name"),
    ("first-name", "given-name"),
    ("given-name", "given-name"),
    ("lname", "family-name"),
    ("lastname", "family-name"),
    ("last-name", "family-name"),
    ("family-name", "family-name"),
    ("surname", "family-name"),
    ("address", "street-address"),
    ("street", "street-address"),
    ("city", "address-level2"),
    ("state", "address-level1"),
    ("province", "address-level1"),
    ("region", "address-level1"),
    ("zip", "postal-code"),
    ("zipcode", "postal-code"),
    ("postal", "postal-code"),
    ("postcode", "postal-code"),
    ("country", "country"),
    ("card-number", "cc-number"),
    ("cc-number", "cc-number"),
    ("card-exp", "cc-exp"),
    ("cc-exp", "cc-exp"),
    ("expiry", "cc-exp"),
    ("cvc", "cc-csc"),
    ("cvv", "cc-csc"),
    ("csc", "cc-csc"),
    ("username", "username"),
    ("password", "current-password"),
];

/// Tokens that mark a field as a filter or search control, not a data-entry field.
const NON_ENTRY_TOKENS: &[&str] = &["filter", "search", "sort", "query", "facet", "order"];

/// Every autofill field name from the HTML standard.
const AUTOFILL_FIELDS: &[&str] = &[
    "name",
    "honorific-prefix",
    "given-name",
    "additional-name",
    "family-name",
    "honorific-suffix",
    "nickname",
    "username",
    "new-password",
    "current-password",
    "one-time-code",
    "organization-title",
    "organization",
    "street-address",
    "address-line1",
    "address-line2",
    "address-line3",
    "address-level1",
    "address-level2",
    "address-level3",
    "address-level4",
    "country",
    "country-name",
    "postal-code",
    "cc-name",
    "cc-given-name",
    "cc-additional-name",
    "cc-family-name",
    "cc-number",
    "cc-exp",
    "cc-exp-month",
    "cc-exp-year",
    "cc-csc",
    "cc-type",
    "transaction-currency",
    "transaction-amount",
    "language",
    "bday",
    "bday-day",
    "bday-month",
    "bday-year",
    "sex",
    "url",
    "photo",
    "tel",
    "tel-country-code",
    "tel-national",
    "tel-area-code",
    "tel-local",
    "tel-local-prefix",
    "tel-local-suffix",
    "tel-extension",
    "email",
    "impp",
];

/// Input types that do not collect user data for autofill purposes.
const SKIP_TYPES: &[&str] = &[
    "hidden", "submit", "reset", "button", "image", "checkbox", "radio", "file",
];

/// Splits a `name` or `id` into lowercase whole tokens: separators are any
/// non-alphanumeric character, a lower-to-upper case change, and a
/// letter/digit change.
fn name_tokens(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in raw.chars() {
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur).to_ascii_lowercase());
            }
            prev = None;
            continue;
        }
        let boundary = prev.is_some_and(|p| {
            (p.is_ascii_lowercase() && c.is_ascii_uppercase())
                || (p.is_ascii_alphabetic() != c.is_ascii_alphabetic())
        });
        if boundary && !cur.is_empty() {
            out.push(std::mem::take(&mut cur).to_ascii_lowercase());
        }
        cur.push(c);
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur.to_ascii_lowercase());
    }
    out
}

fn matches_pattern(name_or_id: &str) -> Option<&'static str> {
    let tokens = name_tokens(name_or_id);
    if tokens
        .iter()
        .any(|t| NON_ENTRY_TOKENS.contains(&t.as_str()))
    {
        return None;
    }
    for &(pattern, token) in USER_DATA_PATTERNS {
        let want: Vec<&str> = pattern.split('-').collect();
        if tokens
            .windows(want.len())
            .any(|w| w.iter().map(String::as_str).eq(want.iter().copied()))
        {
            return Some(token);
        }
    }
    None
}

/// The detail token of an `autocomplete` value, when the value is a valid
/// autofill expression (optional `section-*`, `shipping`/`billing`,
/// `home|work|mobile|fax|pager`, then one field name).
fn autofill_field(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let mut toks: Vec<&str> = lower.split_whitespace().collect();
    if toks.is_empty() {
        return None;
    }
    let field = toks.pop()?;
    if !AUTOFILL_FIELDS.contains(&field) {
        return None;
    }
    let mut it = toks.into_iter().peekable();
    if it.peek().is_some_and(|t| t.starts_with("section-")) {
        it.next();
    }
    if it
        .peek()
        .is_some_and(|t| matches!(*t, "shipping" | "billing"))
    {
        it.next();
    }
    if it.peek().is_some_and(|t| {
        matches!(*t, "home" | "work" | "mobile" | "fax" | "pager")
            && (field.starts_with("tel") || matches!(field, "email" | "impp"))
    }) {
        it.next();
    }
    if it.next().is_some() {
        return None;
    }
    Some(field.to_string())
}

/// True when the autofill `field` is an acceptable token for the suggested purpose.
fn fits_purpose(suggested: &str, field: &str) -> bool {
    match suggested {
        "tel" => field.starts_with("tel"),
        "name" => matches!(
            field,
            "name"
                | "honorific-prefix"
                | "given-name"
                | "additional-name"
                | "family-name"
                | "honorific-suffix"
                | "nickname"
        ),
        "street-address" => matches!(
            field,
            "street-address" | "address-line1" | "address-line2" | "address-line3"
        ),
        "country" => matches!(field, "country" | "country-name"),
        "cc-exp" => matches!(field, "cc-exp" | "cc-exp-month" | "cc-exp-year"),
        "current-password" => matches!(field, "current-password" | "new-password"),
        other => field == other,
    }
}

/// Runs the check.
pub fn run<'a>(em: &mut Emitter<'a>) {
    let ctx = em.ctx;
    let mut found_any = false;
    for el in ctx.elements.iter().copied() {
        if !dom::is_html(el) {
            continue;
        }
        if dom::tag(el) != "input" {
            continue;
        }
        let ty = dom::input_type(el);
        if SKIP_TYPES.contains(&ty.as_str()) {
            continue;
        }
        if dom::is_hidden(el) || dom::is_disabled(el) {
            continue;
        }
        let name = dom::attr(el, "name").unwrap_or("");
        let id = dom::attr(el, "id").unwrap_or("");
        let pattern_match = matches_pattern(name).or_else(|| matches_pattern(id));
        let Some(suggested) = pattern_match else {
            continue;
        };
        found_any = true;
        let autocomplete = dom::attr(el, "autocomplete");
        let valid_for_purpose = autocomplete
            .and_then(autofill_field)
            .is_some_and(|f| fits_purpose(suggested, &f));
        let has_autocomplete = valid_for_purpose;
        let observed = json!({
            "tag": "input",
            "type": &ty,
            "name": name,
            "id": id,
            "matched_pattern": suggested,
            "autocomplete": autocomplete,
            "valid_autocomplete": has_autocomplete,
        });
        let state = if has_autocomplete {
            State::Pass
        } else {
            State::NeedsReview
        };
        let mut outcome = Outcome::new(state, EXPECTED, observed);
        if !has_autocomplete {
            outcome = outcome.limit(
                "The field was matched by name or id only; its purpose is unknown, so a missing or invalid autocomplete value is a prompt to review, not a verdict.",
            );
        }
        em.emit(&INFO, el, outcome);
    }
    if !found_any {
        em.emit_root(&INFO, Outcome::new(State::NotTested, EXPECTED, json!({})));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_tokens_only() {
        assert_eq!(matches_pattern("hotel"), None);
        assert_eq!(matches_pattern("capacity"), None);
        assert_eq!(matches_pattern("statement_date"), None);
        assert_eq!(matches_pattern("filter_state"), None);
        assert_eq!(matches_pattern("homeTel"), Some("tel"));
        assert_eq!(matches_pattern("billing-address"), Some("street-address"));
        assert_eq!(matches_pattern("user_email"), Some("email"));
    }

    #[test]
    fn valid_tokens_only() {
        assert_eq!(autofill_field("off"), None);
        assert_eq!(autofill_field("on"), None);
        assert_eq!(autofill_field(""), None);
        assert_eq!(autofill_field("emial"), None);
        assert_eq!(autofill_field("work email").as_deref(), Some("email"));
        assert_eq!(
            autofill_field("section-a shipping tel").as_deref(),
            Some("tel")
        );
        assert!(!fits_purpose("tel", "email"));
        assert!(fits_purpose("tel", "tel-national"));
    }
}
