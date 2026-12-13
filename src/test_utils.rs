use crate::app::{App, ViewMode};
use crate::json::Json;
use crate::project::Project;
use crate::task::{Task, TASK_PRIORITY_NONE, TASK_STATUS_UP_NEXT};
use ratatui::widgets::ListState;
use std::sync::Mutex;
use tempfile::TempDir;

/// Serializes tests that mutate the process-wide `BASILK_CONFIG_DIR`
/// env var.
pub(crate) static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Points the JSON storage at a fresh temporary directory.
/// The returned `TempDir` must be kept alive for the duration of the test.
pub(crate) fn setup_temp_config() -> TempDir {
    let dir = TempDir::new().unwrap();
    std::env::set_var("BASILK_CONFIG_DIR", dir.path());
    Json::check().unwrap();
    dir
}

pub(crate) fn make_app(projects: Vec<Project>) -> App {
    App {
        selected_project_index: ListState::default().with_selected(Some(0)),
        selected_task_index: ListState::default().with_selected(Some(0)),
        selected_status_task_index: ListState::default().with_selected(Some(0)),
        selected_priority_task_index: ListState::default().with_selected(Some(0)),
        delete_confirm_index: ListState::default().with_selected(Some(0)),
        view_mode: ViewMode::default(),
        previous_view_mode: ViewMode::default(),
        projects,
        hide_done_tasks: true,
        timer: None,
        board_view: false,
        board_lane: 0,
        board_lane_states: [
            ListState::default().with_selected(Some(0)),
            ListState::default().with_selected(Some(0)),
            ListState::default().with_selected(Some(0)),
        ],
        notes: vec![],
        selected_note_index: ListState::default().with_selected(Some(0)),
        note_scroll: 0,
        note_textarea: None,
        last_data_revision: None,
        external_change_notice_until: None,
        swallow_next_key: false,
        watch_external_changes: false,
    }
}

pub(crate) fn make_task(title: &str, status: &str, priority: u8) -> Task {
    Task {
        title: title.to_string(),
        status: status.to_string(),
        priority,
        created_at: Some(1_700_000_000),
        completed_at: None,
        note: String::new(),
        time_spent_secs: 0,
        estimated_hours: 0,
    }
}

pub(crate) fn sample_projects() -> Vec<Project> {
    vec![
        Project {
            title: "alpha".to_string(),
            tasks: vec![
                make_task("a1", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("a2", TASK_STATUS_UP_NEXT, 1),
            ],
        },
        Project {
            title: "beta".to_string(),
            tasks: vec![],
        },
    ]
}
