//! Recover one advisory decision from a complete offline observation.
use crate::{
    Id, MAX_BYTES, Object, Plan,
    attempts::{Action, Attempt, Event, Number, Phase, ReduceError, Revision, reduce},
    batch::{Resource, Schedule, select},
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
#[non_exhaustive]
/// Evidence failures that prevent returning any part of a batch.
pub enum ReplayError {
    /// Input larger than the snapshot byte limit.
    #[error("input exceeds {MAX_BYTES} bytes")]
    TooLarge,
    /// Invalid JSON or unsupported evidence shape.
    #[error("expected replay evidence with plan, resources, requirements and events")]
    Decode(#[source] serde_json::Error),
    /// The revision of the evidence format is unsupported.
    #[error("unsupported replay format version")]
    Version,
    /// The recorded delivery count disagrees with the log.
    #[error("incomplete or inconsistent delivery count")]
    Count,
    /// Invalid graph or excessive deliveries.
    #[error(transparent)]
    Reduction(#[from] ReduceError),
    /// An observation requires reconciliation.
    #[error("reconcile rejected event {0} before replay")]
    Rejected(u64),
    /// Conflicting or invalid scheduling evidence.
    #[error("check resource observations and task requirements")]
    Schedule,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    version: u32,
    revision: u64,
    plan: Plan,
    resources: Vec<Object<Observation>>,
    requirements: Vec<Object<Demand>>,
    event_count: u32,
    events: Vec<Object<Delivery>>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Observation {
    Lock { name: Id, held: bool },
    Pool { name: Id, capacity: u32, used: u32 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Demand {
    task: Id,
    resource: Id,
    units: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// A recorded delivery with its full attempt identity.
pub struct Delivery {
    /// Event ID within this revision.
    pub id: u64,
    /// Plan revision.
    pub revision: u64,
    /// Task ID.
    pub task: String,
    /// Attempt number.
    pub number: u64,
    /// Action ID.
    pub action: u64,
    /// Last observed phase.
    #[serde(deserialize_with = "phase_name")]
    pub phase: Phase,
}

// Serde also accepts externally tagged unit variants such as {"completed":null}.
fn phase_name<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Phase, D::Error> {
    use serde::de::IntoDeserializer;
    Phase::deserialize(String::deserialize(decoder)?.into_deserializer())
}

impl Delivery {
    fn event(&self) -> Event<'_> {
        Event {
            id: self.id,
            attempt: Attempt {
                revision: Revision(self.revision),
                task: &self.task,
                number: Number(self.number),
                action: Action(self.action),
            },
            phase: self.phase,
        }
    }
}

#[derive(Debug)]
/// A proposal with outstanding actions held for reconciliation.
pub struct Decision {
    /// Plan revision.
    pub revision: u64,
    /// Resource-compatible next tasks in task ID order.
    pub selected: Vec<String>,
    /// Current non-completed attempts in task ID order.
    pub unresolved: Vec<Delivery>,
}

fn schedule<'a>(
    resources: &'a [Object<Observation>],
    requirements: &'a [Object<Demand>],
) -> Result<Schedule<'a>, ReplayError> {
    let mut schedule = Schedule::default();
    for Object(observation) in resources {
        let (name, resource) = match observation {
            Observation::Lock { name, held } => (name, Resource::Lock { held: *held }),
            Observation::Pool {
                name,
                capacity,
                used,
            } => (
                name,
                Resource::Pool {
                    capacity: *capacity,
                    used: *used,
                },
            ),
        };
        if schedule.resources.insert(&name.0, resource).is_some() {
            return Err(ReplayError::Schedule);
        }
    }
    for Object(demand) in requirements {
        let claims = schedule.requirements.entry(&demand.task.0).or_default();
        if claims.insert(&demand.resource.0, demand.units).is_some() {
            return Err(ReplayError::Schedule);
        }
    }
    Ok(schedule)
}

/// Reconstruct the next batch without dispatch or I/O. Allocations scale with
/// the bounded input. The caller supplies a complete log and current occupancy.
///
/// # Errors
/// Rejects malformed, oversized or inconsistent evidence, including any
/// rejected event. A matching count cannot prove freshness or authenticity.
///
/// ```
/// let decision = slaps::replay::recover(include_bytes!("../examples/replay.json"))?;
/// assert_eq!(decision.selected, ["check", "docs"]);
/// # Ok::<(), slaps::replay::ReplayError>(())
/// ```
pub fn recover(input: &[u8]) -> Result<Decision, ReplayError> {
    if input.len() > MAX_BYTES {
        return Err(ReplayError::TooLarge);
    }
    let Evidence {
        version,
        revision,
        mut plan,
        resources,
        requirements,
        event_count,
        events,
    } = serde_json::from_slice::<Object<Evidence>>(input)
        .map_err(ReplayError::Decode)?
        .0;
    if version != 1 {
        return Err(ReplayError::Version);
    }
    if usize::try_from(event_count).ok() != Some(events.len()) {
        return Err(ReplayError::Count);
    }
    let log: Vec<_> = events.iter().map(|Object(row)| row.event()).collect();
    let state = reduce(&plan, Revision(revision), &log)?;
    if let Some((event, _)) = state.rejections().first() {
        return Err(ReplayError::Rejected(event.id));
    }

    let mut schedule = schedule(&resources, &requirements)?;
    let mut unresolved = Vec::new();
    // The selector computes readiness from a snapshot. Apply each accepted
    // completion once, even if the log contains duplicate deliveries.
    let Plan(Object(snapshot)) = &mut plan;
    for Object(task) in &snapshot.tasks {
        let Some(event) = state.history(&task.id.0).last() else {
            continue;
        };
        if event.phase == Phase::Completed {
            snapshot.completed.push(Id(task.id.0.clone()));
        } else {
            schedule.withheld.insert(event.attempt.task);
            unresolved.push(Delivery {
                id: event.id,
                revision,
                task: task.id.0.clone(),
                number: event.attempt.number.0,
                action: event.attempt.action.0,
                phase: event.phase,
            });
        }
    }
    unresolved.sort_unstable_by(|a, b| a.task.cmp(&b.task));
    let batch = select(&plan, &schedule).map_err(|_| ReplayError::Schedule)?;
    Ok(Decision {
        revision,
        selected: batch.selected.into_iter().map(str::to_owned).collect(),
        unresolved,
    })
}
