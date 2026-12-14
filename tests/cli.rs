#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code fails loudly"
)]
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn call(args: &[&str], input: &str) -> Output {
    let work = tempfile::tempdir().unwrap();
    let mut p = Command::new(env!("CARGO_BIN_EXE_slaps"))
        .env_clear()
        .current_dir(work.path())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !input.is_empty() {
        p.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    }
    p.wait_with_output().unwrap()
}

fn checked(data: &[u8], event: &str) -> Value {
    let s = std::str::from_utf8(data).unwrap();
    assert_eq!(
        s.lines().count(),
        1,
        "expected one {event} record, received {s}"
    );
    let v: Value = serde_json::from_str(s).unwrap();
    assert_eq!(v.get("event"), Some(&json!(event)));
    let schema: Value =
        serde_json::from_slice(&std::fs::read(format!("schemas/{event}.json")).unwrap()).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    validator.validate(&v).unwrap();
    v
}

#[test]
fn frontier_matches_the_library() {
    let input = r#"{"tasks":[{"id":"Z","predecessors":[]},{"id":"A","predecessors":["B"]},{"id":"B","predecessors":[]}],"completed":["B"]}"#;
    let out = call(&["frontier"], input);
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let p = serde_json::from_str(input).unwrap();
    let record = checked(&out.stdout, "frontier");
    assert_eq!(record["ready"], json!(slaps::ready(&p).unwrap()));
    assert_eq!(record["ready"], json!(["A", "Z"]));
}

#[test]
fn rejects_invalid_input_without_partial_stdout() {
    for (args, input, code) in [
        ("frontier", "{", "invalid_input"),
        ("frontier", "[[],[]]", "invalid_input"),
        (
            "frontier",
            r#"{"tasks":[["A",[]]],"completed":[]}"#,
            "invalid_input",
        ),
        (
            "frontier",
            r#"{"tasks":[],"completed":[],"tasks":[]}"#,
            "invalid_input",
        ),
        (
            "frontier",
            r#"{"tasks":[],"completed":[],"extra":true}"#,
            "invalid_input",
        ),
        (
            "frontier",
            r#"{"tasks":[{"id":"bad id","predecessors":[]}],"completed":[]}"#,
            "invalid_input",
        ),
        (
            "frontier",
            r#"{"tasks":[{"id":"free","predecessors":[]},{"id":"loop","predecessors":["loop"]}],"completed":[]}"#,
            "invalid_plan",
        ),
        ("no-such-command", "", "usage"),
    ] {
        let out = call(&[args], input);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert_eq!(out.stdout, Vec::<u8>::new());
        assert_eq!(checked(&out.stderr, "error")["code"], code);
    }
}

#[test]
fn refuses_input_beyond_one_mibibyte() {
    let value = r#"{"tasks":[],"completed":[]}"#;
    let input = value.to_owned() + &" ".repeat(1_048_576 - value.len());
    assert!(call(&["frontier"], &input).status.success());
    let out = call(&["frontier"], &(input + " "));
    assert_eq!(checked(&out.stderr, "error")["code"], "too_large");
}

#[test]
fn help_and_schema_identify_all_machine_contracts() {
    for (args, event) in [
        (vec!["--help"], "help"),
        (vec!["frontier", "--help"], "help"),
        (vec!["replay", "--help"], "help"),
        (vec!["--schema"], "schema"),
    ] {
        let out = call(&args, "");
        assert!(out.status.success() && out.stderr.is_empty());
        let v = checked(&out.stdout, event);
        for key in ["frontier", "plan", "replay", "error", "help", "schema"] {
            let published: Value =
                serde_json::from_slice(&std::fs::read(format!("schemas/{key}.json")).unwrap())
                    .unwrap();
            assert_eq!(v["schemas"][key], published);
        }
    }
}

#[test]
fn human_help_is_explicit() {
    for option in ["--human", "--humanize"] {
        let out = call(&[option, "--help"], "");
        assert!(out.status.success() && out.stderr.is_empty());
        assert!(
            String::from_utf8(out.stdout)
                .unwrap()
                .contains("slaps frontier")
        );
    }
}

fn assert_output_failure(stdout: Stdio, human: bool) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_slaps"));
    let work = tempfile::tempdir().unwrap();
    cmd.env_clear().current_dir(work.path());
    if human {
        cmd.arg("--human");
    }
    let out = cmd.arg("--help").stdout(stdout).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    if human {
        assert_eq!(out.stderr, b"could not write standard output\n");
    } else {
        let error = checked(&out.stderr, "error");
        assert_eq!(error["code"], "io");
        assert_eq!(error["message"], "could not write standard output");
    }
}

#[test]
fn reports_closed_output_pipe() {
    for human in [false, true] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        assert_output_failure(writer.into(), human);
    }
}

#[cfg(unix)]
#[test]
fn reports_read_only_output_descriptor() {
    for human in [false, true] {
        let file = std::fs::File::open("Cargo.toml").unwrap();
        assert_output_failure(file.into(), human);
    }
}

#[path = "cli/replay.rs"]
mod replay;
