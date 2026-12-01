use crate::{
    Draft,
    messages::{BackendHandle, InvoicePass, Loaded, Message, ReadState},
    state::{App, Field, INVOICING_AVAILABLE, Invoicing, ReturnDraft, Screen},
};
use facturox_core::{
    backend::{Backend, Receipt, RecordedOrder, Request},
    domain::{Command, Event, Product, ReturnLine},
    error::{ExecuteError, StorageError},
    fiscal::FiscalStatus,
};
use iced::{Task, widget};

pub fn return_quantity(value: &str) -> Result<i64, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(0);
    }
    value
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= 0)
        .ok_or("Enter nonnegative whole-unit quantities")
}

pub fn exceeds_returnable(resaleable: i64, damaged: i64, remaining: i64) -> bool {
    resaleable
        .checked_add(damaged)
        .is_none_or(|total| total > remaining)
}

pub fn pesos(value: &str) -> Result<i64, String> {
    let normalized = value.trim().replace(',', ".");
    let (whole, fraction) = normalized.split_once('.').unwrap_or((&normalized, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 2
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("Enter a nonnegative peso amount, e.g. 1250.50".into());
    }
    let cents = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<i64>().map_err(|e| e.to_string())? * 10,
        _ => fraction.parse::<i64>().map_err(|e| e.to_string())?,
    };
    whole
        .parse::<i64>()
        .ok()
        .and_then(|n| n.checked_mul(100))
        .and_then(|n| n.checked_add(cents))
        .ok_or_else(|| "Price overflow".into())
}
pub fn total(draft: &Draft) -> Result<i64, String> {
    draft.lines.iter().try_fold(0_i64, |sum, line| {
        line.unit_price
            .checked_mul(line.quantity)
            .and_then(|n| sum.checked_add(n))
            .ok_or_else(|| "Draft total overflow".into())
    })
}
// Retry once with the identical request, including its operation ID. A retry
// that never reached COMMIT cannot settle an earlier unknown COMMIT.
pub async fn execute_with_recovery<F, Fut>(
    request: Request,
    mut execute: F,
) -> Result<Receipt, ExecuteError>
where
    F: FnMut(Request) -> Fut,
    Fut: std::future::Future<Output = Result<Receipt, ExecuteError>>,
{
    match execute(request.clone()).await {
        Err(ExecuteError::CommitUnknown(first)) => match execute(request).await {
            Err(ExecuteError::NotCommitted(retry)) => Err(ExecuteError::CommitUnknown(format!(
                "{first}; checking again also failed: {retry}"
            ))),
            result => result,
        },
        Err(ExecuteError::NotCommitted(StorageError::Unavailable(_))) => execute(request).await,
        result => result,
    }
}

async fn read_state(backend: &Backend) -> Result<ReadState, StorageError> {
    Ok((
        backend.snapshot().await?,
        backend.order_history(None).await?,
        backend.fiscal_backlog().await?,
    ))
}

fn optional(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let mut app = Self::default();
        let task = app.update(Message::Open);
        (app, task)
    }
    fn return_command(&self) -> Result<Command, &'static str> {
        let draft = self
            .return_draft
            .as_ref()
            .ok_or("Select an order to return")?;
        let order = self
            .history
            .orders
            .iter()
            .find(|order| order.sequence == draft.sequence)
            .ok_or("The original order is no longer visible")?;

        let mut lines = Vec::new();
        for (product_id, [resaleable, damaged]) in &draft.quantities {
            let resaleable = return_quantity(resaleable)?;
            let damaged = return_quantity(damaged)?;
            if exceeds_returnable(resaleable, damaged, order.returnable(product_id)) {
                return Err("Return quantities exceed the units remaining on the order");
            }
            if resaleable != 0 || damaged != 0 {
                lines.push(ReturnLine {
                    product_id: product_id.clone(),
                    resaleable,
                    damaged,
                });
            }
        }
        if lines.is_empty() || draft.reason.trim().is_empty() {
            return Err("Enter a return quantity and a reason");
        }
        Ok(Command::RecordReturn {
            id: uuid::Uuid::new_v4().to_string(),
            order_id: order.order.id.clone(),
            lines,
            reason: draft.reason.trim().into(),
        })
    }
    fn submit(&mut self, command: Command) -> Task<Message> {
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        let request = Request {
            operation_id: uuid::Uuid::new_v4().to_string(),
            command,
        };
        self.pending = Some(request.clone());
        self.error.clear();
        let token = self.begin();
        let id = request.operation_id.clone();
        Task::perform(
            execute_with_recovery(request, move |request| {
                let backend = backend.clone();
                async move { backend.execute(request).await }
            }),
            move |result| Message::Completed(token, id, result),
        )
    }
    fn synchronize(&mut self) -> Task<Message> {
        self.stale = true;
        self.error = "Operation recorded, but local data could not be updated. Changes are locked until data is synchronized.".into();
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        let token = self.begin();
        Task::perform(async move { read_state(&backend).await }, move |result| {
            Message::Synchronized(token, result)
        })
    }
    /// Run one invoicing pass, or send one order an operator confirmed. Then
    /// read the statuses and counts back from storage rather than guessing them.
    fn invoice(&mut self, send: Option<i64>) -> Task<Message> {
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        if !self.invoicing_idle() {
            self.invoicing = Invoicing::RunningThenAgain;
            return Task::none();
        }
        self.invoicing = Invoicing::Running;
        let oldest = self.history.orders.last().map_or(i64::MAX, |o| o.sequence);
        #[cfg(debug_assertions)]
        let mode = self.fake_mode;
        Task::perform(
            async move {
                #[cfg(debug_assertions)]
                let outcome = match facturox_core::fake_arca::FakeArca::open_default(mode) {
                    Ok(arca) => match send {
                        Some(order) => backend.send_invoice(&arca, order).await,
                        None => backend.process_invoices(&arca).await,
                    },
                    Err(error) => Err(error),
                };
                #[cfg(not(debug_assertions))]
                let outcome = {
                    let _ = send;
                    Ok(())
                };
                let read = async {
                    Ok((
                        backend.fiscal_statuses(oldest).await?,
                        backend.fiscal_backlog().await?,
                    ))
                };
                InvoicePass {
                    outcome,
                    fake_credit_notes: backend.fake_credit_notes().await,
                    read: read.await,
                }
            },
            Message::InvoicesChecked,
        )
    }
    fn committed(&mut self, receipt: &Receipt, request: &Request) -> bool {
        // A successful backend result is definitive even if this read model is stale.
        match request.command {
            Command::CommitOrder { .. } => self.draft = Draft::default(),
            Command::CreateProduct { .. } => {
                self.name.clear();
                self.barcode.clear();
                self.price.clear();
                self.opening.clear();
            }
            Command::AdjustProductQuantity { .. } => {
                self.delta.clear();
                self.reason.clear();
            }
            Command::RecordReturn { .. } => self.return_draft = None,
        }
        if receipt.events.is_empty() || matches!(request.command, Command::RecordReturn { .. }) {
            return false;
        }
        let mut next = self.inventory.clone();
        let mut orders = Vec::new();
        for envelope in &receipt.events {
            if envelope.operation_id != request.operation_id
                || envelope.occurred_at < 0
                || next.sequence().checked_add(1) != Some(envelope.sequence)
                || next.apply(&envelope.event).is_err()
            {
                return false;
            }
            if let Event::OrderCommitted(order) = &envelope.event {
                orders.push(RecordedOrder {
                    sequence: envelope.sequence,
                    order: order.clone(),
                    status: FiscalStatus::Pending { reason: None },
                    returns: Vec::new(),
                });
            }
        }
        if next.sequence() != receipt.sequence {
            return false;
        }
        self.inventory = next;
        for order in orders {
            self.history.orders.insert(0, order);
        }
        true
    }
    #[expect(
        clippy::too_many_lines,
        reason = "Explicit Elm transitions keep asynchronous operation guards visible."
    )]
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(screen) => self.screen = screen,
            Message::Resize(width) => self.width = width,
            Message::Focus(backwards) => {
                return if backwards {
                    widget::operation::focus_previous()
                } else {
                    widget::operation::focus_next()
                };
            }
            Message::Open if self.backend.is_none() && self.active.is_none() => {
                let token = self.begin();
                return Task::perform(
                    async {
                        let backend = Backend::open_default().await?;
                        let read = read_state(&backend).await?;
                        let company = backend.load_company_details().await?;
                        let dark = backend.dark_theme().await?;
                        Ok(Loaded {
                            backend: BackendHandle(backend),
                            read,
                            company,
                            dark,
                        })
                    },
                    move |result| Message::Loaded(token, result),
                );
            }
            Message::Loaded(token, result) if self.active == Some(token) => {
                self.active = None;
                match result {
                    Ok(loaded) => {
                        let backend = loaded.backend.0;
                        if backend.rebuilt_on_open() {
                            self.error = "The order history or pending invoice list was damaged and has been rebuilt from recorded events. No recorded sale was changed. Please report this.".into();
                        } else {
                            self.error.clear();
                        }
                        self.backend = Some(backend);
                        (self.inventory, self.history, self.backlog) = loaded.read;
                        self.company = loaded.company;
                        self.dark = loaded.dark;
                        return self.invoice(None);
                    }
                    Err(error) => self.error = error.to_string(),
                }
            }
            Message::Completed(token, id, result)
                if self.active == Some(token)
                    && self.pending.as_ref().is_some_and(|p| p.operation_id == id) =>
            {
                self.active = None;
                match result {
                    Ok(receipt) => {
                        if let Some(request) = self.pending.take() {
                            if !self.committed(&receipt, &request) {
                                return self.synchronize();
                            }
                            self.error.clear();
                            if matches!(request.command, Command::CommitOrder { .. }) {
                                return self.invoice(None);
                            }
                        }
                    }
                    // Nothing is recorded: keep the draft or form and unlock.
                    Err(error @ (ExecuteError::Rejected(_) | ExecuteError::NotCommitted(_))) => {
                        self.pending = None;
                        self.error = error.to_string();
                    }
                    Err(
                        error @ (ExecuteError::CommitUnknown(_)
                        | ExecuteError::OperationConflict
                        | ExecuteError::RecordedUnreadable(_)),
                    ) => {
                        self.error = format!(
                            "{error}. Changes are locked. Inspect recorded history before restarting or submitting this transaction again; it may already be recorded."
                        );
                    }
                }
            }
            Message::Synchronized(token, result)
                if self.active == Some(token) && self.stale && self.pending.is_none() =>
            {
                self.active = None;
                match result {
                    Ok(read) => {
                        (self.inventory, self.history, self.backlog) = read;
                        self.history_error.clear();
                        self.stale = false;
                        self.error.clear();
                        return self.invoice(None);
                    }
                    Err(error) => {
                        self.error = format!(
                            "Operation recorded, but local data synchronization failed: {error}. Changes remain locked to prevent duplicate recording."
                        );
                    }
                }
            }
            // Available while changes are locked: that is when history must be inspected.
            Message::LoadOlder if self.active.is_none() => {
                if let (Some(backend), Some(before)) =
                    (self.backend.clone(), self.history.older_before)
                {
                    let token = self.begin();
                    return Task::perform(
                        async move { backend.order_history(Some(before)).await },
                        move |result| Message::OlderLoaded(token, result),
                    );
                }
            }
            Message::OlderLoaded(token, result) if self.active == Some(token) => {
                self.active = None;
                match result {
                    Ok(page) => {
                        self.history.orders.extend(page.orders);
                        self.history.older_before = page.older_before;
                        // A running pass does not cover the orders just loaded.
                        if !self.invoicing_idle() {
                            self.invoicing = Invoicing::RunningThenAgain;
                        }
                        self.history_error.clear();
                    }
                    Err(error) => {
                        self.history_error = format!("Older orders could not be loaded. {error}");
                    }
                }
            }
            #[cfg(debug_assertions)]
            Message::CheckInvoices => return self.invoice(None),
            Message::AskInvoice(order) if self.invoicing_idle() => self.confirming = Some(order),
            Message::CancelInvoice => self.confirming = None,
            Message::SendInvoice(order)
                if INVOICING_AVAILABLE
                    && self.invoicing_idle()
                    && self.confirming == Some(order) =>
            {
                self.confirming = None;
                return self.invoice(Some(order));
            }
            Message::InvoicesChecked(pass) if !self.invoicing_idle() => {
                let again = self.invoicing == Invoicing::RunningThenAgain;
                self.invoicing = Invoicing::Idle;
                self.invoice_error.clear();
                if let Ok(notes) = pass.fake_credit_notes {
                    self.fake_credit_notes = notes;
                }
                match pass.read {
                    Ok((statuses, backlog)) => {
                        for (sequence, status) in statuses {
                            if let Some(recorded) = self
                                .history
                                .orders
                                .iter_mut()
                                .find(|recorded| recorded.sequence == sequence)
                            {
                                recorded.status = status;
                            }
                        }
                        self.backlog = backlog;
                    }
                    Err(error) => {
                        self.invoice_error = format!("Invoice status may be out of date. {error}");
                    }
                }
                if let Err(error) = pass.outcome {
                    self.invoice_error = format!("Invoicing stopped. {error}");
                }
                if again {
                    return self.invoice(None);
                }
            }
            #[cfg(debug_assertions)]
            Message::SelectFake(mode) => self.fake_mode = mode,
            Message::CompanySaved(token, result) if self.active == Some(token) => {
                self.active = None;
                match result {
                    Ok(details) => {
                        self.company = details;
                        self.error.clear();
                    }
                    Err(error) => {
                        self.error = format!("Company details not confirmed saved: {error}");
                    }
                }
            }
            Message::ThemeSaved(token, result) if self.active == Some(token) => {
                self.active = None;
                match result {
                    Ok(dark) => self.dark = dark,
                    Err(error) => self.error = error.to_string(),
                }
            }
            local
                if self.active.is_none()
                    && self.pending.is_none()
                    && !self.stale
                    && matches!(
                        local,
                        Message::Edit(..)
                            | Message::Select(_)
                            | Message::Add(_)
                            | Message::Minus(_)
                            | Message::SelectPayment(_)
                            | Message::Discard
                    ) =>
            {
                match local {
                    Message::Edit(field, value) => {
                        *match field {
                            Field::CatalogSearch => &mut self.catalog_search,
                            Field::InventorySearch => &mut self.inventory_search,
                            Field::Name => &mut self.name,
                            Field::Barcode => &mut self.barcode,
                            Field::Price => &mut self.price,
                            Field::Opening => &mut self.opening,
                            Field::Delta => &mut self.delta,
                            Field::Reason => &mut self.reason,
                            Field::Business => &mut self.company.business_name,
                            Field::Tax => &mut self.company.tax_identifier,
                            Field::Address => &mut self.company.address,
                            Field::Contact => &mut self.company.contact,
                        } = value;
                    }
                    Message::Select(id) => {
                        if self.selected.as_ref() != Some(&id) {
                            self.delta.clear();
                            self.reason.clear();
                        }
                        self.selected = Some(id);
                    }
                    Message::Add(id) => {
                        if let Some(product) = self.inventory.product(&id) {
                            let mut next = self.draft.clone();
                            match next.add(product).and_then(|()| total(&next).map(|_| ())) {
                                Ok(()) => self.draft = next,
                                Err(error) => self.error = error,
                            }
                        }
                    }
                    Message::Minus(id) => {
                        if let Some(line) = self.draft.lines.iter_mut().find(|l| l.product_id == id)
                        {
                            line.quantity = line.quantity.saturating_sub(1);
                        }
                        self.draft.lines.retain(|l| l.quantity > 0);
                        if self.draft.lines.is_empty() {
                            self.draft = Draft::default();
                        }
                    }
                    // The shortcut works on every screen, so ignore it where the
                    // choice is not visible.
                    Message::SelectPayment(method)
                        if self.screen == Screen::Catalog && !self.draft.lines.is_empty() =>
                    {
                        self.draft.payment_method = Some(method);
                    }
                    Message::Discard => self.draft = Draft::default(),
                    _ => {}
                }
            }
            other if self.editable() => match other {
                Message::BeginReturn(sequence) => {
                    self.return_draft = Some(ReturnDraft {
                        sequence,
                        ..ReturnDraft::default()
                    });
                }
                Message::CancelReturn => self.return_draft = None,
                Message::ReturnQuantity(id, damaged, mut value) => {
                    value.retain(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ' ' | '\''));
                    if let Some(draft) = &mut self.return_draft {
                        let [resaleable, non_resaleable] = draft.quantities.entry(id).or_default();
                        *(if damaged { non_resaleable } else { resaleable }) = value;
                    }
                }
                Message::ReturnReason(reason) => {
                    if let Some(draft) = &mut self.return_draft {
                        draft.reason = reason;
                    }
                }
                Message::SubmitReturn => match self.return_command() {
                    Ok(command) => return self.submit(command),
                    Err(error) => self.error = error.into(),
                },
                Message::Checkout if !self.draft.lines.is_empty() => {
                    if let Some(payment_method) = self.draft.payment_method {
                        return self.submit(Command::CommitOrder {
                            id: uuid::Uuid::new_v4().to_string(),
                            lines: self.draft.lines.clone(),
                            payment_method,
                        });
                    }
                }
                Message::Create => {
                    match (pesos(&self.price), self.opening.trim().parse::<i64>().or_else(|e| if self.opening.trim().is_empty() { Ok(0) } else { Err(e) })) {
                        (Ok(price), Ok(opening_quantity)) if opening_quantity >= 0 => return self.submit(Command::CreateProduct { product: Product { id: uuid::Uuid::new_v4().to_string(), name: self.name.trim().into(), barcode: optional(&self.barcode), price }, opening_quantity }),
                        _ => self.error = "Enter a decimal peso price and nonnegative whole-unit opening quantity.".into(),
                    }
                }
                Message::Adjust => {
                    match (self.selected.clone(), self.delta.trim().parse::<i64>()) {
                        (Some(product_id), Ok(delta)) if delta != 0 => {
                            return self.submit(Command::AdjustProductQuantity {
                                product_id,
                                delta,
                                reason: optional(&self.reason),
                            });
                        }
                        _ => {
                            self.error =
                                "Select a product and enter a nonzero signed whole-unit adjustment."
                                    .into();
                        }
                    }
                }
                Message::SaveCompany => {
                    if let Some(backend) = self.backend.clone() {
                        let details = self.company.clone();
                        let token = self.begin();
                        return Task::perform(
                            async move { backend.save_company_details(&details).await },
                            move |result| Message::CompanySaved(token, result),
                        );
                    }
                }
                Message::Toggle => {
                    if let Some(backend) = self.backend.clone() {
                        let dark = !self.dark;
                        let token = self.begin();
                        return Task::perform(
                            async move { backend.set_dark_theme(dark).await.map(|()| dark) },
                            move |result| Message::ThemeSaved(token, result),
                        );
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Task::none()
    }
}
