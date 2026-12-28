//! Startup configuration errors (L10).

use std::fmt;

/// Collects configuration errors and identifies invalid environment
/// variables before application startup completes (L06, L10).
#[derive(PartialEq, Eq)]
pub(crate) struct ConfigError(pub(super) Vec<String>);

/// Formats configuration errors for `main`, listing each validation
/// error on a separate line.
impl fmt::Debug for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "invalid configuration")?;

        for line in &self.0 {
            writeln!(f, "  - {line}")?;
        }

        Ok(())
    }
}

/// Formats configuration errors as a single line separated by semicolons.
impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid configuration: {}", self.0.join("; "))
    }
}

impl std::error::Error for ConfigError {}
