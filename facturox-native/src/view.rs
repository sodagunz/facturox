mod alert;
mod button;
mod card;
mod format;
mod input;
mod page;
pub mod palette;
mod product_matches;
mod typography;

use self::{
    alert::alert,
    button::{Variant, action, control, selected},
    card::{card, inset},
    format::{checkout_text, invoice_status, local_time, money, order_summary, payment_label},
    input::input,
    page::page,
    product_matches::product_matches,
    typography::{heading, muted},
};
use crate::{
    PAYMENT_METHODS,
    messages::Message,
    payment_key, product_search,
    state::{App, Field, INVOICING_AVAILABLE, Screen},
    update::{exceeds_returnable, return_quantity, total},
};
use facturox_core::{backend::RecordedOrder, domain::PaymentMethod};
use iced::{
    Element, Length,
    widget::{Column, column, row, scrollable, text},
};

impl App {
    pub fn view(&self) -> Element<'_, Message> {
        let enabled = self.editable();
        let nav = column![
            row![heading("Facturox"), muted("LOCAL WORKSPACE")]
                .spacing(16)
                .wrap(),
            row![
                selected(
                    "Catalog",
                    Message::Navigate(Screen::Catalog),
                    true,
                    self.screen == Screen::Catalog
                ),
                selected(
                    "Manage inventory",
                    Message::Navigate(Screen::Inventory),
                    true,
                    self.screen == Screen::Inventory
                ),
                selected(
                    "Settings",
                    Message::Navigate(Screen::Settings),
                    true,
                    self.screen == Screen::Settings
                ),
                selected(
                    "About",
                    Message::Navigate(Screen::About),
                    true,
                    self.screen == Screen::About
                )
            ]
            .spacing(6)
            .wrap()
        ]
        .spacing(18);
        let mut body = column![card(nav)].spacing(20);

        if self.active.is_some() {
            body = body.push(muted("Working…"));
        }
        if !self.error.is_empty() {
            body = body.push(alert(
                column![heading("Operation needs attention"), text(&self.error)].spacing(8),
            ));
        }

        let content = match self.screen {
            Screen::Catalog => self.catalog(),
            Screen::Inventory => self.manage(),
            Screen::Settings => card(column![heading("Company details"), muted("Operator-entered details; not fiscal registration verification."), input("Business name", &self.company.business_name, Field::Business, enabled), input("Tax identifier", &self.company.tax_identifier, Field::Tax, enabled), input("Address", &self.company.address, Field::Address, enabled), input("Contact", &self.company.contact, Field::Contact, enabled), action("Save company details", Message::SaveCompany, enabled), heading("Appearance"), action(if self.dark { "Use light theme" } else { "Use dark theme" }, Message::Toggle, enabled)].spacing(14)),
            Screen::About => card(column![heading("About Facturox"), muted("Catalog, inventory, sales and invoice status."), muted("Recording a sale does not authorize an invoice. Real ARCA invoicing and printing are not implemented. Debug builds use a FAKE ARCA for testing.")].spacing(14)),
        };
        body = body.push(content);
        page(scrollable(body.padding(24)))
    }
    fn product_picker(&self) -> Element<'_, Message> {
        let enabled = self.editable();
        let matches = product_search::filter(self.inventory.products(), &self.catalog_search);
        let products = column![
            heading("Available products"),
            input(
                "Search by product name or barcode",
                &self.catalog_search,
                Field::CatalogSearch,
                enabled
            ),
            muted(format!(
                "{} of {} products",
                matches.len(),
                self.inventory.products().len()
            )),
        ]
        .spacing(12);
        let mut listing = column![].spacing(12);
        if matches.is_empty() {
            listing = listing.push(muted(if self.inventory.products().len() == 0 {
                "Create your first product in Manage inventory."
            } else {
                "No matching products. Try a different name or barcode."
            }));
        }
        for product in matches {
            let quantity = self.inventory.quantity(&product.id).unwrap_or(0);
            listing = listing.push(inset(
                row![
                    column![
                        text(&product.name).size(18),
                        muted(format!("{} · {quantity} available", money(product.price)))
                    ]
                    .width(Length::Fill),
                    action(
                        "Add +",
                        Message::Add(product.id.clone()),
                        enabled && quantity > 0
                    )
                ]
                .spacing(12)
                .wrap(),
            ));
        }
        products.push(scrollable(listing).height(420)).into()
    }

    fn catalog(&self) -> Element<'_, Message> {
        let enabled = self.editable();
        let products = self.product_picker();
        let (checkout_label, checkout_note) =
            checkout_text(self.draft.payment_method, INVOICING_AVAILABLE);
        let mut draft = column![
            heading("Current draft"),
            muted("Review quantities before recording the sale.")
        ]
        .spacing(12);
        if self.draft.lines.is_empty() {
            draft = draft.push(muted("Your draft is empty. Add a product to get started."));
        }
        for line in &self.draft.lines {
            draft = draft.push(inset(
                column![
                    text(format!(
                        "{} · {} × {}",
                        line.name,
                        line.quantity,
                        money(line.unit_price)
                    )),
                    row![
                        control(
                            "−",
                            Message::Minus(line.product_id.clone()),
                            enabled,
                            Variant::Secondary
                        ),
                        control(
                            "+",
                            Message::Add(line.product_id.clone()),
                            enabled,
                            Variant::Secondary
                        )
                    ]
                    .spacing(8)
                ]
                .spacing(6),
            ));
        }
        draft = draft
            .push(
                text(format!(
                    "Total {}",
                    total(&self.draft).map_or_else(|e| e, money)
                ))
                .size(22),
            )
            .push(self.payment_picker())
            .push(
                row![
                    control(
                        "Discard",
                        Message::Discard,
                        enabled && !self.draft.lines.is_empty(),
                        Variant::Destructive
                    ),
                    action(
                        checkout_label,
                        Message::Checkout,
                        enabled
                            && !self.draft.lines.is_empty()
                            && self.draft.payment_method.is_some()
                    )
                ]
                .spacing(8)
                .wrap(),
            )
            .push(muted(checkout_note));
        let panes: Element<'_, Message> = if self.width > 850.0 {
            row![card(products), card(draft)].spacing(18).into()
        } else {
            column![card(products), card(draft)].spacing(18).into()
        };
        column![panes, self.fiscal_backlog(), self.history()]
            .spacing(18)
            .into()
    }
    fn payment_picker(&self) -> Element<'_, Message> {
        let has_lines = !self.draft.lines.is_empty();
        let mut choices = row![].spacing(6);
        for method in PAYMENT_METHODS {
            let chosen = self.draft.payment_method == Some(method);
            choices = choices.push(control(
                format!(
                    "{}{} ({})",
                    if chosen { "✓ " } else { "" },
                    payment_label(method),
                    payment_key(method).1
                ),
                Message::SelectPayment(method),
                self.editable() && has_lines,
                if chosen {
                    Variant::Primary
                } else {
                    Variant::Secondary
                },
            ));
        }
        let mut picker = column![text("Payment method").size(13), choices.wrap()].spacing(7);
        if has_lines && self.draft.payment_method.is_none() {
            picker = picker.push(muted("Choose a payment method to record the sale."));
        }
        picker.into()
    }
    fn fiscal_backlog(&self) -> Element<'_, Message> {
        let backlog = &self.backlog;
        let mut content = column![
            heading("Unresolved invoices"),
            text(format!("Waiting or in progress: {}", backlog.queued)),
            text(format!(
                "Cash with no receipt confirmed: {}",
                backlog.cash_unconfirmed
            )),
            text(format!("Rejected: {}", backlog.rejected)),
        ]
        .spacing(8);
        if let Some(oldest) = backlog.oldest_at {
            let zone = jiff::tz::TimeZone::system();
            content = content
                .push(text(format!("Oldest: {}", local_time(oldest, &zone))))
                .push(muted("None of these sales has an authorized invoice from this app. Cash sales stay here because the app cannot check the register yet. Issuing an invoice after the sale may not meet legal requirements."));
        }
        if !INVOICING_AVAILABLE {
            content = content.push(muted("This version cannot send invoices."));
        }
        if !self.invoice_error.is_empty() {
            content = content.push(text(&self.invoice_error));
        }
        #[cfg(debug_assertions)]
        let content = content.push(self.fake_arca());
        card(content)
    }
    #[cfg(debug_assertions)]
    fn fake_arca(&self) -> Element<'_, Message> {
        use facturox_core::fake_arca::FakeMode;
        let mut modes = row![].spacing(6);
        for mode in FakeMode::ALL {
            let chosen = self.fake_mode == mode;
            let label = match mode {
                FakeMode::Approve => "Approve",
                FakeMode::Reject => "Reject",
                FakeMode::Offline => "Offline",
                FakeMode::LoseResponse => "Approve, lose response",
                FakeMode::Timeout => "Time out, not issued",
                FakeMode::Mismatch => "Approve, lookup mismatch",
            };
            modes = modes.push(control(
                format!("{}{label}", if chosen { "✓ " } else { "" }),
                Message::SelectFake(mode),
                true,
                if chosen {
                    Variant::Primary
                } else {
                    Variant::Secondary
                },
            ));
        }
        alert(
            column![
                heading("FAKE ARCA — debug build"),
                text("Nothing is sent to ARCA, and no result here is a real invoice. The choice applies to the next request or lookup. It returns to Approve after a restart."),
                modes.wrap(),
                control(
                    "Check invoices now",
                    Message::CheckInvoices,
                    self.backend.is_some() && self.invoicing_idle(),
                    Variant::Secondary
                ),
            ]
            .spacing(8),
        )
    }
    /// Add the manual request to an order, with a confirmation step because
    /// invoicing a sale twice cannot be undone.
    fn invoice_request<'a>(
        &'a self,
        recorded: &'a RecordedOrder,
        details: Column<'a, Message>,
    ) -> Column<'a, Message> {
        let method = recorded.order.payment_method;
        if !INVOICING_AVAILABLE || !recorded.status.can_send_manually(method) {
            return details;
        }
        let enabled = self.backend.is_some() && self.invoicing_idle();
        if self.confirming != Some(recorded.sequence) {
            return details.push(control(
                "Request invoice",
                Message::AskInvoice(recorded.sequence),
                enabled,
                Variant::Secondary,
            ));
        }
        details
            .push(text(if method == PaymentMethod::Cash {
                "Only continue if the register did not issue a receipt for this sale. Otherwise it would be invoiced twice."
            } else {
                "The last request was rejected. Fix the cause before sending it again."
            }))
            .push(
                row![
                    control("Cancel", Message::CancelInvoice, true, Variant::Secondary),
                    control(
                        if method == PaymentMethod::Cash {
                            "No receipt was issued: request invoice"
                        } else {
                            "Send again"
                        },
                        Message::SendInvoice(recorded.sequence),
                        enabled,
                        Variant::Destructive,
                    )
                ]
                .spacing(8)
                .wrap(),
            )
    }
    fn return_form<'a>(&'a self, recorded: &'a RecordedOrder) -> Element<'a, Message> {
        let enabled = self.editable();
        let Some(draft) = self
            .return_draft
            .as_ref()
            .filter(|draft| draft.sequence == recorded.sequence)
        else {
            return action(
                "Record return",
                Message::BeginReturn(recorded.sequence),
                enabled
                    && recorded
                        .order
                        .lines
                        .iter()
                        .any(|line| recorded.returnable(&line.product_id) > 0),
            );
        };
        let mut form = column![text("Record return (not a refund)")].spacing(4);
        for line in &recorded.order.lines {
            let remaining = recorded.returnable(&line.product_id);
            let quantities = draft.quantities.get(&line.product_id);
            let line_enabled = enabled && remaining > 0;
            let submit = line_enabled.then_some(Message::SubmitReturn);
            let resaleable =
                iced::widget::text_input(
                    "Resaleable units",
                    quantities.map_or("", |[value, _]| value.as_str()),
                )
                .on_input_maybe(line_enabled.then_some(|value| {
                    Message::ReturnQuantity(line.product_id.clone(), false, value)
                }))
                .on_submit_maybe(submit.clone());
            let damaged =
                iced::widget::text_input(
                    "Damaged units",
                    quantities.map_or("", |[_, value]| value.as_str()),
                )
                .on_input_maybe(line_enabled.then_some(|value| {
                    Message::ReturnQuantity(line.product_id.clone(), true, value)
                }))
                .on_submit_maybe(submit);
            form = form
                .push(text(format!("{} · {remaining} returnable", line.name)))
                .push(row![resaleable, damaged].spacing(4));
            if quantities.is_some_and(|[resaleable, damaged]| {
                match (return_quantity(resaleable), return_quantity(damaged)) {
                    (Ok(resaleable), Ok(damaged)) => {
                        exceeds_returnable(resaleable, damaged, remaining)
                    }
                    _ => false,
                }
            }) {
                form = form.push(text("Exceeds remaining units").style(|theme| {
                    iced::widget::text::Style {
                        color: Some(palette::tokens(theme).danger),
                    }
                }));
            }
        }
        form.push(
            iced::widget::text_input("Reason", &draft.reason)
                .on_input_maybe(enabled.then_some(Message::ReturnReason))
                .on_submit_maybe(enabled.then_some(Message::SubmitReturn)),
        )
        .push(
            row![
                action("Save return", Message::SubmitReturn, enabled),
                action("Cancel", Message::CancelReturn, enabled)
            ]
            .spacing(4),
        )
        .into()
    }
    fn history(&self) -> Element<'_, Message> {
        let mut history = column![heading("Order history")].spacing(12);
        if self.history.orders.is_empty() {
            history = history.push(muted("Recorded sales will appear here."));
        }
        let zone = jiff::tz::TimeZone::system();
        for recorded in &self.history.orders {
            let order = &recorded.order;
            let mut details = column![text(order_summary(order, &zone))].spacing(4);
            for line in &order.lines {
                details = details.push(text(format!(
                    "{} · {} × {}",
                    line.name,
                    line.quantity,
                    money(line.unit_price)
                )));
            }
            details = details
                .push(text(invoice_status(&recorded.status, order.payment_method)))
                .push(muted(format!(
                    "Not an authorized invoice · Order {}",
                    order.id
                )));
            if !recorded.returns.is_empty() {
                use facturox_core::fiscal::CorrectionStep;
                let next = match CorrectionStep::next(&recorded.status, order.payment_method) {
                    CorrectionStep::WaitForInvoice => "Wait for the original invoice",
                    CorrectionStep::ConfirmReceipt => "Confirm the original register receipt",
                    CorrectionStep::ResolveInvoice => "Resolve the original invoice first",
                    CorrectionStep::CreditNote => "Credit note required; issuance unavailable",
                };
                details = details.push(text("Recorded returns"));
                for line in &order.lines {
                    let remaining = recorded.returnable(&line.product_id);
                    let returned = line.quantity.saturating_sub(remaining);
                    if returned > 0 {
                        details = details.push(muted(format!(
                            "{} · {returned} of {} returned",
                            line.name, line.quantity
                        )));
                    }
                }
                for returned in &recorded.returns {
                    details = details.push(text(format!("{} · {}", returned.id, returned.reason)));
                    let correction = if self.fake_credit_notes.contains(&returned.id) {
                        "Simulated credit note issued (not a fiscal document)"
                    } else {
                        next
                    };
                    details = details.push(muted(format!("Fiscal correction: {correction}")));
                    for line in &returned.lines {
                        let name = order
                            .lines
                            .iter()
                            .find(|sold| sold.product_id == line.product_id)
                            .map_or(line.product_id.as_str(), |sold| sold.name.as_str());
                        details = details.push(muted(format!(
                            "{name} · {} resaleable · {} damaged",
                            line.resaleable, line.damaged
                        )));
                    }
                }
            }
            details = details.push(self.return_form(recorded));
            history = history.push(inset(self.invoice_request(recorded, details)));
        }
        if !self.history_error.is_empty() {
            history = history.push(text(&self.history_error));
        }
        if self.history.older_before.is_some() {
            history = history.push(action(
                "Load older orders",
                Message::LoadOlder,
                self.backend.is_some() && self.active.is_none(),
            ));
        }
        card(history)
    }
    fn create_product_form(&self) -> Element<'_, Message> {
        let enabled = self.editable();
        let mut form = column![
            heading("Create product"),
            input("Product name", &self.name, Field::Name, enabled),
        ]
        .spacing(14);
        if let Some(matches) = product_matches(self.inventory.products(), &self.name, &self.barcode)
        {
            form = form.push(matches);
        }
        card(
            form.push(input(
                "Barcode (optional)",
                &self.barcode,
                Field::Barcode,
                enabled,
            ))
            .push(input(
                "Price in pesos (e.g. 1250.50)",
                &self.price,
                Field::Price,
                enabled,
            ))
            .push(input(
                "Opening quantity",
                &self.opening,
                Field::Opening,
                enabled,
            ))
            .push(action("Create product", Message::Create, enabled)),
        )
    }

    fn adjust_product_quantity(&self) -> Element<'_, Message> {
        let enabled = self.editable();
        let matches = product_search::filter(self.inventory.products(), &self.inventory_search);
        let mut adjust = column![
            heading("Adjust inventory"),
            input(
                "Search by product name or barcode",
                &self.inventory_search,
                Field::InventorySearch,
                enabled
            ),
            muted(format!(
                "{} of {} products",
                matches.len(),
                self.inventory.products().len()
            )),
        ]
        .spacing(12);
        let mut listing = column![].spacing(8);
        if matches.is_empty() {
            listing = listing.push(muted(if self.inventory.products().len() == 0 {
                "No products yet. Create your first product alongside."
            } else {
                "No matching products. Try a different name or barcode."
            }));
        }
        for product in matches {
            let quantity = self.inventory.quantity(&product.id).unwrap_or(0);
            listing = listing.push(selected(
                format!(
                    "{}{} · {quantity} units",
                    if self.selected.as_ref() == Some(&product.id) {
                        "✓ "
                    } else {
                        ""
                    },
                    product.name
                ),
                Message::Select(product.id.clone()),
                enabled,
                self.selected.as_ref() == Some(&product.id),
            ));
        }
        adjust = adjust.push(scrollable(listing).height(320));
        if let Some(product) = self
            .selected
            .as_ref()
            .and_then(|id| self.inventory.product(id))
        {
            adjust = adjust.push(inset(text(format!("Adjusting: {}", product.name))));
        }
        adjust = adjust
            .push(input(
                "Quantity change (+ / − units)",
                &self.delta,
                Field::Delta,
                enabled,
            ))
            .push(input(
                "Reason (optional)",
                &self.reason,
                Field::Reason,
                enabled,
            ))
            .push(action(
                "Apply adjustment",
                Message::Adjust,
                enabled && self.selected.is_some(),
            ));
        card(adjust)
    }

    fn manage(&self) -> Element<'_, Message> {
        let create = self.create_product_form();
        let adjust = self.adjust_product_quantity();
        if self.width > 850.0 {
            row![create, adjust].spacing(18).into()
        } else {
            column![create, adjust].spacing(18).into()
        }
    }
}
