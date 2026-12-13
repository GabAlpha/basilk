use clap::{Parser, Subcommand};

/// Command-line surface of basilk.
///
/// Running `basilk` without a subcommand starts the TUI. Every subcommand
/// is a non-interactive query or mutation intended for scripts and agents,
/// and never renders the terminal UI.
#[derive(Debug, Parser)]
#[command(
    name = "basilk",
    about = "A TUI kanban task manager with an agent-friendly CLI",
    long_about = "A TUI kanban task manager with an agent-friendly CLI.\n\n\
                  Run `basilk` without a subcommand to start the TUI. Subcommands are \
                  non-interactive, never render the TUI, and can be used by scripts and \
                  agents. Changes made by subcommands are picked up by a running TUI \
                  automatically.",
    disable_version_flag = true,
    after_help = EXAMPLES
)]
pub struct Cli {
    /// Print machine-readable JSON instead of human-readable text.
    #[arg(long, global = true)]
    pub json: bool,

    /// Print the version and exit.
    #[arg(short = 'V', long = "version")]
    pub version: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

const EXAMPLES: &str = "\
Examples:
  basilk                                      Start the TUI
  basilk status --json                        Summarize projects, tasks and notes
  basilk project list                         List projects with task counts
  basilk task list --project basilk --json    List one project's tasks as JSON
  basilk task add \"write docs\" --project basilk --priority high
  basilk task update \"write docs\" --project basilk --status done
  basilk note add \"ideas\" --body-file -       Create a note from stdin
  basilk history --limit 20 --json            Inspect the append-only audit log

Mutation commands write the same JSON data file as the TUI. A running TUI
reloads externally changed data within ~250 ms (unless a modal edit is open,
in which case the reload happens as soon as the modal closes).

Destructive commands ask for confirmation on a terminal and require --yes
in a non-interactive session. An interactive prompt aborts (and deletes
nothing) if the data file changed while it was waiting.

Exit codes: 0 success, 1 data/not-found/conflict, 2 usage or confirmation
error. With --json, errors are printed to stderr as {\"error\": { ... }}.";

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Manage projects.
    #[command(subcommand)]
    Project(ProjectCommand),

    /// Query and modify tasks.
    #[command(subcommand)]
    Task(TaskCommand),

    /// Manage global Markdown notes.
    #[command(subcommand)]
    Note(NoteCommand),

    /// Summarize the data file, projects, tasks and notes.
    Status,

    /// Show the append-only audit log of data changes (oldest event first).
    History {
        /// Return at most the N newest events (0 = all).
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Filter by exact project title.
        #[arg(long)]
        project: Option<String>,
        /// Filter by exact task title.
        #[arg(long)]
        task: Option<String>,
        /// Filter by exact action, e.g. task.create or task.update.
        #[arg(long)]
        action: Option<String>,
        /// Filter by source.
        #[arg(long, value_parser = ["tui", "cli"])]
        source: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// List projects with task counts.
    List,

    /// Show one project and all of its tasks.
    Get {
        /// Exact project title.
        project: String,
    },

    /// Create a project.
    Add {
        /// Project title.
        title: String,
    },

    /// Rename a project.
    Rename {
        /// Exact current project title.
        project: String,
        /// New project title.
        title: String,
    },

    /// Delete a project and all of its tasks.
    Delete {
        /// Exact project title.
        project: String,
        /// Skip the confirmation prompt.
        #[arg(long, short = 'y')]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// List tasks, optionally filtered by project, status or priority.
    List {
        /// Only show tasks of this project.
        #[arg(long)]
        project: Option<String>,
        /// Filter by status: UpNext, OnGoing or Done (aliases accepted).
        #[arg(long)]
        status: Option<String>,
        /// Filter by priority: 0/none, 1/high, 2/medium or 3/low.
        #[arg(long)]
        priority: Option<String>,
    },

    /// Show one task. Without --project the title must be unique.
    Get {
        /// Exact task title.
        task: String,
        /// Project containing the task (optional when the title is unique).
        #[arg(long)]
        project: Option<String>,
    },

    /// Create a task in a project.
    Add {
        /// Task title.
        title: String,
        /// Project to add the task to (defaults to the only project).
        #[arg(long)]
        project: Option<String>,
        /// Initial status: UpNext, OnGoing or Done.
        #[arg(long, default_value = "UpNext")]
        status: String,
        /// Priority: 0/none, 1/high, 2/medium or 3/low.
        #[arg(long, default_value = "0")]
        priority: String,
        /// Task note (inline text).
        #[arg(long, value_name = "TEXT", conflicts_with = "note_file")]
        note: Option<String>,
        /// Read the task note from a file; "-" reads stdin.
        #[arg(long, value_name = "FILE", conflicts_with = "note")]
        note_file: Option<String>,
        /// Estimated duration in whole hours (0 clears the estimate).
        #[arg(long, default_value_t = 0)]
        estimate: u64,
    },

    /// Update one task. At least one field must be provided.
    Update {
        /// Exact task title.
        task: String,
        /// Project containing the task (optional when the title is unique).
        #[arg(long)]
        project: Option<String>,
        /// New task title.
        #[arg(long)]
        title: Option<String>,
        /// New status: UpNext, OnGoing or Done.
        #[arg(long)]
        status: Option<String>,
        /// New priority: 0/none, 1/high, 2/medium or 3/low.
        #[arg(long)]
        priority: Option<String>,
        /// New task note (inline text).
        #[arg(long, value_name = "TEXT", conflicts_with = "note_file")]
        note: Option<String>,
        /// Read the new task note from a file; "-" reads stdin.
        #[arg(long, value_name = "FILE", conflicts_with = "note")]
        note_file: Option<String>,
        /// Estimated duration in whole hours (0 clears the estimate).
        #[arg(long)]
        estimate: Option<u64>,
    },

    /// Delete a task.
    Delete {
        /// Exact task title.
        task: String,
        /// Project containing the task (optional when the title is unique).
        #[arg(long)]
        project: Option<String>,
        /// Skip the confirmation prompt.
        #[arg(long, short = 'y')]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum NoteCommand {
    /// List global notes with a short snippet.
    List,

    /// Print one note's Markdown body (or its full record with --json).
    Get {
        /// Exact note title.
        note: String,
    },

    /// Create a note.
    Add {
        /// Note title.
        title: String,
        /// Note body (Markdown), inline.
        #[arg(long, value_name = "TEXT", conflicts_with = "body_file")]
        body: Option<String>,
        /// Read the note body from a file; "-" reads stdin.
        #[arg(long, value_name = "FILE", conflicts_with = "body")]
        body_file: Option<String>,
    },

    /// Rename a note and/or replace its body.
    Update {
        /// Exact note title.
        note: String,
        /// New note title.
        #[arg(long)]
        title: Option<String>,
        /// New note body (Markdown), inline.
        #[arg(long, value_name = "TEXT", conflicts_with = "body_file")]
        body: Option<String>,
        /// Read the new note body from a file; "-" reads stdin.
        #[arg(long, value_name = "FILE", conflicts_with = "body")]
        body_file: Option<String>,
    },

    /// Delete a note.
    Delete {
        /// Exact note title.
        note: String,
        /// Skip the confirmation prompt.
        #[arg(long, short = 'y')]
        yes: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).unwrap()
    }

    #[test]
    fn no_arguments_means_run_the_tui() {
        let cli = parse(&["basilk"]);

        assert!(cli.command.is_none());
        assert!(!cli.json);
        assert!(!cli.version);
    }

    #[test]
    fn version_flag_is_recognized() {
        let cli = parse(&["basilk", "--version"]);
        assert!(cli.version);
        assert!(cli.command.is_none());

        let cli = parse(&["basilk", "-V"]);
        assert!(cli.version);
    }

    #[test]
    fn json_is_global() {
        let cli = parse(&["basilk", "--json", "status"]);
        assert!(cli.json);
        assert!(matches!(cli.command, Some(Command::Status)));

        let cli = parse(&["basilk", "task", "list", "--json"]);
        assert!(cli.json);
        assert!(matches!(cli.command, Some(Command::Task(_))));
    }

    #[test]
    fn project_commands_parse() {
        assert!(matches!(
            parse(&["basilk", "project", "list"]).command,
            Some(Command::Project(ProjectCommand::List))
        ));
        assert!(matches!(
            parse(&["basilk", "project", "add", "p"]).command,
            Some(Command::Project(ProjectCommand::Add { title })) if title == "p"
        ));
        assert!(matches!(
            parse(&["basilk", "project", "delete", "p", "--yes"]).command,
            Some(Command::Project(ProjectCommand::Delete { project, yes }))
                if project == "p" && yes
        ));
    }

    #[test]
    fn task_commands_parse() {
        let cli = parse(&[
            "basilk",
            "task",
            "add",
            "t",
            "--project",
            "p",
            "--status",
            "done",
            "--priority",
            "0",
            "--note",
            "n",
            "--estimate",
            "3",
        ]);
        let Some(Command::Task(TaskCommand::Add {
            title,
            project,
            status,
            priority,
            note,
            note_file,
            estimate,
        })) = cli.command
        else {
            panic!("expected task add");
        };
        assert_eq!(title, "t");
        assert_eq!(project.as_deref(), Some("p"));
        assert_eq!(status, "done");
        assert_eq!(priority, "0");
        assert_eq!(note.as_deref(), Some("n"));
        assert!(note_file.is_none());
        assert_eq!(estimate, 3);
    }

    #[test]
    fn task_add_defaults() {
        let Some(Command::Task(TaskCommand::Add {
            status,
            priority,
            estimate,
            ..
        })) = parse(&["basilk", "task", "add", "t"]).command
        else {
            panic!("expected task add");
        };
        assert_eq!(status, "UpNext");
        assert_eq!(priority, "0");
        assert_eq!(estimate, 0);
    }

    #[test]
    fn note_commands_parse() {
        assert!(matches!(
            parse(&["basilk", "note", "get", "n"]).command,
            Some(Command::Note(NoteCommand::Get { note })) if note == "n"
        ));
        assert!(matches!(
            parse(&["basilk", "note", "update", "n", "--title", "m", "--body-file", "-"])
                .command,
            Some(Command::Note(NoteCommand::Update { title, body_file, .. }))
                if title.as_deref() == Some("m") && body_file.as_deref() == Some("-")
        ));
    }

    #[test]
    fn note_and_task_body_flags_conflict() {
        assert!(Cli::try_parse_from([
            "basilk",
            "note",
            "add",
            "n",
            "--body",
            "x",
            "--body-file",
            "f"
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "basilk",
            "task",
            "add",
            "t",
            "--note",
            "x",
            "--note-file",
            "f"
        ])
        .is_err());
    }

    #[test]
    fn unknown_arguments_are_rejected() {
        assert!(Cli::try_parse_from(["basilk", "--nope"]).is_err());
        assert!(Cli::try_parse_from(["basilk", "project", "frobnicate"]).is_err());
    }

    #[test]
    fn history_commands_parse() {
        assert!(matches!(
            parse(&["basilk", "history", "--limit", "5", "--source", "cli"]).command,
            Some(Command::History {
                limit: 5,
                source: Some(source),
                ..
            }) if source == "cli"
        ));
    }

    #[test]
    fn help_mentions_the_agent_contract() {
        let help = Cli::command().render_long_help().to_string();

        assert!(help.contains("project"));
        assert!(help.contains("task"));
        assert!(help.contains("note"));
        assert!(help.contains("status"));
        assert!(help.contains("history"));
        assert!(help.contains("--json"));
        assert!(help.contains("Exit codes"));
    }
}
