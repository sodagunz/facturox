use crate::state::{Field, Screen};
use facturox_core::{
    backend::{Backend, CompanyDetails, FiscalBacklog, OrderPage, Receipt},
    domain::{Inventory, PaymentMethod},
    error::{ExecuteError, SettingsError, StorageError},
    fiscal::FiscalStatus,
};
#[derive(Clone)]
pub struct BackendHandle(pub Backend);
impl std::fmt::Debug for BackendHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Backend")
    }
}
/// Local read state, reloaded together after missing committed events.
pub type ReadState = (Inventory, OrderPage, FiscalBacklog);
#[derive(Debug, Clone)]
pub struct Loaded {
    pub backend: BackendHandle,
    pub read: ReadState,
    pub company: CompanyDetails,
    pub dark: bool,
}
/// Result of one invoicing pass. The state is read even if the pass failed.
#[derive(Debug, Clone)]
pub struct InvoicePass {
    pub outcome: Result<(), StorageError>,
    pub fake_credit_notes: Result<std::collections::BTreeSet<String>, StorageError>,
    pub read: Result<(Vec<(i64, FiscalStatus)>, FiscalBacklog), StorageError>,
}
#[derive(Debug, Clone)]
pub enum Message {
    Open,
    Loaded(u64, Result<Loaded, StorageError>),
    Completed(u64, String, Result<Receipt, ExecuteError>),
    Synchronized(u64, Result<ReadState, StorageError>),
    LoadOlder,
    OlderLoaded(u64, Result<OrderPage, StorageError>),
    #[cfg(debug_assertions)]
    CheckInvoices,
    /// Ask before starting a request for the order at this position.
    AskInvoice(i64),
    CancelInvoice,
    SendInvoice(i64),
    InvoicesChecked(InvoicePass),
    #[cfg(debug_assertions)]
    SelectFake(facturox_core::fake_arca::FakeMode),
    CompanySaved(u64, Result<CompanyDetails, SettingsError>),
    ThemeSaved(u64, Result<bool, StorageError>),
    Edit(Field, String),
    Navigate(Screen),
    Select(String),
    Add(String),
    Minus(String),
    SelectPayment(PaymentMethod),
    Discard,
    Checkout,
    BeginReturn(i64),
    CancelReturn,
    ReturnQuantity(String, bool, String),
    ReturnReason(String),
    SubmitReturn,
    Create,
    Adjust,
    SaveCompany,
    Toggle,

    Focus(bool),
    Resize(f32),
}
