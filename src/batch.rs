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

impl Resource {
    fn capacity(self) -> u32 {
        match self {
            Self::Lock { .. } => 1,
            Self::Pool { capacity, .. } => capacity,
        }
    }

    fn available(self) -> u32 {
        match self {
            Self::Lock { held } => u32::from(!held),
            // The schedule is validated before admission.
            Self::Pool { capacity, used } => capacity.saturating_sub(used),
        }
    }
}

impl<'a> Schedule<'a> {
    fn validate(&self, plan: &Plan) -> Result<(), BatchError<'a>> {
        let Plan(crate::Object(snapshot)) = plan;
        let tasks: BTreeSet<_> = snapshot
            .tasks
            .iter()
            .map(|crate::Object(task)| task.id.0.as_str())
            .collect();
        for &task in self.withheld.iter().chain(self.requirements.keys()) {
            if !tasks.contains(task) {
                return Err(BatchError::UnknownTask(task));
            }
        }
        for (&resource, &state) in &self.resources {
            if let Resource::Pool { capacity, used } = state
                && (capacity == 0 || used > capacity)
            {
                return Err(BatchError::InvalidPool {
                    resource,
                    capacity,
                    used,
                });
            }
        }
        for (&task, demands) in &self.requirements {
            for (&resource, &needed) in demands {
                let capacity = self
                    .resources
                    .get(resource)
                    .ok_or(BatchError::UnknownResource(resource))?
                    .capacity();
                if !(1..=capacity).contains(&needed) {
                    return Err(BatchError::Impossible {
                        task,
                        resource,
                        needed,
                        capacity,
                    });
                }
            }
        }
        Ok(())
    }

    fn admit(
        &self,
        task: &str,
        remaining: &mut BTreeMap<&'a str, u32>,
    ) -> Result<Option<Wait<'a>>, BatchError<'a>> {
        if self.withheld.contains(task) {
            return Ok(Some(Wait::Withheld));
        }
        let Some(demands) = self.requirements.get(task) else {
            return Ok(None);
        };
        // Commit the whole reservation only once every requirement fits.
        let mut changes = Vec::new();
        for (&resource, &needed) in demands {
            let state = self
                .resources
                .get(resource)
                .ok_or(BatchError::UnknownResource(resource))?;
            let available = remaining
                .get(resource)
                .copied()
                .unwrap_or_else(|| state.available());
            let Some(left) = available.checked_sub(needed) else {
                return Ok(Some(match state {
                    Resource::Lock { .. } => Wait::Locked(resource),
                    Resource::Pool { .. } => Wait::Capacity {
                        resource,
                        needed,
                        available,
                    },
                }));
            };
            changes.push((resource, left));
        }
        remaining.extend(changes);
        Ok(None)
    }
}

/// Greedily select ready tasks in ascending task ID order.
///
/// Withheld tasks wait first. Otherwise the first insufficient resource in
/// name order explains a wait. A skipped task consumes nothing. Include
/// existing occupancy separately, even for withheld tasks. This advisory
/// result neither acquires locks nor guarantees a maximum-size batch.
/// Temporary storage scales with the graph and resources. No I/O.
///
/// # Errors
/// Rejects invalid plans, unknown task or resource references, invalid pools,
/// and zero or impossible demands, including those outside the frontier.
///
/// ```
/// use slaps::batch::{select, Resource, Schedule, Wait};
/// let plan = slaps::Plan::from_json(br#"{"tasks":[
///     {"id":"build","predecessors":[]},{"id":"lint","predecessors":[]}
/// ],"completed":[]}"#)?;
/// let schedule = Schedule {
///     resources: [("runner", Resource::Lock { held: true })].into(),
///     requirements: [("build", [("runner", 1)].into())].into(),
///     ..Schedule::default()
/// };
/// let batch = select(&plan, &schedule).unwrap();
/// assert_eq!(batch.selected, ["lint"]);
/// assert_eq!(batch.waiting.get("build"), Some(&Wait::Locked("runner")));
/// # Ok::<(), slaps::DecodeError>(())
/// ```
pub fn select<'a>(plan: &'a Plan, schedule: &Schedule<'a>) -> Result<Batch<'a>, BatchError<'a>> {
    let frontier = crate::ready(plan)?;
    schedule.validate(plan)?;
    let mut batch = Batch::default();
    let mut remaining = BTreeMap::new();
    for task in frontier {
        if let Some(reason) = schedule.admit(task, &mut remaining)? {
            batch.waiting.insert(task, reason);
        } else {
            batch.selected.push(task);
        }
    }
    Ok(batch)
}
