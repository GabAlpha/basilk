<p align="center"><img src="./assets/basil-k.jpg" width=240></img></p>
<p align="center"><i>illustration generated using <a href="https://perchance.org/ai-pixel-art-generator">perchance.org</a></i></p>

<p align="center">English | <a href="./README.zh-CN.md">中文</a></p>

<h1 align="center">basilk</h1>
<p align="center">A Terminal User Interface (TUI) to manage your tasks with minimal kanban logic</p>

<img src="./assets/basilk.gif"></img>

## History
It was a [very hot August night](https://www.meteo.it/notizie/meteo-caldo-in-aumento-la-tendenza-verso-ferragosto-c95aa7dc), and I was organizing my activities when at a certain point I felt the need for a software that could help me with this, something simple and portable. **basilk** is created as a summer project to learn Rust and to be able to use the software anywhere. 

The name [_/ˈbæzəlkeɪ/_](https://gabalpha.github.io/read-audio/?p=https://github.com/GabAlpha/basilk/raw/master/assets/basil-k.wav) comes from the basil plant, which is easy to grow and maintain, and "k" stands for kanban.

<details>
<summary>Another story</summary>

<p align="center"><img src="./assets/bas-silk.jpg" width=240></img></p>
<p align="center"><i>illustration generated using <a href="https://perchance.org/ai-pixel-art-generator">perchance.org</a></i></p>

The name [_/ˈbæzsɪlk/_](https://gabalpha.github.io/read-audio/?p=https://github.com/GabAlpha/basilk/raw/master/assets/bas-silk.wav) comes from the union of basil and silk as a symbol of elaborateness due to its production process.
</details>

## About
**basilk** is structured to create projects and within each project to create tasks with a specific status (Up Next/On Going/Done).

The data structure is saved in `.json` format and is available in the directory:
```
Linux
~/.config/basilk

macOS
~/Library/Application Support/basilk

Windows
<USER>\AppData\Roaming\basilk
```
The choice to use the JSON format is to make easier to export

This is a fork of the original [basilk](https://github.com/GabAlpha/basilk) project. For the original version, please refer to the upstream repository.

## Installation

```sh
git clone https://github.com/LiuYinCarl/basilk && cd basilk
cargo install --path .
```

Prebuilt binaries for Linux, macOS (Intel & Apple Silicon) and Windows are
attached to every [GitHub Release](https://github.com/LiuYinCarl/basilk/releases).

## Versioning & Releases

Basilk follows [Semantic Versioning](https://semver.org/) (`MAJOR.MINOR.PATCH`,
stored in `Cargo.toml`). Releases are **tag-driven** — pushing the `vX.Y.Z`
tag triggers the [Release workflow](.github/workflows/release.yml) to build
and publish.

**Every code change must bump the version in the same commit** — a code
commit without a version bump can never become a release, so this is
enforced for you:

- A `pre-commit` hook blocks code commits that don't bump the version
  (code = `src/`, `tests/`, `Cargo.toml`, `Cargo.lock`). Enable the repo
  hooks once per clone:
  ```sh
  ./scripts/install-hooks.sh
  ```
- A CI check (`version-bump` job) fails any push/PR that changes code
  without bumping the version.

The flow with hooks enabled:

1. Make your code changes, then bump the version (updates `Cargo.toml` +
   `Cargo.lock` in the working tree):
   ```sh
   ./scripts/bump-version.sh patch   # or minor / major
   ```
2. Stage everything and commit — the `post-commit` hook creates the
   `vX.Y.Z` tag automatically.
3. Push — the tag triggers the release build:
   ```sh
   git push origin master --tags
   ```

The workflow then builds binaries for Linux, macOS (Intel & Apple Silicon)
and Windows, attaches them to a GitHub Release with auto-generated notes,
and verifies the tag matches the version in `Cargo.toml` (it fails otherwise,
so release binaries always report the tagged version).

The manual **Run workflow** button can re-publish an existing tag (e.g. after
a CI fix); it takes the tag name as input.

## Usage
Run

```sh
basilk
```

## Agent CLI (non-TUI)

Every subcommand is non-interactive and never renders the TUI, so scripts and
agents can drive basilk while a human keeps the TUI open:

```sh
basilk status --json
basilk project list
basilk project add "Work"
basilk task add "write docs" --project Work --priority high --note "draft"
basilk task update "write docs" --project Work --status done
basilk task list --project Work --json
basilk note add "ideas" --body-file -
basilk history --limit 20 --json
```

- `--json` is global and prints machine-readable JSON; errors go to stderr as
  `{"error":{"kind":...,"message":...,"hint":...}}`.
- Exit codes: `0` success, `1` data / not-found / conflict, `2` usage or
  confirmation error.
- Destructive commands (`project delete`, `task delete`, `note delete`) ask for
  confirmation on a terminal and require `--yes` in a non-interactive session.
  If the data file changes while an interactive prompt is waiting, the CLI
  aborts with `data_changed` and deletes nothing; re-run the command.
- `task add` uses the only project when `--project` is omitted; with several
  projects it requires `--project`. `task get/update/delete` search all
  projects when `--project` is omitted and require it only when the title is
  ambiguous.
- Status aliases: `UpNext`/`todo`, `OnGoing`/`in-progress`/`doing`,
  `Done`/`completed`. Priority: `0`/`none`, `1`/`high`, `2`/`medium`,
  `3`/`low` (the TUI's `!!!`/`!!`/`!` indicators are accepted too).
  `--note-file -` and `--body-file -` read from stdin.
- `basilk --help` lists every command and option.

### Live collaboration with a running TUI

The TUI polls its data file (roughly every 250 ms). Any write made by an agent
CLI command is reloaded automatically, keeping the current selection by title
and rebinding a running timer. If the data changes while a confirmation, edit or
detail modal is open, the TUI cancels that modal, shows `↻ external change`, and
reloads; repeat the action on the fresh state. Read-only views reload in place.
Concurrent writes are last-writer-wins at the file level; the audit log records
both sides so a lost update is visible and recoverable.

### Audit log and recovery

Every project, task and note mutation appends one JSON line to
`basilk_audit.jsonl` in the data directory:

```json
{"ts":1760000000,"source":"cli","action":"task.update","pid":1234,
 "project":"Work","task":"write docs",
 "before":{"title":"write docs","status":"UpNext"},
 "after":{"title":"write docs","status":"Done"}}
```

`source` is `tui` or `cli`; actions are
`project.create|rename|delete`, `task.create|update|delete` and
`note.create|update|delete`. `before`/`after` hold the complete record (the
example above abbreviates it; a create has only `after`, a delete only
`before`), which makes it possible to restore a deleted task, project or note
by hand. The file is append-only and is never rewritten by basilk. Inspect it
with:

```sh
basilk history --limit 50
basilk history --project Work --task "write docs" --json
basilk history --action task.update --source cli
```

`history` returns the newest `--limit` events in chronological order
(`--limit 0` means all) and still works when the data file is corrupt, because
it only reads the audit log.

## Keybindings

Press `h` to view the keybinding list in-app.

### Global
| Key | Action |
|---|---|
| `q` | Quit |

### Project List View
| Key | Action |
|---|---|
| `↑` `↓`  `k` `j`  `Tab` `Shift+Tab` | Navigate projects |
| `Enter`  `→`  `l` | Enter project (view tasks) |
| `m` | Open notes |
| `n` | New project |
| `r` | Rename selected project |
| `d` | Delete selected project |
| `c` | Pomodoro (countdown) timer |
| `h` | Help |

### Task List View
| Key | Action |
|---|---|
| `↑` `↓`  `k` `j`  `Tab` `Shift+Tab` | Navigate tasks |
| `←` `→` | Switch lane (board view) |
| `b` | Toggle board / list view |
| `Esc`  `←` | Back to project list |
| `Enter` | Change task status |
| `p` | Change task priority |
| `n` | New task |
| `r` | Rename selected task |
| `v` | View task details |
| `e` | Edit task note |
| `d` | Delete selected task |
| `t` | Toggle show/hide completed tasks |
| `s` | Stopwatch timer for selected task |
| `c` | Pomodoro (countdown) timer |
| `h` | Help |

### Change Status / Priority Modals
| Key | Action |
|---|---|
| `↑` `↓`  `k` `j`  `Tab` `Shift+Tab` | Navigate options |
| `Enter` | Confirm selection |
| `Esc` | Cancel |

### Input Modals (New / Rename / Edit Note)
| Key | Action |
|---|---|
| `Enter` | Confirm |
| `Esc` | Cancel |

### Delete Confirmation Modals
| Key | Action |
|---|---|
| `y` | Confirm delete |
| `n` | Cancel |

### Task Details View
| Key | Action |
|---|---|
| `e` | Edit task note |
| `g` | Edit estimated time (hours, `0` = no estimate) |
| Any other key | Close details |

### Timer View
| Key | Action |
|---|---|
| `Space` | Pause / resume |
| `Enter` | Stop (a stopwatch saves its elapsed time to the bound task) |
| `Esc` | Close (timer keeps running in the background) |

### Notes List View
| Key | Action |
|---|---|
| `↑` `↓`  `k` `j`  `Tab` `Shift+Tab` | Navigate notes |
| `Enter`  `→`  `l`  `v` | Open the note preview |
| `n` | New note |
| `r` | Rename selected note |
| `d` | Delete selected note |
| `Esc`  `←` | Back to project list |
| `h` | Help |

### Note Preview View
| Key | Action |
|---|---|
| `↑` `↓`  `k` `j` | Scroll |
| `PageUp` `PageDown` | Page up / down |
| `g`  `G` | Top / bottom |
| `e` | Edit (Markdown source) |
| `Esc`  `Enter` | Back to notes list |
| `h` | Help |

### Note Editor View
| Key | Action |
|---|---|
| `Esc` | Save and return to the preview |
| Any other key | Editing (multi-line, handled by the editor) |

The timer keeps running while you navigate (even back to the project list); it stops when you press `Enter` in the timer view or when you quit.

- **Stopwatch** (`s`, task list): bound to the selected task; the elapsed time accumulates into the task's **Time Spent**, shown in the details view next to the task's **Estimate** (how long you expect the task to take, editable per task with `g`; the details view shows what percentage of the estimate has been spent).
- **Pomodoro** (`c`, both views): a global countdown for focus sessions; at zero it rings the terminal bell and stays on screen (showing `time's up!`) until you press any key. It is not tied to any task, so nothing is accumulated.

Tasks are displayed as `[Status] Title` with optional `[Priority]` prefix and, for tasks with an estimate set, a `[x%]` suffix showing how much of the estimate has been spent (red once it reaches 100%).
- Statuses: **UpNext** (magenta), **OnGoing** (yellow), **Done** (green, ~~crossed out~~)
- Priorities: `!` (highest), `!!` (high), `!!!` (low)

Completed tasks are **hidden by default** in the task list view. Press `t` to toggle their visibility.

Press `b` in the task list view to switch to a kanban **board view**: three vertical lanes (**Up Next** / **On Going** / **Done**), each titled with its task count, the focused lane highlighted in its status color. Use `←`/`→` to move between lanes and `↑`/`↓` to select a task within a lane; every other shortcut (`v` details, `Enter` status, `p` priority, timers, …) works the same, and changing a task's status moves it to the matching lane. The board always shows the Done lane, regardless of the `t` setting (which is a no-op while the board is active).

Press `m` in the project list view to open **notes**: global, project-independent memos. A note is a titled entry whose body is Markdown; opening one shows a full-page rendered preview (headings, bold/italic, code blocks, lists, quotes, links), and `e` switches to a full-page multi-line editor for the Markdown source (`Esc` saves and returns to the preview).

## Contributing
> [!NOTE]  
> This project is now in beta version and is expected to have bugs

As I mentioned above, this is my first project in Rust, so contributions and help are welcome! If you have any suggestions, improvements, or bug fixes, feel free to submit a pull request or open a new issue.

### Testing & coverage

The test suite runs with `cargo test` and includes property tests (`src/property_tests.rs`). Coverage is measured with [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) (`cargo llvm-cov --workspace`) and enforced in CI (`--fail-under-lines 95`); the suite currently sits around **99.5% line coverage** — the only uncovered lines are the real-terminal glue in `main.rs` (`main`, `init_terminal`, `restore_terminal`, `CrosstermSource::next_key`), which cannot run inside a unit test. The full event loop, every view mode, and every key handler are exercised in-process via synthetic events and a `TestBackend`.

## License

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg?style=flat&logo=GitHub&labelColor=1D272B&color=819188&logoColor=white)](./LICENSE-MIT)
[![License: Apache 2.0](https://img.shields.io/badge/License-Apache%202.0-blue.svg?style=flat&logo=GitHub&labelColor=1D272B&color=819188&logoColor=white)](./LICENSE-APACHE)

Licensed under either of [Apache License Version 2.0](./LICENSE-APACHE) or [The MIT License](./LICENSE-MIT) at your option.
