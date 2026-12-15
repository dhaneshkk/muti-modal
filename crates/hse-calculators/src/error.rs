use core::fmt;

/// An input outside the domain of the method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HseError {
    field: String,
    message: String,
}

impl HseError {
    pub(crate) fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }

    /// Name of the offending input (e.g. `"hours_worked"`, `"segments[2].leq"`).
    pub fn field(&self) -> &str {
        &self.field
    }

    /// Human-readable reason.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for HseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.field, self.message)
    }
}

impl std::error::Error for HseError {}
