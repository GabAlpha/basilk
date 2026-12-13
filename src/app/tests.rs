use super::*;
use crate::test_utils::{make_app, make_task, sample_projects, setup_temp_config, ENV_LOCK};
use crate::timer::TimerTaskBinding;
use ratatui::crossterm::event::KeyModifiers;
use std::time::Duration;

// ---------- Shared helpers for the handler / loop / render tests ----------

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn release_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Release)
}

fn input_with(value: &str) -> Input {
    Input::default().with_value(value.to_string())
}

fn confirm_items() -> Vec<ListItem<'static>> {
    View::delete_confirm_items()
}

fn note(title: &str, body: &str) -> Note {
    Note {
        title: title.to_string(),
        body: body.to_string(),
        created_at: None,
        updated_at: None,
    }
}

/// A stopped (paused) stopwatch with a fixed accumulated time, so tests
/// do not depend on wall-clock timing.
fn paused_stopwatch(secs: u64, project_index: usize, task_title: &str) -> TimerState {
    TimerState {
        kind: TimerKind::Stopwatch,
        target_secs: 0,
        accumulated: Duration::from_secs(secs),
        started_at: None,
        bound: Some(TimerTaskBinding {
            project_index,
            task_title: task_title.to_string(),
        }),
        rung: false,
    }
}

/// A stopped countdown with a fixed accumulated time.
fn paused_countdown(target_secs: u64, accumulated_secs: u64) -> TimerState {
    TimerState {
        kind: TimerKind::Countdown,
        target_secs,
        accumulated: Duration::from_secs(accumulated_secs),
        started_at: None,
        bound: None,
        rung: false,
    }
}

#[test]
fn next_on_empty_items_does_not_panic() {
    let mut app = make_app(vec![]);
    let items: Vec<ListItem> = vec![];

    app.next(&items);
    app.previous(&items);

    assert_eq!(app.selected_project_index.selected(), Some(0));
}

#[test]
fn next_wraps_around_at_the_end() {
    let mut app = make_app(vec![]);
    let items: Vec<ListItem> = vec![ListItem::from("a"), ListItem::from("b")];

    app.next(&items);
    assert_eq!(app.selected_project_index.selected(), Some(1));

    app.next(&items);
    assert_eq!(app.selected_project_index.selected(), Some(0));
}

#[test]
fn previous_wraps_around_at_the_start() {
    let mut app = make_app(vec![]);
    let items: Vec<ListItem> = vec![ListItem::from("a"), ListItem::from("b")];

    app.previous(&items);
    assert_eq!(app.selected_project_index.selected(), Some(1));
}

#[test]
fn use_state_maps_view_modes_to_the_right_list_state() {
    fn assert_state(app: &mut App, mode: ViewMode, expected: fn(&App) -> *const ListState) {
        app.view_mode = mode;
        let actual = app.use_state() as *const ListState;
        assert_eq!(actual, expected(app));
    }

    let mut app = make_app(vec![]);

    assert_state(&mut app, ViewMode::ViewProjects, |a| {
        &a.selected_project_index
    });
    assert_state(&mut app, ViewMode::RenameProject, |a| {
        &a.selected_project_index
    });
    assert_state(&mut app, ViewMode::ViewTasks, |a| &a.selected_task_index);
    assert_state(&mut app, ViewMode::RenameTask, |a| &a.selected_task_index);
    assert_state(&mut app, ViewMode::ViewTaskDetails, |a| {
        &a.selected_task_index
    });
    assert_state(&mut app, ViewMode::ChangeStatusTask, |a| {
        &a.selected_status_task_index
    });
    assert_state(&mut app, ViewMode::ChangePriorityTask, |a| {
        &a.selected_priority_task_index
    });
    assert_state(&mut app, ViewMode::DeleteProject, |a| {
        &a.delete_confirm_index
    });
    assert_state(&mut app, ViewMode::DeleteTask, |a| &a.delete_confirm_index);
    assert_state(&mut app, ViewMode::ViewNotes, |a| &a.selected_note_index);
    assert_state(&mut app, ViewMode::AddNote, |a| &a.selected_note_index);
    assert_state(&mut app, ViewMode::RenameNote, |a| &a.selected_note_index);
    assert_state(&mut app, ViewMode::ViewNote, |a| &a.selected_note_index);
    assert_state(&mut app, ViewMode::EditNote, |a| &a.selected_note_index);
    assert_state(&mut app, ViewMode::DeleteNote, |a| &a.delete_confirm_index);
}

mod board {
    use super::*;
    use crate::task::{
        TASK_PRIORITY_NONE, TASK_STATUS_DONE, TASK_STATUS_ON_GOING, TASK_STATUS_UP_NEXT,
    };
    use crate::test_utils::{make_task, setup_temp_config, ENV_LOCK};

    fn board_app() -> App {
        make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("ongoing", TASK_STATUS_ON_GOING, TASK_PRIORITY_NONE),
                make_task("upnext", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("done", TASK_STATUS_DONE, TASK_PRIORITY_NONE),
            ],
        }])
    }

    #[test]
    fn board_sync_focuses_the_lane_of_the_selected_task() {
        let mut app = board_app();
        app.selected_task_index.select(Some(0)); // "ongoing"

        app.board_sync();

        // TASK_STATUSES order: UpNext = 0, OnGoing = 1, Done = 2
        assert_eq!(app.board_lane, 1);
        assert_eq!(app.board_lane_states[1].selected(), Some(0));
    }

    #[test]
    fn board_sync_follows_a_task_that_changed_lane() {
        let mut app = board_app();
        app.board_view = true;
        app.selected_task_index.select(Some(0));
        app.projects[0].tasks[0].status = TASK_STATUS_DONE.to_string();

        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        // The selection follows the task into the Done lane instead of
        // jumping to the first still-visible list item
        assert_eq!(Task::get_current(&app).title, "ongoing");
        assert_eq!(app.board_lane, 2);
        assert_eq!(app.selected_task_index.selected(), Some(1));
        assert_eq!(app.board_lane_states[2].selected(), Some(0));
    }

    #[test]
    fn lane_indices_groups_by_status_and_ignores_hide_done() {
        let app = board_app();
        assert!(app.hide_done_tasks);

        assert_eq!(Task::lane_indices(&app, TASK_STATUS_UP_NEXT), vec![1]);
        assert_eq!(Task::lane_indices(&app, TASK_STATUS_ON_GOING), vec![0]);
        assert_eq!(Task::lane_indices(&app, TASK_STATUS_DONE), vec![2]);
    }

    #[test]
    fn board_switch_lane_wraps_and_moves_the_task_selection() {
        let mut app = board_app();
        app.selected_task_index.select(Some(0));
        app.board_sync(); // lane 1 (OnGoing)

        app.board_switch_lane(true); // lane 2 (Done)
        assert_eq!(app.board_lane, 2);
        assert_eq!(app.selected_task_index.selected(), Some(2));

        app.board_switch_lane(true); // wraps to lane 0 (UpNext)
        assert_eq!(app.board_lane, 0);
        assert_eq!(app.selected_task_index.selected(), Some(1));

        app.board_switch_lane(false); // back to lane 2 (Done)
        assert_eq!(app.board_lane, 2);
        assert_eq!(app.selected_task_index.selected(), Some(2));
    }

    #[test]
    fn board_switch_lane_into_an_empty_lane_keeps_the_task_selection() {
        let mut app = board_app();
        app.projects[0]
            .tasks
            .retain(|t| t.status != TASK_STATUS_ON_GOING);
        app.selected_task_index.select(Some(0)); // "upnext"
        app.board_sync();
        assert_eq!(app.board_lane, 0);

        app.board_switch_lane(true); // OnGoing lane, now empty

        assert_eq!(app.board_lane, 1);
        assert!(app.board_lane_is_empty());
        assert_eq!(app.selected_task_index.selected(), Some(0));
    }

    #[test]
    fn board_move_wraps_within_the_lane() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("a", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("b", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
            ],
        }]);
        app.selected_task_index.select(Some(0));
        app.board_sync();

        app.board_move(true);
        assert_eq!(app.selected_task_index.selected(), Some(1));

        app.board_move(true); // wraps to the top
        assert_eq!(app.selected_task_index.selected(), Some(0));

        app.board_move(false); // wraps to the bottom
        assert_eq!(app.selected_task_index.selected(), Some(1));
    }

    /// Regression test: deleting a task in board mode used to leave the
    /// board focus on the deleted task's successor while
    /// `selected_task_index` (the action target) moved to the
    /// predecessor — the two must agree after the delete sequence.
    #[test]
    fn delete_in_board_mode_keeps_focus_and_action_target_consistent() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("a", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("b", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("c", TASK_STATUS_ON_GOING, TASK_PRIORITY_NONE),
            ],
        }]);
        app.board_view = true;

        let mut items = vec![];
        Task::load_items(&mut app, &mut items); // sorted: [c, a, b]
        app.selected_task_index.select(Some(1)); // "a"
        app.board_sync();
        assert_eq!(Task::get_current(&app).title, "a");

        // Exercise the same code path as the DeleteTask handler
        app.delete_current_task(&mut items);

        assert_eq!(Task::get_current(&app).title, "c");
        let lane = app.board_lane;
        let row = app.board_lane_states[lane].selected().unwrap();
        let lane_indices = Task::lane_indices(&app, TASK_STATUSES[lane]);
        assert_eq!(
            lane_indices.get(row).copied(),
            app.selected_task_index.selected(),
            "board focus and action target diverged"
        );
    }
}

// ------------------------------------------------------------------------
// Key handlers
// ------------------------------------------------------------------------
mod handlers {
    use super::*;
    use crate::note::Note;
    use crate::project::Project;
    use crate::task::{
        TASK_PRIORITY_NONE, TASK_STATUS_DONE, TASK_STATUS_ON_GOING, TASK_STATUS_UP_NEXT,
    };
    use tui_textarea::TextArea;

    fn tasks_app() -> App {
        make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("a", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("b", TASK_STATUS_UP_NEXT, 1),
            ],
        }])
    }

    // ---- ViewProjects ----

    #[test]
    fn projects_h_opens_help() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        let action = app.handle_view_projects(key(KeyCode::Char('h')), &mut input, &mut items);

        assert_eq!(action, KeyAction::None);
        assert_eq!(app.view_mode, ViewMode::ViewHelp);
        assert_eq!(app.previous_view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn projects_enter_on_an_empty_list_skips() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        let action = app.handle_view_projects(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(action, KeyAction::Skip);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn projects_enter_opens_tasks_and_loads_them() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);

        let action = app.handle_view_projects(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(action, KeyAction::None);
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.selected_task_index.selected(), Some(0));
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn projects_enter_in_board_mode_resyncs_the_board() {
        let mut app = tasks_app();
        app.board_view = true;
        let mut input = Input::default();
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);

        app.handle_view_projects(key(KeyCode::Right), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.board_lane, 0); // UpNext lane of the selected task
        assert_eq!(app.board_lane_states[0].selected(), Some(0));
    }

    #[test]
    fn projects_l_opens_tasks_too() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);

        app.handle_view_projects(key(KeyCode::Char('l')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
    }

    #[test]
    fn projects_r_starts_renaming_the_selected_project() {
        let mut app = make_app(sample_projects());
        let mut input = Input::default();
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);

        app.handle_view_projects(key(KeyCode::Char('r')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::RenameProject);
        assert_eq!(input.value(), "alpha");
    }

    #[test]
    fn projects_r_on_an_empty_list_skips() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        assert_eq!(
            app.handle_view_projects(key(KeyCode::Char('r')), &mut input, &mut items),
            KeyAction::Skip
        );
    }

    #[test]
    fn projects_n_starts_adding_a_project() {
        let mut app = make_app(vec![]);
        let mut input = input_with("stale");
        let mut items = vec![];

        app.handle_view_projects(key(KeyCode::Char('n')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::AddProject);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn projects_d_opens_the_delete_modal() {
        let mut app = make_app(sample_projects());
        let mut input = Input::default();
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);

        app.handle_view_projects(key(KeyCode::Char('d')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::DeleteProject);
    }

    #[test]
    fn projects_d_on_an_empty_list_skips() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        assert_eq!(
            app.handle_view_projects(key(KeyCode::Char('d')), &mut input, &mut items),
            KeyAction::Skip
        );
    }

    #[test]
    fn projects_navigation_keys_move_the_selection() {
        let mut app = make_app(sample_projects());
        let mut input = Input::default();
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);

        app.handle_view_projects(key(KeyCode::Down), &mut input, &mut items);
        assert_eq!(app.selected_project_index.selected(), Some(1));

        app.handle_view_projects(key(KeyCode::Char('j')), &mut input, &mut items);
        assert_eq!(app.selected_project_index.selected(), Some(0)); // wraps

        app.handle_view_projects(key(KeyCode::Up), &mut input, &mut items);
        assert_eq!(app.selected_project_index.selected(), Some(1)); // wraps

        app.handle_view_projects(key(KeyCode::BackTab), &mut input, &mut items);
        app.handle_view_projects(key(KeyCode::Char('k')), &mut input, &mut items);
        assert_eq!(app.selected_project_index.selected(), Some(1));
    }

    #[test]
    fn projects_c_starts_a_countdown_when_no_timer_runs() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_view_projects(key(KeyCode::Char('c')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::SetCountdown);
        assert_eq!(app.previous_view_mode, ViewMode::ViewProjects);
        assert!(app.timer.is_none());
    }

    #[test]
    fn projects_c_opens_the_timer_when_one_runs() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_stopwatch(10, 0, "t"));
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_view_projects(key(KeyCode::Char('c')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::TimerTask);
        assert_eq!(app.previous_view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn projects_m_opens_the_notes_view() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "body")];
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_view_projects(key(KeyCode::Char('m')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn projects_q_quits() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        assert_eq!(
            app.handle_view_projects(key(KeyCode::Char('q')), &mut input, &mut items),
            KeyAction::Quit
        );
    }

    #[test]
    fn projects_unknown_keys_do_nothing() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        let action = app.handle_view_projects(key(KeyCode::Char('z')), &mut input, &mut items);

        assert_eq!(action, KeyAction::None);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    // ---- RenameProject / AddProject / DeleteProject ----

    #[test]
    fn rename_project_enter_renames_and_returns() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(sample_projects());
        let mut input = input_with("renamed");
        let mut items = vec![];

        app.handle_rename_project(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(app.projects[0].title, "renamed");
        assert_eq!(input.value(), "");
    }

    #[test]
    fn rename_project_esc_cancels() {
        let mut app = make_app(sample_projects());
        let mut input = input_with("discard me");
        let mut items = vec![];

        app.handle_rename_project(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(input.value(), "");
        assert_eq!(app.projects[0].title, "alpha");
    }

    #[test]
    fn rename_project_other_keys_edit_the_input() {
        let mut app = make_app(sample_projects());
        app.view_mode = ViewMode::RenameProject;
        let mut input = input_with("ab");
        let mut items = vec![];

        app.handle_rename_project(key(KeyCode::Char('c')), &mut input, &mut items);

        assert_eq!(input.value(), "abc");
        assert_eq!(app.view_mode, ViewMode::RenameProject);
    }

    #[test]
    fn add_project_esc_cancels() {
        let mut app = make_app(vec![]);
        let mut input = input_with("todo");
        let mut items = vec![];

        app.handle_add_project(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert!(app.projects.is_empty());
    }

    #[test]
    fn add_project_empty_enter_just_returns() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_add_project(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert!(app.projects.is_empty());
    }

    #[test]
    fn add_project_enter_creates_and_selects_the_new_project() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        let mut input = input_with("todo");
        let mut items = vec![];

        app.handle_add_project(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(app.projects.len(), 1);
        assert_eq!(app.projects[0].title, "todo");
        assert_eq!(app.selected_project_index.selected(), Some(0));
    }

    #[test]
    fn add_project_other_keys_edit_the_input() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::AddProject;
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_add_project(key(KeyCode::Char('x')), &mut input, &mut items);

        assert_eq!(input.value(), "x");
        assert_eq!(app.view_mode, ViewMode::AddProject);
    }

    #[test]
    fn delete_project_esc_returns_and_resets_the_selection() {
        let mut app = make_app(sample_projects());
        let mut items = vec![];

        let action = app.handle_delete_project(key(KeyCode::Esc), &mut items);

        assert_eq!(action, KeyAction::Skip);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(app.delete_confirm_index.selected(), Some(0));
    }

    #[test]
    fn delete_project_navigation_moves_the_confirm_selection() {
        let mut app = make_app(sample_projects());
        app.view_mode = ViewMode::DeleteProject;
        let mut items = vec![];

        app.handle_delete_project(key(KeyCode::Down), &mut items);
        assert_eq!(app.delete_confirm_index.selected(), Some(1));

        app.handle_delete_project(key(KeyCode::Char('k')), &mut items);
        assert_eq!(app.delete_confirm_index.selected(), Some(0));

        app.handle_delete_project(key(KeyCode::Char('j')), &mut items);
        assert_eq!(app.delete_confirm_index.selected(), Some(1));
    }

    #[test]
    fn delete_project_confirm_deletes_and_returns() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(sample_projects());
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);

        app.handle_delete_project(key(KeyCode::Enter), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(app.projects.len(), 1);
        assert_eq!(app.projects[0].title, "beta");
        assert_eq!(app.delete_confirm_index.selected(), Some(0));
    }

    #[test]
    fn delete_project_cancel_keeps_the_project() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(sample_projects());
        app.delete_confirm_index.select(Some(1));
        let mut items = vec![];

        app.handle_delete_project(key(KeyCode::Enter), &mut items);

        assert_eq!(app.projects.len(), 2);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn delete_project_drops_a_timer_bound_to_it() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(sample_projects()); // alpha=0, beta=1
        app.selected_project_index.select(Some(1));
        app.timer = Some(paused_stopwatch(10, 1, "t"));
        let mut items = vec![];

        app.handle_delete_project(key(KeyCode::Enter), &mut items);

        assert!(app.timer.is_none());
    }

    #[test]
    fn delete_project_reindexes_a_timer_bound_to_a_later_project() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![
            Project {
                title: "a".to_string(),
                tasks: vec![],
            },
            Project {
                title: "b".to_string(),
                tasks: vec![],
            },
            Project {
                title: "c".to_string(),
                tasks: vec![],
            },
        ]);
        app.selected_project_index.select(Some(1)); // delete "b"
        app.timer = Some(paused_stopwatch(10, 2, "t")); // bound to "c"
        let mut items = vec![];

        app.handle_delete_project(key(KeyCode::Enter), &mut items);

        let bound = app.timer.as_ref().unwrap().bound.as_ref().unwrap();
        assert_eq!(bound.project_index, 1);
    }

    // ---- ViewTasks ----

    #[test]
    fn tasks_h_opens_help() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('h')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewHelp);
        assert_eq!(app.previous_view_mode, ViewMode::ViewTasks);
    }

    #[test]
    fn tasks_esc_returns_to_projects() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(items.len(), 1); // project items reloaded
    }

    #[test]
    fn tasks_left_returns_in_list_mode_but_switches_lane_in_board_mode() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Left), &mut input, &mut items);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);

        // Board mode: Left moves the lane focus instead of going back
        let mut app = tasks_app();
        app.board_view = true;
        app.view_mode = ViewMode::ViewTasks;
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.selected_task_index.select(Some(0));
        app.board_sync();
        assert_eq!(app.board_lane, 0);

        app.handle_view_tasks(key(KeyCode::Left), &mut input, &mut items);
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.board_lane, 2); // wrapped backwards to Done
    }

    #[test]
    fn tasks_right_switches_lane_in_board_mode() {
        let mut app = tasks_app();
        app.board_view = true;
        app.view_mode = ViewMode::ViewTasks;
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.selected_task_index.select(Some(0));
        app.board_sync();

        app.handle_view_tasks(key(KeyCode::Right), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.board_lane, 1);
    }

    #[test]
    fn tasks_b_toggles_the_board_and_rebuilds_the_items() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("a", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("done", TASK_STATUS_DONE, TASK_PRIORITY_NONE),
            ],
        }]);
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        assert_eq!(items.len(), 1); // done tasks are hidden in the list

        app.handle_view_tasks(key(KeyCode::Char('b')), &mut input, &mut items);
        assert!(app.board_view);
        assert_eq!(items.len(), 2); // the board always shows the Done lane

        app.handle_view_tasks(key(KeyCode::Char('b')), &mut input, &mut items);
        assert!(!app.board_view);
    }

    #[test]
    fn tasks_enter_opens_the_status_modal() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        assert_eq!(Task::get_current(&app).status, TASK_STATUS_UP_NEXT);

        app.handle_view_tasks(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ChangeStatusTask);
        assert_eq!(app.selected_status_task_index.selected(), Some(0));
    }

    #[test]
    fn tasks_enter_on_an_empty_list_skips() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        let action = app.handle_view_tasks(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(action, KeyAction::Skip);
    }

    #[test]
    fn tasks_actions_on_an_empty_board_lane_skip() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("a", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.board_view = true;
        app.view_mode = ViewMode::ViewTasks;
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.board_lane = 2; // the Done lane is empty

        for code in [
            KeyCode::Enter,
            KeyCode::Char('p'),
            KeyCode::Char('r'),
            KeyCode::Char('d'),
            KeyCode::Char('v'),
            KeyCode::Char('e'),
        ] {
            assert_eq!(
                app.handle_view_tasks(key(code), &mut input, &mut items),
                KeyAction::Skip
            );
        }

        // 's' is also a no-op without a current task, but stays in the view
        app.handle_view_tasks(key(KeyCode::Char('s')), &mut input, &mut items);
        assert!(app.timer.is_none());
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
    }

    #[test]
    fn tasks_p_opens_the_priority_modal() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('p')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ChangePriorityTask);
        let task = Task::get_current(&app);
        let index = TASK_PRIORITIES
            .into_iter()
            .position(|p| p == task.priority)
            .unwrap();
        assert_eq!(app.selected_priority_task_index.selected(), Some(index));
    }

    #[test]
    fn tasks_r_prefills_the_rename_input() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let title = Task::get_current(&app).title.clone();

        app.handle_view_tasks(key(KeyCode::Char('r')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::RenameTask);
        assert_eq!(input.value(), title);
    }

    #[test]
    fn tasks_n_starts_adding_a_task() {
        let mut app = tasks_app();
        let mut input = input_with("stale");
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('n')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::AddTask);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn tasks_d_opens_the_delete_modal() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('d')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::DeleteTask);
    }

    #[test]
    fn tasks_v_opens_the_details_view() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('v')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTaskDetails);
    }

    #[test]
    fn tasks_e_prefills_the_note_editor() {
        let mut app = tasks_app();
        app.projects[0].tasks[0].note = "my note".to_string();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('e')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::EditTaskNote);
        assert_eq!(input.value(), "my note");
    }

    #[test]
    fn tasks_board_jk_moves_within_the_lane() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("x", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("y", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
            ],
        }]);
        app.board_view = true;
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.selected_task_index.select(Some(0));
        app.board_sync();

        app.handle_view_tasks(key(KeyCode::Char('j')), &mut input, &mut items);
        assert_eq!(app.selected_task_index.selected(), Some(1));

        app.handle_view_tasks(key(KeyCode::Char('k')), &mut input, &mut items);
        assert_eq!(app.selected_task_index.selected(), Some(0));
    }

    #[test]
    fn tasks_jk_navigate_the_list_in_list_mode() {
        let mut app = tasks_app();
        app.view_mode = ViewMode::ViewTasks;
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.selected_task_index.select(Some(0));

        app.handle_view_tasks(key(KeyCode::Char('j')), &mut input, &mut items);
        assert_eq!(app.selected_task_index.selected(), Some(1));

        app.handle_view_tasks(key(KeyCode::Char('k')), &mut input, &mut items);
        assert_eq!(app.selected_task_index.selected(), Some(0));
    }

    #[test]
    fn tasks_t_toggles_done_visibility() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("a", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                make_task("done", TASK_STATUS_DONE, TASK_PRIORITY_NONE),
            ],
        }]);
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        assert_eq!(items.len(), 1);

        app.handle_view_tasks(key(KeyCode::Char('t')), &mut input, &mut items);

        assert!(!app.hide_done_tasks);
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn tasks_t_is_a_no_op_in_board_mode() {
        let mut app = tasks_app();
        app.board_view = true;
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('t')), &mut input, &mut items);

        assert!(app.hide_done_tasks);
    }

    #[test]
    fn tasks_s_starts_a_stopwatch_for_the_selected_task() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let title = Task::get_current(&app).title.clone();

        app.handle_view_tasks(key(KeyCode::Char('s')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::TimerTask);
        assert_eq!(app.previous_view_mode, ViewMode::ViewTasks);
        let timer = app.timer.as_ref().unwrap();
        assert_eq!(timer.kind, TimerKind::Stopwatch);
        assert_eq!(timer.bound.as_ref().unwrap().project_index, 0);
        assert_eq!(timer.bound.as_ref().unwrap().task_title, title);
    }

    #[test]
    fn tasks_s_opens_the_timer_when_one_runs() {
        let mut app = tasks_app();
        app.timer = Some(paused_stopwatch(10, 0, "a"));
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('s')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::TimerTask);
        assert_eq!(app.previous_view_mode, ViewMode::ViewTasks);
    }

    #[test]
    fn tasks_c_opens_the_countdown_or_timer() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        app.handle_view_tasks(key(KeyCode::Char('c')), &mut input, &mut items);
        assert_eq!(app.view_mode, ViewMode::SetCountdown);

        app.timer = Some(paused_stopwatch(10, 0, "a"));
        app.handle_view_tasks(key(KeyCode::Char('c')), &mut input, &mut items);
        assert_eq!(app.view_mode, ViewMode::TimerTask);
    }

    #[test]
    fn tasks_q_quits() {
        let mut app = tasks_app();
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        assert_eq!(
            app.handle_view_tasks(key(KeyCode::Char('q')), &mut input, &mut items),
            KeyAction::Quit
        );
    }

    #[test]
    fn tasks_unknown_keys_do_nothing() {
        let mut app = tasks_app();
        app.view_mode = ViewMode::ViewTasks;
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        let action = app.handle_view_tasks(key(KeyCode::Char('z')), &mut input, &mut items);

        assert_eq!(action, KeyAction::None);
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
    }

    // ---- RenameTask / status / priority / AddTask / DeleteTask ----

    #[test]
    fn rename_task_enter_renames_and_retargets_the_timer() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let old_title = Task::get_current(&app).title.clone();
        app.timer = Some(paused_stopwatch(10, 0, &old_title));
        let mut input = input_with("renamed");

        app.handle_rename_task(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(Task::get_current(&app).title, "renamed");
        assert_eq!(
            app.timer
                .as_ref()
                .unwrap()
                .bound
                .as_ref()
                .unwrap()
                .task_title,
            "renamed"
        );
        assert_eq!(input.value(), "");
    }

    #[test]
    fn rename_task_esc_cancels() {
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("discard");

        app.handle_rename_task(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn rename_task_other_keys_edit_the_input() {
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("ab");

        app.handle_rename_task(key(KeyCode::Char('c')), &mut input, &mut items);

        assert_eq!(input.value(), "abc");
    }

    #[test]
    fn change_status_enter_applies_the_selected_status() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.selected_status_task_index.select(Some(1)); // OnGoing

        app.handle_change_status_task(key(KeyCode::Enter), &mut items, &[]);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(Task::get_current(&app).status, TASK_STATUS_ON_GOING);
        assert_eq!(app.selected_status_task_index.selected(), Some(0));
    }

    #[test]
    fn change_status_navigation_moves_the_selection() {
        let mut app = tasks_app();
        app.view_mode = ViewMode::ChangeStatusTask;
        let mut items = vec![];
        let mut status_items = vec![];
        Task::load_statuses_items(&mut status_items);

        let action = app.handle_change_status_task(key(KeyCode::Down), &mut items, &status_items);

        assert_eq!(action, KeyAction::Skip);
        assert_eq!(app.selected_status_task_index.selected(), Some(1));
    }

    #[test]
    fn change_priority_enter_applies_the_selected_priority() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.selected_priority_task_index.select(Some(2)); // priority 3

        app.handle_change_priority_task(key(KeyCode::Enter), &mut items, &[]);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(Task::get_current(&app).priority, 3);
        assert_eq!(app.selected_priority_task_index.selected(), Some(0));
    }

    #[test]
    fn change_priority_navigation_moves_the_selection() {
        let mut app = tasks_app();
        app.view_mode = ViewMode::ChangePriorityTask;
        let mut items = vec![];
        let mut priority_items = vec![];
        Task::load_priority_items(&mut priority_items);

        let action =
            app.handle_change_priority_task(key(KeyCode::Char('j')), &mut items, &priority_items);

        assert_eq!(action, KeyAction::Skip);
        assert_eq!(app.selected_priority_task_index.selected(), Some(1));
    }

    #[test]
    fn add_task_enter_creates_the_task() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let count = app.projects[0].tasks.len();
        let mut input = input_with("new task");

        app.handle_add_task(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.projects[0].tasks.len(), count + 1);
        assert_eq!(items.len(), count + 1);
    }

    #[test]
    fn add_task_enter_with_a_duplicate_title_stays_in_the_view() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        app.view_mode = ViewMode::AddTask;
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let count = app.projects[0].tasks.len();
        let mut input = input_with("a"); // already exists

        app.handle_add_task(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::AddTask);
        assert_eq!(app.projects[0].tasks.len(), count);
        assert_eq!(input.value(), "a"); // input kept for another try
    }

    #[test]
    fn add_task_enter_with_an_empty_title_stays_in_the_view() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        app.view_mode = ViewMode::AddTask;
        let mut items = vec![];
        let count = app.projects[0].tasks.len();
        let mut input = Input::default();

        app.handle_add_task(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::AddTask);
        assert_eq!(app.projects[0].tasks.len(), count);
    }

    #[test]
    fn rename_task_enter_with_a_duplicate_title_stays_in_the_view() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app(); // selected task is "a", "b" exists
        app.view_mode = ViewMode::RenameTask;
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("b");

        app.handle_rename_task(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::RenameTask);
        assert_eq!(Task::get_current(&app).title, "a");
        assert_eq!(input.value(), "b"); // input kept for another try
    }

    #[test]
    fn add_task_esc_cancels() {
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let count = app.projects[0].tasks.len();
        let mut input = input_with("new task");

        app.handle_add_task(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.projects[0].tasks.len(), count);
    }

    #[test]
    fn add_task_other_keys_edit_the_input() {
        let mut app = tasks_app();
        let mut items = vec![];
        let mut input = Input::default();

        app.handle_add_task(key(KeyCode::Char('x')), &mut input, &mut items);

        assert_eq!(input.value(), "x");
    }

    #[test]
    fn delete_task_confirm_removes_the_task() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let count = app.projects[0].tasks.len();

        app.handle_delete_task(key(KeyCode::Enter), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.projects[0].tasks.len(), count - 1);
    }

    #[test]
    fn delete_task_cancel_keeps_the_task() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let count = app.projects[0].tasks.len();
        app.delete_confirm_index.select(Some(1));

        app.handle_delete_task(key(KeyCode::Enter), &mut items);

        assert_eq!(app.projects[0].tasks.len(), count);
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
    }

    #[test]
    fn delete_task_drops_a_bound_timer() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let title = Task::get_current(&app).title.clone();
        app.timer = Some(paused_stopwatch(10, 0, &title));

        app.handle_delete_task(key(KeyCode::Enter), &mut items);

        assert!(app.timer.is_none());
    }

    #[test]
    fn delete_task_esc_returns() {
        let mut app = tasks_app();
        let mut items = vec![];

        let action = app.handle_delete_task(key(KeyCode::Esc), &mut items);

        assert_eq!(action, KeyAction::Skip);
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
    }

    // ---- ViewTaskDetails / EditTaskNote / SetTaskEstimate ----

    #[test]
    fn task_details_e_edits_the_note() {
        let mut app = tasks_app();
        app.projects[0].tasks[0].note = "my note".to_string();
        let mut input = Input::default();

        app.handle_view_task_details(key(KeyCode::Char('e')), &mut input);

        assert_eq!(app.view_mode, ViewMode::EditTaskNote);
        assert_eq!(input.value(), "my note");
    }

    #[test]
    fn task_details_g_edits_the_estimate() {
        let mut app = tasks_app();
        app.projects[0].tasks[0].estimated_hours = 7;
        let mut input = Input::default();

        app.handle_view_task_details(key(KeyCode::Char('g')), &mut input);

        assert_eq!(app.view_mode, ViewMode::SetTaskEstimate);
        assert_eq!(input.value(), "7");
    }

    #[test]
    fn task_details_g_without_an_estimate_starts_empty() {
        let mut app = tasks_app();
        let mut input = Input::default();

        app.handle_view_task_details(key(KeyCode::Char('g')), &mut input);

        assert_eq!(app.view_mode, ViewMode::SetTaskEstimate);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn task_details_any_other_key_closes() {
        let mut app = tasks_app();
        let mut input = Input::default();

        app.handle_view_task_details(key(KeyCode::Esc), &mut input);

        assert_eq!(app.view_mode, ViewMode::ViewTasks);
    }

    #[test]
    fn edit_task_note_enter_saves() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("the note");

        app.handle_edit_task_note(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTaskDetails);
        assert_eq!(Task::get_current(&app).note, "the note");
        assert_eq!(input.value(), "");
    }

    #[test]
    fn edit_task_note_esc_cancels() {
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("discard");

        app.handle_edit_task_note(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTaskDetails);
        assert_eq!(input.value(), "");
        assert_eq!(Task::get_current(&app).note, "");
    }

    #[test]
    fn edit_task_note_other_keys_edit_the_input() {
        let mut app = tasks_app();
        let mut items = vec![];
        let mut input = input_with("ab");

        app.handle_edit_task_note(key(KeyCode::Char('c')), &mut input, &mut items);

        assert_eq!(input.value(), "abc");
    }

    #[test]
    fn set_estimate_enter_applies_the_value() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("  5  ");

        app.handle_set_task_estimate(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTaskDetails);
        assert_eq!(Task::get_current(&app).estimated_hours, 5);
    }

    #[test]
    fn set_estimate_empty_enter_returns_without_changes() {
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = Input::default();

        app.handle_set_task_estimate(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTaskDetails);
        assert_eq!(Task::get_current(&app).estimated_hours, 0);
    }

    #[test]
    fn set_estimate_invalid_enter_stays_in_the_modal() {
        let mut app = tasks_app();
        app.view_mode = ViewMode::SetTaskEstimate;
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("abc");

        app.handle_set_task_estimate(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::SetTaskEstimate);
        assert_eq!(Task::get_current(&app).estimated_hours, 0);
    }

    #[test]
    fn set_estimate_esc_returns() {
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("5");

        app.handle_set_task_estimate(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTaskDetails);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn set_estimate_filters_non_digit_keys() {
        let mut app = tasks_app();
        let mut items = vec![];
        let mut input = Input::default();

        app.handle_set_task_estimate(key(KeyCode::Char('a')), &mut input, &mut items);
        assert_eq!(input.value(), "");

        app.handle_set_task_estimate(key(KeyCode::Char('7')), &mut input, &mut items);
        assert_eq!(input.value(), "7");

        app.handle_set_task_estimate(key(KeyCode::Backspace), &mut input, &mut items);
        assert_eq!(input.value(), "");
    }

    // ---- TimerTask / SetCountdown ----

    #[test]
    fn timer_task_space_pauses_and_resumes() {
        let mut app = make_app(vec![]);
        app.timer = Some(TimerState::new_stopwatch(0, "t".to_string()));
        let mut items = vec![];

        app.handle_timer_task(key(KeyCode::Char(' ')), &mut items);
        assert!(!app.timer.as_ref().unwrap().is_running());

        app.handle_timer_task(key(KeyCode::Char(' ')), &mut items);
        assert!(app.timer.as_ref().unwrap().is_running());
    }

    #[test]
    fn timer_task_enter_settles_and_returns() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let title = Task::get_current(&app).title.clone();
        app.timer = Some(paused_stopwatch(90, 0, &title));
        app.previous_view_mode = ViewMode::ViewTasks;

        app.handle_timer_task(key(KeyCode::Enter), &mut items);

        assert!(app.timer.is_none());
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(Task::get_current(&app).time_spent_secs, 90);
    }

    #[test]
    fn timer_task_esc_returns_without_settling() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_stopwatch(90, 0, "t"));
        app.previous_view_mode = ViewMode::ViewProjects;
        let mut items = vec![];

        app.handle_timer_task(key(KeyCode::Esc), &mut items);

        assert!(app.timer.is_some());
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn timer_task_finished_countdown_dismisses_on_any_key() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![],
        }]);
        app.timer = Some(paused_countdown(60, 60)); // finished
        app.previous_view_mode = ViewMode::ViewTasks;
        let mut items = vec![];

        let action = app.handle_timer_task(key(KeyCode::Char('x')), &mut items);

        assert_eq!(action, KeyAction::Skip);
        assert!(app.timer.is_none());
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
    }

    #[test]
    fn set_countdown_enter_starts_a_countdown() {
        let mut app = make_app(vec![]);
        app.previous_view_mode = ViewMode::ViewProjects;
        let mut input = input_with("2.5");

        app.handle_set_countdown(key(KeyCode::Enter), &mut input);

        assert_eq!(app.view_mode, ViewMode::TimerTask);
        let timer = app.timer.as_ref().unwrap();
        assert_eq!(timer.kind, TimerKind::Countdown);
        assert_eq!(timer.target_secs, 150);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn set_countdown_empty_enter_returns_to_the_previous_view() {
        let mut app = make_app(vec![]);
        app.previous_view_mode = ViewMode::ViewProjects;
        let mut input = Input::default();

        app.handle_set_countdown(key(KeyCode::Enter), &mut input);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert!(app.timer.is_none());
    }

    #[test]
    fn set_countdown_invalid_enter_stays_in_the_modal() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::SetCountdown;
        let mut input = input_with("abc");

        app.handle_set_countdown(key(KeyCode::Enter), &mut input);

        assert_eq!(app.view_mode, ViewMode::SetCountdown);
        assert!(app.timer.is_none());
    }

    #[test]
    fn set_countdown_esc_returns() {
        let mut app = make_app(vec![]);
        app.previous_view_mode = ViewMode::ViewNotes;
        let mut input = input_with("25");

        app.handle_set_countdown(key(KeyCode::Esc), &mut input);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn set_countdown_filters_input() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();

        app.handle_set_countdown(key(KeyCode::Char('a')), &mut input);
        assert_eq!(input.value(), "");

        app.handle_set_countdown(key(KeyCode::Char('.')), &mut input);
        assert_eq!(input.value(), ".");

        app.handle_set_countdown(key(KeyCode::Char('9')), &mut input);
        assert_eq!(input.value(), ".9");
    }

    // ---- ViewNotes / AddNote / RenameNote / DeleteNote ----

    #[test]
    fn notes_h_opens_help() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_view_notes(key(KeyCode::Char('h')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewHelp);
        assert_eq!(app.previous_view_mode, ViewMode::ViewNotes);
    }

    #[test]
    fn notes_esc_returns_to_projects() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_view_notes(key(KeyCode::Esc), &mut input, &mut items);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);

        app.handle_view_notes(key(KeyCode::Left), &mut input, &mut items);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn notes_enter_on_an_empty_list_skips() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        let action = app.handle_view_notes(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(action, KeyAction::Skip);
    }

    #[test]
    fn notes_enter_opens_the_preview_and_resets_the_scroll() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "body")];
        let mut input = Input::default();
        let mut items = vec![];
        Note::load_items(&mut app, &mut items);
        app.note_scroll = 5;

        app.handle_view_notes(key(KeyCode::Char('v')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNote);
        assert_eq!(app.note_scroll, 0);
    }

    #[test]
    fn notes_n_starts_adding_a_note() {
        let mut app = make_app(vec![]);
        let mut input = input_with("stale");
        let mut items = vec![];

        app.handle_view_notes(key(KeyCode::Char('n')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::AddNote);
        assert_eq!(input.value(), "");
    }

    #[test]
    fn notes_r_prefills_the_rename_input() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("my note", "")];
        let mut input = Input::default();
        let mut items = vec![];
        Note::load_items(&mut app, &mut items);

        app.handle_view_notes(key(KeyCode::Char('r')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::RenameNote);
        assert_eq!(input.value(), "my note");
    }

    #[test]
    fn notes_r_on_an_empty_list_skips() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        assert_eq!(
            app.handle_view_notes(key(KeyCode::Char('r')), &mut input, &mut items),
            KeyAction::Skip
        );
    }

    #[test]
    fn notes_d_opens_the_delete_modal() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        let mut input = Input::default();
        let mut items = vec![];
        Note::load_items(&mut app, &mut items);

        app.handle_view_notes(key(KeyCode::Char('d')), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::DeleteNote);
    }

    #[test]
    fn notes_d_on_an_empty_list_skips() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        assert_eq!(
            app.handle_view_notes(key(KeyCode::Char('d')), &mut input, &mut items),
            KeyAction::Skip
        );
    }

    #[test]
    fn notes_unknown_keys_do_nothing() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        let action = app.handle_view_notes(key(KeyCode::Char('z')), &mut input, &mut items);

        assert_eq!(action, KeyAction::None);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn notes_navigation_moves_the_selection() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::ViewNotes;
        app.notes = vec![note("n1", ""), note("n2", "")];
        let mut input = Input::default();
        let mut items = vec![];
        Note::load_items(&mut app, &mut items);

        app.handle_view_notes(key(KeyCode::Down), &mut input, &mut items);
        assert_eq!(app.selected_note_index.selected(), Some(1));

        app.handle_view_notes(key(KeyCode::Char('k')), &mut input, &mut items);
        assert_eq!(app.selected_note_index.selected(), Some(0));
    }

    #[test]
    fn notes_q_quits() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        assert_eq!(
            app.handle_view_notes(key(KeyCode::Char('q')), &mut input, &mut items),
            KeyAction::Quit
        );
    }

    #[test]
    fn add_note_enter_creates_and_selects_the_new_note() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        let mut input = input_with("shopping");
        let mut items = vec![];

        app.handle_add_note(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(app.notes.len(), 1);
        assert_eq!(app.notes[0].title, "shopping");
        assert_eq!(app.selected_note_index.selected(), Some(0));
    }

    #[test]
    fn add_note_empty_enter_just_returns() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_add_note(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert!(app.notes.is_empty());
    }

    #[test]
    fn add_note_esc_cancels() {
        let mut app = make_app(vec![]);
        let mut input = input_with("shopping");
        let mut items = vec![];

        app.handle_add_note(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert!(app.notes.is_empty());
    }

    #[test]
    fn add_note_other_keys_edit_the_input() {
        let mut app = make_app(vec![]);
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_add_note(key(KeyCode::Char('x')), &mut input, &mut items);

        assert_eq!(input.value(), "x");
    }

    #[test]
    fn rename_note_enter_renames_and_returns() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("old", "")];
        let mut input = input_with("new");
        let mut items = vec![];

        app.handle_rename_note(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(app.notes[0].title, "new");
    }

    #[test]
    fn rename_note_enter_with_an_empty_title_keeps_the_note() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("old", "")];
        let mut input = Input::default();
        let mut items = vec![];

        app.handle_rename_note(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(app.notes[0].title, "old");
    }

    #[test]
    fn rename_note_esc_cancels() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("old", "")];
        let mut input = input_with("discard");
        let mut items = vec![];

        app.handle_rename_note(key(KeyCode::Esc), &mut input, &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(app.notes[0].title, "old");
    }

    #[test]
    fn rename_note_other_keys_edit_the_input() {
        let mut app = make_app(vec![]);
        let mut input = input_with("ab");
        let mut items = vec![];

        app.handle_rename_note(key(KeyCode::Char('c')), &mut input, &mut items);

        assert_eq!(input.value(), "abc");
    }

    #[test]
    fn delete_note_confirm_removes_the_note() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("n1", ""), note("n2", "")];
        app.selected_note_index.select(Some(1));
        let mut items = vec![];
        Note::load_items(&mut app, &mut items);

        app.handle_delete_note(key(KeyCode::Enter), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(app.notes.len(), 1);
        assert_eq!(app.notes[0].title, "n1");
    }

    #[test]
    fn delete_note_cancel_keeps_the_note() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("n1", ""), note("n2", "")];
        app.delete_confirm_index.select(Some(1));
        let mut items = vec![];
        Note::load_items(&mut app, &mut items);

        app.handle_delete_note(key(KeyCode::Enter), &mut items);

        assert_eq!(app.notes.len(), 2);
    }

    #[test]
    fn delete_note_esc_returns() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n1", "")];
        let mut items = vec![];

        let action = app.handle_delete_note(key(KeyCode::Esc), &mut items);

        assert_eq!(action, KeyAction::Skip);
        assert_eq!(app.view_mode, ViewMode::ViewNotes);
    }

    // ---- ViewNote / EditNote ----

    #[test]
    fn view_note_scrolling_keys() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "body")];
        let mut items = vec![];

        app.handle_view_note(key(KeyCode::Down), &mut items);
        assert_eq!(app.note_scroll, 1);
        app.handle_view_note(key(KeyCode::Char('j')), &mut items);
        assert_eq!(app.note_scroll, 2);
        app.handle_view_note(key(KeyCode::Up), &mut items);
        assert_eq!(app.note_scroll, 1);
        app.handle_view_note(key(KeyCode::Char('k')), &mut items);
        assert_eq!(app.note_scroll, 0);
        app.handle_view_note(key(KeyCode::Up), &mut items); // clamped at 0
        assert_eq!(app.note_scroll, 0);
        app.handle_view_note(key(KeyCode::PageDown), &mut items);
        assert_eq!(app.note_scroll, 10);
        app.handle_view_note(key(KeyCode::PageUp), &mut items);
        assert_eq!(app.note_scroll, 0);
        app.handle_view_note(key(KeyCode::End), &mut items);
        assert_eq!(app.note_scroll, u16::MAX);
        app.handle_view_note(key(KeyCode::Home), &mut items);
        assert_eq!(app.note_scroll, 0);
        app.handle_view_note(key(KeyCode::Char('g')), &mut items);
        assert_eq!(app.note_scroll, 0);
    }

    #[test]
    fn view_note_e_opens_the_editor() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "# body")];
        let mut items = vec![];

        app.handle_view_note(key(KeyCode::Char('e')), &mut items);

        assert_eq!(app.view_mode, ViewMode::EditNote);
        let textarea = app.note_textarea.as_ref().unwrap();
        assert_eq!(textarea.lines(), &["# body"]);
    }

    #[test]
    fn view_note_h_opens_help() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        let mut items = vec![];

        app.handle_view_note(key(KeyCode::Char('h')), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewHelp);
        assert_eq!(app.previous_view_mode, ViewMode::ViewNote);
    }

    #[test]
    fn view_note_esc_returns_to_the_list() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        let mut items = vec![];
        Note::load_items(&mut app, &mut items);
        items.clear();

        app.handle_view_note(key(KeyCode::Enter), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(items.len(), 1); // list refreshed
    }

    #[test]
    fn view_note_e_with_an_empty_body_starts_with_one_line() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        let mut items = vec![];

        app.handle_view_note(key(KeyCode::Char('e')), &mut items);

        assert_eq!(app.view_mode, ViewMode::EditNote);
        assert_eq!(
            app.note_textarea.as_ref().unwrap().lines(),
            &["".to_string()]
        );
    }

    #[test]
    fn view_note_unknown_keys_do_nothing() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        let mut items = vec![];

        let action = app.handle_view_note(key(KeyCode::Char('z')), &mut items);

        assert_eq!(action, KeyAction::None);
    }

    #[test]
    fn view_note_q_quits() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        let mut items = vec![];

        assert_eq!(
            app.handle_view_note(key(KeyCode::Char('q')), &mut items),
            KeyAction::Quit
        );
    }

    #[test]
    fn edit_note_esc_saves_changes_and_returns_to_the_preview() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "old")];
        app.note_textarea = Some(TextArea::from(vec!["new body".to_string()]));
        let mut items = vec![];

        app.handle_edit_note(key(KeyCode::Esc), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNote);
        assert!(app.note_textarea.is_none());
        assert_eq!(app.notes[0].body, "new body");
        assert!(app.notes[0].updated_at.is_some());
    }

    #[test]
    fn edit_note_esc_without_changes_skips_the_write() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        app.note_textarea = Some(TextArea::from(vec![String::new()]));
        let mut items = vec![];

        app.handle_edit_note(key(KeyCode::Esc), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNote);
        assert_eq!(app.notes[0].updated_at, None);
    }

    #[test]
    fn edit_note_esc_without_a_textarea_returns() {
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "")];
        let mut items = vec![];

        app.handle_edit_note(key(KeyCode::Esc), &mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNote);
    }

    #[test]
    fn edit_note_other_keys_go_to_the_textarea() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::EditNote;
        app.notes = vec![note("n", "")];
        app.note_textarea = Some(TextArea::from(vec![String::new()]));
        let mut items = vec![];

        app.handle_edit_note(key(KeyCode::Char('a')), &mut items);

        assert_eq!(app.view_mode, ViewMode::EditNote);
        assert_eq!(
            app.note_textarea.as_ref().unwrap().lines(),
            &["a".to_string()]
        );
    }

    // ---- handle_modal_nav ----

    #[test]
    fn delete_project_leaves_a_countdown_untouched() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(sample_projects());
        app.selected_project_index.select(Some(1));
        app.timer = Some(paused_countdown(60, 10)); // not bound to any task
        let mut items = vec![];

        app.handle_delete_project(key(KeyCode::Enter), &mut items);

        assert!(app.timer.is_some());
        assert_eq!(app.timer.as_ref().unwrap().kind, TimerKind::Countdown);
    }

    #[test]
    fn rename_task_without_a_timer_is_fine() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut input = input_with("renamed");

        app.handle_rename_task(key(KeyCode::Enter), &mut input, &mut items);

        assert!(app.timer.is_none());
        assert_eq!(Task::get_current(&app).title, "renamed");
    }

    #[test]
    fn timer_task_space_without_a_timer_is_a_no_op() {
        let mut app = make_app(vec![]);
        let mut items = vec![];

        app.handle_timer_task(key(KeyCode::Char(' ')), &mut items); // must not panic

        assert!(app.timer.is_none());
    }

    #[test]
    fn delete_project_keeps_a_timer_bound_to_an_earlier_project() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![
            Project {
                title: "a".to_string(),
                tasks: vec![],
            },
            Project {
                title: "b".to_string(),
                tasks: vec![],
            },
        ]);
        app.selected_project_index.select(Some(1)); // delete "b"
        app.timer = Some(paused_stopwatch(10, 0, "t")); // bound to "a"
        let mut items = vec![];

        app.handle_delete_project(key(KeyCode::Enter), &mut items);

        let bound = app.timer.as_ref().unwrap().bound.as_ref().unwrap();
        assert_eq!(bound.project_index, 0); // unchanged
    }

    #[test]
    fn rename_task_leaves_a_timer_bound_to_another_task_alone() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.timer = Some(paused_stopwatch(10, 0, "other task"));
        let mut input = input_with("renamed");

        app.handle_rename_task(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(
            app.timer
                .as_ref()
                .unwrap()
                .bound
                .as_ref()
                .unwrap()
                .task_title,
            "other task"
        );
    }

    #[test]
    fn next_and_previous_with_no_selection_start_at_zero() {
        let mut app = make_app(vec![]);
        let items: Vec<ListItem> = vec![ListItem::from("a"), ListItem::from("b")];
        app.selected_project_index.select(None);

        app.next(&items);
        assert_eq!(app.selected_project_index.selected(), Some(0));

        app.selected_project_index.select(None);
        app.previous(&items);
        assert_eq!(app.selected_project_index.selected(), Some(0));
    }

    #[test]
    fn board_sync_without_a_selection_is_a_no_op() {
        let mut app = tasks_app();
        app.selected_task_index.select(None);

        app.board_sync(); // must not panic

        assert_eq!(app.board_lane, 0);
    }

    #[test]
    fn board_sync_with_an_out_of_range_project_is_a_no_op() {
        let mut app = tasks_app();
        app.selected_project_index.select(Some(5)); // only one project

        app.board_sync(); // must not panic

        assert_eq!(app.board_lane, 0);
    }

    #[test]
    fn board_sync_with_an_unknown_status_keeps_the_current_lane() {
        let mut app = tasks_app();
        app.selected_task_index.select(Some(0));
        app.projects[0].tasks[0].status = "Bogus".to_string();
        app.board_lane = 2;

        app.board_sync(); // must not panic

        assert_eq!(app.board_lane, 2);
    }

    #[test]
    fn board_move_on_an_empty_lane_is_a_no_op() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("a", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.board_lane = 2; // Done lane is empty

        app.board_move(true);
        app.board_move(false);

        assert_eq!(app.selected_task_index.selected(), Some(0));
    }

    #[test]
    fn modal_nav_esc_resets_and_returns() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::DeleteProject;
        app.delete_confirm_index.select(Some(1));
        let items = confirm_items();

        let handled = app.handle_modal_nav(KeyCode::Esc, &items, ViewMode::ViewProjects);

        assert!(handled);
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(app.delete_confirm_index.selected(), Some(0));
    }

    #[test]
    fn modal_nav_keys_move_the_selection() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::DeleteProject;
        let items = confirm_items();

        assert!(app.handle_modal_nav(KeyCode::Down, &items, ViewMode::ViewProjects));
        assert_eq!(app.delete_confirm_index.selected(), Some(1));
        assert!(app.handle_modal_nav(KeyCode::Tab, &items, ViewMode::ViewProjects));
        assert_eq!(app.delete_confirm_index.selected(), Some(0)); // next wraps
        assert!(app.handle_modal_nav(KeyCode::BackTab, &items, ViewMode::ViewProjects));
        assert_eq!(app.delete_confirm_index.selected(), Some(1)); // previous wraps
        assert!(app.handle_modal_nav(KeyCode::Char('j'), &items, ViewMode::ViewProjects));
        assert_eq!(app.delete_confirm_index.selected(), Some(0));
        assert!(app.handle_modal_nav(KeyCode::Char('k'), &items, ViewMode::ViewProjects));
        assert_eq!(app.delete_confirm_index.selected(), Some(1));
    }

    #[test]
    fn modal_nav_other_keys_are_not_handled() {
        let mut app = make_app(vec![]);
        let items = confirm_items();

        assert!(!app.handle_modal_nav(KeyCode::Enter, &items, ViewMode::ViewProjects));
    }

    // ---- misc ----

    #[test]
    fn delete_current_task_moves_to_the_previous_task() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        app.selected_task_index.select(Some(1));

        app.delete_current_task(&mut items);

        assert_eq!(app.projects[0].tasks.len(), 1);
        assert_eq!(app.selected_task_index.selected(), Some(0));
    }

    #[test]
    fn handle_key_dispatches_every_view_mode() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = tasks_app();
        app.notes = vec![note("n", "")];
        app.timer = Some(paused_countdown(60, 10));
        let mut input = Input::default();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);
        let mut status_items = vec![];
        Task::load_statuses_items(&mut status_items);
        let mut priority_items = vec![];
        Task::load_priority_items(&mut priority_items);

        let modes = [
            ViewMode::ViewProjects,
            ViewMode::RenameProject,
            ViewMode::AddProject,
            ViewMode::DeleteProject,
            ViewMode::ViewTasks,
            ViewMode::RenameTask,
            ViewMode::ChangeStatusTask,
            ViewMode::ChangePriorityTask,
            ViewMode::AddTask,
            ViewMode::DeleteTask,
            ViewMode::ViewTaskDetails,
            ViewMode::EditTaskNote,
            ViewMode::SetTaskEstimate,
            ViewMode::TimerTask,
            ViewMode::SetCountdown,
            ViewMode::ViewHelp,
            ViewMode::ViewNotes,
            ViewMode::AddNote,
            ViewMode::RenameNote,
            ViewMode::DeleteNote,
            ViewMode::ViewNote,
            ViewMode::EditNote,
            ViewMode::InfoMigration,
        ];

        for mode in modes {
            app.view_mode = mode;
            app.handle_key(
                key(KeyCode::Char('q')),
                &mut input,
                &mut items,
                &status_items,
                &priority_items,
            );
        }
    }

    #[test]
    fn use_state_maps_the_remaining_view_modes() {
        fn assert_state(app: &mut App, mode: ViewMode, expected: fn(&App) -> *const ListState) {
            app.view_mode = mode;
            let actual = app.use_state() as *const ListState;
            assert_eq!(actual, expected(app));
        }

        let mut app = make_app(vec![]);

        assert_state(&mut app, ViewMode::AddProject, |a| {
            &a.selected_project_index
        });
        assert_state(&mut app, ViewMode::AddTask, |a| &a.selected_task_index);
        assert_state(&mut app, ViewMode::EditTaskNote, |a| &a.selected_task_index);
        assert_state(&mut app, ViewMode::SetTaskEstimate, |a| {
            &a.selected_task_index
        });
        assert_state(&mut app, ViewMode::ViewHelp, |a| &a.selected_project_index);
        assert_state(&mut app, ViewMode::InfoMigration, |a| {
            &a.selected_project_index
        });

        // Help uses the selection state of the view it was opened from
        app.previous_view_mode = ViewMode::ViewTasks;
        assert_state(&mut app, ViewMode::ViewHelp, |a| &a.selected_task_index);
        app.previous_view_mode = ViewMode::ViewNotes;
        assert_state(&mut app, ViewMode::ViewHelp, |a| &a.selected_note_index);
        app.previous_view_mode = ViewMode::ViewNote;
        assert_state(&mut app, ViewMode::ViewHelp, |a| &a.selected_note_index);
        app.previous_view_mode = ViewMode::ViewTaskDetails;
        assert_state(&mut app, ViewMode::ViewHelp, |a| &a.selected_project_index);

        app.previous_view_mode = ViewMode::ViewProjects;
        assert_state(&mut app, ViewMode::TimerTask, |a| &a.selected_project_index);
        assert_state(&mut app, ViewMode::SetCountdown, |a| {
            &a.selected_project_index
        });

        app.previous_view_mode = ViewMode::ViewTasks;
        assert_state(&mut app, ViewMode::TimerTask, |a| &a.selected_task_index);
        assert_state(&mut app, ViewMode::SetCountdown, |a| &a.selected_task_index);
    }
}

// ------------------------------------------------------------------------
// External data changes (agent CLI <-> TUI collaboration)

mod refresh {
    use super::*;
    use crate::json::Json;
    use crate::task::{TASK_PRIORITY_NONE, TASK_STATUS_ON_GOING, TASK_STATUS_UP_NEXT};
    use crate::test_utils::{make_task, setup_temp_config, ENV_LOCK};
    use ratatui::{backend::TestBackend, Terminal};
    use std::collections::VecDeque;
    use std::io;

    fn load_app(projects: Vec<Project>) -> App {
        let mut app = make_app(projects.clone());
        Json::write(&projects).unwrap();
        app.last_data_revision = Json::data_revision();
        app.watch_external_changes = true;
        app
    }

    #[test]
    fn external_changes_reload_the_visible_task_list() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("old", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = load_app(projects.clone());
        app.view_mode = ViewMode::ViewTasks;
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        let mut updated = projects;
        updated[0]
            .tasks
            .push(make_task("new", TASK_STATUS_ON_GOING, 1));
        Json::write(&updated).unwrap();

        app.poll_external_changes(&mut items);

        assert!(app.projects[0].tasks.iter().any(|task| task.title == "new"));
        assert_eq!(items.len(), 2);
        assert!(app.external_change_notice_until.is_some());
    }

    #[test]
    fn external_change_cancels_an_open_mutating_modal() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("old", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = load_app(projects.clone());
        app.view_mode = ViewMode::AddTask;
        let mut items = vec![];

        let mut updated = projects;
        updated[0]
            .tasks
            .push(make_task("new", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE));
        Json::write(&updated).unwrap();

        app.poll_external_changes(&mut items);

        assert_eq!(app.view_mode, ViewMode::ViewTasks, "modal is cancelled");
        assert_eq!(app.projects[0].tasks.len(), 2, "data is reloaded");
        assert!(app.external_change_notice_until.is_some());
    }

    #[test]
    fn in_app_writes_are_not_mistaken_for_external_changes() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = load_app(projects);
        app.view_mode = ViewMode::ViewTaskDetails;
        app.hide_done_tasks = false;
        app.last_data_revision = Json::data_revision();
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        Task::change_status(&mut app, &mut items, crate::task::TASK_STATUS_DONE);

        // The write itself advanced the revision; polling must not treat it
        // as an external change and cancel the details modal.
        app.poll_external_changes(&mut items);
        assert_eq!(app.view_mode, ViewMode::ViewTaskDetails);
        assert!(app.external_change_notice_until.is_none());
    }

    #[test]
    fn stale_modal_confirm_is_cancelled_instead_of_overwriting() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("old", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = load_app(projects.clone());
        app.view_mode = ViewMode::RenameTask;
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        // Another process renames the task while the modal is open.
        let mut updated = projects;
        updated[0].tasks[0].title = "agent".to_string();
        Json::write(&updated).unwrap();

        let mut input = input_with("human");
        let action = app.handle_rename_task(key(KeyCode::Enter), &mut input, &mut items);

        assert_eq!(action, KeyAction::None);
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert_eq!(app.projects[0].tasks[0].title, "agent");
        assert_eq!(input.value(), "");
    }

    #[test]
    fn buffered_key_is_swallowed_after_a_modal_is_cancelled() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = make_app(projects.clone());
        Json::write(&projects).unwrap();
        app.last_data_revision = Json::data_revision();
        app.watch_external_changes = true;
        app.view_mode = ViewMode::AddTask;

        let mut updated = projects;
        updated[0].tasks.push(make_task(
            "external",
            TASK_STATUS_UP_NEXT,
            TASK_PRIORITY_NONE,
        ));
        let backend = TestBackend::new(80, 24);
        let terminal = Terminal::new(backend).unwrap();
        let mut source = ExternalWriteKeys {
            projects: updated,
            wrote: false,
            first: None,
            keys: VecDeque::from([Some(key(KeyCode::Enter)), Some(key(KeyCode::Char('q')))]),
        };

        app.run_with_source(terminal, false, &mut source).unwrap();

        // The external write was noticed on the next loop, after the modal
        // was drawn; the Enter already buffered for that modal is discarded.
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert!(app.projects[0]
            .tasks
            .iter()
            .any(|task| task.title == "external"));
    }

    #[test]
    fn reload_restores_selection_by_title_and_rebinds_the_timer() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let alpha = Project {
            title: "alpha".to_string(),
            tasks: vec![make_task("a1", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        };
        let beta = Project {
            title: "beta".to_string(),
            tasks: vec![make_task("b1", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        };
        let mut app = load_app(vec![alpha.clone(), beta.clone()]);
        app.view_mode = ViewMode::ViewTasks;
        app.selected_project_index.select(Some(1));
        app.timer = Some(TimerState::new_stopwatch(0, "a1".to_string()));
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        // A new project is inserted before alpha, shifting every index.
        let updated = vec![
            Project {
                title: "gamma".to_string(),
                tasks: vec![],
            },
            alpha,
            beta,
        ];
        Json::write(&updated).unwrap();

        app.poll_external_changes(&mut items);

        assert_eq!(Project::get_current(&app).title, "beta");
        assert_eq!(Task::get_current(&app).title, "b1");
        let bound = app.timer.as_ref().unwrap().bound.as_ref().unwrap();
        assert_eq!(bound.project_index, 1);
    }

    #[test]
    fn reload_drops_a_timer_whose_task_disappeared() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = load_app(projects);
        app.timer = Some(TimerState::new_stopwatch(0, "t".to_string()));
        let mut items = vec![];

        Json::write(&[]).unwrap();
        app.poll_external_changes(&mut items);

        assert!(app.timer.is_none());
    }

    #[test]
    fn deleting_the_last_project_leaves_the_task_view_safely() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = load_app(projects);
        app.view_mode = ViewMode::ViewTasks;
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        Json::write(&[]).unwrap();
        app.poll_external_changes(&mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert!(app.projects.is_empty());
        assert!(items.is_empty());
    }

    #[test]
    fn deleting_the_last_project_in_board_view_is_safe() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = load_app(projects);
        app.view_mode = ViewMode::ViewTasks;
        app.board_view = true;
        let mut items = vec![];
        Task::load_items(&mut app, &mut items);

        Json::write(&[]).unwrap();
        app.poll_external_changes(&mut items);

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert!(app.projects.is_empty());
        assert!(items.is_empty());
    }

    #[test]
    fn deleting_the_open_note_returns_to_the_note_list() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "body")];
        app.selected_note_index.select(Some(0));
        app.view_mode = ViewMode::ViewNote;
        app.watch_external_changes = true;
        let mut items = vec![];
        Json::write_notes(&[]).unwrap();

        app.poll_external_changes(&mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert!(app.notes.is_empty());
        assert!(app.note_textarea.is_none());
    }

    #[test]
    fn deleting_the_open_note_while_help_is_shown_returns_to_the_note_list() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.notes = vec![note("n", "body")];
        app.selected_note_index.select(Some(0));
        app.view_mode = ViewMode::ViewNote;
        app.previous_view_mode = ViewMode::ViewNote;
        app.watch_external_changes = true;
        // Help renders over the note preview; dismissing it must not return
        // to the deleted note.
        app.view_mode = ViewMode::ViewHelp;
        let mut items = vec![];
        Json::write_notes(&[]).unwrap();

        app.poll_external_changes(&mut items);

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(app.previous_view_mode, ViewMode::ViewNotes);
        assert!(app.notes.is_empty());
    }

    struct ExternalWriteKeys {
        projects: Vec<Project>,
        wrote: bool,
        first: Option<KeyEvent>,
        keys: VecDeque<Option<KeyEvent>>,
    }

    impl KeySource for ExternalWriteKeys {
        fn next_key(&mut self) -> io::Result<Option<KeyEvent>> {
            if !self.wrote {
                self.wrote = true;
                Json::write(&self.projects).unwrap();
                return Ok(self.first.take());
            }

            Ok(self.keys.pop_front().flatten())
        }
    }

    #[test]
    fn event_loop_reloads_after_a_timeout() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]);
        app.last_data_revision = Json::data_revision();
        app.watch_external_changes = true;

        let backend = TestBackend::new(80, 24);
        let terminal = Terminal::new(backend).unwrap();
        let mut source = ExternalWriteKeys {
            projects: vec![Project {
                title: "external".to_string(),
                tasks: vec![],
            }],
            wrote: false,
            first: None,
            keys: VecDeque::from([Some(key(KeyCode::Char('q')))]),
        };

        app.run_with_source(terminal, false, &mut source).unwrap();

        assert_eq!(app.projects.len(), 1);
        assert_eq!(app.projects[0].title, "external");
    }

    #[test]
    fn external_change_cancels_modal_and_swallows_the_key() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let projects = vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }];
        let mut app = make_app(projects.clone());
        Json::write(&projects).unwrap();
        app.last_data_revision = Json::data_revision();
        app.watch_external_changes = true;
        app.view_mode = ViewMode::AddTask;

        let mut updated = projects;
        updated[0].tasks.push(make_task(
            "external",
            TASK_STATUS_UP_NEXT,
            TASK_PRIORITY_NONE,
        ));
        let backend = TestBackend::new(80, 24);
        let terminal = Terminal::new(backend).unwrap();
        let mut source = ExternalWriteKeys {
            projects: updated,
            wrote: false,
            first: Some(key(KeyCode::Enter)),
            keys: VecDeque::from([Some(key(KeyCode::Char('q')))]),
        };

        app.run_with_source(terminal, false, &mut source).unwrap();

        // The external write cancelled AddTask. The Enter that was aimed at
        // the modal must not open the status modal on the list underneath.
        assert_eq!(app.view_mode, ViewMode::ViewTasks);
        assert!(app.projects[0]
            .tasks
            .iter()
            .any(|task| task.title == "external"));
    }
}

// Event loop (`run_with_source`)
// ------------------------------------------------------------------------
mod event_loop {
    use super::*;
    use crate::task::{TASK_PRIORITY_NONE, TASK_STATUS_DONE, TASK_STATUS_UP_NEXT};
    use crate::test_utils::make_task;
    use crate::CrosstermSource;
    use ratatui::{backend::TestBackend, Terminal};
    use std::collections::VecDeque;

    struct QueuedKeys {
        keys: VecDeque<Option<KeyEvent>>,
    }

    impl QueuedKeys {
        fn from_keys(keys: Vec<KeyEvent>) -> Self {
            Self {
                keys: keys.into_iter().map(Some).collect(),
            }
        }
    }

    impl KeySource for QueuedKeys {
        fn next_key(&mut self) -> io::Result<Option<KeyEvent>> {
            Ok(self.keys.pop_front().flatten())
        }
    }

    fn run(app: &mut App, keys: Vec<KeyEvent>, migrations: bool) -> io::Result<()> {
        let backend = TestBackend::new(80, 24);
        let terminal = Terminal::new(backend).unwrap();
        let mut source = QueuedKeys::from_keys(keys);
        app.run_with_source(terminal, migrations, &mut source)
    }

    #[test]
    fn quit_key_ends_the_loop() {
        let mut app = make_app(vec![]);

        let result = run(&mut app, vec![key(KeyCode::Char('q'))], false);

        assert!(result.is_ok());
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn crossterm_source_polls_without_panicking() {
        let mut source = CrosstermSource;
        // On CI stdin is /dev/null (no events); on a local tty this waits
        // up to 250 ms and returns `None` unless the user happens to type.
        // Either outcome is fine — the poll itself must not panic.
        let _ = source.next_key();
    }

    #[test]
    fn applied_migrations_start_in_the_info_view() {
        let mut app = make_app(vec![]);

        let result = run(
            &mut app,
            vec![key(KeyCode::Char('x')), key(KeyCode::Char('q'))],
            true,
        );

        assert!(result.is_ok());
        // 'x' dismissed the migration info, 'q' quit from ViewProjects
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn skip_keys_redraw_and_continue() {
        let mut app = make_app(vec![]); // no projects: Enter skips

        let result = run(
            &mut app,
            vec![key(KeyCode::Enter), key(KeyCode::Char('q'))],
            false,
        );

        assert!(result.is_ok());
    }

    #[test]
    fn timeouts_tick_the_timer_without_input() {
        let mut app = make_app(vec![]);
        let mut source = QueuedKeys {
            keys: VecDeque::from([None, None, Some(key(KeyCode::Char('q')))]),
        };
        let backend = TestBackend::new(80, 24);
        let terminal = Terminal::new(backend).unwrap();

        let result = app.run_with_source(terminal, false, &mut source);

        assert!(result.is_ok());
    }

    #[test]
    fn help_over_an_all_done_task_list_does_not_panic() {
        // Regression: when every task is done (and done tasks are
        // hidden), the task list is empty. Opening help must not
        // corrupt the project selection — ratatui clears the state of
        // an empty list on render, which used to wipe
        // `selected_project_index` and panic in `Project::get_current`
        // on the next frame.
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_DONE, TASK_PRIORITY_NONE)],
        }]);

        let result = run(
            &mut app,
            vec![
                key(KeyCode::Enter),
                key(KeyCode::Char('h')),
                key(KeyCode::Char('x')),
                key(KeyCode::Char('q')),
            ],
            false,
        );

        assert!(result.is_ok());
        assert_eq!(app.selected_project_index.selected(), Some(0));
    }

    struct ExhaustiveKeys {
        keys: VecDeque<Option<KeyEvent>>,
    }

    impl KeySource for ExhaustiveKeys {
        fn next_key(&mut self) -> io::Result<Option<KeyEvent>> {
            match self.keys.pop_front() {
                Some(k) => Ok(k),
                // End the loop once the scripted keys are used up —
                // a bare `None` would tick forever.
                None => Err(io::Error::other("keys exhausted")),
            }
        }
    }

    /// Brute-force smoke test: random key sequences over projects with
    /// all-done / empty / mixed task lists must never panic. Guards the
    /// selection-state invariants (ratatui clears or clamps the state of
    /// a list rendered empty/short, so a view using the wrong `ListState`
    /// corrupts it).
    #[test]
    fn fuzz_random_keys_never_panics() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let pool = [
            KeyCode::Char('h'),
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Char('b'),
            KeyCode::Char('t'),
            KeyCode::Char('n'),
            KeyCode::Char('r'),
            KeyCode::Char('d'),
            KeyCode::Char('v'),
            KeyCode::Char('e'),
            KeyCode::Char('p'),
            KeyCode::Char('s'),
            KeyCode::Char('c'),
            KeyCode::Char('m'),
            KeyCode::Char('j'),
            KeyCode::Char('k'),
            KeyCode::Char('g'),
            KeyCode::Char('1'),
            KeyCode::Char(' '),
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Char('x'),
            KeyCode::Char('q'),
        ];
        let mut seed: u64 = 0x1234_5678_9abc_def0;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for round in 0..300 {
            let mut app = make_app(vec![
                Project {
                    title: "all done".to_string(),
                    tasks: vec![
                        make_task("t1", TASK_STATUS_DONE, TASK_PRIORITY_NONE),
                        make_task("t2", TASK_STATUS_DONE, 1),
                    ],
                },
                Project {
                    title: "empty".to_string(),
                    tasks: vec![],
                },
                Project {
                    title: "mixed".to_string(),
                    tasks: vec![
                        make_task("m1", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE),
                        make_task("m2", TASK_STATUS_DONE, 2),
                    ],
                },
            ]);
            let keys: Vec<KeyEvent> = (0..40)
                .map(|_| key(pool[(next() % pool.len() as u64) as usize]))
                .collect();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let backend = TestBackend::new(80, 24);
                let terminal = Terminal::new(backend).unwrap();
                let mut source = ExhaustiveKeys {
                    keys: keys.clone().into_iter().map(Some).collect(),
                };
                let _ = app.run_with_source(terminal, false, &mut source);
            }));
            if result.is_err() {
                panic!(
                    "round {round} panicked with keys: {:?}",
                    keys.iter().map(|k| k.code).collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn release_events_are_ignored() {
        let mut app = make_app(vec![]);
        // If the Release event were handled, 'n' would open AddProject and
        // the following 'q' would just be input text — the loop would not
        // terminate, so reaching the end proves the filter works.
        let keys = vec![release_key(KeyCode::Char('n')), key(KeyCode::Char('q'))];

        let result = run(&mut app, keys, false);

        assert!(result.is_ok());
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn quitting_settles_a_running_stopwatch() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.timer = Some(paused_stopwatch(45, 0, "t"));

        let result = run(&mut app, vec![key(KeyCode::Char('q'))], false);

        assert!(result.is_ok());
        assert!(app.timer.is_none());
        assert_eq!(app.projects[0].tasks[0].time_spent_secs, 45);
    }
}

// ------------------------------------------------------------------------
// Timer behaviour (tick / settle / navigation helpers)
// ------------------------------------------------------------------------
mod timer_behaviour {
    use super::*;
    use crate::task::{TASK_PRIORITY_NONE, TASK_STATUS_UP_NEXT};
    use crate::test_utils::make_task;

    #[test]
    fn tick_timer_rings_the_bell_once_at_zero() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_countdown(60, 60));

        app.tick_timer();
        assert!(app.timer.as_ref().unwrap().rung);

        // Already rung: nothing more happens (and it must not panic)
        app.tick_timer();
        assert!(app.timer.as_ref().unwrap().rung);
    }

    #[test]
    fn tick_timer_does_nothing_without_a_timer() {
        let mut app = make_app(vec![]);

        app.tick_timer();

        assert!(app.timer.is_none());
    }

    #[test]
    fn tick_timer_ignores_running_timers() {
        let mut app = make_app(vec![]);
        app.timer = Some(TimerState::new_stopwatch(0, "t".to_string()));

        app.tick_timer();

        assert!(!app.timer.as_ref().unwrap().rung);
    }

    #[test]
    fn settle_timer_accumulates_stopwatch_seconds_into_the_task() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.timer = Some(paused_stopwatch(90, 0, "t"));
        let mut items = vec![];

        app.settle_timer(&mut items);

        assert!(app.timer.is_none());
        assert_eq!(app.projects[0].tasks[0].time_spent_secs, 90);
    }

    #[test]
    fn settle_timer_discards_a_countdown() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_countdown(60, 10));
        let mut items = vec![];

        app.settle_timer(&mut items);

        assert!(app.timer.is_none());
    }

    #[test]
    fn back_to_previous_view_falls_back_to_projects_without_projects() {
        let mut app = make_app(vec![]);
        app.previous_view_mode = ViewMode::ViewTasks;

        app.back_to_previous_view();

        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(app.previous_view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn back_to_previous_view_restores_and_resets() {
        let mut app = make_app(vec![]);
        app.previous_view_mode = ViewMode::ViewNotes;

        app.back_to_previous_view();

        assert_eq!(app.view_mode, ViewMode::ViewNotes);
        assert_eq!(app.previous_view_mode, ViewMode::ViewProjects);
    }

    #[test]
    fn setup_reads_persisted_state() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();

        let app = App::setup().unwrap();

        assert!(app.projects.is_empty());
        assert!(app.notes.is_empty());
        assert_eq!(app.view_mode, ViewMode::ViewProjects);
        assert_eq!(app.selected_project_index.selected(), Some(0));
        assert!(app.hide_done_tasks);
        assert!(!app.board_view);
        assert!(app.timer.is_none());
        assert!(app.watch_external_changes);
    }

    #[test]
    fn setup_errors_on_a_corrupt_data_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        std::fs::write(Json::get_data_path(), "{ not json").unwrap();

        assert!(App::setup().is_err());
    }
}

// ------------------------------------------------------------------------
// Rendering (all view modes, hint readouts, modal content)
// ------------------------------------------------------------------------
mod render {
    use super::*;
    use crate::task::{
        TASK_PRIORITY_NONE, TASK_STATUS_DONE, TASK_STATUS_ON_GOING, TASK_STATUS_UP_NEXT,
    };
    use crate::test_utils::make_task;
    use ratatui::{backend::TestBackend, Terminal};

    fn draw_with(app: &mut App, input: &Input, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut items = vec![];
        Project::load_items(app, &mut items);
        let mut status_items = vec![];
        Task::load_statuses_items(&mut status_items);
        let mut priority_items = vec![];
        Task::load_priority_items(&mut priority_items);

        let frame = terminal
            .draw(|f| app.render(f, f.size(), input, &items, &status_items, &priority_items))
            .unwrap();

        frame.buffer.content.iter().map(|c| c.symbol()).collect()
    }

    fn draw_text(app: &mut App, width: u16, height: u16) -> String {
        let input = Input::default();
        draw_with(app, &input, width, height)
    }

    #[test]
    fn render_never_panics_in_any_view_mode() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![
                make_task("a", TASK_STATUS_UP_NEXT, 1),
                make_task("b", TASK_STATUS_ON_GOING, TASK_PRIORITY_NONE),
                make_task("c", TASK_STATUS_DONE, TASK_PRIORITY_NONE),
            ],
        }]);
        app.projects[0].tasks[0].note = "note".to_string();
        app.projects[0].tasks[1].estimated_hours = 2;
        app.notes = vec![note("n", "# hi")];
        app.timer = Some(paused_countdown(60, 30));

        let modes = [
            ViewMode::ViewProjects,
            ViewMode::RenameProject,
            ViewMode::AddProject,
            ViewMode::DeleteProject,
            ViewMode::ViewTasks,
            ViewMode::RenameTask,
            ViewMode::ChangeStatusTask,
            ViewMode::ChangePriorityTask,
            ViewMode::AddTask,
            ViewMode::DeleteTask,
            ViewMode::ViewTaskDetails,
            ViewMode::EditTaskNote,
            ViewMode::SetTaskEstimate,
            ViewMode::TimerTask,
            ViewMode::SetCountdown,
            ViewMode::ViewHelp,
            ViewMode::ViewNotes,
            ViewMode::AddNote,
            ViewMode::RenameNote,
            ViewMode::DeleteNote,
            ViewMode::ViewNote,
            ViewMode::EditNote,
            ViewMode::InfoMigration,
        ];

        for mode in modes {
            app.view_mode = mode;
            app.previous_view_mode = ViewMode::ViewProjects;
            draw_text(&mut app, 80, 24);
            draw_text(&mut app, 40, 10); // tiny sizes must not panic either
        }

        // Board rendering goes through the same `show_items` path
        app.view_mode = ViewMode::ViewTasks;
        app.board_view = true;
        app.selected_task_index.select(Some(0));
        app.board_sync();
        draw_text(&mut app, 80, 24);
    }

    #[test]
    fn hint_shows_help_and_no_timer_readout_without_a_timer() {
        let mut app = make_app(vec![]);

        let text = draw_text(&mut app, 120, 60);

        assert!(text.contains("h  help"));
        assert!(!text.contains("pomodoro"));
    }

    #[test]
    fn hint_renders_a_running_stopwatch() {
        let mut app = make_app(vec![]);
        app.timer = Some(TimerState::new_stopwatch(0, "t".to_string()));

        let text = draw_text(&mut app, 120, 60);

        assert!(text.contains('▶'));
    }

    #[test]
    fn hint_renders_a_paused_stopwatch() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_stopwatch(65, 0, "short"));

        let text = draw_text(&mut app, 120, 60);

        assert!(text.contains("❚❚"));
        assert!(text.contains("00:01:05"));
        assert!(text.contains("short"));
    }

    #[test]
    fn hint_truncates_long_task_titles_with_an_ellipsis() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_stopwatch(0, 0, &"x".repeat(30)));

        let text = draw_text(&mut app, 120, 60);

        assert!(text.contains('…'));
        assert_eq!(text.matches('x').count(), 20);
    }

    #[test]
    fn hint_renders_a_low_running_countdown() {
        let mut app = make_app(vec![]);
        app.timer = Some(TimerState::new_countdown(10)); // ~10s left

        let text = draw_text(&mut app, 120, 60);

        assert!(text.contains('▼'));
    }

    #[test]
    fn hint_renders_an_unbound_timer_as_pomodoro() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_countdown(600, 60));

        let text = draw_text(&mut app, 120, 60);

        assert!(text.contains("pomodoro"));
        assert!(text.contains("00:09:00"));
    }

    #[test]
    fn timer_modal_running_countdown_turns_red_when_low() {
        let mut app = make_app(vec![]);
        // Running (started just now) with ~10s left: red readout
        app.timer = Some(TimerState::new_countdown(10));
        app.view_mode = ViewMode::TimerTask;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("running"));
        assert!(text.contains("█"));
    }

    #[test]
    fn timer_modal_running_countdown_is_green_when_plenty_left() {
        let mut app = make_app(vec![]);
        app.timer = Some(TimerState::new_countdown(600));
        app.view_mode = ViewMode::TimerTask;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("running"));
    }

    #[test]
    fn timer_modal_stopwatch_shows_an_over_estimate_in_red() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.projects[0].tasks[0].estimated_hours = 1;
        app.projects[0].tasks[0].time_spent_secs = 7200; // 200%
        app.timer = Some(paused_stopwatch(0, 0, "t"));
        app.view_mode = ViewMode::TimerTask;
        app.previous_view_mode = ViewMode::ViewTasks;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("1h (200% spent)"));
    }

    #[test]
    fn timer_modal_bound_without_an_estimate_hides_the_estimate_line() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.timer = Some(paused_stopwatch(0, 0, "t"));
        app.view_mode = ViewMode::TimerTask;
        app.previous_view_mode = ViewMode::ViewTasks;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("Task: t"));
        assert!(!text.contains("Estimate:"));
    }

    #[test]
    fn timer_modal_finished_countdown_shows_time_is_up() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_countdown(60, 60)); // finished
        app.view_mode = ViewMode::TimerTask;
        app.previous_view_mode = ViewMode::ViewProjects;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("time's up!"));
        assert!(text.contains("Press any key to close"));
    }

    #[test]
    fn timer_modal_stopwatch_shows_estimate_progress() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.projects[0].tasks[0].estimated_hours = 2; // 7200s
        app.projects[0].tasks[0].time_spent_secs = 3600; // 50%
        app.timer = Some(paused_stopwatch(0, 0, "t"));
        app.view_mode = ViewMode::TimerTask;
        app.previous_view_mode = ViewMode::ViewTasks;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("Task: t"));
        assert!(text.contains("Estimate:"));
        assert!(text.contains("2h (50% spent)"));
    }

    #[test]
    fn timer_modal_countdown_shows_the_target() {
        let mut app = make_app(vec![]);
        app.timer = Some(paused_countdown(1500, 600));
        app.view_mode = ViewMode::TimerTask;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("Pomodoro"));
        assert!(text.contains("of 00:25:00"));
        // The readout itself is rendered as block digits
        assert!(text.contains("█"));
    }

    #[test]
    fn timer_modal_handles_a_missing_timer_gracefully() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::TimerTask;

        draw_text(&mut app, 80, 24); // must not panic
    }

    #[test]
    fn details_modal_renders_all_task_fields() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_ON_GOING, 2)],
        }]);
        app.projects[0].tasks[0].created_at = Some(1_700_000_000);
        app.projects[0].tasks[0].completed_at = Some(1_700_000_100);
        app.projects[0].tasks[0].note = "a note".to_string();
        app.projects[0].tasks[0].time_spent_secs = 5400; // 1h 30m
        app.projects[0].tasks[0].estimated_hours = 3; // 50% of 3h
        app.view_mode = ViewMode::ViewTaskDetails;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("Task: t"));
        assert!(text.contains("Status: OnGoing"));
        assert!(text.contains("Priority: 2 (!!)"));
        assert!(text.contains("Note: a note"));
        assert!(text.contains("Created:"));
        assert!(text.contains("Completed:"));
        assert!(text.contains("Time Consumed:"));
        assert!(text.contains("Time Spent:"));
        assert!(text.contains("1h 30m"));
        assert!(text.contains("Estimate: 3h (50% spent)"));
    }

    #[test]
    fn details_modal_without_dates_or_estimate() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.projects[0].tasks[0].created_at = None;
        app.projects[0].tasks[0].completed_at = None;
        app.view_mode = ViewMode::ViewTaskDetails;

        let text = draw_text(&mut app, 80, 24);

        assert!(text.contains("Priority: None"));
        assert!(text.contains("Estimate: none"));
        assert!(!text.contains("Created:"));
        assert!(!text.contains("Completed:"));
    }

    #[test]
    fn delete_modal_titles_the_selected_item() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "proj".to_string(),
            tasks: vec![make_task("task", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.notes = vec![note("note", "")];

        app.view_mode = ViewMode::DeleteTask;
        assert!(draw_text(&mut app, 80, 24).contains("Delete \"task\"?"));

        app.view_mode = ViewMode::DeleteProject;
        assert!(draw_text(&mut app, 80, 24).contains("Delete \"proj\"?"));

        app.view_mode = ViewMode::DeleteNote;
        assert!(draw_text(&mut app, 80, 24).contains("Delete \"note\"?"));
    }

    #[test]
    fn help_over_an_empty_task_list_keeps_the_project_selection() {
        // Regression: entering a project with no tasks, opening help, and
        // letting the loop redraw used to clear `selected_project_index`
        // (the empty task list was rendered with the project state) and
        // panic in `Project::get_current` on the next frame.
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![],
        }]);
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut input = Input::default();
        let mut items = vec![];
        Project::load_items(&mut app, &mut items);
        let mut status_items = vec![];
        Task::load_statuses_items(&mut status_items);
        let mut priority_items = vec![];
        Task::load_priority_items(&mut priority_items);

        // projects -> Enter -> tasks (empty) -> h -> help
        app.handle_view_projects(key(KeyCode::Enter), &mut input, &mut items);
        app.handle_view_tasks(key(KeyCode::Char('h')), &mut input, &mut items);

        for _ in 0..3 {
            terminal
                .draw(|f| app.render(f, f.size(), &input, &items, &status_items, &priority_items))
                .unwrap();
        }

        assert_eq!(app.view_mode, ViewMode::ViewHelp);
        assert_eq!(app.selected_project_index.selected(), Some(0));
    }

    #[test]
    fn help_over_an_empty_notes_list_keeps_the_project_selection() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let mut app = make_app(vec![]); // no projects and no notes
        app.view_mode = ViewMode::ViewHelp;
        app.previous_view_mode = ViewMode::ViewNotes;

        let text = draw_text(&mut app, 80, 24);
        draw_text(&mut app, 80, 24);

        assert!(text.contains("Press any key to close"));
        assert_eq!(app.selected_project_index.selected(), Some(0));
    }

    #[test]
    fn help_modal_lists_the_bindings_of_the_previous_view() {
        let mut app = make_app(vec![Project {
            title: "p".to_string(),
            tasks: vec![make_task("t", TASK_STATUS_UP_NEXT, TASK_PRIORITY_NONE)],
        }]);
        app.view_mode = ViewMode::ViewHelp;

        app.previous_view_mode = ViewMode::ViewProjects;
        assert!(draw_text(&mut app, 80, 24).contains("go to tasks"));

        app.previous_view_mode = ViewMode::ViewNotes;
        assert!(draw_text(&mut app, 80, 24).contains("preview"));

        app.previous_view_mode = ViewMode::ViewNote;
        assert!(draw_text(&mut app, 80, 24).contains("scroll"));

        app.previous_view_mode = ViewMode::ViewTasks;
        app.board_view = false;
        assert!(draw_text(&mut app, 80, 24).contains("toggle done"));

        app.board_view = true;
        assert!(draw_text(&mut app, 80, 24).contains("switch lane"));

        app.previous_view_mode = ViewMode::ViewTaskDetails; // no bindings
        assert!(draw_text(&mut app, 80, 24).contains("Press any key to close"));
    }

    #[test]
    fn input_modal_scrolls_a_long_value() {
        let mut app = make_app(vec![]);
        app.view_mode = ViewMode::AddProject;
        let input = input_with(&"x".repeat(200));

        let text = draw_with(&mut app, &input, 40, 10);

        assert!(text.contains(&"x".repeat(30)));
    }
}
