//! Resolve command paths from the embedded Wesley declaration.
use super::{Failure, frontier, replay};
use serde_json::json;
use wesley_cli_canon::{CanonV1, CommandSpec};

fn invalid_declaration() -> Failure {
    Failure("internal", "invalid embedded command declaration".into())
}

fn usage(canon: &CanonV1) -> Result<String, Failure> {
    let mut lines = Vec::new();
    for command in &canon.commands {
        let input = match command.args_type.as_str() {
            "FrontierArgs" => "plan.json",
            "ReplayArgs" => "evidence.json",
            _ => return Err(invalid_declaration()),
        };
        lines.push(format!(
            "{} {} < {input}\n{}",
            canon.tool.name, command.id, command.intent
        ));
    }
    lines.push("Use --schema to inspect the contracts, --help for help or --human (alias --humanize) for text.".into());
    Ok(lines.join("\n"))
}

pub(super) fn run(args: &[String], human: bool) -> Result<u8, Failure> {
    let ir = wesley_core::lower_schema_sdl(include_str!("../schemas/slaps.graphql"))
        .map_err(|_| invalid_declaration())?;
    let canon = wesley_cli_lowering::lower_ir(&ir).map_err(|_| invalid_declaration())?;
    let words: Vec<_> = args
        .iter()
        .map(String::as_str)
        .filter(|s| !matches!(*s, "--human" | "--humanize"))
        .collect();
    let usage_error = || Failure("usage", "run slaps --help for supported commands".into());
    let lookup = |name: &str| {
        canon
            .commands
            .iter()
            .find(|cmd| cmd.path == [name])
            .ok_or_else(usage_error)
    };
    let message = match words.as_slice() {
        ["--schema"] => super::machine(json!({
            "event": "schema",
            "_schema": {"id": "slaps.schema", "version": "1.1.0"},
            "schemas": super::schemas()?
        })),
        ["--help"] | [_, "--help"] => {
            if let [name, _] = words.as_slice() {
                lookup(name)?;
            }
            let usage = usage(&canon)?;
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
        [name] => return dispatch(&canon, lookup(name)?, human),
        _ => return Err(usage_error()),
    };
    Ok(super::deliver(Ok(message), human))
}

fn dispatch(canon: &CanonV1, command: &CommandSpec, human: bool) -> Result<u8, Failure> {
    if human && !command.flags.iter().any(|flag| flag.long == "--human") {
        return Err(invalid_declaration());
    }
    let handler = match command.args_type.as_str() {
        "FrontierArgs" => frontier,
        "ReplayArgs" => replay,
        _ => return Err(invalid_declaration()),
    };
    #[cfg(unix)]
    {
        super::receipt::record(canon, command, human, handler)
    }
    #[cfg(not(unix))]
    {
        let _ = canon;
        let result = super::read_input().and_then(|bytes| handler(&bytes, human));
        Ok(super::deliver(result.map(|(text, _)| text), human))
    }
}
