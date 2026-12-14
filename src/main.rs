//! Single-snapshot CLI adapter. All plan decisions belong to the library.
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]

use serde_json::{Value, json};
use slaps::{DecodeError, MAX_BYTES, Plan, ready};
use std::io::{self, Read, Write};
use std::process::ExitCode;

const USAGE: &str = "slaps frontier < plan.json\nRead one JSON object containing tasks and completed IDs from stdin.\nslaps replay < evidence.json\nRecover the next batch and unresolved actions from one offline record.\nUse --schema to inspect the contracts, --help for help or --human (alias --humanize) for text.";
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

fn frontier(human: bool) -> Result<String, Failure> {
    let plan = Plan::from_json(&read_input()?).map_err(|error| {
        let code = if matches!(error, DecodeError::TooLarge) {
            "too_large"
        } else {
            "invalid_input"
        };
        Failure(code, error.to_string())
    })?;
    let ids = ready(&plan).map_err(|err| Failure("invalid_plan", err.to_string()))?;
    if human {
        return Ok(if ids.is_empty() {
            "No tasks ready".into()
        } else {
            ids.join("\n")
        });
    }
    Ok(
        json!({"event":"frontier","_schema":{"id":"slaps.frontier","version":"1.0.0"},"ready":ids})
            .to_string(),
    )
}

fn run(args: &[String], human: bool) -> Result<String, Failure> {
    let words: Vec<_> = args
        .iter()
        .map(String::as_str)
        .filter(|s| !matches!(*s, "--human" | "--humanize"))
        .collect();
    match words.as_slice() {
        ["replay"] => replay(human),
        ["frontier"] => frontier(human),
        ["--help"] | ["frontier" | "replay", "--help"] if human => Ok(USAGE.into()),
        ["--help"] | ["frontier" | "replay", "--help"] => Ok(json!({
            "event": "help",
            "_schema": {"id": "slaps.help", "version": "1.1.0"},
            "usage": USAGE,
            "schemas": schemas()?
        })
        .to_string()),
        ["--schema"] => Ok(json!({
            "event": "schema",
            "_schema": {"id": "slaps.schema", "version": "1.1.0"},
            "schemas": schemas()?
        })
        .to_string()),
        _ => Err(Failure(
            "usage",
            "run slaps --help for supported commands".into(),
        )),
    }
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
        json!({
            "event": "error",
            "_schema": {"id": "slaps.error", "version": "1.0.0"},
            "code": code,
            "message": message
        })
        .to_string()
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
    match run(&args, human) {
        Ok(message) if emit(&message).is_ok() => ExitCode::SUCCESS,
        Ok(_) => {
            report(
                Failure("io", "could not write standard output".into()),
                human,
            );
            ExitCode::FAILURE
        }
        Err(failure) => {
            report(failure, human);
            ExitCode::from(2)
        }
    }
}

fn replay(human: bool) -> Result<String, Failure> {
    use slaps::replay::{ReplayError, recover};

    let decision = recover(&read_input()?).map_err(|error| {
        let code = if matches!(error, ReplayError::TooLarge) {
            "too_large"
        } else {
            "invalid_input"
        };
        Failure(code, error.to_string())
    })?;
    if human {
        let mut lines = vec![format!("Revision {}", decision.revision)];
        lines.extend(decision.selected.iter().map(|id| format!("Selected {id}")));
        for event in decision.unresolved {
            lines.push(format!(
                "Reconcile {} attempt {} action {} ({:?})",
                event.task, event.number, event.action, event.phase
            ));
        }
        return Ok(lines.join("\n"));
    }
    Ok(json!({
        "_schema":{"id":"slaps.replay","version":"1.0.0"},
        "event":"replay", "revision":decision.revision,
        "selected":decision.selected, "unresolved":decision.unresolved
    })
    .to_string())
}
