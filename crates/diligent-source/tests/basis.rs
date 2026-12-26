//! Invariants for `CheckInfo::basis`, checked against every HTML fixture under `fixtures/source/`
//! (Diligent-authored) and `fixtures/act/` (kept W3C ACT cases). Some normative checks have their
//! failing example only in the ACT set.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use diligent_source::checks;
use diligent_source::model::CheckBasis;
use diligent_source::{scan_html, SourceRef, State};
use serde_json::Value;

fn fixture_roots() -> [PathBuf; 2] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    [root.join("source"), root.join("act")]
}

fn html_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e == "html") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn informs_is_empty_if_and_only_if_the_basis_is_advisory() {
    for check in checks::all() {
        assert_eq!(
            check.info.informs.is_empty(),
            check.info.basis == CheckBasis::Advisory,
            "{}: informs is empty iff the basis is advisory",
            check.info.id
        );
    }
}

#[test]
fn only_normative_checks_fail_and_each_check_shows_its_negative_state() {
    let basis: BTreeMap<&str, CheckBasis> = checks::all()
        .iter()
        .map(|c| (c.info.id, c.info.basis))
        .collect();
    let files: Vec<PathBuf> = fixture_roots().iter().flat_map(|r| html_files(r)).collect();
    assert!(!files.is_empty(), "no source fixtures");

    let mut failed_on: BTreeSet<String> = BTreeSet::new();
    let mut reviewed_on: BTreeSet<String> = BTreeSet::new();
    let mut problems: Vec<String> = Vec::new();
    for path in &files {
        let html = fs::read_to_string(path).unwrap();
        for f in scan_html(&html, &SourceRef::new(path.to_string_lossy())) {
            let id = f.result.check_id.as_str();
            if f.result.status == State::NeedsReview {
                reviewed_on.insert(id.to_string());
            }
            if f.result.status != State::Fail {
                continue;
            }
            match basis.get(id) {
                Some(b) if b.can_fail() => {
                    failed_on.insert(id.to_string());
                }
                _ => problems.push(format!("{id} emitted fail on {}", path.display())),
            }
        }
    }
    for (id, b) in &basis {
        if b.can_fail() && !failed_on.contains(*id) {
            problems.push(format!("{id}: normative but no fixture makes it fail"));
        }
        if !b.can_fail() && !reviewed_on.contains(*id) {
            problems.push(format!(
                "{id}: cannot fail but no fixture makes it needs_review"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn only_fail_rows_of_listed_checks_carry_the_escalation_flag() {
    let listed = checks::ESCALATION_CHECKS;
    for id in listed {
        let found = checks::all().into_iter().find(|c| c.info.id == *id);
        let info = found
            .unwrap_or_else(|| panic!("{id} is not in the catalog"))
            .info;
        assert_eq!(info.basis, CheckBasis::Normative, "{id}");
    }
    let mut flagged = 0_usize;
    for path in fixture_roots().iter().flat_map(|r| html_files(r)) {
        let html = fs::read_to_string(&path).expect("fixture");
        for f in scan_html(&html, &SourceRef::new(path.to_string_lossy())) {
            let r = f.result;
            let expected = r.status == State::Fail && listed.contains(&r.check_id.as_str());
            let flag = r.extensions["diligent.source"].get("escalation");
            // Exactly `true` on a listed failing row, and no key at all on any other row.
            assert_eq!(
                flag,
                expected.then_some(&Value::Bool(true)),
                "{} {}",
                path.display(),
                r.check_id
            );
            flagged += usize::from(expected);
        }
    }
    assert!(flagged > 0, "no fixture produced an escalation");
}
