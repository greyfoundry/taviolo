//! Explicit offline operator commands; no listener or long-lived state store.

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use taviolo_runtime::configuration::{BootstrapConfig, ConfigLoadError};
use taviolo_runtime::persistence::{DatabaseError, prepare_database};

const USAGE: &str = "usage:
  taviolo --help
  taviolo check-config --config <path>
  taviolo prepare-state --config <path>
";

enum Failure {
    Usage,
    Configuration(ConfigLoadError),
    Database(DatabaseError),
    Output,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => f.write_str(USAGE),
            Self::Configuration(error) => write!(f, "{error}"),
            Self::Database(error) => write!(f, "{error}"),
            Self::Output => f.write_str("offline command output failed"),
        }
    }
}

fn execute(arguments: &[OsString], output: &mut impl Write) -> Result<(), Failure> {
    if arguments.len() == 1 && arguments[0] == "--help" {
        return output
            .write_all(USAGE.as_bytes())
            .map_err(|_| Failure::Output);
    }
    let [command, option, source] = arguments else {
        return Err(Failure::Usage);
    };
    if option != "--config" || (command != "check-config" && command != "prepare-state") {
        return Err(Failure::Usage);
    }
    let config = BootstrapConfig::from_file(Path::new(source)).map_err(Failure::Configuration)?;
    if command == "check-config" {
        writeln!(output, "bootstrap configuration is valid").map_err(|_| Failure::Output)
    } else {
        let report = prepare_database(config.state_root()).map_err(Failure::Database)?;
        writeln!(
            output,
            "database prepared: schema {}, SQLite {}",
            report.schema_version, report.sqlite_version
        )
        .map_err(|_| Failure::Output)
    }
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    match execute(&arguments, &mut io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            ExitCode::from(if matches!(error, Failure::Usage) {
                2
            } else {
                1
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::io::{self, Write};

    struct RejectOutput;

    impl Write for RejectOutput {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "sensitive-output-detail",
            ))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn output_failure_has_fixed_message_instead_of_panicking() {
        let error = execute(&[OsString::from("--help")], &mut RejectOutput).unwrap_err();
        assert!(matches!(error, Failure::Output));
        assert_eq!(error.to_string(), "offline command output failed");
    }
}
