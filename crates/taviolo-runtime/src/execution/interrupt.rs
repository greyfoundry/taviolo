//! Explicit process-wide signal opt-in; registrations outlive their receivers.
use std::io;
#[cfg(unix)]
pub(super) struct Interrupt(tokio::signal::unix::Signal, tokio::signal::unix::Signal);
#[cfg(windows)]
pub(super) struct Interrupt(
    tokio::signal::windows::CtrlC,
    tokio::signal::windows::CtrlBreak,
);
#[cfg(not(any(unix, windows)))]
pub(super) struct Interrupt;
impl Interrupt {
    pub(super) fn new() -> io::Result<Self> {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            Ok(Self(
                signal(SignalKind::interrupt())?,
                signal(SignalKind::terminate())?,
            ))
        }
        #[cfg(windows)]
        {
            use tokio::signal::windows::{ctrl_break, ctrl_c};
            Ok(Self(ctrl_c()?, ctrl_break()?))
        }
        #[cfg(not(any(unix, windows)))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "process signals unavailable",
            ))
        }
    }
    pub(super) async fn recv(&mut self) {
        #[cfg(any(unix, windows))]
        tokio::select! {_=self.0.recv()=>{},_=self.1.recv()=>{}}
        #[cfg(not(any(unix, windows)))]
        std::future::pending::<()>().await;
    }
}
