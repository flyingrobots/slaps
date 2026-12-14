use super::{call, checked};
use serde_json::{Value, json};
use slaps::{
    Plan,
    attempts::{Action, Attempt, Event, Number, Phase, Revision, reduce},
    batch::{Resource, Schedule, select},
};

const RECORD: &str = include_str!("../../examples/replay.json");

fn interrupted(count: usize) -> Value {
    let mut evidence: Value = serde_json::from_str(RECORD).unwrap();
    evidence["events"].as_array_mut().unwrap().truncate(count);
    evidence["event_count"] = json!(count);
    evidence
}

fn compare_restart(count: usize, expected: &[&str]) {
    let evidence = interrupted(count);
    // The uninterrupted coordinator sees typed observations and maintains its
    // own completion snapshot. No replay decoder participates in this oracle.
    let attempt = Attempt {
        revision: Revision(7),
        task: "build",
        number: Number(1),
        action: Action(42),
    };
    let events: Vec<_> = [
        (20, Phase::Requested),
        (30, Phase::Running),
        (10, Phase::Waiting),
        (40, Phase::Completed),
    ]
    .into_iter()
    .take(count)
    .map(|(id, phase)| Event { id, attempt, phase })
    .collect();
    let mut snapshot = evidence["plan"].clone();
    let plan: Plan = serde_json::from_value(snapshot.clone()).unwrap();
    let state = reduce(&plan, Revision(7), &events).unwrap();
    assert!(state.rejections().is_empty());
    let mut schedule = Schedule {
        resources: [
            (
                "runner",
                Resource::Pool {
                    capacity: 2,
                    used: 1,
                },
            ),
            ("index", Resource::Lock { held: true }),
        ]
        .into(),
        requirements: [
            ("check", [("runner", 1)].into()),
            ("test", [("runner", 1)].into()),
            ("lint", [("index", 1)].into()),
        ]
        .into(),
        ..Schedule::default()
    };
    let unresolved = if state.history("build").last().unwrap().phase == Phase::Completed {
        snapshot["completed"] = json!(["prepare", "build"]);
        json!([])
    } else {
        schedule.withheld.insert("build");
        json!([evidence["events"].as_array().unwrap().last().unwrap()])
    };
    let current: Plan = serde_json::from_value(snapshot).unwrap();
    let next = select(&current, &schedule).unwrap();
    assert_eq!(next.selected, expected);

    let input = evidence.to_string();
    let first = call(&["replay"], &input);
    assert!(
        first.status.success() && first.stderr.is_empty(),
        "{first:?}"
    );
    assert_eq!(
        checked(&first.stdout, "replay"),
        json!({
            "_schema":{"id":"slaps.replay","version":"1.0.0"},"event":"replay",
            "revision":7,"selected":next.selected,"unresolved":unresolved
        })
    );
    assert_eq!(call(&["replay"], &input), first);
}

#[test]
fn before_acknowledgment() {
    compare_restart(1, &["docs", "test"]);
}
#[test]
fn during_run() {
    compare_restart(2, &["docs", "test"]);
}
#[test]
fn during_wait() {
    compare_restart(3, &["docs", "test"]);
}
#[test]
fn after_completion() {
    compare_restart(4, &["check", "docs"]);
}

fn rejects(input: &str) {
    let out = call(&["replay"], input);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(checked(&out.stderr, "error")["code"], "invalid_input");
}

#[test]
fn rejects_torn_and_short_histories() {
    rejects(RECORD.trim_end().strip_suffix('}').unwrap());
    let mut short = interrupted(3);
    short["event_count"] = json!(4);
    rejects(&short.to_string());
}

#[test]
fn rejects_ambiguous_observations() {
    for field in ["id", "action", "revision", "number"] {
        let mut record = interrupted(4);
        record["events"][1][field] = json!(20);
        rejects(&record.to_string());
    }
    for field in ["resources", "requirements"] {
        let mut record = interrupted(4);
        let duplicate = record[field][0].clone();
        record[field].as_array_mut().unwrap().push(duplicate);
        rejects(&record.to_string());
    }
}

#[test]
fn failed_action_needs_explicit_retry() {
    let mut record = interrupted(2);
    record["events"][1]["phase"] = json!("failed");
    let out = call(&["replay"], &record.to_string());
    assert!(out.status.success());
    let result = checked(&out.stdout, "replay");
    assert_eq!(result["selected"], json!(["docs", "test"]));
    assert_eq!(result["unresolved"], json!([record["events"][1]]));
}
