# Footprint

Sendcast is built to run all day on a small machine (a Raspberry Pi) next to other services. This page records what it costs; `specs/resource-footprint/spec.md` sets the budget.

## Release binary

| Date | Version | Target | Size | Notes |
|---|---|---|---|---|
| 2026-12-05 | 0.1.0 | x86_64-apple-darwin | 7,540,944 bytes (7.2 MiB) | `cargo build --release`; opt-level `s`, LTO, one codegen unit, stripped. Fake connector and stub connectors included; LinkedIn, X and git-site not yet implemented |

The binary holds everything the instance serves: templates, the stylesheet and both scripts are compiled in, and SQLite is bundled. Nothing else needs installing.

Dependencies are kept to what is used. The CLI has no argument-parsing library: its commands and flags are generated from the operation registry, which already knows every input's name, type and allowed values, so a parser would only describe the same inputs twice.

The ARM Linux size is recorded here once release builds exist (task 13.2).

## Memory

Measured by the memory script (task 13.1); not yet recorded.

What keeps memory flat today, checked by tests:

1. Media is streamed in fixed-size chunks for hashing, storing and uploading; a 200 MiB file read through the chunk reader grows resident memory by less than 24 MiB (`tests/memory_chunk_reader.rs`).
2. The scheduler keeps no list of posts in memory: it sleeps until the earliest due time it reads from the database.
3. At most two publishes run at once.
