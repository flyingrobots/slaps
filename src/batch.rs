//! Advisory resource selection for a validated frontier.
use crate::{Plan, PlanError};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// A named resource and its occupancy before the batch.
#[derive(Clone, Copy, Debug)]
pub enum Resource {
    /// An exclusive resource. Request exactly one unit.
    Lock {
        /// Whether an external worker holds the lock.
        held: bool,
    },
    /// A pool of interchangeable units.
    Pool {
        /// Positive total number of units.
        capacity: u32,
        /// Units already occupied, at most the total.
        used: u32,
    },
}

/// Resource snapshot for one plan. Missing requirements cost nothing.
#[derive(Debug, Default)]
pub struct Schedule<'a> {
    /// Resource names share one case-sensitive namespace.
    pub resources: BTreeMap<&'a str, Resource>,
    /// Task ID to resource name to positive demand in units.
    pub requirements: BTreeMap<&'a str, BTreeMap<&'a str, u32>>,
    /// Tasks to exclude, for example attempts already in progress.
    pub withheld: BTreeSet<&'a str>,
}

/// A single reason a ready task must wait.
#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Wait<'a> {
    /// Excluded by the caller.
    Withheld,
    /// Another worker or an earlier selection holds the named lock.
    Locked(&'a str),
    /// The request exceeds the units left.
    Capacity {
        /// Name of the pool.
        resource: &'a str,
        /// Units requested.
        needed: u32,
        /// Units free when the task was considered.
        available: u32,
    },
}

/// A partition of all ready tasks.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Batch<'a> {
    /// Compatible tasks in ascending ID order.
    pub selected: Vec<&'a str>,
    /// Each skipped task and its first blocker.
    pub waiting: BTreeMap<&'a str, Wait<'a>>,
}

/// Input failures that invalidate the entire batch.
#[derive(Debug, Error, Eq, PartialEq)]
#[non_exhaustive]
pub enum BatchError<'a> {
    /// Invalid graph or completions.
    #[error(transparent)]
    Plan(#[from] PlanError),
    /// Undeclared task in the schedule.
    #[error("unknown task {0}")]
    UnknownTask(&'a str),
    /// Requirement for an undeclared resource.
    #[error("unknown resource {0}")]
    UnknownResource(&'a str),
    /// Pool has no capacity or more occupied units than total.
    #[error("invalid pool {resource} with {used} used of {capacity}")]
    InvalidPool {
        /// Pool name.
        resource: &'a str,
        /// Declared total.
        capacity: u32,
        /// Occupied units.
        used: u32,
    },
    /// A demand outside the resource's supported range.
    #[error("task {task} requests {needed} units of {resource}, expected 1 through {capacity}")]
    Impossible {
        /// Requesting task.
        task: &'a str,
        /// Resource name.
        resource: &'a str,
        /// Requested amount.
        needed: u32,
        /// Total units, one for a lock.
        capacity: u32,
    },
}

/// Select an advisory batch.
///
/// # Errors
/// Reject invalid plans and schedules.
pub fn select<'a>(_plan: &'a Plan, _schedule: &Schedule<'a>) -> Result<Batch<'a>, BatchError<'a>> {
    Ok(Batch::default())
}
