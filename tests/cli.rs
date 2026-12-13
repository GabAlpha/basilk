//! End-to-end tests that spawn the real binary. They verify the agent CLI
//! contract: non-TUI commands, JSON output, exit codes, the audit log and
//! the `history` query. The TUI refresh itself is covered by the in-process
//! event-loop tests in `src/app/tests.rs`.

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::Value;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_basilk"))
        .args(args)
        .env("BASILK_CONFIG_DIR", dir)
        .output()
        .expect("failed to spawn basilk")
}

fn run_stdin(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_basilk"))
        .args(args)
        .env("BASILK_CONFIG_DIR", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn basilk");

    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(input.as_bytes())
        .expect("write stdin");
    drop(child.stdin.take());

    child.wait_with_output().expect("wait for basilk")
}

fn stdout_json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "expected success, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("stdout is JSON")
}

fn stderr_json(output: &Output) -> Value {
    assert!(!output.status.success(), "expected a failure");
    serde_json::from_slice(&output.stderr).expect("stderr is JSON")
}

#[test]
fn version_flag_prints_the_version_and_exits_successfully() {
    for flag in ["--version", "-V"] {
        let out = Command::new(env!("CARGO_BIN_EXE_basilk"))
            .arg(flag)
            .output()
            .expect("failed to spawn basilk");

        assert!(out.status.success(), "expected exit code 0");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            env!("CARGO_PKG_VERSION"),
            "{flag} must print exactly the package version"
        );
    }
}

#[test]
fn help_flags_list_every_command_and_exit_successfully() {
    for flag in ["--help", "-h"] {
        let out = Command::new(env!("CARGO_BIN_EXE_basilk"))
            .arg(flag)
            .output()
            .expect("failed to spawn basilk");

        assert!(out.status.success(), "{flag}: expected exit code 0");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("Usage: basilk"), "{flag}: missing usage");
        for command in ["project", "task", "note", "status", "history"] {
            assert!(
                stdout.contains(command),
                "{flag}: missing command {command}"
            );
        }
        assert!(stdout.contains("--json"), "{flag}: missing --json");
        assert!(stdout.contains("Exit codes"), "{flag}: missing exit codes");
    }
}

#[test]
fn status_bootstraps_the_data_file_and_reports_paths() {
    let dir = tempfile::tempdir().unwrap();

    let report = stdout_json(&run(dir.path(), &["status", "--json"]));

    assert_eq!(report["projects"], 0);
    assert_eq!(report["tasks"], 0);
    assert_eq!(report["notes"], 0);
    assert_eq!(report["audit_events"], 0);
    assert_eq!(
        report["data_path"].as_str().unwrap(),
        dir.path().join("basilk_data.json").to_str().unwrap()
    );
    assert!(dir.path().join("basilk_data.json").is_file());
}

#[test]
fn project_and_task_crud_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let created = stdout_json(&run(root, &["project", "add", "Work", "--json"]));
    assert_eq!(created["title"], "Work");
    assert!(created["tasks"].as_array().unwrap().is_empty());

    let duplicate = run(root, &["project", "add", "Work", "--json"]);
    assert_eq!(duplicate.status.code(), Some(1));
    assert_eq!(stderr_json(&duplicate)["error"]["kind"], "conflict");

    let task = stdout_json(&run(
        root,
        &[
            "task",
            "add",
            "write docs",
            "--project",
            "Work",
            "--priority",
            "high",
            "--note",
            "draft",
            "--estimate",
            "3",
            "--json",
        ],
    ));
    assert_eq!(task["project"], "Work");
    assert_eq!(task["status"], "UpNext");
    assert_eq!(task["priority"], 1);
    assert_eq!(task["note"], "draft");
    assert_eq!(task["estimated_hours"], 3);
    assert!(task["created_at"].as_u64().is_some());

    let tasks = stdout_json(&run(root, &["task", "list", "--project", "Work", "--json"]));
    assert_eq!(tasks.as_array().unwrap().len(), 1);

    let done = stdout_json(&run(
        root,
        &[
            "task",
            "update",
            "write docs",
            "--project",
            "Work",
            "--status",
            "done",
            "--json",
        ],
    ));
    assert_eq!(done["status"], "Done");
    assert_eq!(done["priority"], 0);
    assert!(done["completed_at"].as_u64().is_some());

    let reopened = stdout_json(&run(
        root,
        &[
            "task",
            "update",
            "write docs",
            "--project",
            "Work",
            "--status",
            "in-progress",
            "--priority",
            "medium",
            "--json",
        ],
    ));
    assert_eq!(reopened["status"], "OnGoing");
    assert_eq!(reopened["priority"], 2);
    assert!(reopened["completed_at"].is_null());

    // --project is optional when the title is unique.
    let fetched = stdout_json(&run(root, &["task", "get", "write docs", "--json"]));
    assert_eq!(fetched["project"], "Work");

    let project = stdout_json(&run(root, &["project", "get", "Work", "--json"]));
    assert_eq!(project["tasks"].as_array().unwrap().len(), 1);

    let renamed = stdout_json(&run(
        root,
        &["project", "rename", "Work", "Personal", "--json"],
    ));
    assert_eq!(renamed["title"], "Personal");

    let deleted = stdout_json(&run(
        root,
        &[
            "task",
            "delete",
            "write docs",
            "--project",
            "Personal",
            "--yes",
            "--json",
        ],
    ));
    assert_eq!(deleted["deleted"], true);
    assert_eq!(
        stdout_json(&run(
            root,
            &["task", "list", "--project", "Personal", "--json"]
        ))
        .as_array()
        .unwrap()
        .len(),
        0
    );

    let project = stdout_json(&run(
        root,
        &["project", "delete", "Personal", "--yes", "--json"],
    ));
    assert_eq!(project["deleted"], true);
    assert_eq!(project["tasks"], 0);
}

#[test]
fn non_interactive_delete_requires_yes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    stdout_json(&run(root, &["project", "add", "p", "--json"]));
    stdout_json(&run(
        root,
        &["task", "add", "t", "--project", "p", "--json"],
    ));

    let refused = run(root, &["task", "delete", "t", "--project", "p", "--json"]);
    let error = stderr_json(&refused);
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(error["error"]["kind"], "confirmation_required");
    assert!(error["error"]["hint"].as_str().unwrap().contains("--yes"));

    // The refusal did not delete anything.
    assert_eq!(
        stdout_json(&run(root, &["task", "list", "--json"]))
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let deleted = stdout_json(&run(
        root,
        &["task", "delete", "t", "--project", "p", "--yes", "--json"],
    ));
    assert_eq!(deleted["deleted"], true);
}

#[test]
fn ambiguous_task_title_requires_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    stdout_json(&run(root, &["project", "add", "a", "--json"]));
    stdout_json(&run(root, &["project", "add", "b", "--json"]));
    stdout_json(&run(
        root,
        &["task", "add", "t", "--project", "a", "--json"],
    ));
    stdout_json(&run(
        root,
        &["task", "add", "t", "--project", "b", "--json"],
    ));

    let ambiguous = run(root, &["task", "get", "t", "--json"]);
    let error = stderr_json(&ambiguous);
    assert_eq!(ambiguous.status.code(), Some(1));
    assert_eq!(error["error"]["kind"], "ambiguous");
    assert!(error["error"]["hint"]
        .as_str()
        .unwrap()
        .contains("--project"));

    let fetched = stdout_json(&run(
        root,
        &["task", "get", "t", "--project", "b", "--json"],
    ));
    assert_eq!(fetched["project"], "b");
}

#[test]
fn status_and_priority_validation_is_machine_readable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    stdout_json(&run(root, &["project", "add", "p", "--json"]));

    let invalid_status = run(
        root,
        &[
            "task",
            "add",
            "t",
            "--project",
            "p",
            "--status",
            "blocked",
            "--json",
        ],
    );
    assert_eq!(invalid_status.status.code(), Some(2));
    assert_eq!(
        stderr_json(&invalid_status)["error"]["kind"],
        "invalid_status"
    );

    let invalid_priority = run(
        root,
        &[
            "task",
            "add",
            "t",
            "--project",
            "p",
            "--priority",
            "urgent",
            "--json",
        ],
    );
    assert_eq!(invalid_priority.status.code(), Some(2));
    assert_eq!(
        stderr_json(&invalid_priority)["error"]["kind"],
        "invalid_priority"
    );

    let done_with_priority = run(
        root,
        &[
            "task",
            "add",
            "t",
            "--project",
            "p",
            "--status",
            "done",
            "--priority",
            "high",
            "--json",
        ],
    );
    assert_eq!(done_with_priority.status.code(), Some(2));
    assert_eq!(
        stderr_json(&done_with_priority)["error"]["kind"],
        "invalid_priority"
    );

    stdout_json(&run(
        root,
        &["task", "add", "t", "--project", "p", "--json"],
    ));
    let no_fields = run(root, &["task", "update", "t", "--project", "p", "--json"]);
    assert_eq!(no_fields.status.code(), Some(2));
    assert_eq!(
        stderr_json(&no_fields)["error"]["kind"],
        "nothing_to_update"
    );
}

#[test]
fn note_crud_and_stdin_body() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    let created = stdout_json(&run_stdin(
        root,
        &["note", "add", "ideas", "--body-file", "-", "--json"],
        "hello\nworld\n",
    ));
    assert_eq!(created["title"], "ideas");
    assert_eq!(created["body"], "hello\nworld\n");

    let list = stdout_json(&run(root, &["note", "list", "--json"]));
    assert_eq!(list[0]["snippet"], "hello");

    let raw = run(root, &["note", "get", "ideas"]);
    assert!(raw.status.success());
    assert_eq!(String::from_utf8_lossy(&raw.stdout), "hello\nworld\n");

    let updated = stdout_json(&run(
        root,
        &[
            "note", "update", "ideas", "--title", "plan", "--body", "new body", "--json",
        ],
    ));
    assert_eq!(updated["title"], "plan");
    assert_eq!(updated["body"], "new body");
    assert!(updated["updated_at"].as_u64().is_some());

    let deleted = stdout_json(&run(root, &["note", "delete", "plan", "--yes", "--json"]));
    assert_eq!(deleted["deleted"], true);
    assert_eq!(
        stdout_json(&run(root, &["note", "list", "--json"]))
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn audit_log_records_before_after_and_history_filters() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    stdout_json(&run(root, &["project", "add", "p", "--json"]));
    stdout_json(&run(
        root,
        &["task", "add", "t", "--project", "p", "--json"],
    ));
    stdout_json(&run(
        root,
        &[
            "task",
            "update",
            "t",
            "--project",
            "p",
            "--status",
            "done",
            "--json",
        ],
    ));
    stdout_json(&run(
        root,
        &["note", "add", "n", "--body", "body", "--json"],
    ));

    let log = fs::read_to_string(root.join("basilk_audit.jsonl")).unwrap();
    let events: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events.len(), 4);
    assert_eq!(events[0]["action"], "project.create");
    assert_eq!(events[0]["source"], "cli");
    assert_eq!(events[1]["action"], "task.create");
    assert_eq!(events[2]["action"], "task.update");
    assert_eq!(events[2]["before"]["status"], "UpNext");
    assert_eq!(events[2]["after"]["status"], "Done");
    assert_eq!(events[3]["action"], "note.create");
    assert!(events.iter().all(|event| event["pid"].as_u64().is_some()));

    let history = stdout_json(&run(root, &["history", "--json"]));
    assert_eq!(history.as_array().unwrap().len(), 4);

    let last_two = stdout_json(&run(root, &["history", "--limit", "2", "--json"]));
    assert_eq!(last_two.as_array().unwrap().len(), 2);
    assert_eq!(last_two[0]["action"], "task.update");
    assert_eq!(last_two[1]["action"], "note.create");

    let task_updates = stdout_json(&run(
        root,
        &["history", "--action", "task.update", "--json"],
    ));
    assert_eq!(task_updates.as_array().unwrap().len(), 1);

    let cli_events = stdout_json(&run(root, &["history", "--source", "cli", "--json"]));
    assert_eq!(cli_events.as_array().unwrap().len(), 4);

    let human = run(root, &["history", "--limit", "1"]);
    assert!(human.status.success());
    let stdout = String::from_utf8_lossy(&human.stdout);
    assert!(stdout.contains("cli"));
    assert!(stdout.contains("note.create"));
    assert!(stdout.contains("note=n"));
}

#[test]
fn history_still_works_when_the_data_file_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    stdout_json(&run(root, &["project", "add", "p", "--json"]));
    fs::write(root.join("basilk_data.json"), "{ not json").unwrap();

    let history = stdout_json(&run(root, &["history", "--json"]));
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["action"], "project.create");
}

#[test]
fn missing_project_error_has_a_hint() {
    let dir = tempfile::tempdir().unwrap();

    let out = run(dir.path(), &["task", "list", "--project", "nope", "--json"]);
    let error = stderr_json(&out);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(error["error"]["kind"], "not_found");
    assert!(error["error"]["hint"].as_str().is_some());
}

#[test]
fn json_without_a_subcommand_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();

    let out = run(dir.path(), &["--json"]);
    let error = stderr_json(&out);

    assert_eq!(out.status.code(), Some(2));
    assert_eq!(error["error"]["kind"], "usage");
}

#[test]
fn missing_subcommand_is_json_when_requested() {
    let dir = tempfile::tempdir().unwrap();

    let out = run(dir.path(), &["project", "--json"]);
    let error = stderr_json(&out);

    assert_eq!(out.status.code(), Some(2));
    assert_eq!(error["error"]["kind"], "usage");
}

#[test]
fn task_mutations_require_a_project_when_several_exist() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    stdout_json(&run(root, &["project", "add", "a", "--json"]));
    stdout_json(&run(root, &["project", "add", "b", "--json"]));

    let out = run(root, &["task", "add", "t", "--json"]);
    let error = stderr_json(&out);

    assert_eq!(out.status.code(), Some(2));
    assert_eq!(error["error"]["kind"], "project_required");
    assert!(error["error"]["hint"].as_str().unwrap().contains("a, b"));
}

#[test]
fn clap_errors_are_json_when_requested() {
    let dir = tempfile::tempdir().unwrap();

    let out = run(dir.path(), &["task", "frobnicate", "--json"]);
    let error = stderr_json(&out);

    assert_eq!(out.status.code(), Some(2));
    assert_eq!(error["error"]["kind"], "usage");

    let out = run(dir.path(), &["history", "--source", "other", "--json"]);
    let error = stderr_json(&out);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(error["error"]["kind"], "usage");
}
