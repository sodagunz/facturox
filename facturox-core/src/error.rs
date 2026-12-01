//! Outcome types for the application interface. Variants state what is known
//! about persistence, because callers unlock or lock recording based on them.
use crate::domain::CommandError;
use std::fmt;

/// Failure to open, read or maintain local storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageError {
    /// Storage could not be accessed; the same call may succeed later.
    Unavailable(String),
    /// Stored data contradicts itself. Retrying cannot help.
    Corrupt(String),
    /// The database was created by a different schema.
    Incompatible(String),
}
impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(detail) => write!(f, "Local storage is unavailable: {detail}"),
            Self::Corrupt(detail) => write!(f, "Stored data is inconsistent: {detail}"),
            Self::Incompatible(detail) => {
                write!(f, "The database belongs to another app version: {detail}")
            }
        }
    }
}
impl std::error::Error for StorageError {}
impl From<sqlx::Error> for StorageError {
    fn from(error: sqlx::Error) -> Self {
        const CONSTRAINT: i32 = 19;
        const CORRUPT: i32 = 11;
        const NOT_A_DATABASE: i32 = 26;
        let detail = error.to_string();
        match &error {
            sqlx::Error::ColumnDecode { .. }
            | sqlx::Error::Decode(_)
            | sqlx::Error::RowNotFound => Self::Corrupt(detail),
            sqlx::Error::Database(database) => {
                // SQLite keeps the primary result code in the low byte.
                let primary = database
                    .code()
                    .and_then(|code| code.parse::<i32>().ok())
                    .map(|code| code & 0xff);
                match primary {
                    Some(CONSTRAINT | CORRUPT | NOT_A_DATABASE) => Self::Corrupt(detail),
                    _ => Self::Unavailable(detail),
                }
            }
            _ => Self::Unavailable(detail),
        }
    }
}
impl From<sqlx::migrate::MigrateError> for StorageError {
    fn from(error: sqlx::migrate::MigrateError) -> Self {
        use sqlx::migrate::MigrateError;
        match error {
            MigrateError::Execute(error) | MigrateError::ExecuteMigration(error, _) => error.into(),
            other => Self::Incompatible(other.to_string()),
        }
    }
}

/// A definite refusal: the submitted operation is not recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    MissingOperationId,
    /// Another operation already recorded an order with this ID.
    DuplicateOrder,
    /// Another operation already recorded a return with this ID.
    DuplicateReturn,
    /// The return refers to an order that is not recorded.
    UnknownOrder,
    Command(CommandError),
}
impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingOperationId => f.write_str("Missing operation id"),
            Self::DuplicateOrder => f.write_str("An order with this id is already recorded"),
            Self::DuplicateReturn => f.write_str("A return with this id is already recorded"),
            Self::UnknownOrder => f.write_str("The original order is not recorded"),
            Self::Command(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for Rejection {}

/// Why one attempt to execute a request did not return its receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecuteError {
    /// The identity lookup found no earlier commit and the command was refused.
    Rejected(Rejection),
    /// COMMIT was never attempted, so *this attempt* wrote nothing. It says
    /// nothing about an earlier attempt with the same operation ID.
    NotCommitted(StorageError),
    /// COMMIT was attempted and its outcome is unknown. Only an exact retry can
    /// resolve it.
    CommitUnknown(String),
    /// The operation ID is already recorded with different contents. Not a
    /// rejection: something was committed under this identity.
    OperationConflict,
    /// The operation ID is already recorded, but its record cannot be read.
    RecordedUnreadable(StorageError),
}
impl fmt::Display for ExecuteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected(rejection) => rejection.fmt(f),
            Self::NotCommitted(error) => write!(f, "Nothing was saved. {error}"),
            Self::CommitUnknown(detail) => write!(f, "The save could not be confirmed: {detail}"),
            Self::OperationConflict => {
                f.write_str("This operation id is already recorded with different contents")
            }
            Self::RecordedUnreadable(error) => write!(
                f,
                "This operation is already recorded, but its record cannot be read. {error}"
            ),
        }
    }
}
impl std::error::Error for ExecuteError {}

/// Failure to save operator-entered settings, which are safe to save again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    InvalidField {
        field: &'static str,
        max_chars: usize,
    },
    Storage(StorageError),
}
impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidField { field, max_chars } => write!(
                f,
                "{field} must contain at most {max_chars} characters and no control characters."
            ),
            Self::Storage(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for SettingsError {}
impl From<StorageError> for SettingsError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}
impl From<sqlx::Error> for SettingsError {
    fn from(error: sqlx::Error) -> Self {
        Self::Storage(error.into())
    }
}
