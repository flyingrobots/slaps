//! Reduce local attempt observations for one plan revision.
use crate::{Plan, PlanError};
use std::collections::BTreeMap;

/// Caller-assigned plan revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Revision(pub u64);
/// Attempt number within a task, starting at one.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Number(pub u64);
/// Identity of the external action, unique within a revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Action(pub u64);

/// Claimed identity on an incoming observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Attempt<'a> {
    /// Plan containing this task.
    pub revision: Revision,
    /// Task ID in the plan.
    pub task: &'a str,
    /// Sequence within the task.
    pub number: Number,
    /// Action recorded before acknowledgment.
    pub action: Action,
}

/// The observed phase of an attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Phase {
    /// An action is outstanding.
    Requested,
    /// The worker acknowledged the action.
    Running,
    /// Progress depends on an external event.
    Waiting,
    /// Work failed and needs an explicit retry.
    Failed,
    /// Work succeeded and satisfies dependencies.
    Completed,
}

/// One local observation in delivery order.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Event<'a> {
    /// Stable identifier unique across the input log.
    pub id: u64,
    /// Claimed attempt and action.
    pub attempt: Attempt<'a>,
    /// Observed phase.
    pub phase: Phase,
}

/// Reason a distinct observation had no effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Rejection {
    /// Same event ID with a different payload.
    EventConflict,
    /// Different plan revision.
    WrongRevision,
    /// Task absent from the plan.
    UnknownTask,
    /// Missing prerequisite.
    Blocked,
    /// No matching request.
    MissingRequest,
    /// Another action or reused action ID.
    ActionConflict,
    /// An older attempt has been replaced.
    Superseded,
    /// Attempt numbers must be consecutive.
    OutOfSequence,
    /// The attempt has already ended.
    Terminal,
    /// A retry cannot replace an unconfirmed or running action.
    Outstanding,
}

/// Reconstructed attempts and outstanding work.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct State<'a> {
    history: BTreeMap<&'a str, Vec<Event<'a>>>,
    rejected: Vec<(Event<'a>, Rejection)>,
    eligible: Vec<String>,
}

impl<'a> State<'a> {
    /// Last observation per attempt, oldest first. Only the last attempt is current.
    pub fn history(&self, task: &str) -> &[Event<'a>] {
        self.history.get(task).map_or(&[], Vec::as_slice)
    }
    /// Rejected records in first delivery order.
    pub fn rejections(&self) -> &[(Event<'a>, Rejection)] {
        &self.rejected
    }
    /// Sorted ready tasks with no attempt yet.
    pub fn eligible(&self) -> &[String] {
        &self.eligible
    }
}

/// Compute local state from ordered observations.
///
/// # Errors
/// Returns a plan error if validation fails or the history is too large.
pub fn reduce<'a>(
    _plan: &Plan,
    _revision: Revision,
    _events: &[Event<'a>],
) -> Result<State<'a>, PlanError> {
    Ok(State::default())
}
