//! State-free contract export through the existing native SDK.
use super::Failure;
use std::{ffi::OsString, io::Write};
use taviolo_runtime::execution::native;

pub(super) fn execute(arguments: &[OsString], output: &mut impl Write) -> Result<(), Failure> {
    let [command, option, composition] = arguments else {
        return Err(Failure::Usage);
    };
    if command != "export-browser-schema-v1" || option != "--composition" {
        return Err(Failure::Usage);
    }
    let document = match composition.to_str() {
        Some("session") => native::browser_service_json_v1(false),
        Some("http-queue") => native::browser_service_json_v1(true),
        Some("http-queue-control") => native::browser_control_service_json_v1(),
        Some("http-queue-admission") => native::browser_admission_service_json_v1(),
        _ => return Err(Failure::Usage),
    }
    .map_err(Failure::Content)?;
    output
        .write_all(document.as_bytes())
        .map_err(|_| Failure::Output)?;
    output.flush().map_err(|_| Failure::Output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    enum FailOn {
        Write,
        Flush,
    }
    impl Write for FailOn {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if matches!(self, Self::Write) {
                Err(io::Error::other("owned output failure"))
            } else {
                Ok(bytes.len())
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            if matches!(self, Self::Flush) {
                Err(io::Error::other("owned output failure"))
            } else {
                Ok(())
            }
        }
    }
    fn arguments() -> Vec<OsString> {
        ["export-browser-schema-v1", "--composition", "session"]
            .into_iter()
            .map(OsString::from)
            .collect()
    }
    #[test]
    fn schema_export_write_failure_uses_the_existing_fixed_output_category() {
        let error = execute(&arguments(), &mut FailOn::Write).unwrap_err();
        assert!(matches!(error, Failure::Output));
        assert_eq!(format!("{error}"), "offline command output failed");
    }
    #[test]
    fn schema_export_flush_failure_is_not_reported_as_success() {
        assert!(matches!(
            execute(&arguments(), &mut FailOn::Flush),
            Err(Failure::Output)
        ));
    }
}
