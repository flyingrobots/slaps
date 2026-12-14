//! Compute the structurally ready tasks in a local precedence snapshot.
//!
//! All graph validation precedes any result. This crate never dispatches work.
//!
//! ```
//! let input = br#"{"tasks":[{"id":"build","predecessors":[]}],"completed":[]}"#;
//! let plan = slaps::Plan::from_json(input)?;
//! assert_eq!(slaps::ready(&plan)?, ["build"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]
#![deny(missing_docs, clippy::print_stdout, clippy::print_stderr, clippy::exit)]
#![deny(clippy::arithmetic_side_effects)]

pub mod batch;

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

// Serde's struct decoder also accepts positional sequences. Require maps at
// both object boundaries so a JSON array cannot impersonate a plan or task.
#[derive(Debug)]
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct RequireMap<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for RequireMap<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> Result<Self::Value, M::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }
        decoder.deserialize_map(RequireMap(std::marker::PhantomData))
    }
}

/// Maximum input size accepted by [`Plan::from_json`], in bytes.
pub const MAX_BYTES: usize = 1_048_576;
const TASK_LIMIT: usize = 4096;
const EDGE_LIMIT: usize = 16_384;

#[derive(Debug, Deserialize, Ord, PartialOrd, Eq, PartialEq)]
#[serde(try_from = "String")]
struct Id(String);

impl TryFrom<String> for Id {
    type Error = &'static str;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        if (1..=128).contains(&id.len())
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._#:/-".contains(&c))
        {
            Ok(Self(id))
        } else {
            Err("invalid task identifier")
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    id: Id,
    predecessors: Vec<Id>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    tasks: Vec<Object<Task>>,
    completed: Vec<Id>,
}

/// Failure to decode a bounded JSON input.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DecodeError {
    /// The byte limit was exceeded.
    #[error("input exceeds {MAX_BYTES} bytes")]
    TooLarge,
    /// The JSON or its shape was invalid.
    #[error("expected a plan with tasks and completed identifiers")]
    Invalid(#[source] serde_json::Error),
}

/// A decoded snapshot. Validate the graph and completed set with [`ready`].
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct Plan(Object<Snapshot>);

impl Plan {
    /// Decode one JSON object, allocating storage proportional to the bounded input.
    ///
    /// # Errors
    /// Rejects excess bytes, malformed JSON, unknown fields and invalid identifiers.
    pub fn from_json(input: &[u8]) -> Result<Self, DecodeError> {
        if input.len() > MAX_BYTES {
            return Err(DecodeError::TooLarge);
        }
        serde_json::from_slice(input).map_err(DecodeError::Invalid)
    }
}

/// A graph invariant that prevents computing a frontier.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlanError {
    /// A task, edge or completion count exceeded the limit.
    #[error("plan exceeds the limit of {TASK_LIMIT} tasks or completions or {EDGE_LIMIT} edges")]
    Limit,
    /// Task declarations, predecessors per task and completions must each be unique.
    #[error("duplicate {0} identifier {1}")]
    Duplicate(&'static str, String),
    /// A reference has no corresponding task declaration.
    #[error("unknown {0} identifier {1}")]
    Unknown(&'static str, String),
    /// Completed tasks must have completed predecessors.
    #[error("inconsistent completion of {0} before {1}")]
    Inconsistent(String, String),
    /// A task depends on itself through one or more edges.
    #[error("the plan contains a cycle")]
    Cycle,
}

struct Graph<'a> {
    parents: BTreeMap<&'a Id, BTreeSet<&'a Id>>,
    children: BTreeMap<&'a Id, Vec<&'a Id>>,
}

impl<'a> Graph<'a> {
    fn new(plan: &'a Snapshot) -> Result<Self, PlanError> {
        if plan.tasks.len() > TASK_LIMIT || plan.completed.len() > TASK_LIMIT {
            return Err(PlanError::Limit);
        }
        let mut budget = EDGE_LIMIT;
        let mut parents = BTreeMap::new();
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for Object(task) in &plan.tasks {
            budget = budget
                .checked_sub(task.predecessors.len())
                .ok_or(PlanError::Limit)?;
            let mut unique = BTreeSet::new();
            for parent in &task.predecessors {
                if !unique.insert(parent) {
                    return Err(PlanError::Duplicate("predecessor", parent.0.clone()));
                }
                children.entry(parent).or_default().push(&task.id);
            }
            if parents.insert(&task.id, unique).is_some() {
                return Err(PlanError::Duplicate("task", task.id.0.clone()));
            }
        }
        for parent in children.keys() {
            if !parents.contains_key(parent) {
                return Err(PlanError::Unknown("predecessor", parent.0.clone()));
            }
        }
        Ok(Self { parents, children })
    }

    // Remove roots iteratively, including in the completed subgraph. A claimed
    // completion cannot hide a cycle, and plan depth cannot exhaust the stack.
    fn check_acyclic(self) -> Result<(), PlanError> {
        let mut remaining = self.parents;
        let mut roots: Vec<_> = remaining
            .iter()
            .filter_map(|(&id, p)| p.is_empty().then_some(id))
            .collect();
        while let Some(id) = roots.pop() {
            remaining.remove(id);
            for child in self.children.get(id).into_iter().flatten() {
                if let Some(parents) = remaining.get_mut(child) {
                    parents.remove(id);
                    if parents.is_empty() {
                        roots.push(*child);
                    }
                }
            }
        }
        if remaining.is_empty() {
            Ok(())
        } else {
            Err(PlanError::Cycle)
        }
    }
}

/// Return all unfinished tasks with completed direct predecessors, sorted by ID.
/// Allocates temporary storage proportional to tasks and edges. No I/O.
///
/// # Errors
/// Rejects invalid graph structure, inconsistent completions and excess counts.
/// A failure never exposes a partial result.
pub fn ready(plan: &Plan) -> Result<Vec<&str>, PlanError> {
    let Plan(Object(plan)) = plan;
    let graph = Graph::new(plan)?;
    let mut done = BTreeSet::new();
    for id in &plan.completed {
        if !graph.parents.contains_key(id) {
            return Err(PlanError::Unknown("completion", id.0.clone()));
        }
        if !done.insert(id) {
            return Err(PlanError::Duplicate("completion", id.0.clone()));
        }
    }
    let mut frontier = Vec::new();
    for (&id, parents) in &graph.parents {
        match (done.contains(id), parents.difference(&done).next()) {
            (true, Some(parent)) => {
                return Err(PlanError::Inconsistent(id.0.clone(), parent.0.clone()));
            }
            (false, None) => frontier.push(id.0.as_str()),
            _ => {}
        }
    }
    graph.check_acyclic()?;
    Ok(frontier)
}

pub mod attempts;

pub mod replay;
