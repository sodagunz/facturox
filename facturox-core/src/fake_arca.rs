//! A pretend invoice service for debug builds and tests.
//!
//! Release builds do not compile it. Approvals are files outside the database, like a remote system's
//! records, so they survive restarts and crashes of the app.
use crate::{
    backend::data_directory,
    error::StorageError,
    fiscal::{
        Authorization, AuthorizationSource, AuthorizeOutcome, FiscalRequest, FiscalService,
        LookupOutcome,
    },
};
use std::{io::ErrorKind, path::PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FakeMode {
    #[default]
    Approve,
    Reject,
    /// Nothing can be sent or looked up.
    Offline,
    /// Approves, but the response is lost. A lookup finds the approval.
    LoseResponse,
    /// Times out without approving. A lookup conclusively finds nothing.
    Timeout,
    /// Approves and loses the response. Lookups return different details.
    Mismatch,
}
impl FakeMode {
    pub const ALL: [Self; 6] = [
        Self::Approve,
        Self::Reject,
        Self::Offline,
        Self::LoseResponse,
        Self::Timeout,
        Self::Mismatch,
    ];
}
#[derive(Debug, Clone)]
pub struct FakeArca {
    directory: PathBuf,
    mode: FakeMode,
}
impl FakeArca {
    #[must_use]
    pub const fn new(directory: PathBuf, mode: FakeMode) -> Self {
        Self { directory, mode }
    }
    /// Keep fake records beside the debug database.
    /// # Errors
    /// Returns an error if there is no platform data directory.
    pub fn open_default(mode: FakeMode) -> Result<Self, StorageError> {
        Ok(Self::new(data_directory()?.join("fake-arca"), mode))
    }
    fn path(&self, request: &FiscalRequest) -> PathBuf {
        let order: String = request
            .order_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.directory.join(format!("{order}-{}", request.attempt))
    }
    fn contents(request: &FiscalRequest) -> String {
        format!("{}\n{}", request.order_id, request.total)
    }
    fn authorization(request: &FiscalRequest) -> Authorization {
        Authorization {
            code: format!("FAKE-{}", request.attempt),
            source: AuthorizationSource::Fake,
        }
    }
}
impl FiscalService for FakeArca {
    async fn authorize(&self, request: &FiscalRequest) -> AuthorizeOutcome {
        match self.mode {
            FakeMode::Reject => return AuthorizeOutcome::Rejected("FAKE rejection".into()),
            FakeMode::Offline => return AuthorizeOutcome::NotSent("FAKE ARCA is offline".into()),
            FakeMode::Timeout => return AuthorizeOutcome::Unknown("FAKE timeout".into()),
            FakeMode::Approve | FakeMode::LoseResponse | FakeMode::Mismatch => {}
        }
        let written = async {
            tokio::fs::create_dir_all(&self.directory).await?;
            tokio::fs::write(self.path(request), Self::contents(request)).await
        };
        match written.await {
            Err(error) => AuthorizeOutcome::Unknown(format!("FAKE ARCA failed: {error}")),
            Ok(()) if self.mode == FakeMode::Approve => {
                AuthorizeOutcome::Authorized(Self::authorization(request))
            }
            Ok(()) => AuthorizeOutcome::Unknown("FAKE response was lost".into()),
        }
    }
    async fn look_up(&self, request: &FiscalRequest) -> LookupOutcome {
        match self.mode {
            FakeMode::Offline => return LookupOutcome::Unavailable("FAKE ARCA is offline".into()),
            FakeMode::Mismatch => {
                return LookupOutcome::Mismatch("FAKE lookup returned different details".into());
            }
            _ => {}
        }
        match tokio::fs::read_to_string(self.path(request)).await {
            Ok(found) if found == Self::contents(request) => {
                LookupOutcome::Found(Self::authorization(request))
            }
            Ok(_) => LookupOutcome::Mismatch("FAKE record has different details".into()),
            Err(error) if error.kind() == ErrorKind::NotFound => LookupOutcome::NotFound,
            Err(error) => LookupOutcome::Unavailable(format!("FAKE ARCA failed: {error}")),
        }
    }
}
