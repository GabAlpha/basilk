# Basilk Agent Guide

Basilk is a TUI-based kanban task manager written in Rust using `ratatui`.

## Essential Commands

- **Build**: `cargo build`
- **Run**: `cargo run` (no subcommand starts the TUI)
- **Agent CLI**: `cargo run -- task list --json`, `cargo run -- history --limit 20` (non-TUI; see `README.md`)
- **Test**: `cargo test` (unit tests live in per-module `#[cfg(test)]` blocks; `src/property_tests.rs` holds proptest-based fuzz/property tests)
- **Coverage**: `cargo llvm-cov --workspace` (install with `cargo install cargo-llvm-cov`; CI runs it via `taiki-e/install-action` with `--fail-under-lines 95`). Local runs measure ~99.5% line coverage. The only uncovered lines are the real-terminal glue in `main.rs` (`main`, `init_terminal`, `restore_terminal`, `CrosstermSource::next_key`), which cannot run inside a unit test; everything else — including the full event loop and every view/modal render — is covered by in-process tests.
- **Releases**: Tag-driven. **Every code change must bump the version in the same commit** — a code commit without a version bump can never become a release, so this is enforced twice: locally by `.githooks/pre-commit` (blocks the commit; enable once per clone with `./scripts/install-hooks.sh`) and on GitHub by the `version-bump` job in `.github/workflows/ci.yml`. "Code" means `src/`, `tests/`, `Cargo.toml`, `Cargo.lock`; docs/scripts/CI changes are exempt. `./scripts/bump-version.sh [patch|minor|major]` updates `Cargo.toml` + `Cargo.lock` in the working tree only (no commit, no tag); the `.githooks/post-commit` hook then creates the `vX.Y.Z` tag automatically after a version-bump commit. Pushing that tag triggers `.github/workflows/release.yml`, which verifies the tag matches `Cargo.toml`, builds binaries for Linux / macOS (Intel + ARM) / Windows and publishes a GitHub Release. The workflow never bumps versions or commits on its own; `workflow_dispatch` re-publishes an existing tag (takes the tag name as input). A `concurrency: group: release` queue prevents racing builds.
- **Benchmarks**: `./scripts/bench.sh` (or `cargo test --release --bin basilk perf_tests -- --ignored --nocapture`) runs the opt-in `perf_tests` module — scaling of `load_items`, full-frame render at 2k tasks, Markdown rendering, JSON persistence. Typical release-build numbers: ~0.3 ms/frame at 2k tasks (250 ms budget), ~2 ms for 10k-task `load_items`, idle CPU 0%.
- **Lint**: `cargo fmt --all -- --check` and `cargo clippy --all-targets --all-features -- -D warnings` (both used in CI)
- **Format**: `cargo fmt`

## Project Structure

- `src/main.rs`: Entry point, clap parsing/JSON usage errors, terminal initialization/restore (including the panic hook), TUI vs. agent dispatch, and `CrosstermSource` (the real-terminal `KeySource`). The event loop lives in `app.rs`.
- `src/app.rs`: The `App` struct, `ViewMode`, `KeyAction`, the `KeySource` trait, all `handle_*` key handlers, board logic, timer tick/settle, external-change reload, `App::render`, and the `run_with_source` event loop. Its tests live in `src/app/tests.rs` (handlers, board, event loop, timer behaviour, external refresh, rendering) and `src/app/perf_tests.rs` (opt-in benchmarks).
- `src/cli.rs`: clap command surface for the non-TUI agent CLI (`project`, `task`, `note`, `status`, `history`; global `--json`, custom `--version`).
- `src/agent.rs`: Execution and presentation for the agent CLI: project/task/note resolution, mutations, JSON/text output, `status`, `history`, and `AgentError` (stable `kind`, `hint`, exit code).
- `src/audit.rs`: Append-only JSONL audit log (`basilk_audit.jsonl`): event helpers, append (`tui`/`cli` source, pid, full before/after), filtered `query`, and counts.
- `src/json.rs`: Data persistence layer (JSON format, atomic writes, `read_all`, data revision fingerprint).
- `src/markdown.rs`: Markdown → ratatui `Text` renderer (`pulldown-cmark` event stream + style stack) used by the note preview.
- `src/migration.rs`: JSON data schema migrations.
- `src/note.rs`: Global note data model and logic (project-independent Markdown memos).
- `src/project.rs`: Project data model and logic.
- `src/task.rs`: Task data model, status/priority constants, and logic.
- `src/timer.rs`: Task-bound stopwatch/countdown runtime state (not persisted); on settle the elapsed seconds are accumulated into `Task.time_spent_secs`.
- `src/ui.rs`: UI utility functions for creating modals and layouts.
- `src/view.rs`: Higher-level UI rendering logic (rendering specific views/modals).
- `src/util.rs`: Miscellaneous utility functions.
- `src/property_tests.rs`: `#[cfg(test)]`-only module with proptest property/fuzz tests.
- `src/test_utils.rs`: `#[cfg(test)]`-only shared fixtures (`make_app`, `make_task`, `setup_temp_config`, `ENV_LOCK`).

## Code Patterns

### App State Management
The `App` struct in `src/app.rs` manages the application state, including selected indices for projects and tasks, the current `ViewMode`, and loaded data.

### View Modes
`ViewMode` enum in `src/app.rs` defines the different screens and states (e.g., `ViewProjects`, `AddTask`, `ViewTasks`).

### Data Persistence
- Data is stored in `basilk_data.json` (a versioned wrapper around the project list, plus a global `notes` list) in the user's config directory; older releases used per-version files (e.g., `911fc.json`) that are migrated on startup.
- `Json::read()` (returns `Result`; a corrupt data file is a startup error with the file path, not a panic) and `Json::write()` handle loading and saving the entire project list; `Json::read_notes()` / `Json::write_notes()` do the same for notes. `Json::read_all()` returns both from the same snapshot. Both write paths read the counterpart back from disk first with a strict parse, so writing projects never drops notes and vice versa — and a write fails without touching the file when the on-disk data cannot be parsed, instead of overwriting the corrupt file with an empty counterpart. Writes are atomic: the payload goes to a sibling `basilk_data.json.tmp` file which is then renamed over the target, so an interrupted write cannot leave a truncated data file.
- `Json::data_revision()` hashes the data file's bytes; the TUI polls it to detect writes from the agent CLI. `Json::read_version()` exposes the schema version for `basilk status`.
- Every mutation also appends an audit event after the data write. The audit log is append-only (never rewritten), uses JSONL, and stores the full before/after record. TUI call sites use `audit::append_best_effort` (a logging failure must not abort an already-applied UI action); CLI call sites use `audit::append_or_warn`. Keep new mutations wired to the corresponding `audit::*` helper with source `SOURCE_TUI` or `SOURCE_CLI`.
- Set the `BASILK_CONFIG_DIR` env var to redirect storage (used by tests with a temp dir).
- Migrations are handled in `migration.rs` by mapping version hashes to transformation functions. A legacy migration deletes the old versioned file only after the rewritten `basilk_data.json` verifies (a recursive `Json::check()`), and the deletion is best-effort.

### TUI Logic
- Uses `ratatui` with `crossterm` backend.
- `App::render` in `src/app.rs` delegates rendering to `View` methods in `view.rs`.
- Modals are created using `Ui` helper methods in `ui.rs`.
- `App::run_with_source` calls `poll_external_changes` before drawing, before dispatching a key, and after handling it. On an external change, `is_data_modal` decides whether the current modal must be cancelled: edit/confirmation modals return to their base list with a `↻ external change` notice, while read-only views and timer/help overlays reload in place. Every write handler calls `begin_write`, which re-checks the revision and cancels the write/returns to the base list if the data changed between the poll and the confirmation. `reload_from_disk` restores selections by title, rebinds a running timer, clamps board lane rows, and falls back safely when the selected project/note disappeared. A cancellation also sets `swallow_next_key` so a key that was already buffered for the cancelled modal cannot act on the list underneath. There is deliberately no pending/deferred-reload state; the CLI is not a long-running service and the TUI prefers a clear abort over a stale confirmation.
- `App.watch_external_changes` is `true` in `App::setup` and `false` in the `make_app` test fixture: the suite shares the process-wide `BASILK_CONFIG_DIR`, and tests must opt in explicitly (see the `app::tests::refresh` module).

## Conventions

- **Naming**: Standard Rust naming conventions (CamelCase for types, snake_case for functions/variables).
- **Static Constants**: Used for task statuses (`TASK_STATUS_DONE`, etc.) and priorities.
- **Error Handling**: Uses `Box<dyn Error>` in `main` and `Result` elsewhere. `unwrap()` is frequently used in data operations.

## Gotchas

- **Input Handling**: `tui-input` is used for text fields. Note that the event loop (`App::run_with_source` in `src/app.rs`) filters for `KeyEventKind::Press` to avoid double-processing on Windows.
- **Panic Safety**: `init_terminal` installs a panic hook that calls `restore_terminal()` before delegating to the default hook, so a panic never strands the terminal in raw mode / alternate screen. Keep this hook in place when touching terminal setup.
- **Event Loop**: `CrosstermSource` in `src/main.rs` uses `event::poll(250ms)` instead of a blocking read so the task timer (`App.timer`) can tick and redraw every second; `App::tick_timer` runs after each iteration of `App::run_with_source` in `src/app.rs`.
- **Timers**: `s` in the task view starts a stopwatch bound to the selected task; `c` in either view starts a global pomodoro countdown (`src/timer.rs`, binding is `Option<TimerTaskBinding>`). A stopwatch persists its seconds on settle (`App::settle_timer` → `Task::add_time_spent` into `time_spent_secs`): on stop or on quit; a pomodoro never persists — at zero it rings the terminal bell once and stays visible in a finished state (modal shows big block digits and "time's up!") until the user dismisses it with any key. Timers keep running across view switches; deleting the bound task drops the timer, deleting a project drops or re-indexes it. Timer modals return to the view they were opened from via `previous_view_mode`.
- **Time Estimate**: Each task has an `estimated_hours` field (0 = no estimate, editable with `g` in the task details view); the details view and timer modal show the percentage of the estimate already spent (both computed via `Task::estimate_progress`, so the two cannot drift), and the task list renders a `[x%]` suffix. Progress math lives in `Task::estimate_progress` (saturating arithmetic — arbitrary JSON values must not overflow). Timers are bound to a task by `(project_index, task_title)`; renaming a bound task updates the timer, deleting it drops the timer. Task titles are unique within a project (the title is the task's stable identity): `Task::create` and `Task::rename` reject duplicates and return `false`, and the add/rename handlers keep the input view open on a rejection so nothing is silently dropped.
- **Data Loading**: `Project::reload` and `Task::reload` read the entire JSON file from disk. Changes are written back to disk immediately after most operations (create, rename, delete, change status/priority). The agent CLI reads the same file and writes it atomically; a running TUI picks the change up via the data revision poll (≈250 ms), except while a modal is open.
- **Audit schema**: `basilk_audit.jsonl` is append-only; do not add compaction/rotation without an explicit product decision. Events have `ts`, `source`, `action`, `pid`, optional `project`/`task`/`note`, and optional `before`/`after` full record snapshots. Actions are `project.create|rename|delete`, `task.create|update|delete`, and `note.create|update|delete` (the before/after diff identifies the changed fields). `basilk history` deliberately skips `Json::check` so it can diagnose a corrupt data file.
- **CLI destructive actions**: `project/task/note delete` prompt only when both stdin and stderr are terminals; otherwise they require `--yes` and return exit code 2 with kind `confirmation_required`. An interactive prompt captures the data revision before reading and calls `ensure_unchanged` after the answer: if another process wrote while the prompt was waiting, it exits with kind `data_changed` (exit 1) and deletes nothing. Data failures use exit code 1; malformed input uses 2.
- **Sorting**: Tasks are sorted during `Task::load_items`. `sort_by_key` is stable and the priority sort runs last, so the final order is **priority-major** with status as the tie-breaker; done tasks (priority reset to NONE) end up last. Unknown statuses/priorities (hand-edited JSON) map past the end of the known sort keys, so they sort last instead of first. `load_items` also normalizes `status == Done ⇒ priority = NONE` on every load, restoring the invariant that hand-edited JSON can break (in-app transitions enforce it in `Task::change_status`).
- **Board View**: `b` in the task view toggles a kanban board (three lanes: Up Next / On Going / Done) rendered by `View::show_board` in `view.rs`. It is a display mode of `ViewMode::ViewTasks`, not a separate `ViewMode`, so all task keybindings work unchanged. State lives in `App.board_view`, `App.board_lane`, and `App.board_lane_states` (per-lane `ListState`); `selected_task_index` (full sorted-list index) remains the selection source of truth — lane navigation just translates (lane, row) into it via `Task::lane_indices`, and `App::board_sync` (called at the end of `Task::load_items` when the board is active, plus explicitly after `DeleteTask`'s `select_previous` via `App::delete_current_task`) re-derives the lane/row after any mutation so the focus follows a task that changed status. While the board is active, `Task::load_items` skips the `hide_done_tasks` filter (the board always shows the Done lane) and `t` is a no-op; `←`/`→` switch lanes (`←` no longer goes back to projects), `Esc` still does. Task lines are built by the shared `Task::repr_spans` helper so the list and board renderings cannot drift.
- **Notes**: `m` in the project view opens the global notes list (`ViewMode::ViewNotes`); notes live in `App.notes` (model in `src/note.rs`) and are stored in the same `basilk_data.json` wrapper (`#[serde(default)]`, so pre-notes files load unchanged; the `e5a1c` migration only bumps the version). `Enter`/`v` opens `ViewNote`, a full-page Markdown preview (`View::show_note` → `markdown::render_markdown`) scrolled via `App.note_scroll`, which is clamped at render time against an estimated wrapped line count (`G` just sets `u16::MAX`). `e` opens `EditNote`, a full-page `tui-textarea` editor stored in `App.note_textarea` (created on entry from the body lines); every key except `Esc` is forwarded to the textarea, and `Esc` saves (`Note::update_body`) and returns to the preview. `ViewNote`/`EditNote` bypass `View::show_items` in `App::render` and take the whole main area. `Note::create` and `Note::rename` reject empty titles (silent no-op, matching the project/task style); `rename` and `update_body` both stamp `updated_at`.
- **Testing**: Tests share fixtures from `src/test_utils.rs`. Any test touching the disk layer must hold `ENV_LOCK` and use `setup_temp_config()` (sets `BASILK_CONFIG_DIR`).
  - **Event loop**: `App::run_with_source` drives the whole draw/dispatch/tick loop against an injected `KeySource`; tests feed it a queue of synthetic `KeyEvent`s (see `app::tests::event_loop` in `src/app/tests.rs`). `CrosstermSource` (the real terminal poll/read, in `src/main.rs`) is the one `KeySource` that tests cannot drive in-process.
  - **Rendering**: `App::render` (and the `View::show_*` functions) are exercised with `ratatui::TestBackend` across every `ViewMode`, including the timer/help/details/delete modals and the board view; `app::tests::render` asserts on the drawn buffer content (`CompletedFrame::buffer`).
  - **Key handlers**: every `App::handle_*` method has direct unit tests (`app::tests::handlers`). Handlers change views themselves via `self.change_view(...)`; tests must set `app.view_mode` before calling a handler that depends on `use_state()` (navigation, modal lists), because `use_state()` picks the `ListState` from the current `view_mode`.
  - **CLI**: `src/cli.rs` unit-tests clap parsing; `src/agent.rs` unit-tests resolution/parsing/presentation; `tests/cli.rs` spawns the real binary via `CARGO_BIN_EXE_basilk` and covers CRUD, JSON errors, exit codes, stdin, the audit log and `history`.
  - **Audit**: `src/audit.rs` unit-tests append-only behavior, malformed-line tolerance, filters/limits and before/after capture. Task/TUI mutation tests assert the emitted `tui` event. Use `setup_temp_config()` so the log path is a temp dir.
  - **External refresh**: `app::tests::refresh` covers immediate list reloads, modal cancellation on an external change, buffered-key swallowing, stale-confirm cancellation, own-write revision handling, selection/timer rebinding, deleted project/note fallbacks, and an event-loop timeout reload.
- **Migrations**: If you change the data schema (e.g., in `Project` or `Task` structs), you **must** add a new migration in `migration.rs` and update `JSON_VERSIONS`.

## Configuration
There is currently no config file mechanism in the codebase (an earlier `src/config.rs` with `ui.show_help` no longer exists). All behavior is compiled in; per-task settings like `estimated_hours` live in the JSON data.
