use std::{
    fmt, fs,
    io::{self, IsTerminal, Read, Write},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use crate::{
    audit,
    cli::{Command, NoteCommand, ProjectCommand, TaskCommand},
    json::Json,
    note::Note,
    project::Project,
    task::{
        Task, TASK_PRIORITIES, TASK_PRIORITY_NONE, TASK_STATUS_DONE, TASK_STATUS_ON_GOING,
        TASK_STATUS_UP_NEXT,
    },
    util::Util,
};

/// A failed agent command. `kind` is a stable machine-readable category,
/// `hint` is an actionable next step for a human or an agent, and
/// `exit_code` follows the CLI contract (1 = data/lookup error, 2 = usage).
#[derive(Debug)]
pub struct AgentError {
    pub kind: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub exit_code: u8,
}

impl AgentError {
    fn data(message: impl Into<String>) -> Self {
        Self {
            kind: "data",
            message: message.into(),
            hint: None,
            exit_code: 1,
        }
    }

    pub(crate) fn usage(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint: None,
            exit_code: 2,
        }
    }

    /// A failed operation caused by the data (missing/duplicate/ambiguous
    /// records), as opposed to malformed command usage.
    fn failed(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint: None,
            exit_code: 1,
        }
    }

    fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    error: ErrorBody<'a>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    kind: &'a str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
}

/// Print an error either as JSON (stderr) or as human-readable text and
/// return the process exit code.
pub fn report(error: &AgentError, json: bool) -> ExitCode {
    if json {
        let envelope = ErrorEnvelope {
            error: ErrorBody {
                kind: error.kind,
                message: &error.message,
                hint: error.hint.as_deref(),
            },
        };
        let rendered = serde_json::to_string_pretty(&envelope)
            .unwrap_or_else(|_| "{\"error\":{\"kind\":\"internal\"}}".to_string());
        eprintln!("{rendered}");
    } else {
        eprintln!("basilk: error: {}", error.message);
        if let Some(hint) = &error.hint {
            eprintln!("hint: {hint}");
        }
    }

    ExitCode::from(error.exit_code)
}

/// Run one non-TUI command. All commands read and write the same JSON data
/// file as the TUI; a running TUI picks the changes up automatically.
pub fn run(command: Command, json: bool) -> Result<(), AgentError> {
    // The audit log is also the troubleshooting tool for a corrupt data
    // file, so reading it must not require the data file to parse.
    if !matches!(&command, Command::History { .. }) {
        Json::check().map_err(|e| AgentError::data(format!("failed to prepare data: {e}")))?;
    }

    match command {
        Command::Project(command) => run_project(command, json),
        Command::Task(command) => run_task(command, json),
        Command::Note(command) => run_note(command, json),
        Command::Status => run_status(json),
        Command::History {
            limit,
            project,
            task,
            action,
            source,
        } => run_history(
            limit,
            project.as_deref(),
            task.as_deref(),
            action.as_deref(),
            source.as_deref(),
            json,
        ),
    }
}

// ---------- Projects ----------

fn run_project(command: ProjectCommand, json: bool) -> Result<(), AgentError> {
    match command {
        ProjectCommand::List => {
            let projects = read_projects()?;
            let summaries: Vec<ProjectSummary> =
                projects.iter().map(ProjectSummary::from).collect();

            if json {
                print_json(&summaries)
            } else {
                print_project_summaries(&summaries);
                Ok(())
            }
        }
        ProjectCommand::Get { project } => {
            let projects = read_projects()?;
            let index = resolve_project(&projects, Some(&project))?;
            let project = &projects[index];

            if json {
                print_json(project)
            } else {
                print_project_detail(project);
                Ok(())
            }
        }
        ProjectCommand::Add { title } => {
            title_arg(&title, "project")?;
            let mut projects = read_projects()?;

            if projects.iter().any(|p| p.title == title) {
                return Err(AgentError::failed(
                    "conflict",
                    format!("project '{title}' already exists"),
                )
                .with_hint("choose another title or rename the existing project"));
            }

            let project = Project {
                title: title.clone(),
                tasks: vec![],
            };
            projects.push(project.clone());
            write_projects(&projects)?;
            audit::append_or_warn(audit::project_created(audit::SOURCE_CLI, &project));

            if json {
                print_json(&project)
            } else {
                println!("created project '{title}'");
                Ok(())
            }
        }
        ProjectCommand::Rename { project, title } => {
            title_arg(&title, "project")?;
            let mut projects = read_projects()?;
            let index = resolve_project(&projects, Some(&project))?;

            if projects
                .iter()
                .enumerate()
                .any(|(i, p)| i != index && p.title == title)
            {
                return Err(AgentError::failed(
                    "conflict",
                    format!("project '{title}' already exists"),
                )
                .with_hint("choose another title"));
            }

            projects[index].title = title.clone();
            write_projects(&projects)?;
            audit::append_or_warn(audit::project_renamed(audit::SOURCE_CLI, &project, &title));

            if json {
                print_json(&projects[index])
            } else {
                println!("renamed project '{project}' to '{title}'");
                Ok(())
            }
        }
        ProjectCommand::Delete { project, yes } => {
            let revision_before = Json::data_revision();
            let mut projects = read_projects()?;
            let index = resolve_project(&projects, Some(&project))?;
            let task_count = projects[index].tasks.len();

            confirm_delete(
                &format!("project '{project}' and its {task_count} task(s)"),
                yes,
                revision_before,
            )?;

            let deleted = projects.remove(index);
            write_projects(&projects)?;
            audit::append_or_warn(audit::project_deleted(audit::SOURCE_CLI, &deleted));

            let report = DeleteReport {
                deleted: true,
                project: Some(project.clone()),
                tasks: Some(task_count),
                ..DeleteReport::default()
            };
            if json {
                print_json(&report)
            } else {
                println!("deleted project '{project}' ({task_count} task(s))");
                Ok(())
            }
        }
    }
}

// ---------- Tasks ----------

fn run_task(command: TaskCommand, json: bool) -> Result<(), AgentError> {
    match command {
        TaskCommand::List {
            project,
            status,
            priority,
        } => {
            let projects = read_projects()?;
            let project_filter = match project {
                Some(project) => Some(resolve_project(&projects, Some(&project))?),
                None => None,
            };
            let status_filter = match status {
                Some(status) => Some(parse_status(&status)?),
                None => None,
            };
            let priority_filter = match priority {
                Some(priority) => Some(parse_priority(&priority)?),
                None => None,
            };

            let mut rows: Vec<(usize, &Project, &Task)> = vec![];
            for (project_index, project) in projects.iter().enumerate() {
                if project_filter.is_some_and(|filter| filter != project_index) {
                    continue;
                }
                for task in &project.tasks {
                    if status_filter.is_some_and(|filter| filter != task.status) {
                        continue;
                    }
                    if priority_filter.is_some_and(|filter| filter != task.priority) {
                        continue;
                    }
                    rows.push((project_index, project, task));
                }
            }

            // Same presentation order as the TUI: priority-major, status as
            // the tie-breaker, title last so the output is deterministic.
            rows.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| priority_rank(a.2.priority).cmp(&priority_rank(b.2.priority)))
                    .then_with(|| status_rank(&a.2.status).cmp(&status_rank(&b.2.status)))
                    .then_with(|| a.2.title.cmp(&b.2.title))
            });

            let views: Vec<TaskView> = rows
                .into_iter()
                .map(|(_, project, task)| task_view(project, task))
                .collect();

            if json {
                print_json(&views)
            } else {
                print_task_table(&views);
                Ok(())
            }
        }
        TaskCommand::Get { task, project } => {
            let projects = read_projects()?;
            let (project_index, task_index) = resolve_task(&projects, project.as_deref(), &task)?;
            let project = &projects[project_index];
            let task = &project.tasks[task_index];

            if json {
                print_json(&task_view(project, task))
            } else {
                print_task_detail(project, task);
                Ok(())
            }
        }
        TaskCommand::Add {
            title,
            project,
            status,
            priority,
            note,
            note_file,
            estimate,
        } => {
            title_arg(&title, "task")?;
            let mut projects = read_projects()?;
            let project_index = resolve_project(&projects, project.as_deref())?;

            if projects[project_index]
                .tasks
                .iter()
                .any(|t| t.title == title)
            {
                return Err(AgentError::failed(
                    "conflict",
                    format!(
                        "task '{title}' already exists in project '{}'",
                        projects[project_index].title
                    ),
                )
                .with_hint("choose another title or update the existing task"));
            }

            let status = parse_status(&status)?;
            let priority = parse_priority(&priority)?;
            if status == TASK_STATUS_DONE && priority != TASK_PRIORITY_NONE {
                return Err(AgentError::usage(
                    "invalid_priority",
                    "a Done task cannot have a priority",
                )
                .with_hint("use --priority 0 (none) or another status"));
            }

            let note = read_optional_text(note.as_deref(), note_file.as_deref())?;
            let now = now();
            let mut task = Task::new(&title, now);
            task.apply_status(status, now);
            if status != TASK_STATUS_DONE {
                task.priority = priority;
            }
            task.note = note.unwrap_or_default();
            task.estimated_hours = estimate;

            projects[project_index].tasks.push(task.clone());
            write_projects(&projects)?;
            audit::append_or_warn(audit::task_created(
                audit::SOURCE_CLI,
                &projects[project_index].title,
                &task,
            ));

            let project = &projects[project_index];
            if json {
                print_json(&task_view(project, &task))
            } else {
                println!(
                    "created task '{}' in project '{}'",
                    task.title, project.title
                );
                Ok(())
            }
        }
        TaskCommand::Update {
            task,
            project,
            title,
            status,
            priority,
            note,
            note_file,
            estimate,
        } => {
            let mut projects = read_projects()?;
            let (project_index, task_index) = resolve_task(&projects, project.as_deref(), &task)?;

            if title.is_none()
                && status.is_none()
                && priority.is_none()
                && note.is_none()
                && note_file.is_none()
                && estimate.is_none()
            {
                return Err(AgentError::usage(
                    "nothing_to_update",
                    "no fields to update",
                )
                .with_hint(
                    "pass at least one of --title, --status, --priority, --note, --note-file, --estimate",
                ));
            }

            let new_title = match title {
                Some(title) => {
                    title_arg(&title, "task")?;
                    Some(title)
                }
                None => None,
            };
            if let Some(new_title) = &new_title {
                if projects[project_index]
                    .tasks
                    .iter()
                    .enumerate()
                    .any(|(i, t)| i != task_index && t.title == *new_title)
                {
                    return Err(AgentError::failed(
                        "conflict",
                        format!(
                            "task '{new_title}' already exists in project '{}'",
                            projects[project_index].title
                        ),
                    )
                    .with_hint("choose another title"));
                }
            }

            let new_status = match status {
                Some(status) => Some(parse_status(&status)?),
                None => None,
            };
            let new_priority = match priority {
                Some(priority) => Some(parse_priority(&priority)?),
                None => None,
            };
            let new_note = read_optional_text(note.as_deref(), note_file.as_deref())?;

            let before = projects[project_index].tasks[task_index].clone();
            let current_status = before.status.clone();
            let final_status = new_status.unwrap_or(current_status.as_str());
            if final_status == TASK_STATUS_DONE
                && new_priority.is_some_and(|priority| priority != TASK_PRIORITY_NONE)
            {
                return Err(AgentError::usage(
                    "invalid_priority",
                    "a Done task cannot have a priority",
                )
                .with_hint("set a non-Done status first, or use --priority 0"));
            }

            let now = now();
            let updated = &mut projects[project_index].tasks[task_index];
            if let Some(new_title) = new_title {
                updated.title = new_title;
            }
            if let Some(status) = new_status {
                updated.apply_status(status, now);
            }
            if let Some(priority) = new_priority {
                if final_status != TASK_STATUS_DONE {
                    updated.priority = priority;
                }
            }
            if let Some(note) = new_note {
                updated.note = note;
            }
            if let Some(estimate) = estimate {
                updated.estimated_hours = estimate;
            }

            let updated = updated.clone();
            write_projects(&projects)?;
            audit::append_or_warn(audit::task_changed(
                audit::SOURCE_CLI,
                "task.update",
                &projects[project_index].title,
                &before,
                &updated,
            ));

            let project = &projects[project_index];
            if json {
                print_json(&task_view(project, &updated))
            } else {
                println!(
                    "updated task '{}' in project '{}'",
                    updated.title, project.title
                );
                Ok(())
            }
        }
        TaskCommand::Delete { task, project, yes } => {
            let revision_before = Json::data_revision();
            let mut projects = read_projects()?;
            let (project_index, task_index) = resolve_task(&projects, project.as_deref(), &task)?;
            let project_title = projects[project_index].title.clone();

            confirm_delete(
                &format!("task '{task}' from project '{project_title}'"),
                yes,
                revision_before,
            )?;

            let deleted = projects[project_index].tasks.remove(task_index);
            write_projects(&projects)?;
            audit::append_or_warn(audit::task_deleted(
                audit::SOURCE_CLI,
                &project_title,
                &deleted,
            ));

            let report = DeleteReport {
                deleted: true,
                project: Some(project_title.clone()),
                task: Some(task.clone()),
                ..DeleteReport::default()
            };
            if json {
                print_json(&report)
            } else {
                println!("deleted task '{task}' from project '{project_title}'");
                Ok(())
            }
        }
    }
}

// ---------- Notes ----------

fn run_note(command: NoteCommand, json: bool) -> Result<(), AgentError> {
    match command {
        NoteCommand::List => {
            let notes = read_notes();
            let summaries: Vec<NoteSummary> = notes.iter().map(NoteSummary::from).collect();

            if json {
                print_json(&summaries)
            } else {
                print_note_summaries(&summaries);
                Ok(())
            }
        }
        NoteCommand::Get { note } => {
            let notes = read_notes();
            let index = resolve_note(&notes, &note)?;
            let note = &notes[index];

            if json {
                print_json(note)
            } else {
                print_body(&note.body);
                Ok(())
            }
        }
        NoteCommand::Add {
            title,
            body,
            body_file,
        } => {
            title_arg(&title, "note")?;
            let mut notes = read_notes();

            if notes.iter().any(|n| n.title == title) {
                return Err(AgentError::failed(
                    "conflict",
                    format!("note '{title}' already exists"),
                )
                .with_hint("choose another title or update the existing note"));
            }

            let note = Note {
                title: title.clone(),
                body: read_optional_text(body.as_deref(), body_file.as_deref())?
                    .unwrap_or_default(),
                created_at: Some(now()),
                updated_at: None,
            };
            notes.push(note.clone());
            write_notes(&notes)?;
            audit::append_or_warn(audit::note_created(audit::SOURCE_CLI, &note));

            if json {
                print_json(&note)
            } else {
                println!("created note '{title}'");
                Ok(())
            }
        }
        NoteCommand::Update {
            note,
            title,
            body,
            body_file,
        } => {
            let mut notes = read_notes();
            let index = resolve_note(&notes, &note)?;

            if title.is_none() && body.is_none() && body_file.is_none() {
                return Err(
                    AgentError::usage("nothing_to_update", "no fields to update")
                        .with_hint("pass at least one of --title, --body, --body-file"),
                );
            }

            let new_title = match title {
                Some(title) => {
                    title_arg(&title, "note")?;
                    if notes
                        .iter()
                        .enumerate()
                        .any(|(i, n)| i != index && n.title == title)
                    {
                        return Err(AgentError::failed(
                            "conflict",
                            format!("note '{title}' already exists"),
                        )
                        .with_hint("choose another title"));
                    }
                    Some(title)
                }
                None => None,
            };
            let new_body = read_optional_text(body.as_deref(), body_file.as_deref())?;
            let before = notes[index].clone();

            let updated = &mut notes[index];
            if let Some(title) = new_title {
                updated.title = title;
            }
            if let Some(body) = new_body {
                updated.body = body;
            }
            updated.updated_at = Some(now());

            let updated = updated.clone();
            write_notes(&notes)?;
            audit::append_or_warn(audit::note_changed(
                audit::SOURCE_CLI,
                "note.update",
                &before,
                &updated,
            ));

            if json {
                print_json(&updated)
            } else {
                println!("updated note '{}'", updated.title);
                Ok(())
            }
        }
        NoteCommand::Delete { note, yes } => {
            let revision_before = Json::data_revision();
            let mut notes = read_notes();
            let index = resolve_note(&notes, &note)?;

            confirm_delete(&format!("note '{note}'"), yes, revision_before)?;

            let deleted = notes.remove(index);
            write_notes(&notes)?;
            audit::append_or_warn(audit::note_deleted(audit::SOURCE_CLI, &deleted));

            let report = DeleteReport {
                deleted: true,
                note: Some(note.clone()),
                ..DeleteReport::default()
            };
            if json {
                print_json(&report)
            } else {
                println!("deleted note '{note}'");
                Ok(())
            }
        }
    }
}

// ---------- Status ----------

fn run_status(json: bool) -> Result<(), AgentError> {
    let (projects, notes) = read_all()?;
    let counts = Counts::from_projects(&projects);
    let report = StatusReport {
        package_version: env!("CARGO_PKG_VERSION"),
        data_version: Json::read_version(),
        data_path: Json::get_data_path().display().to_string(),
        audit_path: audit::audit_path().display().to_string(),
        audit_events: audit::count_events(),
        projects: projects.len(),
        tasks: counts.total,
        up_next: counts.up_next,
        on_going: counts.on_going,
        done: counts.done,
        other: counts.other,
        notes: notes.len(),
    };

    if json {
        print_json(&report)
    } else {
        print_status(&report);
        Ok(())
    }
}

// ---------- History ----------

fn run_history(
    limit: usize,
    project: Option<&str>,
    task: Option<&str>,
    action: Option<&str>,
    source: Option<&str>,
    json: bool,
) -> Result<(), AgentError> {
    let events = audit::query(limit, project, task, action, source);

    if json {
        print_json(&events)
    } else {
        print_history(&events);
        Ok(())
    }
}

// ---------- Data access ----------

fn read_projects() -> Result<Vec<Project>, AgentError> {
    Ok(read_all()?.0)
}

fn read_all() -> Result<(Vec<Project>, Vec<Note>), AgentError> {
    Json::read_all().map_err(|e| {
        AgentError::data(format!(
            "failed to read data from {}: {e}",
            Json::get_data_path().display()
        ))
    })
}

fn read_notes() -> Vec<Note> {
    Json::read_notes()
}

fn write_projects(projects: &[Project]) -> Result<(), AgentError> {
    Json::write(projects).map(|_| ()).map_err(|e| {
        AgentError::data(format!(
            "failed to write data to {}: {e}",
            Json::get_data_path().display()
        ))
    })
}

fn write_notes(notes: &[Note]) -> Result<(), AgentError> {
    Json::write_notes(notes).map(|_| ()).map_err(|e| {
        AgentError::data(format!(
            "failed to write notes to {}: {e}",
            Json::get_data_path().display()
        ))
    })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// ---------- Resolution ----------

fn resolve_project(projects: &[Project], selector: Option<&str>) -> Result<usize, AgentError> {
    let Some(title) = selector else {
        return match projects.len() {
            0 => Err(
                AgentError::failed("no_projects", "there are no projects yet")
                    .with_hint("basilk project add <TITLE>"),
            ),
            1 => Ok(0),
            _ => Err(AgentError::usage(
                "project_required",
                "several projects exist; pass --project",
            )
            .with_hint(format!("projects: {}", project_titles(projects)))),
        };
    };

    let matches: Vec<usize> = projects
        .iter()
        .enumerate()
        .filter(|(_, project)| project.title == title)
        .map(|(index, _)| index)
        .collect();

    match matches.as_slice() {
        [] => Err(
            AgentError::failed("not_found", format!("project '{title}' not found")).with_hint(
                if projects.is_empty() {
                    "basilk project add <TITLE>".to_string()
                } else {
                    format!("projects: {}", project_titles(projects))
                },
            ),
        ),
        [index] => Ok(*index),
        _ => Err(AgentError::failed(
            "ambiguous",
            format!(
                "project title '{title}' is ambiguous ({} matches)",
                matches.len()
            ),
        )
        .with_hint("rename the duplicate projects in the data file")),
    }
}

fn resolve_task(
    projects: &[Project],
    project: Option<&str>,
    title: &str,
) -> Result<(usize, usize), AgentError> {
    let project_indices: Vec<usize> = match project {
        Some(project) => vec![resolve_project(projects, Some(project))?],
        None => (0..projects.len()).collect(),
    };

    let mut matches: Vec<(usize, usize)> = vec![];
    for project_index in project_indices {
        for (task_index, task) in projects[project_index].tasks.iter().enumerate() {
            if task.title == title {
                matches.push((project_index, task_index));
            }
        }
    }

    match matches.as_slice() {
        [] => {
            let hint = if let Some(project) = project {
                let project_index = resolve_project(projects, Some(project))?;
                format!(
                    "tasks in '{}': {}",
                    projects[project_index].title,
                    task_titles(&projects[project_index])
                )
            } else if projects.is_empty() {
                "basilk project add <TITLE>".to_string()
            } else {
                format!("projects: {}", project_titles(projects))
            };

            Err(
                AgentError::failed("not_found", format!("task '{title}' not found"))
                    .with_hint(hint),
            )
        }
        [only] => Ok(*only),
        _ => {
            if project.is_some() {
                Err(AgentError::failed(
                    "ambiguous",
                    format!("task title '{title}' is ambiguous in the project"),
                )
                .with_hint("deduplicate the task titles in the data file"))
            } else {
                let projects: Vec<&str> = matches
                    .iter()
                    .map(|(project_index, _)| projects[*project_index].title.as_str())
                    .collect();
                Err(AgentError::failed(
                    "ambiguous",
                    format!("task '{title}' exists in several projects"),
                )
                .with_hint(format!("pass --project; matches: {}", projects.join(", "))))
            }
        }
    }
}

fn resolve_note(notes: &[Note], title: &str) -> Result<usize, AgentError> {
    let matches: Vec<usize> = notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.title == title)
        .map(|(index, _)| index)
        .collect();

    match matches.as_slice() {
        [] => Err(
            AgentError::failed("not_found", format!("note '{title}' not found")).with_hint(
                if notes.is_empty() {
                    "basilk note add <TITLE>".to_string()
                } else {
                    format!("notes: {}", note_titles(notes))
                },
            ),
        ),
        [index] => Ok(*index),
        _ => Err(AgentError::failed(
            "ambiguous",
            format!(
                "note title '{title}' is ambiguous ({} matches)",
                matches.len()
            ),
        )
        .with_hint("rename the duplicate notes in the data file")),
    }
}

fn project_titles(projects: &[Project]) -> String {
    projects
        .iter()
        .map(|project| project.title.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn task_titles(project: &Project) -> String {
    if project.tasks.is_empty() {
        return "none".to_string();
    }

    project
        .tasks
        .iter()
        .map(|task| task.title.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn note_titles(notes: &[Note]) -> String {
    notes
        .iter()
        .map(|note| note.title.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

// ---------- Parsing ----------

fn parse_status(raw: &str) -> Result<&'static str, AgentError> {
    let normalized: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();

    match normalized.as_str() {
        "upnext" | "todo" | "backlog" => Ok(TASK_STATUS_UP_NEXT),
        "ongoing" | "inprogress" | "doing" | "active" | "started" => Ok(TASK_STATUS_ON_GOING),
        "done" | "completed" | "complete" | "finished" => Ok(TASK_STATUS_DONE),
        _ => Err(
            AgentError::usage("invalid_status", format!("unknown status '{raw}'")).with_hint(
                "valid statuses: UpNext, OnGoing, Done (aliases: todo, in-progress, completed)",
            ),
        ),
    }
}

fn parse_priority(raw: &str) -> Result<u8, AgentError> {
    let normalized = raw.trim().to_ascii_lowercase();
    let value = match normalized.as_str() {
        "none" | "no" | "p0" | "-" => TASK_PRIORITY_NONE,
        "high" | "p1" | "!!!" => 1,
        "medium" | "med" | "p2" | "!!" => 2,
        "low" | "p3" | "!" => 3,
        other => other.parse::<u8>().map_err(|_| invalid_priority(raw))?,
    };

    if TASK_PRIORITIES.contains(&value) {
        Ok(value)
    } else {
        Err(invalid_priority(raw))
    }
}

fn invalid_priority(raw: &str) -> AgentError {
    AgentError::usage("invalid_priority", format!("unknown priority '{raw}'"))
        .with_hint("valid priorities: 0/none, 1/high, 2/medium, 3/low")
}

fn priority_rank(priority: u8) -> usize {
    TASK_PRIORITIES
        .iter()
        .position(|candidate| *candidate == priority)
        .unwrap_or(TASK_PRIORITIES.len())
}

fn status_rank(status: &str) -> usize {
    [TASK_STATUS_ON_GOING, TASK_STATUS_UP_NEXT, TASK_STATUS_DONE]
        .iter()
        .position(|candidate| *candidate == status)
        .unwrap_or(3)
}

fn title_arg<'a>(value: &'a str, what: &str) -> Result<&'a str, AgentError> {
    if value.trim().is_empty() {
        return Err(AgentError::usage(
            "empty_title",
            format!("{what} title must not be empty"),
        ));
    }

    // Titles are single-line identities in the TUI, tables and audit log.
    if value.chars().any(char::is_control) {
        return Err(AgentError::usage(
            "invalid_title",
            format!("{what} title must not contain control characters"),
        ));
    }

    Ok(value)
}

fn read_optional_text(
    inline: Option<&str>,
    file: Option<&str>,
) -> Result<Option<String>, AgentError> {
    match (inline, file) {
        (Some(text), _) => Ok(Some(text.to_string())),
        (None, Some(path)) => {
            let text = if path == "-" {
                let mut buffer = String::new();
                io::stdin()
                    .read_to_string(&mut buffer)
                    .map_err(|e| AgentError::data(format!("failed to read stdin: {e}")))?;
                buffer
            } else {
                fs::read_to_string(path)
                    .map_err(|e| AgentError::data(format!("failed to read '{path}': {e}")))?
            };
            Ok(Some(text))
        }
        (None, None) => Ok(None),
    }
}

fn confirm_delete(what: &str, yes: bool, revision_before: Option<u64>) -> Result<(), AgentError> {
    if yes {
        return Ok(());
    }

    if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
        return Err(AgentError::usage(
            "confirmation_required",
            format!("refusing to delete {what} without --yes in a non-interactive session"),
        )
        .with_hint("re-run with --yes"));
    }

    eprint!("delete {what}? [y/N] ");
    io::stderr()
        .flush()
        .map_err(|e| AgentError::data(format!("failed to write prompt: {e}")))?;

    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|e| AgentError::data(format!("failed to read confirmation: {e}")))?;

    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return Err(AgentError::usage("cancelled", "delete cancelled"));
    }

    // The CLI is not a long-running UI: if the data changed while the prompt
    // was waiting, abort and let the user re-run instead of deleting from a
    // stale snapshot.
    ensure_unchanged(revision_before)
}

fn ensure_unchanged(revision_before: Option<u64>) -> Result<(), AgentError> {
    if Json::data_revision() == revision_before {
        Ok(())
    } else {
        Err(AgentError::failed(
            "data_changed",
            "data changed while waiting for confirmation; nothing was deleted",
        )
        .with_hint("re-run the command"))
    }
}

// ---------- Presentation ----------

#[derive(Serialize)]
struct TaskView<'a> {
    project: &'a str,
    #[serde(flatten)]
    task: &'a Task,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress_percent: Option<u64>,
}

fn task_view<'a>(project: &'a Project, task: &'a Task) -> TaskView<'a> {
    TaskView {
        project: &project.title,
        task,
        progress_percent: task.estimate_progress(0),
    }
}

#[derive(Default)]
struct Counts {
    total: usize,
    up_next: usize,
    on_going: usize,
    done: usize,
    other: usize,
}

impl Counts {
    fn from_projects(projects: &[Project]) -> Self {
        let mut counts = Counts::default();
        for task in projects.iter().flat_map(|project| &project.tasks) {
            counts.add(&task.status);
        }
        counts
    }

    fn add(&mut self, status: &str) {
        self.total += 1;
        match status {
            TASK_STATUS_UP_NEXT => self.up_next += 1,
            TASK_STATUS_ON_GOING => self.on_going += 1,
            TASK_STATUS_DONE => self.done += 1,
            _ => self.other += 1,
        }
    }
}

#[derive(Serialize)]
struct ProjectSummary {
    title: String,
    total_tasks: usize,
    up_next: usize,
    on_going: usize,
    done: usize,
    other: usize,
    completion_percent: usize,
}

impl From<&Project> for ProjectSummary {
    fn from(project: &Project) -> Self {
        let mut counts = Counts::default();
        for task in &project.tasks {
            counts.add(&task.status);
        }

        Self {
            title: project.title.clone(),
            total_tasks: counts.total,
            up_next: counts.up_next,
            on_going: counts.on_going,
            done: counts.done,
            other: counts.other,
            completion_percent: (counts.done * 100).checked_div(counts.total).unwrap_or(0),
        }
    }
}

#[derive(Serialize)]
struct NoteSummary {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_at: Option<u64>,
    snippet: String,
}

impl From<&Note> for NoteSummary {
    fn from(note: &Note) -> Self {
        let snippet: String = note
            .body
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .chars()
            .take(80)
            .collect();

        Self {
            title: note.title.clone(),
            updated_at: note.updated_at,
            snippet,
        }
    }
}

#[derive(Serialize)]
struct StatusReport {
    package_version: &'static str,
    data_version: Option<String>,
    data_path: String,
    audit_path: String,
    audit_events: usize,
    projects: usize,
    tasks: usize,
    up_next: usize,
    on_going: usize,
    done: usize,
    other: usize,
    notes: usize,
}

#[derive(Default, Serialize)]
struct DeleteReport {
    deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    task: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tasks: Option<usize>,
}

fn print_json<T: Serialize>(value: &T) -> Result<(), AgentError> {
    let rendered = serde_json::to_string_pretty(value)
        .map_err(|e| AgentError::data(format!("failed to serialize output: {e}")))?;
    println!("{rendered}");
    Ok(())
}

fn print_project_summaries(summaries: &[ProjectSummary]) {
    if summaries.is_empty() {
        println!("no projects");
        return;
    }

    for summary in summaries {
        println!(
            "{}  {}/{} done ({}%)  UpNext {}  OnGoing {}  Done {}{}",
            summary.title,
            summary.done,
            summary.total_tasks,
            summary.completion_percent,
            summary.up_next,
            summary.on_going,
            summary.done,
            if summary.other > 0 {
                format!("  Other {}", summary.other)
            } else {
                String::new()
            }
        );
    }
}

fn print_project_detail(project: &Project) {
    let summary = ProjectSummary::from(project);
    println!(
        "{}  {}/{} done ({}%)",
        summary.title, summary.done, summary.total_tasks, summary.completion_percent
    );
    println!();

    let views: Vec<TaskView> = project
        .tasks
        .iter()
        .map(|task| task_view(project, task))
        .collect();
    print_task_table(&views);
}

fn print_task_table(views: &[TaskView]) {
    if views.is_empty() {
        println!("no tasks");
        return;
    }

    let project_width = views
        .iter()
        .map(|view| view.project.chars().count())
        .max()
        .unwrap_or(0)
        .max("PROJECT".len());
    let status_width = views
        .iter()
        .map(|view| view.task.status.chars().count())
        .max()
        .unwrap_or(0)
        .max("STATUS".len());
    let priority_width = "PRIORITY".len();

    println!(
        "{:<project_width$}  {:<status_width$}  {:<priority_width$}  TITLE",
        "PROJECT", "STATUS", "PRIORITY"
    );
    for view in views {
        println!(
            "{:<project_width$}  {:<status_width$}  {:<priority_width$}  {}",
            view.project,
            view.task.status,
            priority_label(view.task.priority),
            view.task.title
        );
    }
}

fn print_task_detail(project: &Project, task: &Task) {
    println!("project:   {}", project.title);
    println!("task:      {}", task.title);
    println!("status:    {}", task.status);
    println!(
        "priority:  {} ({})",
        priority_label(task.priority),
        task.priority
    );
    println!("created:   {}", Util::format_timestamp(task.created_at));
    println!("completed: {}", Util::format_timestamp(task.completed_at));
    println!("time:      {}", Util::format_secs(task.time_spent_secs));
    match task.estimate_progress(0) {
        Some(percent) => println!("estimate:  {}h ({}% spent)", task.estimated_hours, percent),
        None => println!("estimate:  none"),
    }
    println!("note:");

    if task.note.is_empty() {
        println!("  (empty)");
    } else {
        for line in task.note.lines() {
            println!("  {line}");
        }
    }
}

fn print_note_summaries(summaries: &[NoteSummary]) {
    if summaries.is_empty() {
        println!("no notes");
        return;
    }

    for summary in summaries {
        if summary.snippet.is_empty() {
            println!("{}", summary.title);
        } else {
            println!("{}  {}", summary.title, summary.snippet);
        }
    }
}

fn print_body(body: &str) {
    if body.is_empty() {
        return;
    }

    print!("{body}");
    if !body.ends_with('\n') {
        println!();
    }
}

fn print_history(events: &[serde_json::Value]) {
    if events.is_empty() {
        println!("no audit events");
        return;
    }

    for event in events {
        println!("{}", audit_line(event));
    }
}

fn audit_line(event: &serde_json::Value) -> String {
    let field = |name: &str| event.get(name).and_then(serde_json::Value::as_str);
    let timestamp = event.get("ts").and_then(serde_json::Value::as_u64);

    let mut line = format!(
        "{}  {:<3}  {:<15}",
        Util::format_timestamp(timestamp),
        field("source").unwrap_or("?"),
        field("action").unwrap_or("?"),
    );

    for (key, label) in [("project", "project"), ("task", "task"), ("note", "note")] {
        if let Some(value) = field(key) {
            line.push_str(&format!("  {label}={value}"));
        }
    }

    line
}

fn print_status(report: &StatusReport) {
    println!("data:      {}", report.data_path);
    println!(
        "audit:     {} ({} event(s))",
        report.audit_path, report.audit_events
    );
    println!(
        "schema:    {}",
        report.data_version.as_deref().unwrap_or("unknown")
    );
    println!("version:   {}", report.package_version);
    println!("projects:  {}", report.projects);
    println!(
        "tasks:     {} (UpNext {}, OnGoing {}, Done {}, other {})",
        report.tasks, report.up_next, report.on_going, report.done, report.other
    );
    println!("notes:     {}", report.notes);
}

fn priority_label(priority: u8) -> &'static str {
    match priority {
        0 => "none",
        1 => "high",
        2 => "medium",
        3 => "low",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::{make_task, setup_temp_config, ENV_LOCK};

    fn project(title: &str, tasks: Vec<Task>) -> Project {
        Project {
            title: title.to_string(),
            tasks,
        }
    }

    #[test]
    fn status_parsing_accepts_canonical_names_and_aliases() {
        for raw in ["UpNext", "up next", "up-next", "up_next", "TODO"] {
            assert_eq!(parse_status(raw).unwrap(), TASK_STATUS_UP_NEXT);
        }
        for raw in ["OnGoing", "on going", "in-progress", "doing", "ACTIVE"] {
            assert_eq!(parse_status(raw).unwrap(), TASK_STATUS_ON_GOING);
        }
        for raw in ["Done", "completed", "finished"] {
            assert_eq!(parse_status(raw).unwrap(), TASK_STATUS_DONE);
        }

        let error = parse_status("blocked").unwrap_err();
        assert_eq!(error.kind, "invalid_status");
        assert_eq!(error.exit_code, 2);
        assert!(error.hint.is_some());
    }

    #[test]
    fn priority_parsing_accepts_numbers_and_names() {
        assert_eq!(parse_priority("0").unwrap(), 0);
        assert_eq!(parse_priority("none").unwrap(), 0);
        assert_eq!(parse_priority("1").unwrap(), 1);
        assert_eq!(parse_priority("HIGH").unwrap(), 1);
        assert_eq!(parse_priority("med").unwrap(), 2);
        assert_eq!(parse_priority("p3").unwrap(), 3);
        assert_eq!(parse_priority("!").unwrap(), 3);
        assert_eq!(parse_priority("!!").unwrap(), 2);
        assert_eq!(parse_priority("!!!").unwrap(), 1);
        assert_eq!(parse_priority("-").unwrap(), 0);

        for raw in ["4", "urgent", ""] {
            let error = parse_priority(raw).unwrap_err();
            assert_eq!(error.kind, "invalid_priority");
        }
    }

    #[test]
    fn title_validation_rejects_blank_values() {
        assert_eq!(title_arg("task", "task").unwrap(), "task");
        assert_eq!(title_arg(" task ", "task").unwrap(), " task ");
        assert_eq!(title_arg("   ", "task").unwrap_err().kind, "empty_title");
        assert_eq!(title_arg("a\nb", "task").unwrap_err().kind, "invalid_title");
    }

    #[test]
    fn resolve_project_defaults_to_the_only_project() {
        let projects = vec![project("only", vec![])];

        assert_eq!(resolve_project(&projects, None).unwrap(), 0);
        assert_eq!(resolve_project(&projects, Some("only")).unwrap(), 0);
    }

    #[test]
    fn resolve_project_requires_a_selector_when_several_exist() {
        let projects = vec![project("a", vec![]), project("b", vec![])];

        let error = resolve_project(&projects, None).unwrap_err();
        assert_eq!(error.kind, "project_required");
        assert!(error.hint.unwrap().contains("a, b"));

        assert_eq!(resolve_project(&projects, Some("b")).unwrap(), 1);
        assert_eq!(
            resolve_project(&projects, Some("missing"))
                .unwrap_err()
                .kind,
            "not_found"
        );
    }

    #[test]
    fn resolve_project_reports_duplicate_titles() {
        let projects = vec![project("a", vec![]), project("a", vec![])];

        let error = resolve_project(&projects, Some("a")).unwrap_err();
        assert_eq!(error.kind, "ambiguous");
    }

    #[test]
    fn resolve_task_can_search_all_projects_or_one() {
        let projects = vec![
            project("a", vec![make_task("t", TASK_STATUS_UP_NEXT, 0)]),
            project("b", vec![make_task("u", TASK_STATUS_UP_NEXT, 0)]),
        ];

        assert_eq!(resolve_task(&projects, None, "u").unwrap(), (1, 0));
        assert_eq!(resolve_task(&projects, Some("a"), "t").unwrap(), (0, 0));
        assert_eq!(
            resolve_task(&projects, Some("b"), "t").unwrap_err().kind,
            "not_found"
        );
    }

    #[test]
    fn resolve_task_reports_cross_project_ambiguity() {
        let projects = vec![
            project("a", vec![make_task("t", TASK_STATUS_UP_NEXT, 0)]),
            project("b", vec![make_task("t", TASK_STATUS_UP_NEXT, 0)]),
        ];

        let error = resolve_task(&projects, None, "t").unwrap_err();
        assert_eq!(error.kind, "ambiguous");
        assert!(error.hint.unwrap().contains("--project"));
    }

    #[test]
    fn resolve_note_reports_duplicates() {
        let notes = vec![
            Note {
                title: "n".to_string(),
                body: String::new(),
                created_at: None,
                updated_at: None,
            },
            Note {
                title: "n".to_string(),
                body: String::new(),
                created_at: None,
                updated_at: None,
            },
        ];

        assert_eq!(resolve_note(&notes, "n").unwrap_err().kind, "ambiguous");
    }

    #[test]
    fn counts_and_summaries_cover_every_status() {
        let projects = vec![project(
            "p",
            vec![
                make_task("a", TASK_STATUS_UP_NEXT, 0),
                make_task("b", TASK_STATUS_ON_GOING, 1),
                make_task("c", TASK_STATUS_DONE, 0),
                make_task("d", "Unknown", 0),
            ],
        )];

        let counts = Counts::from_projects(&projects);
        assert_eq!(
            (
                counts.total,
                counts.up_next,
                counts.on_going,
                counts.done,
                counts.other
            ),
            (4, 1, 1, 1, 1)
        );

        let summary = ProjectSummary::from(&projects[0]);
        assert_eq!(summary.total_tasks, 4);
        assert_eq!(summary.completion_percent, 25);
        assert_eq!(summary.other, 1);
    }

    #[test]
    fn empty_project_summary_has_zero_completion() {
        let summary = ProjectSummary::from(&project("p", vec![]));

        assert_eq!(summary.total_tasks, 0);
        assert_eq!(summary.completion_percent, 0);
    }

    #[test]
    fn task_view_flattens_the_task_and_adds_the_project() {
        let project = project("p", vec![]);
        let mut task = make_task("t", TASK_STATUS_UP_NEXT, 1);
        task.estimated_hours = 10;
        task.time_spent_secs = 3600;

        let view = task_view(&project, &task);
        let json = serde_json::to_value(&view).unwrap();

        assert_eq!(json["project"], "p");
        assert_eq!(json["title"], "t");
        assert_eq!(json["priority"], 1);
        assert_eq!(json["progress_percent"], 10);
    }

    #[test]
    fn note_summary_snippet_uses_the_first_non_empty_line() {
        let note = Note {
            title: "n".to_string(),
            body: "\n# Heading\nbody".to_string(),
            created_at: None,
            updated_at: Some(1),
        };

        let summary = NoteSummary::from(&note);
        assert_eq!(summary.snippet, "# Heading");
        assert_eq!(summary.updated_at, Some(1));
    }

    #[test]
    fn ensure_unchanged_detects_a_write_during_confirmation() {
        let _guard = ENV_LOCK.lock().unwrap();
        let _dir = setup_temp_config();
        let before = Json::data_revision();
        Json::write(&[Project {
            title: "p".to_string(),
            tasks: vec![],
        }])
        .unwrap();

        let error = ensure_unchanged(before).unwrap_err();
        assert_eq!(error.kind, "data_changed");
        assert_eq!(error.exit_code, 1);
        assert!(error.hint.unwrap().contains("re-run"));

        assert!(ensure_unchanged(Json::data_revision()).is_ok());
    }

    #[test]
    fn inline_text_wins_and_no_source_is_none() {
        assert_eq!(
            read_optional_text(Some("inline"), None).unwrap(),
            Some("inline".to_string())
        );
        assert_eq!(read_optional_text(None, None).unwrap(), None);
    }
}
