use std::{
    env,
    error::Error,
    io::{self, stdout},
    process::exit,
    time::Duration,
};

use cli::{Cli, CliAction};
use ratatui::{
    crossterm::{
        event::{self, Event, KeyEvent},
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
        ExecutableCommand,
    },
    prelude::*,
};

mod app;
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

fn main() -> Result<(), Box<dyn Error>> {
    match Cli::parse(env::args().skip(1)) {
        CliAction::ShowVersion => {
            print!(env!("CARGO_PKG_VERSION"));
            exit(0);
        }
        CliAction::ShowHelp => {
            print!("{}", cli::USAGE);
            exit(0);
        }
        CliAction::Run => {}
    }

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
