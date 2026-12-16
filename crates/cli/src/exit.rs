//! How a run ends: its exit code, and the error that means the command was called wrong.

use std::fmt;
use std::process::ExitCode;

/// How a run ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// The command did what it was asked.
    Success,
    /// The tool or the platform refused or failed.
    Failed,
    /// The command was called wrong.
    Usage,
    /// `remix apply` cannot ask, so it needs a plan ID.
    Unplanned,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        match exit {
            Exit::Success => ExitCode::SUCCESS,
            Exit::Failed => ExitCode::from(1),
            Exit::Usage => ExitCode::from(2),
            Exit::Unplanned => ExitCode::from(3),
        }
    }
}

/// A command called wrong, such as an unreadable settings file. It exits with code 2.
#[derive(Debug)]
pub struct Usage(pub String);

impl fmt::Display for Usage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Usage {}

/// The exit for an error that stopped a command.
pub fn classify(error: &anyhow::Error) -> Exit {
    if error.downcast_ref::<Usage>().is_some() {
        Exit::Usage
    } else {
        Exit::Failed
    }
}

/// A usage error with this message.
pub fn reject(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Usage(message.into()))
}
