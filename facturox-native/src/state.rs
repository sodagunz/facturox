use facturox_core::{
    backend::{Backend, CompanyDetails, FiscalBacklog, OrderPage, Request},
    domain::Inventory,
};

use crate::Draft;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Catalog,
    Inventory,
    Settings,
    About,
}
#[derive(Debug, Clone, Copy)]
pub enum Field {
    CatalogSearch,
    InventorySearch,
    Name,
    Barcode,
    Price,
    Opening,
    Delta,
    Reason,
    Business,
    Tax,
    Address,
    Contact,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Invoicing {
    #[default]
    Idle,
    Running,
    /// Run another pass when this one ends.
    RunningThenAgain,
}
#[derive(Default)]
pub struct ReturnDraft {
    pub sequence: i64,
    pub quantities: std::collections::BTreeMap<String, [String; 2]>,
    pub reason: String,
}
#[derive(Default)]
pub struct App {
    pub backend: Option<Backend>,
    pub inventory: Inventory,
    pub history: OrderPage,
    pub backlog: FiscalBacklog,
    pub fake_credit_notes: std::collections::BTreeSet<String>,
    /// Invoicing is separate from `active`, so a slow service never blocks checkout.
    pub invoicing: Invoicing,
    pub invoice_error: String,
    /// The order waiting for confirmation that it should be sent.
    pub confirming: Option<i64>,
    #[cfg(debug_assertions)]
    pub fake_mode: facturox_core::fake_arca::FakeMode,
    /// Kept apart from `error` so paging cannot hide a warning about locked changes.
    pub history_error: String,
    pub draft: Draft,
    pub return_draft: Option<ReturnDraft>,
    pub pending: Option<Request>,
    pub active: Option<u64>,
    pub serial: u64,
    pub stale: bool,
    pub dark: bool,
    pub screen: Screen,
    pub width: f32,
    pub error: String,
    pub name: String,
    pub barcode: String,
    pub price: String,
    pub opening: String,
    pub catalog_search: String,
    pub inventory_search: String,
    pub selected: Option<String>,
    pub delta: String,
    pub reason: String,
    pub company: CompanyDetails,
}
/// Only debug builds have an invoice service: the fake one.
pub const INVOICING_AVAILABLE: bool = cfg!(debug_assertions);

impl App {
    pub const fn editable(&self) -> bool {
        self.backend.is_some() && self.active.is_none() && self.pending.is_none() && !self.stale
    }
    pub fn invoicing_idle(&self) -> bool {
        self.invoicing == Invoicing::Idle
    }
    pub const fn begin(&mut self) -> u64 {
        self.serial = self.serial.wrapping_add(1);
        self.active = Some(self.serial);
        self.serial
    }
}
