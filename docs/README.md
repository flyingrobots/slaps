# Computing readiness

## Input contract

Send `slaps frontier` one UTF-8 JSON object on standard input, then close the stream. Use the [diamond example](../examples/diamond.json) as a template. The snapshot captures only hard precedence and declared completions from the wider [T.A.S.K.S. model](https://github.com/flyingrobots/TASKS/blob/main/docs/formal-spec.md).

- Declare each task once in `tasks`. Give it a unique `id` and a `predecessors` array of distinct task IDs. Use an empty array for a root.
- List each finished task once in `completed`. Include all of its predecessors. A waiting task remains unfinished.
- Use case-sensitive IDs of 1 to 128 ASCII letters, digits or characters from `._#:/-`. Supply every field and omit extra fields.
- Limit the snapshot to 4,096 tasks, 4,096 completions and 16,384 predecessor references across all tasks. Both the CLI and `Plan::from_json` accept at most 1,048,576 bytes including whitespace. Callers using Serde directly must bound their own input.

The [plan schema](../schemas/plan.json) describes the JSON shape. The library also checks references, unique IDs, the total edge count, cycles and completion consistency across every component. A failure anywhere rejects the entire snapshot.

## Reading results

A successful command exits with status 0 and prints one JSON Lines record on standard output. The [frontier record](../schemas/frontier.json) lists ready IDs in ascending ASCII order. An empty graph and a fully completed graph both return an empty array. Readiness alone grants no permission to act. The caller must account for work already in progress and any resource restrictions.

Use `--human` or `--humanize` for plain text help, task IDs or diagnostics. Run `slaps --help`, `slaps frontier --help` or `slaps replay --help` to see usage and the [public stream schemas](../schemas) in one JSON record. The `--schema` option always returns JSON. SLAPS uses [generated Rust code](../src/generated.rs) for argument parsing, command lookup and the Unix Parley-vous declaration. Running SLAPS requires no Wesley compiler, JavaScript or Python runtime.

On invalid arguments, invalid input or a read failure, the CLI exits with status 2 and sends one [error record](../schemas/error.json) to standard error in machine mode. Standard output stays empty. Inspect `code` to distinguish `usage`, `too_large`, `invalid_input`, `invalid_plan` and `io`. A failed standard output write exits with status 1. Discard any incomplete output.

If the reader closes its pipe or a Unix output descriptor is read-only, the CLI reports `io` on standard error, or a text diagnostic in human mode. On Unix, SLAPS duplicates the output descriptor for the write and requires one free descriptor. Other platforms rely on the errors their standard output stream exposes. If standard error also fails, rely on the exit status.

## Replay an interruption offline

Use `slaps replay` to reconstruct a proposed batch from one recorded decision point. It never contacts workers, reserves resources or retries actions. From the repository root, run the [recorded example](../examples/replay.json) after fetching locked dependencies.

```sh
cargo run --quiet --locked --offline -- replay < examples/replay.json
```

_Listing 1. Replay the completion of action 42._

```json
{"_schema":{"id":"slaps.replay","version":"1.0.0"},"event":"replay","revision":7,"selected":["check","docs"],"unresolved":[]}
```

_Listing 2. Completing `build` makes `check` ready. It takes the last runner slot before `test`. The held index lock blocks `lint`._

The [restart tests](../tests/cli/replay.rs) compare two fresh processes against the in-memory reducer and selector at each interruption. With only the first three deliveries recorded, `build` is waiting. The [replay result](../schemas/replay.json) lists action 42 under `unresolved` and selects `docs` and `test`. The same tasks can proceed before acknowledgment and during execution.

### Capture a decision point

Send one UTF-8 JSON object of at most 1,048,576 bytes, including whitespace. Use the example's field names. Supply every field and omit extras.

1. Set `version` to 1. Bind a numeric `revision` to the initial `plan` using the frontier input contract. Keep hard prerequisites and initial completions separate from later observations.
2. Retain every delivery in `events` in arrival order. Set `event_count` to the expected number of deliveries, including exact repeats. The limit is 65,536 deliveries within the byte budget. Event IDs identify observations and need no numerical ordering.
3. Record `requested` before sending an action. Keep the same revision, task, attempt `number` and `action` across updates. Give distinct deliveries unique IDs. Use unsigned 64-bit integers for revision, event ID, attempt number and action. Start attempts at one. A retry after `waiting` or `failed` needs the next number and a fresh action. Preserve earlier attempts.
4. Capture current `resources` including all existing occupancy. Give each resource a unique name using the task ID syntax. A lock requires `held`. A pool requires positive `capacity` and `used` between zero and capacity. In `requirements`, declare each task and resource pair once with positive `units` up to capacity, one for a lock. Use unsigned 32-bit quantities. Omitted requirements cost nothing.

The current `requested`, `running`, `waiting` and `failed` actions remain unresolved until an explicit update or permitted retry. Only `completed` releases successors. Both output lists follow task ID order. The help and schema records now use version 1.1.0 to include the replay result.

### Limits of the experiment

A torn JSON object, mismatched count, rejected event or inconsistent schedule returns `invalid_input` with no proposal. Reconcile the evidence before proceeding. A valid older snapshot or a rewritten log with a matching count can pass. The caller must verify freshness, completeness, plan identity and occupancy independently. This experiment tests replay from a supplied file. It provides no durable writer, crash-safe publication or guarantee about external effects.

The [formal specification](https://github.com/flyingrobots/TASKS/blob/main/docs/formal-spec.md) describes the wider runtime. During a pilot, log operator suggestions separately. Defer UI changes to the retrospective.

## Inspect an invocation

On Unix, the native Parley-vous writer records each `frontier` and `replay` execution in machine and human mode. Look in `.parley-vous/receipts/` under the working directory. If local placement fails, the writer can use a directory specific to the working directory under `$XDG_STATE_HOME/parley-vous/` or `$HOME/.local/state/parley-vous/`. Discovery, rejected arguments, library calls and non-Unix builds produce no receipts.

Use a **private directory dedicated to Parley-vous history**. Before SLAPS reads standard input, Parley-vous can automatically delete old files named `YYYY-MM-DD.jsonl`, including unrelated files. This can happen even when the command later rejects its input. Keep archives elsewhere. To try shared history on Unix, start at the repository root after fetching dependencies.

```sh
history_dir=$(mktemp -d)
PARLEY_VOUS_HISTORY="${history_dir:?}" cargo run --quiet --locked --offline -- frontier < examples/diamond.json
cat "${history_dir:?}"/*.jsonl
```

_Listing 3. Inspect one run in the shared history. The diamond should report two ready tasks and exit successfully._

Match records by `run` and order them by `seq`. The head identifies the command and resolved human mode. The [result summary](../schemas/summary.json) counts ready tasks or selected tasks and unresolved actions. An error records a category such as `slaps.invalid_input`. Check the terminal `end.status` even if a result exists. A missing end leaves completion uncertain. The [reader test](../tests/evidence.rs) shows how to query the history segments from another Rust process.

The writer records a SHA-256 digest of complete, in-limit stdin, including malformed input, and derives the invocation identity at settlement. It leaves unreadable or oversized input without a complete digest. SLAPS omits raw input, task IDs and diagnostic text from the decision evidence. Keep both copies private. They can disclose filesystem paths, timing, counts and equality with a known input. Retain the original snapshot separately for replay.

Set `PARLEY_VOUS_HISTORY` to the absolute path of the dedicated directory. When unset, Parley-vous uses an existing `parley-vous/history` directory under the state directory if present. The default retention window spans 14 UTC days including today. Set `PARLEY_VOUS_HISTORY_DAYS` to a whole number from 1 to 36,500 to change the window. Use `PARLEY_VOUS_HISTORY=off` to disable shared history and its cleanup. Check the files for delivery because adapter warnings stay off the public streams.

If the writer cannot start, SLAPS reports `io` and exits 2. A receipt failure during finalization can also produce `io` after stdout was written. Discard output on a nonzero exit. If the command itself fails, its original status and diagnostic take precedence. These records provide local observations with no guarantee of crash recovery or external execution.

## Regenerate the CLI

Edit the [Wesley declaration](../schemas/slaps.graphql). From the repository root, use Cargo and `jq` to run the `wesley-cli-rust` revision pinned in the [Cargo manifest](../Cargo.toml).

```sh
metadata=$(cargo metadata --locked --format-version 1 | jq -e '.packages[] | select(.name == "wesley-cli-rust")') &&
  manifest=$(printf '%s' "$metadata" | jq -er '.manifest_path') &&
  revision=$(printf '%s' "$metadata" | jq -er '.source | split("#")[1]') &&
  generator="target/wesley-${revision:?}" &&
  cargo build --locked --manifest-path "${manifest:?}" --bin wesley-cli-rust --target-dir "$generator" &&
  "$generator/debug/wesley-cli-rust" --parley-vous schemas/slaps.graphql -o src/generated.rs &&
  cargo test --locked --test generated
```

_Listing 4. The tests verify the command fingerprint and compare the generated file byte for byte with the pinned generator’s output._

Review and commit the declaration and generated code together. SLAPS supplies the [domain handlers](../src/commands.rs) and [receipt privacy rules](../src/receipt.rs).
