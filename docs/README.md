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

Use `--human` or `--humanize` for plain text help, task IDs or diagnostics. The default `--help` and `--schema` responses include the [published schemas](../schemas). The schema command always returns JSON.

On invalid arguments, invalid input or a read failure, the CLI exits with status 2 and sends one [error record](../schemas/error.json) to standard error in machine mode. Standard output stays empty. Inspect `code` to distinguish `usage`, `too_large`, `invalid_input`, `invalid_plan` and `io`. A failed standard output write exits with status 1. Discard any incomplete output.

If the reader closes its pipe or a Unix output descriptor is read-only, the CLI reports `io` on standard error, or a text diagnostic in human mode. On Unix, SLAPS duplicates the output descriptor for the write and requires one free descriptor. Other platforms rely on the errors their standard output stream exposes. If standard error also fails, rely on the exit status.

## Execution recovery

The first experiment asks whether independent work can advance when a worker is waiting and whether a fresh coordinator can reconstruct the next safe action.

1. Compute ready tasks from hard prerequisites and completions. Reject invalid plans before scheduling.
2. Admit compatible work under resource limits without adding dependency edges.
3. Keep the identity of each attempt and distinguish work waiting on an external event from completed work.
4. Replay a recorded interruption. Show what resumed, what still needs judgment and what evidence is missing.

The [formal specification](https://github.com/flyingrobots/TASKS/blob/main/docs/formal-spec.md) describes the wider runtime. The early slices use local data only. Eligibility carries no permission to act.

During a pilot, log operator suggestions separately. Defer UI changes to the retrospective.
