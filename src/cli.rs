pub struct Cli;

/// What the program should do based on its command-line arguments.
#[derive(Debug, PartialEq, Eq)]
pub enum CliAction {
    Run,
    ShowVersion,
    ShowHelp,
}

pub const USAGE: &str = "basilk - a TUI kanban task manager

Usage: basilk [OPTIONS]

Options:
  -h, --help     Print this help message and exit
      --version  Print the version and exit
";

impl Cli {
    /// Decide what to do from the command-line arguments (without the
    /// program name, which is always the first argument).
    pub fn parse(mut args: impl Iterator<Item = String>) -> CliAction {
        match args.next() {
            Some(arg) if arg == "--version" => CliAction::ShowVersion,
            Some(arg) if arg == "--help" || arg == "-h" => CliAction::ShowHelp,
            _ => CliAction::Run,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_arguments_means_run() {
        assert_eq!(Cli::parse(std::iter::empty()), CliAction::Run);
    }

    #[test]
    fn version_flag_is_recognized() {
        assert_eq!(
            Cli::parse(["--version".to_string()].into_iter()),
            CliAction::ShowVersion
        );
    }

    #[test]
    fn help_flags_are_recognized() {
        assert_eq!(
            Cli::parse(["--help".to_string()].into_iter()),
            CliAction::ShowHelp
        );
        assert_eq!(
            Cli::parse(["-h".to_string()].into_iter()),
            CliAction::ShowHelp
        );
    }

    #[test]
    fn usage_mentions_the_program_and_every_flag() {
        assert!(USAGE.contains("basilk"));
        assert!(USAGE.contains("--version"));
        assert!(USAGE.contains("--help"));
    }

    #[test]
    fn unknown_arguments_are_ignored() {
        assert_eq!(
            Cli::parse(["--nope".to_string()].into_iter()),
            CliAction::Run
        );
        assert_eq!(
            Cli::parse(["basilk".to_string()].into_iter()),
            CliAction::Run
        );
        // Only the first argument counts
        assert_eq!(
            Cli::parse(["basilk".to_string(), "--version".to_string()].into_iter()),
            CliAction::Run
        );
    }
}
