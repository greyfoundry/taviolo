//! Foreground host with an explicit private recipe and flushed bound readiness.
use super::Failure;
use std::{
    ffi::OsString,
    io::{Read, Write},
    path::Path,
};
use taviolo_runtime::{
    configuration::BootstrapConfig,
    execution::native::{self, BrowserOperatorError},
};

pub(super) fn execute(
    arguments: &[OsString],
    output: &mut impl Write,
    input: impl Read,
    input_terminal: bool,
) -> Result<(), Failure> {
    let [command, flag, path] = arguments else {
        return Err(Failure::Usage);
    };
    if command != "serve-browser" || flag != "--config" {
        return Err(Failure::Usage);
    }
    if input_terminal {
        return Err(Failure::BrowserOperator(
            BrowserOperatorError::InputTerminal,
        ));
    }
    let config = BootstrapConfig::from_file(Path::new(path)).map_err(Failure::Configuration)?;
    native::serve_browser(&config, input, |address| {
        writeln!(output, "browser service ready: {address}").map_err(|_| ())?;
        output.flush().map_err(|_| ())
    })
    .map_err(Failure::BrowserOperator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io, num::NonZeroU16};
    use taviolo_runtime::{
        execution::native::BrowserHostError,
        persistence::{
            local_authority::{ProvisioningKey, provision_local_scope},
            store::StoreOwner,
        },
    };

    struct NoRead;
    impl Read for NoRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("grammar and terminal refusal must not read private input")
        }
    }
    #[test]
    fn host_grammar_and_terminal_refusal_precede_config_or_private_input() {
        let arguments: Vec<OsString> = ["serve-browser", "--config", "missing-owned-config"]
            .into_iter()
            .map(OsString::from)
            .collect();
        assert!(matches!(
            execute(&arguments[..1], &mut Vec::new(), NoRead, false),
            Err(Failure::Usage)
        ));
        assert!(matches!(
            execute(&arguments, &mut Vec::new(), NoRead, true),
            Err(Failure::BrowserOperator(
                BrowserOperatorError::InputTerminal
            ))
        ));
    }

    enum FailOn {
        Write,
        Flush,
    }
    impl Write for FailOn {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if matches!(self, Self::Write) {
                Err(io::Error::other("owned readiness failure"))
            } else {
                Ok(bytes.len())
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            if matches!(self, Self::Flush) {
                Err(io::Error::other("owned readiness failure"))
            } else {
                Ok(())
            }
        }
    }
    fn rejects_readiness(mut output: FailOn) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("state");
        std::fs::create_dir(&root).unwrap();
        provision_local_scope(&root, &ProvisioningKey::parse("owned-cli-ready").unwrap()).unwrap();
        let bootstrap = directory.path().join("bootstrap.json");
        std::fs::write(
            &bootstrap,
            serde_json::to_vec(&serde_json::json!({
                "schema_version":1, "state_root":root, "max_parallelism":2,
            }))
            .unwrap(),
        )
        .unwrap();
        let generated = rcgen::generate_simple_self_signed(vec!["taviolo.test".into()]).unwrap();
        let cert = directory.path().join("certificate.pem");
        let key = directory.path().join("key.pem");
        std::fs::write(&cert, generated.cert.pem()).unwrap();
        std::fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
        let recipe = serde_json::to_vec(&serde_json::json!({
            "schema_version":1, "address":"127.0.0.1:0", "canonical_origin":"https://taviolo.test",
            "certificate_chain":cert, "private_key":key,
            "password_workers":1, "session_lifetime_seconds":3600,
            "requests_per_minute":60, "max_in_flight":8, "max_connections":8,
            "composition":{"kind":"session"},
        }))
        .unwrap();
        let arguments = [
            OsString::from("serve-browser"),
            OsString::from("--config"),
            bootstrap.into_os_string(),
        ];
        assert!(matches!(
            execute(&arguments, &mut output, recipe.as_slice(), false),
            Err(Failure::BrowserOperator(BrowserOperatorError::Host(
                BrowserHostError::Ready
            )))
        ));
        let owner = StoreOwner::open(&root, NonZeroU16::MIN).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(owner.shutdown())
            .unwrap();
    }
    #[test]
    fn rejected_host_readiness_write_returns_failure_and_closes_state() {
        rejects_readiness(FailOn::Write);
    }
    #[test]
    fn rejected_host_readiness_flush_returns_failure_and_closes_state() {
        rejects_readiness(FailOn::Flush);
    }
}
