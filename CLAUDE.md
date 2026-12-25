# Working on MoonCapture

Read `docs/plan.md` first. It has the requirements (F1 to F16, N1 to N10), the design and
the state of every phase. Update the state in section 6 with the commit that changes it.

## Commands

```sh
cargo test                                   # everything that runs on any machine
cargo clippy --all-targets -- -D warnings
cargo fmt --all --check
```

## Rules

- Anything that can be decided without macOS or a speech model belongs in `crates/core`
  and has a test there.
- `unsafe` is only allowed in `crates/capture` and `apps/mooncapture`. Every block says
  why it is sound.
- Every file in a session folder has exactly one writer. Changing its format means a new
  version number and a change to `docs/session-format.md`.
- Never log spoken text or window titles. Never commit audio of real people or model files.
- Code, comments and docs are in English. Text in the app is in English and Vietnamese
  (`crates/core/src/ui/strings.rs`).
- Commits follow Conventional Commits: `feat(core): …`, `fix(capture): …`, `docs: …`.
