#![allow(
    clippy::unwrap_used,
    reason = "test failures show the unexpected result"
)]
use serde_json::json;
use slaps::batch::{
    Batch, BatchError,
    Resource::{Lock, Pool},
    Schedule, Wait, select,
};
use slaps::{Plan, PlanError, ready};

fn roots(ids: &[&str]) -> Plan {
    let tasks: Vec<_> = ids
        .iter()
        .map(|id| json!({"id":id,"predecessors":[]}))
        .collect();
    serde_json::from_value(json!({"tasks":tasks,"completed":[]})).unwrap()
}

#[test]
fn lock_conflicts_leave_both_capacity_and_other_locks_available() {
    let schedule = Schedule {
        resources: [
            (
                "cpu",
                Pool {
                    capacity: 2,
                    used: 0,
                },
            ),
            ("disk", Lock { held: false }),
            ("usb", Lock { held: false }),
        ]
        .into(),
        requirements: [
            ("A", [("usb", 1)].into()),
            ("B", [("cpu", 2), ("disk", 1), ("usb", 1)].into()),
            ("C", [("disk", 1), ("cpu", 2)].into()),
        ]
        .into(),
        ..Schedule::default()
    };
    for order in [
        ["A", "B", "C"],
        ["A", "C", "B"],
        ["B", "A", "C"],
        ["B", "C", "A"],
        ["C", "A", "B"],
        ["C", "B", "A"],
    ] {
        assert_eq!(
            select(&roots(&order), &schedule).unwrap(),
            Batch {
                selected: vec!["A", "C"],
                waiting: [("B", Wait::Locked("usb"))].into()
            },
            "{order:?}"
        );
    }
}

#[test]
fn existing_occupancy_and_withheld_attempts_are_independent() {
    let schedule = Schedule {
        resources: [
            (
                "cpu",
                Pool {
                    capacity: u32::MAX,
                    used: u32::MAX - 1,
                },
            ),
            ("usb", Lock { held: true }),
        ]
        .into(),
        requirements: [
            ("A", [("cpu", 1)].into()),
            ("B", [("cpu", 2)].into()),
            ("C", [("cpu", 1)].into()),
            ("D", [("usb", 1)].into()),
            ("E", [("cpu", 1)].into()),
        ]
        .into(),
        withheld: ["A"].into(),
    };
    let plan = roots(&["A", "B", "C", "D", "E", "F"]);
    assert_eq!(
        select(&plan, &schedule).unwrap(),
        Batch {
            selected: vec!["C", "F"],
            waiting: [
                ("A", Wait::Withheld),
                (
                    "B",
                    Wait::Capacity {
                        resource: "cpu",
                        needed: 2,
                        available: 1
                    }
                ),
                ("D", Wait::Locked("usb")),
                (
                    "E",
                    Wait::Capacity {
                        resource: "cpu",
                        needed: 1,
                        available: 0
                    }
                ),
            ]
            .into()
        }
    );
}

#[test]
fn selection_preserves_structural_readiness() {
    let plan=Plan::from_json(br#"{"tasks":[{"id":"A","predecessors":[]},{"id":"B","predecessors":["A"]}],"completed":[]}"#).unwrap();
    assert_eq!(select(&plan, &Schedule::default()).unwrap().selected, ["A"]);
    assert_eq!(ready(&plan).unwrap(), ["A"]);
}

#[test]
fn impossible_requirements_even_on_blocked_tasks_reject_the_whole_snapshot() {
    let plan=Plan::from_json(br#"{"tasks":[{"id":"A","predecessors":[]},{"id":"B","predecessors":["A"]}],"completed":[]}"#).unwrap();
    for (resource, amount) in [
        (
            Pool {
                capacity: 3,
                used: 0,
            },
            4,
        ),
        (Lock { held: true }, 2),
        (Lock { held: false }, 0),
    ] {
        let schedule = Schedule {
            resources: [("r", resource)].into(),
            requirements: [("B", [("r", amount)].into())].into(),
            ..Schedule::default()
        };
        assert!(
            matches!(
                select(&plan, &schedule),
                Err(BatchError::Impossible {
                    task: "B",
                    resource: "r",
                    ..
                })
            ),
            "{resource:?} {amount}"
        );
    }
}

#[test]
fn invalid_pool_snapshots_are_rejected() {
    for (capacity, used) in [(0, 0), (1, 2)] {
        let schedule = Schedule {
            resources: [("r", Pool { capacity, used })].into(),
            ..Schedule::default()
        };
        assert!(matches!(
            select(&roots(&[]), &schedule),
            Err(BatchError::InvalidPool { resource: "r", .. })
        ));
    }
}

#[test]
fn unknown_references_are_rejected() {
    let plan = roots(&["A"]);
    let mut schedule = Schedule {
        withheld: ["Z"].into(),
        ..Schedule::default()
    };
    assert_eq!(select(&plan, &schedule), Err(BatchError::UnknownTask("Z")));
    schedule.withheld.clear();
    schedule.requirements.insert("Z", [].into());
    assert_eq!(select(&plan, &schedule), Err(BatchError::UnknownTask("Z")));
    schedule.requirements = [("A", [("r", 1)].into())].into();
    assert_eq!(
        select(&plan, &schedule),
        Err(BatchError::UnknownResource("r"))
    );
}

#[test]
fn invalid_graph_rejects_the_batch() {
    assert_eq!(
        select(&roots(&["A", "A"]), &Schedule::default()),
        Err(BatchError::Plan(PlanError::Duplicate("task", "A".into())))
    );
}

#[test]
fn small_pools_match_a_wider_integer_model() {
    for capacity in 1_u32..=8 {
        for used in 0..=capacity {
            for demand in 1..=capacity {
                let schedule = Schedule {
                    resources: [("r", Pool { capacity, used })].into(),
                    requirements: ["A", "B", "C"]
                        .map(|id| (id, [("r", demand)].into()))
                        .into(),
                    ..Schedule::default()
                };
                let plan = roots(&["A", "B", "C"]);
                let batch = select(&plan, &schedule).unwrap();
                // With equal costs the largest fitting prefix is the unique greedy answer.
                let expected = (1..=3_u64)
                    .filter(|n| u64::from(used) + n * u64::from(demand) <= u64::from(capacity))
                    .count();
                assert_eq!(batch.selected.len(), expected, "{schedule:?}");
                assert_eq!(batch.waiting.len(), 3 - expected, "{schedule:?}");
            }
        }
    }
}
