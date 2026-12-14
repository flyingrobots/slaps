//! Reconstruct attempts for one plan revision without dispatching work.
//!
//! Record a request before sending an action. Keep its identity across worker
//! updates. A matching completion can arrive even if the acknowledgment was
//! lost. A retry needs a fresh action and the next attempt number after a
//! wait or failure. It leaves the previous attempt in history.
//!
//! Feed observations in delivery order. Exact repeats have no effect, even
//! after rejection. The first record reserves its event ID. Review rejections
//! before acting on eligibility. This reducer cannot detect a truncated log
//! or verify the caller's binding between the plan and its revision.
//!
//! ```
//! use slaps::attempts::{Action, Attempt, Event, Number, Phase, Revision, reduce};
//! let plan = slaps::Plan::from_json(br#"{"tasks":[{"id":"build","predecessors":[]}],"completed":[]}"#)?;
//! let attempt = Attempt { revision: Revision(1), task: "build", number: Number(1), action: Action(7) };
//! let request = Event { id: 10, attempt, phase: Phase::Requested };
//! let state = reduce(&plan, Revision(1), &[request])?;
//! assert_eq!(state.history("build"), [request]);
//! assert_eq!(state.eligible(), Vec::<String>::new());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
use crate::{Object, Plan, PlanError, ready};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// Maximum number of deliveries, including repeats, per reduction.
pub const MAX_EVENTS: usize = 65_536;

/// Errors that prevent reconstruction of the entire history.
#[derive(Debug, Error, Eq, PartialEq)]
#[non_exhaustive]
pub enum ReduceError {
    /// Invalid base plan.
    #[error(transparent)]
    Plan(#[from] PlanError),
    /// Input log exceeded the delivery limit.
    #[error("history exceeds {MAX_EVENTS} deliveries")]
    TooManyEvents,
}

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
#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Deserialize, serde::Serialize,
)]
#[serde(rename_all = "lowercase")]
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

struct Dependencies<'a> {
    done: BTreeSet<&'a str>,
    pending: BTreeMap<&'a str, BTreeSet<&'a str>>,
    children: BTreeMap<&'a str, Vec<&'a str>>,
}

impl<'a> Dependencies<'a> {
    fn new(plan: &'a Plan) -> Result<Self, PlanError> {
        ready(plan)?;
        let Plan(Object(snapshot)) = plan;
        let done: BTreeSet<_> = snapshot.completed.iter().map(|id| id.0.as_str()).collect();
        // Track each unresolved edge once. Repeated blocked requests must not
        // rescan a long list of predecessors.
        let mut pending = BTreeMap::new();
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for Object(task) in &snapshot.tasks {
            let id = task.id.0.as_str();
            let mut parents = BTreeSet::new();
            for parent in &task.predecessors {
                let name = parent.0.as_str();
                if !done.contains(name) {
                    parents.insert(name);
                    children.entry(name).or_default().push(id);
                }
            }
            pending.insert(id, parents);
        }
        Ok(Self {
            done,
            pending,
            children,
        })
    }

    fn check(&self, task: &str) -> Result<(), Rejection> {
        match self.pending.get(task) {
            None => Err(Rejection::UnknownTask),
            Some(_) if self.done.contains(task) => Err(Rejection::Terminal),
            Some(parents) if !parents.is_empty() => Err(Rejection::Blocked),
            Some(_) => Ok(()),
        }
    }

    fn complete(&mut self, task: &'a str) {
        self.done.insert(task);
        for child in self.children.remove(task).unwrap_or_default() {
            if let Some(parents) = self.pending.get_mut(child) {
                parents.remove(task);
            }
        }
    }
}

/// Compute local state from ordered observations. Allocates storage proportional
/// to the plan and log. Event task names remain borrowed.
///
/// # Errors
/// Rejects invalid plans and logs longer than [`MAX_EVENTS`]. Individual
/// observation failures appear in [`State::rejections`].
pub fn reduce<'a>(
    plan: &Plan,
    revision: Revision,
    events: &[Event<'a>],
) -> Result<State<'a>, ReduceError> {
    if events.len() > MAX_EVENTS {
        return Err(ReduceError::TooManyEvents);
    }
    let mut dependencies = Dependencies::new(plan)?;
    let mut state = State::default();
    let mut deliveries = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut actions = BTreeSet::new();
    for &event in events {
        // Remember rejected deliveries too. A later request must never
        // turn an earlier, uncorrelated completion into success.
        if !deliveries.insert(event) {
            continue;
        }
        let task = event.attempt.task;
        let result = if !ids.insert(event.id) {
            Err(Rejection::EventConflict)
        } else if event.attempt.revision != revision {
            Err(Rejection::WrongRevision)
        } else {
            dependencies
                .check(task)
                .and_then(|()| state.apply(event, &mut actions))
        };
        match result {
            Err(reason) => state.rejected.push((event, reason)),
            Ok(()) if event.phase == Phase::Completed => dependencies.complete(task),
            Ok(()) => {}
        }
    }
    for (id, parents) in dependencies.pending {
        if !dependencies.done.contains(id) && !state.history.contains_key(id) && parents.is_empty()
        {
            state.eligible.push(id.to_owned());
        }
    }
    Ok(state)
}

impl<'a> State<'a> {
    fn apply(&mut self, event: Event<'a>, actions: &mut BTreeSet<Action>) -> Result<(), Rejection> {
        let attempt = event.attempt;
        let current = self
            .history
            .get_mut(attempt.task)
            .and_then(|records| records.last_mut());
        if event.phase == Phase::Requested {
            let next = match current {
                None => Some(1),
                Some(previous) if matches!(previous.phase, Phase::Failed | Phase::Waiting) => {
                    previous.attempt.number.0.checked_add(1)
                }
                Some(_) => return Err(Rejection::Outstanding),
            };
            if next != Some(attempt.number.0) {
                return Err(Rejection::OutOfSequence);
            }
            if !actions.insert(attempt.action) {
                return Err(Rejection::ActionConflict);
            }
            self.history.entry(attempt.task).or_default().push(event);
            return Ok(());
        }
        let previous = current.ok_or(Rejection::MissingRequest)?;
        if attempt.number < previous.attempt.number {
            return Err(Rejection::Superseded);
        }
        if attempt.number > previous.attempt.number {
            return Err(Rejection::MissingRequest);
        }
        if attempt.action != previous.attempt.action {
            return Err(Rejection::ActionConflict);
        }
        if previous.phase == Phase::Failed {
            return Err(Rejection::Terminal);
        }
        *previous = event;
        Ok(())
    }
}
