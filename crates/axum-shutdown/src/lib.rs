#![deny(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]

use std::io;

/// Register Ctrl+C and, on Unix, SIGTERM. The future completes on the first signal.
///
/// Call this inside a Tokio runtime before accepting requests. Registration
/// happens immediately, even if the future has not yet been polled. On Unix,
/// dropping it does not restore the process's previous signal handlers.
///
/// # Errors
///
/// Returns an error if Tokio cannot register a signal handler.
///
/// # Panics
///
/// On Unix, panics outside a Tokio runtime with I/O enabled.
pub fn signal() -> io::Result<impl Future<Output = ()> + Send + 'static> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{self, SignalKind};

        let mut interrupt = unix::signal(SignalKind::interrupt())?;
        let mut terminate = unix::signal(SignalKind::terminate())?;
        Ok(async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
        })
    }

    #[cfg(windows)]
    {
        let mut interrupt = tokio::signal::windows::ctrl_c()?;
        Ok(async move {
            interrupt.recv().await;
        })
    }
}
