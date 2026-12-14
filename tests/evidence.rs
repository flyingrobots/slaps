//! Real CLI processes and a fresh Parley-vous reader share only isolated files.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test code fails loudly")]

use parley_vous::read::{AskerRequest, QueryOptions, QueryOutcome, QueryRequest, WindowRequest};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn invoke(root: &Path, args: &[&str], input: &str, history: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_slaps"));
    cmd.env_clear().current_dir(root).args(args);
    if history {
        cmd.env("PARLEY_VOUS_HISTORY", root.join("history"));
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn records(dir: &Path, forbidden: &str) -> Vec<Value> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "jsonl"))
        .collect();
    files.sort();
    let mut lines = Vec::new();
    for file in files {
        let raw = fs::read_to_string(file).unwrap();
        assert!(!raw.contains(forbidden));
        lines.extend(
            raw.lines()
                .map(|s| serde_json::from_str::<Value>(s).unwrap()),
        );
    }
    lines
}

fn check_run(root: &Path, command: &str, status: u8, forbidden: &str) -> Vec<Value> {
    let receipt = records(&root.join(".parley-vous/receipts"), forbidden);
    let head = receipt.first().unwrap();
    assert_eq!(head["tool"], "slaps");
    assert_eq!(head["resolved"]["command"], command);
    let end = receipt.last().unwrap();
    assert_eq!(end["event"], "end");
    assert_eq!(end["status"], status);
    assert!(head["run"].is_string() && receipt.iter().all(|line| line["run"] == head["run"]));
    receipt
}

fn counts(receipt: &[Value]) -> &Value {
    let summary = receipt
        .iter()
        .find(|line| line["event"] == "result")
        .unwrap();
    let schema = serde_json::from_str(include_str!("../schemas/summary.json")).unwrap();
    jsonschema::validator_for(&schema)
        .unwrap()
        .validate(summary)
        .unwrap();
    &summary["counts"]
}

#[test]
fn human_replay_needs_no_history_or_home() {
    let work = tempfile::tempdir().unwrap();
    let out = invoke(
        work.path(),
        &["replay", "--humanize"],
        include_str!("../examples/replay.json"),
        false,
    );
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, b"Revision 7\nSelected check\nSelected docs\n");
    let receipt = check_run(work.path(), "replay", 0, "build");
    assert_eq!(counts(&receipt), &json!({"selected":2,"unresolved":0}));
    assert!(!work.path().join("history").exists());
}

#[test]
fn malformed_plan_records_failure_without_input() {
    let work = tempfile::tempdir().unwrap();
    let out = invoke(work.path(), &["frontier"], "{secret-marker", true);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, Vec::<u8>::new());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stderr).unwrap()["code"],
        "invalid_input"
    );
    let receipt = check_run(work.path(), "frontier", 2, "secret-marker");
    let error = receipt
        .iter()
        .find(|line| line["event"] == "error")
        .unwrap();
    assert_eq!(error["code"], "slaps.invalid_input");
    assert_eq!(
        records(&work.path().join("history"), "secret-marker"),
        receipt
    );
}

#[test]
fn fresh_reader_finds_the_successful_frontier_in_history() {
    if let Some(history) = std::env::var_os("SLAPS_TEST_READER_HISTORY") {
        return query_history(Path::new(&history));
    }
    let work = tempfile::tempdir().unwrap();
    let input = r#"{"tasks":[{"id":"private-task","predecessors":[]}],"completed":[]}"#;
    let out = invoke(work.path(), &["frontier"], input, true);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["ready"],
        json!(["private-task"])
    );
    let receipt = check_run(work.path(), "frontier", 0, "private-task");
    assert_eq!(counts(&receipt), &json!({"ready":1}));
    let settled = receipt
        .iter()
        .find(|line| line["event"] == "receipt.inputs")
        .unwrap();
    assert_eq!(
        settled["inputs"],
        json!([{"path":"-", "role":"stdin", "sha256":"9b4dcca2414f3e0702b2fa9050bc59ecbe453c737fcaa196be3bf0c04ce81c69"}])
    );
    assert!(settled["inv"].is_string());
    let history = work.path().join("history");
    assert_eq!(records(&history, "private-task"), receipt);
    let reader = tempfile::tempdir().unwrap();
    let read = Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .current_dir(reader.path())
        .env("SLAPS_TEST_READER_HISTORY", history)
        .args([
            "--exact",
            "fresh_reader_finds_the_successful_frontier_in_history",
            "--nocapture",
        ])
        .output()
        .unwrap();
    assert!(read.status.success(), "{read:?}");
    let lens = String::from_utf8(read.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["event"] == "lens")
        .unwrap();
    let ids = lens["records"].as_array().unwrap();
    assert!(
        !ids.is_empty()
            && ids
                .iter()
                .all(|r| r["run"] == receipt.first().unwrap()["run"])
    );
}

fn query_history(history: &Path) {
    let request = QueryRequest {
        asker: Some(AskerRequest {
            tool: Some("inspector".into()),
            ..Default::default()
        }),
        view: Some("everything".into()),
        window: Some(WindowRequest {
            from: Some(json!(0)),
            to: Some(json!(9_007_199_254_740_991_u64)),
        }),
        ..Default::default()
    };
    let options = QueryOptions {
        history: fs::read_dir(history)
            .unwrap()
            .map(|e| e.unwrap().path().to_str().unwrap().to_owned())
            .collect(),
        ..Default::default()
    };
    let answer = parley_vous::Adapter::new()
        .unwrap()
        .query(&request, &options)
        .unwrap();
    assert!(matches!(answer, QueryOutcome::Answered(a) if a.status == 0
        && a.ranking.outcomes.len() == 1
        && a.ranking.outcomes.values().next() == Some(&parley_vous::read::Outcome::Succeeded)));
}
