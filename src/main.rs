//! Single-snapshot CLI adapter. All plan decisions belong to the library.
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

use serde_json::{Value, json};
use slaps::{DecodeError, MAX_BYTES, Plan, ready};
use std::io::{self, Read, Write};
use std::process::ExitCode;

mod commands;
#[cfg(unix)]
mod receipt;

// Wesley enables serde_json's insertion-order maps. Keep the CLI's original
// sorted keys, including nested objects in discovery and replay responses.
fn machine(mut record: Value) -> String {
    record.sort_all_objects();
    record.to_string()
}

const SCHEMAS: [(&str, &str); 6] = [
    ("frontier", include_str!("../schemas/frontier.json")),
    ("replay", include_str!("../schemas/replay.json")),
    ("plan", include_str!("../schemas/plan.json")),
    ("error", include_str!("../schemas/error.json")),
    ("help", include_str!("../schemas/help.json")),
    ("schema", include_str!("../schemas/schema.json")),
];

struct Failure(&'static str, String);

fn schemas() -> Result<Value, Failure> {
    let mut all = serde_json::Map::new();
    for (name, raw) in SCHEMAS {
        let value = serde_json::from_str(raw)
            .map_err(|_| Failure("internal", "invalid embedded schema".into()))?;
        all.insert(name.into(), value);
    }
    Ok(Value::Object(all))
}

fn read_input() -> Result<Vec<u8>, Failure> {
    let mut input = Vec::new();
    let limit = u64::try_from(MAX_BYTES)
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or_else(|| Failure("internal", "invalid byte limit".into()))?;
    io::stdin()
        .lock()
        .take(limit)
        .read_to_end(&mut input)
        .map_err(|_| Failure("io", "could not read standard input".into()))?;
    Ok(input)
}

fn frontier(input: &[u8], human: bool) -> Result<(String, Value), Failure> {
    let plan = Plan::from_json(input).map_err(|error| {
        let code = if matches!(error, DecodeError::TooLarge) {
            "too_large"
        } else {
            "invalid_input"
        };
        Failure(code, error.to_string())
    })?;
    let ids = ready(&plan).map_err(|err| Failure("invalid_plan", err.to_string()))?;
    let counts = json!({"ready": ids.len()});
    if human {
        return Ok((
            if ids.is_empty() {
                "No tasks ready".into()
            } else {
                ids.join("\n")
            },
            counts,
        ));
    }
    Ok((
        machine(
            json!({"event":"frontier","_schema":{"id":"slaps.frontier","version":"1.0.0"},"ready":ids}),
        ),
        counts,
    ))
}

// Rust's standard output wrapper treats a bad descriptor as a successful
// write. A File over a duplicate preserves the actual write result on Unix.
#[cfg(unix)]
fn emit(message: &str) -> io::Result<()> {
    use std::os::fd::AsFd;

    let fd = io::stdout().as_fd().try_clone_to_owned()?;
    writeln!(std::fs::File::from(fd), "{message}")
}

#[cfg(not(unix))]
fn emit(message: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{message}")?;
    stdout.flush()
}

fn report(Failure(code, message): Failure, human: bool) {
    let line = if human {
        message
    } else {
        machine(json!({
            "event": "error",
            "_schema": {"id": "slaps.error", "version": "1.0.0"},
            "code": code,
            "message": message
        }))
    };
    let _ = writeln!(io::stderr().lock(), "{line}");
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let human = args
        .iter()
        .any(|s| matches!(s.as_str(), "--human" | "--humanize"));
    match commands::run(&args, human) {
        Ok(status) => ExitCode::from(status),
        Err(failure) => {
            report(failure, human);
            ExitCode::from(2)
        }
    }
}

fn deliver(result: Result<String, Failure>, human: bool) -> u8 {
    match result {
        Ok(message) if emit(&message).is_ok() => 0,
        Ok(_) => {
            report(
                Failure("io", "could not write standard output".into()),
                human,
            );
            1
        }
        Err(failure) => {
            report(failure, human);
            2
        }
    }
}

fn replay(input: &[u8], human: bool) -> Result<(String, Value), Failure> {
    use slaps::replay::{ReplayError, recover};

    let decision = recover(input).map_err(|error| {
        let code = if matches!(error, ReplayError::TooLarge) {
            "too_large"
        } else {
            "invalid_input"
        };
        Failure(code, error.to_string())
    })?;
    let counts =
        json!({"selected": decision.selected.len(), "unresolved": decision.unresolved.len()});
    if human {
        let mut lines = vec![format!("Revision {}", decision.revision)];
        lines.extend(decision.selected.iter().map(|id| format!("Selected {id}")));
        for event in decision.unresolved {
            lines.push(format!(
                "Reconcile {} attempt {} action {} ({:?})",
                event.task, event.number, event.action, event.phase
            ));
        }
        return Ok((lines.join("\n"), counts));
    }
    Ok((
        machine(json!({
            "_schema":{"id":"slaps.replay","version":"1.0.0"},
            "event":"replay", "revision":decision.revision,
            "selected":decision.selected, "unresolved":decision.unresolved
        })),
        counts,
    ))
}
