# Execution recovery

The first experiment asks whether independent work can advance when a worker is waiting and whether a fresh coordinator can reconstruct the next safe action.

1. Compute ready tasks from hard prerequisites and completions. Reject invalid plans before scheduling.
2. Admit compatible work under resource limits without adding dependency edges.
3. Keep the identity of each attempt and distinguish work waiting on an external event from completed work.
4. Replay a recorded interruption. Show what resumed, what still needs judgment and what evidence is missing.

The [formal specification](https://github.com/flyingrobots/TASKS/blob/main/docs/formal-spec.md) describes the wider runtime. The early slices use local data only. Eligibility carries no permission to act.

During a pilot, log operator suggestions separately. Defer UI changes to the retrospective.
