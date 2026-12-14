#![allow(clippy::expect_used, reason = "fixtures must be valid")]
use slaps::Plan;
use slaps::attempts::{Action, Attempt, Event, Number, Phase, Rejection, Revision, State, reduce};

const BUILD: Attempt<'static> = Attempt {
    revision: Revision(5),
    task: "build",
    number: Number(1),
    action: Action(27),
};
const RETRY: Attempt<'static> = Attempt {
    number: Number(2),
    action: Action(28),
    ..BUILD
};

fn event(id: u64, attempt: Attempt<'static>, phase: Phase) -> Event<'static> {
    Event { id, attempt, phase }
}

fn replay(events: &[Event<'static>]) -> State<'static> {
    let plan = Plan::from_json(
        br#"{"tasks":[
        {"id":"test","predecessors":["build"]},
        {"id":"lint","predecessors":[]},
        {"id":"build","predecessors":[]}
    ],"completed":[]}"#,
    )
    .expect("valid plan");
    reduce(&plan, Revision(5), events).expect("bounded history")
}

#[test]
fn interrupted_before_acknowledgment_preserves_the_outstanding_action() {
    let request = event(1, BUILD, Phase::Requested);
    let state = replay(&[request]);
    assert_eq!(state.history("build"), [request]);
    assert_eq!(state.eligible(), ["lint"]);
}

#[test]
fn interrupted_wait_holds_only_its_own_branch() {
    let wait = event(2, BUILD, Phase::Waiting);
    let state = replay(&[event(1, BUILD, Phase::Requested), wait]);
    assert_eq!(state.eligible(), ["lint"]);
    assert_eq!(state.history("build"), [wait]);
}

#[test]
fn failed_attempt_needs_explicit_retry() {
    let failure = event(2, BUILD, Phase::Failed);
    let state = replay(&[event(1, BUILD, Phase::Requested), failure]);
    assert_eq!(state.eligible(), ["lint"]);
    assert_eq!(state.history("build"), [failure]);
}

#[test]
fn only_retry_completion_unlocks_the_successor() {
    let failure = event(2, BUILD, Phase::Failed);
    let completion = event(4, RETRY, Phase::Completed);
    let state = replay(&[
        event(1, BUILD, Phase::Requested),
        failure,
        event(3, RETRY, Phase::Requested),
        completion,
    ]);
    assert_eq!(state.eligible(), ["lint", "test"]);
    assert_eq!(state.history("build"), [failure, completion]);
    assert_eq!(state.rejections(), []);
}

#[test]
fn late_completion_cannot_replace_the_retry() {
    let wait = event(2, BUILD, Phase::Waiting);
    let retry = event(3, RETRY, Phase::Requested);
    let late = event(4, BUILD, Phase::Completed);
    let state = replay(&[event(1, BUILD, Phase::Requested), wait, retry, late]);
    assert_eq!(state.rejections(), [(late, Rejection::Superseded)]);
    assert_eq!(state.history("build"), [wait, retry]);
    assert_eq!(state.eligible(), ["lint"]);
}

#[test]
fn missing_request_remains_rejected_on_duplicate_delivery() {
    let early = event(1, BUILD, Phase::Completed);
    let request = event(2, BUILD, Phase::Requested);
    let state = replay(&[early, request, early]);
    assert_eq!(state.rejections(), [(early, Rejection::MissingRequest)]);
    assert_eq!(state.history("build"), [request]);
}

#[test]
fn conflicting_identifiers_never_advance_an_attempt() {
    let request = event(1, BUILD, Phase::Requested);
    let alias = event(1, BUILD, Phase::Completed);
    let foreign = event(
        2,
        Attempt {
            revision: Revision(6),
            ..BUILD
        },
        Phase::Completed,
    );
    let wrong = event(
        3,
        Attempt {
            action: Action(5),
            ..BUILD
        },
        Phase::Completed,
    );
    let stolen = event(
        4,
        Attempt {
            task: "lint",
            ..BUILD
        },
        Phase::Requested,
    );
    let state = replay(&[request, alias, foreign, wrong, stolen]);
    assert_eq!(
        state.rejections(),
        [
            (alias, Rejection::EventConflict),
            (foreign, Rejection::WrongRevision),
            (wrong, Rejection::ActionConflict),
            (stolen, Rejection::ActionConflict)
        ]
    );
    assert_eq!(state.history("build"), [request]);
    assert_eq!(state.eligible(), ["lint"]);
}

#[test]
fn blocked_requests_and_terminal_reversals_are_rejected() {
    let blocked = event(
        1,
        Attempt {
            task: "test",
            action: Action(42),
            ..BUILD
        },
        Phase::Requested,
    );
    let completion = event(3, BUILD, Phase::Completed);
    let reversal = event(4, BUILD, Phase::Failed);
    let state = replay(&[
        blocked,
        event(2, BUILD, Phase::Requested),
        completion,
        reversal,
    ]);
    assert_eq!(
        state.rejections(),
        [
            (blocked, Rejection::Blocked),
            (reversal, Rejection::Terminal)
        ]
    );
    assert_eq!(state.eligible(), ["lint", "test"]);
}

#[test]
fn replaying_any_record_preserves_the_complete_result() {
    let trace = [
        event(1, BUILD, Phase::Requested),
        event(2, BUILD, Phase::Running),
        event(3, BUILD, Phase::Waiting),
        event(4, RETRY, Phase::Requested),
        event(5, BUILD, Phase::Completed),
        event(6, RETRY, Phase::Completed),
    ];
    let expected = replay(&trace);
    assert_eq!(
        expected.rejections(),
        [(event(5, BUILD, Phase::Completed), Rejection::Superseded)]
    );
    for (index, &record) in trace.iter().enumerate() {
        for position in index.saturating_add(1)..=trace.len() {
            let mut duplicated = trace.to_vec();
            duplicated.insert(position, record);
            assert_eq!(
                replay(&duplicated),
                expected,
                "record={index} position={position}"
            );
        }
    }
}

#[test]
fn a_retry_cannot_skip_a_request_or_replace_unacknowledged_work() {
    let skipped = event(1, RETRY, Phase::Requested);
    let request = event(2, BUILD, Phase::Requested);
    let premature = event(3, RETRY, Phase::Requested);
    let missing = event(4, RETRY, Phase::Completed);
    let state = replay(&[skipped, request, premature, missing]);
    assert_eq!(
        state.rejections(),
        [
            (skipped, Rejection::OutOfSequence),
            (premature, Rejection::Outstanding),
            (missing, Rejection::MissingRequest)
        ]
    );
    assert_eq!(state.history("build"), [request]);
}

#[test]
fn snapshot_completions_are_final_and_unknown_tasks_stay_outside_the_plan() {
    let plan =
        Plan::from_json(br#"{"tasks":[{"id":"build","predecessors":[]}],"completed":["build"]}"#)
            .expect("valid plan");
    let request = event(1, BUILD, Phase::Requested);
    let unknown = event(
        2,
        Attempt {
            task: "unknown",
            ..BUILD
        },
        Phase::Requested,
    );
    let state = reduce(&plan, Revision(5), &[request, unknown]).expect("valid plan");
    assert_eq!(
        state.rejections(),
        [
            (request, Rejection::Terminal),
            (unknown, Rejection::UnknownTask)
        ]
    );
    assert_eq!(state.eligible(), Vec::<String>::new());
}

#[test]
fn failed_attempt_cannot_be_completed_by_a_late_update() {
    let failure = event(2, BUILD, Phase::Failed);
    let late = event(3, BUILD, Phase::Completed);
    let state = replay(&[event(1, BUILD, Phase::Requested), failure, late]);
    assert_eq!(state.rejections(), [(late, Rejection::Terminal)]);
    assert_eq!(state.history("build"), [failure]);
    assert_eq!(state.eligible(), ["lint"]);
}

#[test]
fn excess_deliveries_reject_the_entire_log() {
    use slaps::attempts::{MAX_EVENTS, ReduceError};
    let plan = Plan::from_json(br#"{"tasks":[],"completed":[]}"#).expect("valid plan");
    let events = vec![event(1, BUILD, Phase::Requested); MAX_EVENTS + 1];
    assert_eq!(
        reduce(&plan, Revision(5), &events),
        Err(ReduceError::TooManyEvents)
    );
}

#[test]
fn completion_of_last_parent_allows_a_new_request_in_the_same_log() {
    let plan = Plan::from_json(
        br#"{"tasks":[
        {"id":"test","predecessors":["build","lint"]},
        {"id":"lint","predecessors":[]},
        {"id":"build","predecessors":[]}
    ],"completed":["lint"]}"#,
    )
    .expect("valid plan");
    let child = event(
        3,
        Attempt {
            task: "test",
            action: Action(50),
            ..BUILD
        },
        Phase::Requested,
    );
    let events = [
        event(1, BUILD, Phase::Requested),
        event(2, BUILD, Phase::Completed),
        child,
    ];
    let state = reduce(&plan, Revision(5), &events).expect("valid plan");
    assert_eq!(state.history("test"), [child]);
    assert_eq!(state.eligible(), Vec::<String>::new());
}
