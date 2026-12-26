//! `BRW-PRESENTATIONAL-CHILDREN` on nested owners: one element is never both `pass` and `fail`.

use diligent_assess::{checks, Finding, State};
use diligent_capture::CaptureSet;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Element ids, in document order, with their parent's position in this list (`None` is the body).
type Tree<'a> = &'a [(&'a str, &'a str, Option<usize>)];

fn node(index: usize, tag: &str, attributes: Value, parent: Option<usize>) -> Value {
    json!({
        "index": index,
        "node_type": if index == 0 { 9 } else { 1 },
        "tag": tag,
        "attributes": attributes,
        "text": null,
        "parent": parent,
        "backend_node_id": index + 1,
        "bounding_box": { "x": 0.0, "y": 0.0, "width": 100.0, "height": 20.0 },
        "styles": { "display": "block" }
    })
}

/// Runs the check over `tree` (id, role, parent), with a Tab stop on each position in `stops`.
fn run(name: &str, tree: Tree<'_>, stops: &[usize]) -> Vec<Finding> {
    const FIRST: usize = 3;
    let mut nodes = vec![
        node(0, "#document", json!([]), None),
        node(1, "html", json!([]), Some(0)),
        node(2, "body", json!([]), Some(1)),
    ];
    for (k, (id, role, parent)) in tree.iter().enumerate() {
        let attributes = json!([["id", id], ["role", role], ["tabindex", "0"]]);
        let parent = parent.map_or(2, |p| p + FIRST);
        nodes.push(node(k + FIRST, "span", attributes, Some(parent)));
    }
    let dom = json!({ "document_url": "http://example.com", "nodes": nodes }).to_string();
    let walk = json!({
        "stops": stops.iter().map(|k| json!({
            "backend_node_id": k + FIRST + 1,
            "tag": "span",
            "name": "",
            "had_visible_indicator": null
        })).collect::<Vec<_>>(),
        "terminated_by": "no_focusable"
    })
    .to_string();

    let dir = std::env::temp_dir().join(format!("diligent-pc-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut manifest = Vec::new();
    for (kind, content) in [("dom_snapshot", dom), ("focus_order", walk)] {
        let sha: String = Sha256::digest(content.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        std::fs::write(dir.join(format!("{sha}.json")), &content).unwrap();
        manifest.push(
            json!({
                "evidence_id": sha, "kind": kind,
                "viewport": { "width": 1280, "height": 800, "dpr": 1.0 },
                "media": "baseline", "path": format!("{sha}.json"), "sha256": sha,
                "bytes": content.len(), "captured_at": "2026-10-18T00:00:00Z",
                "final_url": "http://example.com", "collector_version": "0.1.0",
                "protocol_version": "1.1.0"
            })
            .to_string(),
        );
    }
    std::fs::write(dir.join("manifest.jsonl"), manifest.join("\n")).unwrap();
    let set = CaptureSet::load(&dir).expect("capture loads");
    std::fs::remove_dir_all(&dir).unwrap();
    checks::run(&set)
        .into_iter()
        .filter(|f| f.check_id == "BRW-PRESENTATIONAL-CHILDREN")
        .collect()
}

fn states(findings: &[Finding], id: &str) -> Vec<State> {
    let instance = format!("span#{id}");
    findings
        .iter()
        .filter(|f| f.instance == instance)
        .map(|f| f.state)
        .collect()
}

#[test]
fn a_focusable_owner_inside_an_owner_only_fails_and_its_sibling_still_passes() {
    let tree = [
        ("outer", "button", None),
        ("inner", "button", Some(0)),
        ("lone", "button", None),
    ];
    let got = run("nested", &tree, &[0, 1, 2]);
    assert_eq!(states(&got, "inner"), [State::Fail]);
    assert_eq!(states(&got, "lone"), [State::Pass]);
    assert_eq!(got.len(), 2);
}

#[test]
fn a_three_level_nest_gives_each_element_one_row() {
    let tree = [
        ("top", "button", None),
        ("middle", "button", Some(0)),
        ("bottom", "button", Some(1)),
        ("leaf", "img", Some(2)),
    ];
    let got = run("three", &tree, &[0, 1, 2]);
    assert!(states(&got, "top").is_empty());
    assert_eq!(states(&got, "middle"), [State::Fail]);
    assert_eq!(states(&got, "bottom"), [State::Fail]);
    assert_eq!(states(&got, "leaf"), [State::Pass]);
}
