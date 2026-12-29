# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

Nog is a project to create the full utility of the gitup ui (https://gitup.co/) using a colorized terminal interface.

The project should be built in whatever language has the bests text ui (tui) support for unix terminals.

## Tech Stack

- **Language:** Rust
- **TUI Framework:** Ratatui 0.29 + Crossterm 0.28
- **Git Access:** git2 0.19 (libgit2 bindings — direct database access, no shelling out)
- **Error handling:** anyhow

## Architecture

- `src/main.rs` — Entry point, terminal setup/teardown, event loop
- `src/app.rs` — Application state machine, key handling
- `src/ui.rs` — Top-level layout (graph pane + quick view pane)
- `src/theme.rs` — Color palette
- `src/git/` — Git data layer (types, repo, log walking, diff, status, stash, sync, fetch)
- `src/graph/` — DAG layout algorithm, box-drawing glyphs
- `src/widgets/` — Ratatui widgets (graph view, commit detail, commit window, stash view, branch picker, conflict view)
- `tests/` — Integration tests
- `scripts/` — Repo maintenance scripts (used by pre-commit and the Makefile)

## Build & Run

The toolchain is pinned to Rust 1.93.1 by `rust-toolchain.toml` (rustup) and
`.tool-versions` (asdf). Bump both together — they are read by different tools.
`make check-versions` (also a pre-commit hook) fails if they drift apart.

```bash
cargo build           # debug build
cargo run             # run in current git repo
cargo run -- /path    # run against specific repo
```

A Makefile wraps the common tasks. `make help` lists every target.

```bash
make install          # build --release and install to ~/.cargo/bin (CARGO_HOME/BINDIR override)
make test             # run the test suite
make fmt-check        # fail if sources are not formatted
make lint             # clippy with warnings denied
```

`make fmt-check` and `make lint` must pass before a change is committed.

Run `make init-pre-commit-hooks` once after cloning to enforce this
automatically; `make pre-commit-run-all-files` runs every hook against the
whole tree.

## Key Bindings

- `j/k` or `↑/↓` — Navigate commits
- `Space` — Toggle Quick View (commit detail + diff)
- `/` — Search forward (type query, Enter to confirm, Esc to cancel)
- `?` — Search backward
- `n` — Next match
- `N` — Previous match
- `c` — Open commit window (stage/unstage files, write message, commit)
- `s` — Open stash view (browse stash stack, view files, apply/pop/drop)
- `p` — Pull from remote as a fast-forward (stash, fetch --all --prune, pop)
- `P` — Pull from remote as a merge commit (stash, fetch --all --prune, pop)
- `f` — Fetch all remotes with pruning (`git fetch --all --prune`)
- `F` — Fetch all remotes (`git fetch --all`)
- `b` — Toggle branch filter (show the current branch's main line, first-parent history)
- `B` — Open branch picker (Enter to checkout, Esc to cancel)
- `w` — Toggle worktree checkouts in the graph
- `r` — Toggle remote branch tips
- `g/G` — Jump to first/last commit
- `Ctrl+f/b`, `PgDn/PgUp` — Page down/up
- `q/Esc` — Quit (or close Quick View)
