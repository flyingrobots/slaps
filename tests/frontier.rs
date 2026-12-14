#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code fails loudly"
)]
use proptest::prelude::*;
use serde_json::{Value, json};
use slaps::{Plan, ready};

fn task(id: &str, parents: &[&str]) -> Value {
    json!({"id":id,"predecessors":parents})
}

fn plan(tasks: &[Value], done: &[&str]) -> Plan {
    serde_json::from_value(json!({"tasks":tasks,"completed":done})).unwrap()
}

#[test]
fn diamond_releases_exactly_the_unblocked_tasks() {
    for (done, want) in [
        (vec![], vec!["A"]),
        (vec!["A"], vec!["B", "C"]),
        (vec!["B", "A"], vec!["C"]),
        (vec!["A", "C", "B"], vec!["D"]),
        (vec!["D", "A", "B", "C"], vec![]),
    ] {
        let tasks = [
            task("D", &["C", "B"]),
            task("B", &["A"]),
            task("C", &["A"]),
            task("A", &[]),
        ];
        let p = plan(&tasks, &done);
        assert_eq!(ready(&p).unwrap(), want, "done={done:?}");
    }
}

#[test]
fn empty_plan_is_valid() {
    assert_eq!(ready(&plan(&[], &[])).unwrap(), Vec::<&str>::new());
}

#[test]
fn disconnected_work_does_not_wait_for_a_whole_wave() {
    let p = plan(&[task("Z", &[]), task("A", &["X"]), task("X", &[])], &["X"]);
    assert_eq!(ready(&p).unwrap(), ["A", "Z"]);
}

#[test]
fn rejects_every_invalid_component_before_returning_work() {
    for (mut tasks, done, cause) in [
        (vec![task("A", &["A"])], vec![], "cycle"),
        (
            vec![task("A", &["B"]), task("B", &["A"])],
            vec!["A", "B"],
            "cycle",
        ),
        (vec![task("A", &["B"])], vec![], "unknown"),
        (vec![task("A", &[])], vec!["B"], "unknown"),
        (vec![task("A", &[]), task("A", &[])], vec![], "duplicate"),
        (vec![task("A", &[])], vec!["A", "A"], "duplicate"),
        (
            vec![task("A", &[]), task("B", &["A", "A"])],
            vec![],
            "duplicate",
        ),
        (
            vec![task("A", &[]), task("B", &["A"])],
            vec!["B"],
            "inconsistent",
        ),
    ] {
        tasks.push(task("free", &[]));
        let error = ready(&plan(&tasks, &done)).unwrap_err().to_string();
        assert!(error.contains(cause), "{cause}: {error}");
    }
}

#[test]
fn enforces_task_and_edge_limits() {
    let mut tasks: Vec<Value> = (0..4096).map(|i| task(&i.to_string(), &[])).collect();
    assert_eq!(ready(&plan(&tasks, &[])).unwrap().len(), 4096);
    tasks.push(task("extra", &[]));
    assert!(
        ready(&plan(&tasks, &[]))
            .unwrap_err()
            .to_string()
            .contains("limit")
    );
    let parents: Vec<_> = (0..128).map(|i| i.to_string()).collect();
    let mut wide: Vec<_> = parents.iter().map(|id| task(id, &[])).collect();
    wide.extend((0..128).map(|i| json!({"id":format!("S{i}"),"predecessors":parents})));
    assert_eq!(ready(&plan(&wide, &[])).unwrap().len(), 128);
    wide.push(task("extra", &["0"]));
    assert!(
        ready(&plan(&wide, &[]))
            .unwrap_err()
            .to_string()
            .contains("limit")
    );
}

proptest! {
    // Topological IDs let a completed prefix serve as a valid cut.
    // The direct predicate supplies an independent oracle for generated DAGs.
    #[test]
    fn input_order_never_changes_the_ready_set(
        masks in prop::collection::vec(any::<u8>(), 1..=8),
        cut in 0usize..=8,
        order in any::<[u8; 8]>(),
    ) {
        let ids: Vec<_> = (0..masks.len()).map(|i| i.to_string()).collect();
        let mut done: Vec<_> = ids.iter().take(cut).map(String::as_str).collect();
        let mut expected = Vec::new();
        let mut tasks = Vec::new();
        for (i, (id, mask)) in ids.iter().zip(masks).enumerate() {
            let mut parents: Vec<_> = ids.iter().take(i).enumerate()
                .filter(|(j, _)| mask & (1 << j) != 0)
                .map(|(_, parent)| parent.as_str())
                .collect();
            if i >= cut && parents.iter().all(|parent| done.contains(parent)) {
                expected.push(id.as_str());
            }
            parents.reverse();
            tasks.push(task(id, &parents));
        }
        let mut by_rank: Vec<_> = order.into_iter().zip(tasks).collect();
        by_rank.sort_by_key(|pair| pair.0);
        let shuffled: Vec<_> = by_rank.into_iter().map(|(_, task)| task).collect();
        done.reverse();
        let p = plan(&shuffled, &done);
        prop_assert_eq!(ready(&p).unwrap(), expected);
    }
}
