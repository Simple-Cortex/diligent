//! The self-check must be silent on every recorded capture: a warning there is a real engine
//! defect or a bad rule.

use std::path::{Path, PathBuf};

use std::process::Command;

use diligent_assess::self_check::MAX_LISTED;
use diligent_assess::{assess_set, cli, AssessOptions};
use diligent_capture::CaptureSet;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Set for the child process that runs the command line, so its stderr can be read.
const CHILD_DIR: &str = "DILIGENT_SELF_CHECK_CAPTURE";
const CONFLICTS: usize = MAX_LISTED + 10;

/// Image inputs with a checkbox role and only the browser's default name, "Submit". The default is
/// not an authored name, so `BRW-AX-NAME-REQUIRED` fails each one while `BRW-LABEL-ASSOC` passes
/// its non-empty name: this capture must warn.
fn write_conflicting_capture(dir: &Path) {
    let node = |index: usize, tag: &str, attributes: Value, parent: Option<usize>| {
        json!({
            "index": index, "node_type": if index == 0 { 9 } else { 1 }, "tag": tag,
            "attributes": attributes, "text": null, "parent": parent,
            "backend_node_id": index + 1,
            "bounding_box": { "x": 0.0, "y": 0.0, "width": 20.0, "height": 20.0 },
            "styles": { "display": "block" }
        })
    };
    let mut nodes = vec![
        node(0, "#document", json!([]), None),
        node(1, "html", json!([]), Some(0)),
        node(2, "body", json!([]), Some(1)),
    ];
    let mut ax = Vec::new();
    for _ in 0..CONFLICTS {
        let input = nodes.len();
        let attributes = json!([["type", "image"], ["role", "checkbox"]]);
        nodes.push(node(input, "input", attributes, Some(2)));
        ax.push(json!({
            "node_id": format!("{}", input + 1), "role": "checkbox", "name": "Submit",
            "name_source": "attribute", "description": null, "value": null,
            "properties": [], "ignored": false, "backend_dom_node_id": input + 1,
            "children": []
        }));
    }
    let dom = json!({ "document_url": "http://example.com", "nodes": nodes }).to_string();
    let ax = json!({ "nodes": ax }).to_string();
    std::fs::create_dir_all(dir).unwrap();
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
}

#[test]
fn a_contradictory_capture_lists_the_cap_counts_all_and_prints_each_listed_warning() {
    if let Ok(dir) = std::env::var(CHILD_DIR) {
        let dir = PathBuf::from(dir);
        let args = [
            "--capture".to_string(),
            dir.display().to_string(),
            "--out".to_string(),
            dir.join("out").display().to_string(),
        ];
        let _ = cli(&args);
        return;
    }
    let dir = std::env::temp_dir().join(format!("diligent-self-check-{}", std::process::id()));
    write_conflicting_capture(&dir);
    let set = CaptureSet::load(&dir).expect("capture loads");
    let summary = assess_set(&set, &AssessOptions::default())
        .expect("assess")
        .summary;
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_contradictory_capture_lists_the_cap_counts_all_and_prints_each_listed_warning",
            "--nocapture",
        ])
        .env(CHILD_DIR, &dir)
        .output()
        .expect("child runs");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(summary.self_check_warnings.len(), MAX_LISTED);
    assert_eq!(summary.self_check_warning_count, CONFLICTS);
    let stderr = String::from_utf8_lossy(&child.stderr);
    let printed: Vec<&str> = stderr
        .lines()
        .filter(|l| l.starts_with("self-check: "))
        .collect();
    assert_eq!(printed.len(), MAX_LISTED, "{stderr}");
    for (line, warning) in printed.iter().zip(&summary.self_check_warnings) {
        assert_eq!(*line, format!("self-check: {}", warning.message));
    }
}

#[test]
fn every_recorded_capture_assesses_without_self_check_warnings() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/a11y/captures");
    let dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .expect("captures directory")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    assert!(!dirs.is_empty(), "no recorded captures");
    let mut problems = Vec::new();
    let mut checked = 0_usize;
    for dir in &dirs {
        let set = match CaptureSet::load(dir) {
            Ok(set) => set,
            Err(e) => {
                problems.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        for component in [false, true] {
            let opts = AssessOptions {
                component,
                ..AssessOptions::default()
            };
            let report = assess_set(&set, &opts).expect("assess");
            for w in &report.summary.self_check_warnings {
                problems.push(format!("{}: {:?} {}", dir.display(), w.kind, w.message));
            }
        }
        checked += 1;
    }
    println!("self-check: {checked} of {} recorded captures", dirs.len());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
