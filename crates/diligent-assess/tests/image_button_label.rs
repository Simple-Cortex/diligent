//! `BRW-AX-NAME-REQUIRED` on image buttons: the browser's name source decides whether a name
//! that no attribute authored counts.

use diligent_assess::{checks, State};
use diligent_capture::CaptureSet;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// One node under the body: tag and attributes.
type Node<'a> = (&'a str, Value);

fn input(id: &str) -> Node<'static> {
    ("input", json!([["type", "image"], ["id", id]]))
}

/// The browser's name for one image button and where it took it from.
type AxName<'a> = (&'a str, Option<&'a str>);

const DEFAULT: AxName<'static> = ("Submit", Some("attribute"));

fn labelled(name: &str) -> AxName<'_> {
    (name, Some("relatedElement"))
}

/// The state of each image button, in document order, given the browser's name for each.
fn states(name: &str, body: &[Node<'_>], names: &[AxName<'_>]) -> Vec<State> {
    const FIRST: usize = 3;
    let node = |index: usize, tag: &str, attributes: &Value, parent: usize| {
        json!({
            "index": index, "node_type": 1,
            "tag": tag, "attributes": attributes, "text": null, "parent": parent,
            "backend_node_id": index + 1,
            "bounding_box": null, "styles": {}
        })
    };
    let mut nodes = vec![
        json!({ "index": 0, "node_type": 9, "tag": "#document", "attributes": [], "text": null,
                "parent": null, "backend_node_id": 1, "bounding_box": null, "styles": {} }),
        node(1, "html", &json!([]), 0),
        node(2, "body", &json!([]), 1),
    ];
    for (k, (tag, attributes)) in body.iter().enumerate() {
        nodes.push(node(k + FIRST, tag, attributes, 2));
    }
    let buttons = body.iter().enumerate().filter(|(_, n)| n.0 == "input");
    let ax: Vec<Value> = buttons
        .zip(names)
        .map(|((k, _), (name, source))| {
            json!({
                "node_id": format!("{k}"), "role": "button", "name": name,
                "name_source": source, "description": null, "value": null, "properties": [],
                "ignored": false, "backend_dom_node_id": k + FIRST + 1, "children": []
            })
        })
        .collect();
    assert_eq!(ax.len(), names.len(), "one name per input");

    let dom = json!({ "document_url": "http://example.com", "nodes": nodes }).to_string();
    let ax = json!({ "nodes": ax }).to_string();
    let dir = std::env::temp_dir().join(format!("diligent-ibl-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut manifest = Vec::new();
    for (kind, content) in [("dom_snapshot", dom), ("ax_tree", ax)] {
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
        .filter(|f| f.check_id == "BRW-AX-NAME-REQUIRED")
        .map(|f| f.state)
        .collect()
}

#[test]
fn a_name_from_another_element_passes() {
    let got = states("related", &[input("a")], &[labelled("Search")]);
    assert_eq!(got, [State::Pass]);
}

#[test]
fn a_label_reading_submit_is_an_authored_name() {
    let got = states("submit", &[input("a")], &[labelled("Submit")]);
    assert_eq!(got, [State::Pass]);
}

#[test]
fn the_browser_default_fails() {
    let got = states("default", &[input("a")], &[DEFAULT]);
    assert_eq!(got, [State::Fail]);
}

#[test]
fn an_empty_name_from_another_element_fails() {
    // Hidden or empty label text: Chrome computes an empty name.
    let got = states("hidden", &[input("a")], &[labelled("")]);
    assert_eq!(got, [State::Fail]);
}

#[test]
fn without_a_name_source_the_attributes_decide() {
    let body = [
        input("a"),
        ("input", json!([["type", "image"], ["alt", "Go"]])),
    ];
    let got = states("unknown", &body, &[("Submit", None), ("Go", None)]);
    assert_eq!(got, [State::Fail, State::Pass]);
}
