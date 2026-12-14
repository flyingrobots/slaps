# SLAPS

Use SLAPS to find every unfinished task whose hard prerequisites have finished. It reads one local snapshot and returns ready task IDs in byte order. It never dispatches workers or reserves resources.

## Try it

From the repository root, use the pinned Rust toolchain and the [diamond example](examples/diamond.json). The first command downloads locked dependencies. The second runs offline.

```sh
cargo fetch --locked
cargo run --quiet --locked --offline -- frontier < examples/diamond.json
```

_Listing 1. Compute the ready tasks after the build completes._

```json
{"_schema":{"id":"slaps.frontier","version":"1.0.0"},"event":"frontier","ready":["check","test"]}
```

_Listing 2. Both branches can start immediately._

Add `check` to `completed` and run the command again. Only `test` remains ready. Once you also add `test`, the command returns `publish`. A branch in another component can advance independently throughout.

To inspect the CLI from the same checkout, run both commands.

```sh
cargo run --quiet --locked --offline -- --human --help
cargo run --quiet --locked --offline -- --schema
```

_Listing 3. Print human-readable help and the JSON schemas without installing SLAPS._

In Rust, decode a snapshot with `slaps::Plan::from_json` and pass the borrowed plan to `slaps::ready`. Run `cargo test --workspace --locked --offline` to exercise both interfaces.

On Unix, each `frontier` or `replay` execution writes a local Parley-vous receipt. Read about [input limits, replay and optional shared history](docs/README.md) before integrating SLAPS with another tool.

[Track issues](https://github.com/flyingrobots/slaps/issues) · [Apache 2.0 license](LICENSE)
