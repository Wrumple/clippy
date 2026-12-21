# Contributing

Thanks for looking. Bug reports with the exact command and its answer are the most useful thing
you can send.

## Build and test

```console
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
```

Tests that need a window open it on a private desktop: running them shows nothing on your screen
and never moves your pointer. Some of them also watch for injected keys and clicks, so a program
that sends its own while they run (PowerToys, AutoHotkey) fails one: run it again.

To look at the Yes / No box after a change to it, set `CLIPPY_ASK_SHOTS` to a folder and run
`cargo test the_box_as_pictures`. It saves a PNG of each question in both themes, drawn on a
private desktop. With `CLIPPY_ASK_SHOTS_REAL` set too, one more is copied from your own screen,
where the box then shows for half a second: Windows draws its corners and shadow only there.

## Layout

| Path | What |
|---|---|
| `crates/clippy-desktop` | The library and `clippy.exe` |
| `crates/clippy-desktop/src/tools` | One module per group of tools; `schema.rs` is what an agent reads |
| `crates/clippy-desktop/src/private.rs`, `gate.rs` | The private-window rules and the questions to the owner (spend, post, send, upload) |
| `crates/clippy-desktop/src/mcp.rs`, `worker.rs` | The MCP server and its per-desktop threads |
| `crates/clippy-ghost` | The helper DLL for ghost apps |

## Rules for a change

- A fix comes with a test that fails without it.
- Tests are quick (about a second) and wait on events, not sleeps.
- Nothing a test does may show on the screen, take focus, or move the pointer.
- Text an agent reads (tool descriptions, answers, errors) is short and says what to do next.
  The tool list is read on every turn of every session, so it has a size budget, and a test keeps it.
- A change to what is private or what asks before spending needs its reasoning in the pull request.
