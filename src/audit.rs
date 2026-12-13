//! Append-only audit log.
//!
//! Every mutation of projects, tasks or notes appends one JSON object per
//! line to `basilk_audit.jsonl` in the data directory. The log records the
//! source (`tui` or `cli`), the action, and the full before/after record, so
//! a human or an agent can inspect what changed and restore an accidentally
//! deleted item. The file is never rewritten or truncated by basilk.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{json::Json, note::Note, project::Project, task::Task};

pub(crate) const SOURCE_TUI: &str = "tui";
pub(crate) const SOURCE_CLI: &str = "cli";

static AUDIT_FILE_NAME: &str = "basilk_audit.jsonl";

/// One line of the audit log. `before`/`after` are omitted for creations and
/// deletions respectively; a change stores the complete record on both sides.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct AuditEvent {
    pub ts: u64,
    pub source: String,
    pub action: String,
    #[serde(default)]
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

impl AuditEvent {
    fn new(source: &str, action: &str) -> Self {
        Self {
            ts: now(),
            source: source.to_string(),
            action: action.to_string(),
            pid: std::process::id(),
            project: None,
            task: None,
            note: None,
            before: None,
            after: None,
        }
    }

    fn project(mut self, title: &str) -> Self {
        self.project = Some(title.to_string());
        self
    }

    fn task(mut self, title: &str) -> Self {
        self.task = Some(title.to_string());
        self
    }

    fn note(mut self, title: &str) -> Self {
        self.note = Some(title.to_string());
        self
    }

    fn before<T: Serialize>(mut self, value: &T) -> Self {
        self.before = serde_json::to_value(value).ok();
        self
    }

    fn after<T: Serialize>(mut self, value: &T) -> Self {
        self.after = serde_json::to_value(value).ok();
        self
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(crate) fn audit_path() -> PathBuf {
    Json::get_dir_path().join(AUDIT_FILE_NAME)
}

/// Append one event. The file is opened in append mode for every event, so
/// the TUI and CLI can log concurrently without coordinating: `O_APPEND`
/// keeps each small write at the end of the file.
pub(crate) fn append(event: &AuditEvent) -> Result<(), String> {
    let line = serde_json::to_string(event)
        .map_err(|e| format!("failed to serialize audit event: {e}"))?;
    let path = audit_path();

    fs::create_dir_all(Json::get_dir_path())
        .map_err(|e| format!("failed to create audit directory: {e}"))?;

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("failed to open {}: {e}", path.display()))?;

    file.write_all(format!("{line}\n").as_bytes())
        .map_err(|e| format!("failed to append to {}: {e}", path.display()))?;
    file.flush()
        .map_err(|e| format!("failed to flush {}: {e}", path.display()))?;

    Ok(())
}

/// TUI call sites must never fail because the audit file is unavailable:
/// the data mutation already succeeded by the time we log it.
pub(crate) fn append_best_effort(event: AuditEvent) {
    let _ = append(&event);
}

/// CLI call sites warn on stderr but still report the mutation as successful.
pub(crate) fn append_or_warn(event: AuditEvent) {
    if let Err(error) = append(&event) {
        eprintln!("basilk: warning: {error}");
    }
}

/// All parseable events, oldest first. Malformed lines (for example a line
/// observed while another process is writing it) are skipped.
pub(crate) fn read_events() -> Vec<AuditEvent> {
    let Ok(content) = fs::read_to_string(audit_path()) else {
        return vec![];
    };

    content
        .lines()
        .filter_map(|line| serde_json::from_str::<AuditEvent>(line).ok())
        .collect()
}

pub(crate) fn count_events() -> usize {
    read_events().len()
}

/// Raw events for `basilk history`: keeps every field, filters by the
/// recorded identifiers/source/action, then returns the newest `limit`
/// events in chronological order (`limit == 0` means all).
pub(crate) fn query(
    limit: usize,
    project: Option<&str>,
    task: Option<&str>,
    action: Option<&str>,
    source: Option<&str>,
) -> Vec<Value> {
    let Ok(content) = fs::read_to_string(audit_path()) else {
        return vec![];
    };

    let mut events: Vec<Value> = content
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(Value::is_object)
        .filter(|event| matches_filter(event, "project", project))
        .filter(|event| matches_filter(event, "task", task))
        .filter(|event| matches_filter(event, "action", action))
        .filter(|event| matches_filter(event, "source", source))
        .collect();

    if limit > 0 && events.len() > limit {
        events.drain(..events.len() - limit);
    }

    events
}

fn matches_filter(event: &Value, field: &str, expected: Option<&str>) -> bool {
    match expected {
        Some(expected) => event.get(field).and_then(Value::as_str) == Some(expected),
        None => true,
    }
}

// ---------- Event helpers ----------

pub(crate) fn project_created(source: &str, project: &Project) -> AuditEvent {
    AuditEvent::new(source, "project.create")
        .project(&project.title)
        .after(project)
}

pub(crate) fn project_renamed(source: &str, old_title: &str, new_title: &str) -> AuditEvent {
    AuditEvent::new(source, "project.rename")
        .project(new_title)
        .before(&json!({ "title": old_title }))
        .after(&json!({ "title": new_title }))
}

pub(crate) fn project_deleted(source: &str, project: &Project) -> AuditEvent {
    AuditEvent::new(source, "project.delete")
        .project(&project.title)
        .before(project)
}

pub(crate) fn task_created(source: &str, project: &str, task: &Task) -> AuditEvent {
    AuditEvent::new(source, "task.create")
        .project(project)
        .task(&task.title)
        .after(task)
}

pub(crate) fn task_changed(
    source: &str,
    action: &str,
    project: &str,
    before: &Task,
    after: &Task,
) -> AuditEvent {
    AuditEvent::new(source, action)
        .project(project)
        .task(&after.title)
        .before(before)
        .after(after)
}

pub(crate) fn task_deleted(source: &str, project: &str, task: &Task) -> AuditEvent {
    AuditEvent::new(source, "task.delete")
        .project(project)
        .task(&task.title)
        .before(task)
}

pub(crate) fn note_created(source: &str, note: &Note) -> AuditEvent {
    AuditEvent::new(source, "note.create")
        .note(&note.title)
        .after(note)
}

pub(crate) fn note_changed(source: &str, action: &str, before: &Note, after: &Note) -> AuditEvent {
    AuditEvent::new(source, action)
        .note(&after.title)
        .before(before)
        .after(after)
}

pub(crate) fn note_deleted(source: &str, note: &Note) -> AuditEvent {
    AuditEvent::new(source, "note.delete")
        .note(&note.title)
        .before(note)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::{TASK_PRIORITY_NONE, TASK_STATUS_DONE};
    use crate::test_utils::{make_task, setup_temp_config, ENV_LOCK};

    fn event(action: &str) -> AuditEvent {
        AuditEvent::new(SOURCE_CLI, action)
            .project("p")
            .task("t")
            .note("n")
    }

    #[test]
    fn append_creates_jsonl_and_appends_in_order() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();

        append(&event("one")).unwrap();
        append(&event("two")).unwrap();

        let content = fs::read_to_string(audit_path()).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            serde_json::from_str::<AuditEvent>(lines[0]).unwrap().action,
            "one"
        );
        assert_eq!(
            serde_json::from_str::<AuditEvent>(lines[1]).unwrap().action,
            "two"
        );
    }

    #[test]
    fn appended_events_record_source_and_pid() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();

        append(&event("task.create")).unwrap();
        let events = read_events();

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].source, SOURCE_CLI);
        assert_eq!(events[0].action, "task.create");
        assert_eq!(events[0].pid, std::process::id());
    }

    #[test]
    fn read_events_skips_malformed_lines() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();

        append(&event("good")).unwrap();
        let mut content = fs::read_to_string(audit_path()).unwrap();
        content.push_str("{ not json\n");
        fs::write(audit_path(), content).unwrap();

        assert_eq!(read_events().len(), 1);
    }

    #[test]
    fn query_filters_and_limits_are_applied() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();

        append(&AuditEvent::new(SOURCE_CLI, "a").project("p1").task("t1")).unwrap();
        append(&AuditEvent::new(SOURCE_TUI, "b").project("p2").task("t2")).unwrap();
        append(&AuditEvent::new(SOURCE_CLI, "c").project("p1").task("t2")).unwrap();

        assert_eq!(query(0, None, None, None, None).len(), 3);
        assert_eq!(query(2, None, None, None, None).len(), 2);
        assert_eq!(query(0, Some("p1"), None, None, None).len(), 2);
        assert_eq!(query(0, None, Some("t2"), None, None).len(), 2);
        assert_eq!(query(0, None, None, Some("a"), None).len(), 1);
        assert_eq!(query(0, None, None, None, Some(SOURCE_TUI)).len(), 1);

        // The newest `limit` events are returned, oldest first.
        let events = query(1, None, None, None, None);
        assert_eq!(events[0]["action"], "c");
    }

    #[test]
    fn query_returns_empty_when_the_log_does_not_exist() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();

        assert!(query(10, None, None, None, None).is_empty());
        assert_eq!(count_events(), 0);
    }

    #[test]
    fn event_helpers_capture_before_and_after() {
        let task = make_task("t", TASK_STATUS_DONE, TASK_PRIORITY_NONE);
        let project = Project {
            title: "p".to_string(),
            tasks: vec![task.clone()],
        };

        let created = project_created(SOURCE_TUI, &project);
        assert_eq!(created.action, "project.create");
        assert!(created.before.is_none());
        assert_eq!(created.after.unwrap()["title"], "p");

        let renamed = project_renamed(SOURCE_CLI, "old", "new");
        assert_eq!(renamed.project.as_deref(), Some("new"));
        assert_eq!(renamed.before.unwrap()["title"], "old");
        assert_eq!(renamed.after.unwrap()["title"], "new");

        let deleted = project_deleted(SOURCE_TUI, &project);
        assert!(deleted.after.is_none());
        assert_eq!(deleted.before.unwrap()["title"], "p");

        let created_task = task_created(SOURCE_CLI, "p", &task);
        assert_eq!(created_task.task.as_deref(), Some("t"));
        assert_eq!(created_task.after.unwrap()["status"], TASK_STATUS_DONE);

        let mut after = task.clone();
        after.title = "renamed".to_string();
        let changed = task_changed(SOURCE_TUI, "task.update", "p", &task, &after);
        assert_eq!(changed.task.as_deref(), Some("renamed"));
        assert_eq!(changed.before.unwrap()["title"], "t");
        assert_eq!(changed.after.unwrap()["title"], "renamed");

        let task_deleted = task_deleted(SOURCE_CLI, "p", &task);
        assert!(task_deleted.after.is_none());
        assert_eq!(task_deleted.before.unwrap()["title"], "t");
    }

    #[test]
    fn note_helpers_capture_full_records() {
        let note = Note {
            title: "n".to_string(),
            body: "# body".to_string(),
            created_at: Some(1),
            updated_at: Some(2),
        };

        let created = note_created(SOURCE_CLI, &note);
        assert_eq!(created.note.as_deref(), Some("n"));
        assert_eq!(created.after.unwrap()["body"], "# body");

        let mut after = note.clone();
        after.body = "new".to_string();
        let changed = note_changed(SOURCE_TUI, "note.update", &note, &after);
        assert_eq!(changed.before.unwrap()["body"], "# body");
        assert_eq!(changed.after.unwrap()["body"], "new");

        let deleted = note_deleted(SOURCE_CLI, &note);
        assert!(deleted.after.is_none());
        assert_eq!(deleted.before.unwrap()["title"], "n");
    }

    #[test]
    fn append_reports_an_unwritable_directory() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("not-a-directory");
        fs::write(&file, b"x").unwrap();
        std::env::set_var("BASILK_CONFIG_DIR", &file);

        let error = append(&event("x")).unwrap_err();
        assert!(error.contains("audit"));

        std::env::remove_var("BASILK_CONFIG_DIR");
    }
}
