//! Keep Parley-vous bookkeeping separate from the public SLAPS streams.
use super::Failure;
use parley_vous::{
    Adapter,
    bridge::{EmitOutcome, EndOutcome, Host, InputOutcome, StartOutcome},
    port::{StreamError, StreamName, Streams},
};
use serde_json::{Value, json};
use wesley_cli_canon::{CanonV1, CommandSpec};

// SLAPS owns stdout and stderr, including their write failure semantics.
// Only the receipt and its optional history copy leave this adapter.
struct PrivateStreams;
impl Streams for PrivateStreams {
    fn write(&mut self, _: StreamName, _: &[u8]) -> Result<(), StreamError> {
        Ok(())
    }
}

fn unavailable() -> Failure {
    Failure("io", "could not record invocation".into())
}

fn declaration(canon: &CanonV1, command: &CommandSpec) -> Result<Value, Failure> {
    let schema: Value =
        serde_json::from_str(include_str!("../schemas/summary.json")).map_err(|_| unavailable())?;
    Ok(json!({
        "tool": canon.tool.name,
        "version": canon.tool.version,
        "commands": [{
            "name": command.id, "intent": command.intent,
            "effects": {
                "reads": ["stdin"], "writes": [],
                "idempotent":command.idempotent, "network":command.network
            },
            "secrets": [], "emits": [{"id":"slaps.summary","version":"1.0.0","schema":schema}]
        }]
    }))
}

fn evidence(result: &Result<(String, Value), Failure>) -> Value {
    // A diagnostic or decision can contain private IDs. Only the category
    // or the aggregate counts may enter either copy of the receipt.
    match result {
        Ok((_, counts)) => json!({
            "event":"result", "counts":counts,
            "_schema":{"id":"slaps.summary","version":"1.0.0"}
        }),
        Err(Failure(code, _)) => json!({
            "event":"error", "code":format!("slaps.{code}"), "problem":"could not process invocation",
            "_schema":{"id":"parley-vous.error","version":"1.0.0"}
        }),
    }
}

pub(super) fn record(
    canon: &CanonV1,
    command: &CommandSpec,
    human: bool,
    execute: impl FnOnce(&[u8], bool) -> Result<(String, Value), Failure>,
) -> Result<u8, Failure> {
    let mut adapter = Adapter::new().map_err(|_| unavailable())?;
    let (bridge, native) = adapter.wire();
    let mut host = Host {
        streams: &mut PrivateStreams,
        fs: native.fs,
        env: native.env,
        clock: native.clock,
        randomness: native.randomness,
    };
    let config = json!({
        "argv": [&command.id],
        "inputs": [{"path":"-","role":"stdin"}],
        "resolved": {"command": command.id, "human": human}
    });
    let bytes = bridge.start(
        &mut host,
        declaration(canon, command)?.to_string().as_bytes(),
        config.to_string().as_bytes(),
    );
    let start: StartOutcome = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
    let run = start
        .run
        .and_then(|id| u32::try_from(id).ok())
        .ok_or_else(unavailable)?;

    let result = super::read_input().and_then(|bytes| {
        if bytes.len() <= slaps::MAX_BYTES {
            let supply = json!({"action":"supply", "path":"-", "hex":hex::encode(&bytes)});
            let response = bridge.input(&mut host, run, supply.to_string().as_bytes());
            let observed: InputOutcome =
                serde_json::from_slice(&response).map_err(|_| unavailable())?;
            if observed.outcome.code != "input.supplied" {
                return Err(unavailable());
            }
        }
        execute(&bytes, human)
    });
    let request = json!({"route":"stdout","record":evidence(&result)});
    let emitted = bridge.emit(&mut host, run, request.to_string().as_bytes());
    let status = super::deliver(result.map(|(text, _)| text), human);
    let end = bridge.end(&mut host, run, status);
    let closed = adapter.close(run);
    // Preserve the original diagnostic and status if the command failed.
    if status == 0 {
        let outcome: EndOutcome = serde_json::from_slice(&end).map_err(|_| unavailable())?;
        let event: EmitOutcome = serde_json::from_slice(&emitted).map_err(|_| unavailable())?;
        if event.outcome.code != "write.written"
            || outcome.status != Some(0)
            || closed.map_err(|_| unavailable())?.outcome.code != "run.closed"
        {
            return Err(unavailable());
        }
    }
    Ok(status)
}
