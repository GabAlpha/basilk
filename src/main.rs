use std::{
    env,
    error::Error,
    io::{self, stdout},
    process::ExitCode,
    time::Duration,
};

use clap::Parser;
use cli::Cli;
use ratatui::{
    crossterm::{
        event::{self, Event, KeyEvent},
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
        ExecutableCommand,
    },
    prelude::*,
};

mod agent;
mod app;
mod audit;
mod cli;
mod json;
mod markdown;
mod migration;
mod note;
mod project;
mod task;
mod timer;
mod ui;
mod util;
mod view;

use app::{App, KeySource};
use json::Json;

/// Reads one key event from the terminal, blocking up to 250 ms so the
/// timer can tick between key presses; `None` on timeout. Touches the real
/// terminal, so it is excluded from coverage (tests use `QueuedKeys`).
pub(crate) struct CrosstermSource;

impl KeySource for CrosstermSource {
    fn next_key(&mut self) -> io::Result<Option<KeyEvent>> {
        if event::poll(Duration::from_millis(250))? {
            if let Event::Key(key) = event::read()? {
                return Ok(Some(key));
            }
        }
        Ok(None)
    }
}

fn init_terminal() -> Result<Terminal<impl Backend>, Box<dyn Error>> {
    // Restore the terminal even if the app panics later: without this a
    // panic leaves the terminal in raw mode / alternate screen, which
    // looks like "the terminal can no longer accept input".
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = restore_terminal();
        default_hook(panic_info);
    }));

    enable_raw_mode()?;
    stdout().execute(EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout());
    let terminal = Terminal::new(backend)?;
    Ok(terminal)
}

fn restore_terminal() -> Result<(), Box<dyn Error>> {
    disable_raw_mode()?;
    stdout().execute(LeaveAlternateScreen)?;
    Ok(())
}

fn main() -> ExitCode {
    // Parse errors are normally human-readable clap output. When the caller
    // asked for JSON, keep the machine-readable contract instead.
    let json_requested = env::args().any(|arg| arg == "--json");
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            use clap::error::ErrorKind;

            let is_help = matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            );

            if json_requested && !is_help {
                let error = agent::AgentError::usage("usage", error.to_string());
                return agent::report(&error, true);
            }

            error.exit();
        }
    };

    if cli.version {
        print!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    if let Some(command) = cli.command {
        return match agent::run(command, cli.json) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => agent::report(&error, cli.json),
        };
    }

    if cli.json {
        let error =
            agent::AgentError::usage("usage", "no command given; --json requires a subcommand");
        return agent::report(&error, true);
    }

    match run_tui() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("basilk: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_tui() -> Result<(), Box<dyn Error>> {
    // Check the version of the json file
    let were_applied_migrations = Json::check()?;

    // Load the data before touching the terminal so a corrupt data file
    // fails with a clear message instead of panicking in raw mode.
    let mut app = App::setup().map_err(|e| {
        format!(
            "failed to load data from {}: {e}",
            Json::get_data_path().display()
        )
    })?;

    // setup terminal
    let terminal = init_terminal()?;

    // create app and run it
    app.run_with_source(terminal, were_applied_migrations, &mut CrosstermSource)?;

    restore_terminal()?;

    Ok(())
}

#[cfg(test)]
mod property_tests;

#[cfg(test)]
pub(crate) mod test_utils;
