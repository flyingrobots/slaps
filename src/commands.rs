//! Connect the generated command parser to SLAPS discovery and domain handlers.
use super::{Failure, frontier, generated, replay};
use serde_json::json;

type Execution = Result<(String, serde_json::Value), Failure>;

struct Handler {
    input: &'static str,
    execute: fn(&[u8], bool) -> Execution,
}

fn handler(command: &generated::Command) -> Result<Handler, Failure> {
    match command.args_type {
        "FrontierArgs" => Ok(Handler {
            input: "plan.json",
            execute: frontier,
        }),
        "ReplayArgs" => Ok(Handler {
            input: "evidence.json",
            execute: replay,
        }),
        _ => Err(Failure(
            "internal",
            "invalid embedded command declaration".into(),
        )),
    }
}

fn usage() -> Result<String, Failure> {
    let mut lines = Vec::new();
    for command in generated::COMMANDS {
        let input = handler(command)?.input;
        lines.push(format!(
            "{} {} < {input}\n{}",
            generated::TOOL,
            command.id,
            command.intent
        ));
    }
    lines.push("Use --schema to inspect the contracts, --help for help or --human (alias --humanize) for text.".into());
    Ok(lines.join("\n"))
}

pub(super) fn run(args: &[String], human: bool) -> Result<u8, Failure> {
    if let Some((command, mode)) = generated::parse(args) {
        return dispatch(command, mode);
    }
    let words: Vec<_> = args
        .iter()
        .map(String::as_str)
        .filter(|s| !generated::human_flag(s))
        .collect();
    let usage_error = || Failure("usage", "run slaps --help for supported commands".into());
    let message = match words.as_slice() {
        ["--schema"] => super::machine(json!({
            "event": "schema",
            "_schema": {"id": "slaps.schema", "version": "1.1.0"},
            "schemas": super::schemas()?
        })),
        ["--help"] | [_, "--help"] => {
            if let [name, _] = words.as_slice() {
                generated::lookup(name).ok_or_else(usage_error)?;
            }
            let usage = usage()?;
            if human {
                usage
            } else {
                super::machine(json!({
                    "event": "help",
                    "_schema": {"id": "slaps.help", "version": "1.1.0"},
                    "usage": usage,
                    "schemas": super::schemas()?
                }))
            }
        }
        _ => return Err(usage_error()),
    };
    Ok(super::deliver(Ok(message), human))
}

fn dispatch(command: &generated::Command, human: bool) -> Result<u8, Failure> {
    let execute = handler(command)?.execute;
    #[cfg(unix)]
    {
        super::receipt::record(command, human, execute)
    }
    #[cfg(not(unix))]
    {
        let result = super::read_input().and_then(|bytes| execute(&bytes, human));
        Ok(super::deliver(result.map(|(text, _)| text), human))
    }
}
