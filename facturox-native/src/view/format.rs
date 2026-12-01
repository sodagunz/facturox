use facturox_core::{
    domain::{Order, PaymentMethod},
    fiscal::{AuthorizationSource, FiscalStatus, sends_automatically},
};
use jiff::{Timestamp, tz::TimeZone};

pub fn money(cents: i64) -> String {
    let magnitude = cents.unsigned_abs();
    format!(
        "{}$ {}.{:02}",
        if cents < 0 { "−" } else { "" },
        magnitude / 100,
        magnitude % 100
    )
}

pub const fn payment_label(method: PaymentMethod) -> &'static str {
    match method {
        PaymentMethod::Cash => "Cash",
        PaymentMethod::Card => "Card",
        PaymentMethod::Mp => "MP",
    }
}

/// The checkout button and the note below it. They follow the rule that decides
/// what is sent, and never promise an invoice: the request can still fail.
pub fn checkout_text(
    method: Option<PaymentMethod>,
    invoicing_available: bool,
) -> (&'static str, &'static str) {
    match (method.map(sends_automatically), invoicing_available) {
        (None, _) => (
            "Record sale",
            "What happens next depends on the payment method.",
        ),
        (Some(true), true) => (
            "Record sale and request invoice",
            "The sale is saved first. Check the order history for the invoice result. This debug build uses a FAKE ARCA, so it is never a real invoice.",
        ),
        (Some(true), false) => (
            "Record sale",
            "This version cannot request invoices. The sale will wait to be invoiced.",
        ),
        (Some(false), true) => (
            "Record sale",
            "No invoice is requested: the register must issue the receipt. If it is down, request an invoice from the order history.",
        ),
        (Some(false), false) => (
            "Record sale",
            "No invoice is requested: the register must issue the receipt. This version cannot request one if the register is down.",
        ),
    }
}

/// Say what is known about an order's invoice, without implying there is one.
pub fn invoice_status(status: &FiscalStatus, method: PaymentMethod) -> String {
    match status {
        FiscalStatus::Pending { reason } => {
            let next = if sends_automatically(method) {
                "Waiting to be invoiced"
            } else {
                "Cash: no receipt confirmed. Check that the register issued one"
            };
            reason
                .as_ref()
                .map_or_else(|| next.into(), |reason| format!("{next} · {reason}"))
        }
        FiscalStatus::Dispatching { .. } => "Request started; result not known yet".into(),
        FiscalStatus::Uncertain { reason, .. } => {
            format!("Result unclear; it will be looked up before sending again · {reason}")
        }
        FiscalStatus::NeedsAttention { reason, .. } => {
            format!("Needs attention; it will not be sent again · {reason}")
        }
        FiscalStatus::Rejected { reason } => format!("Rejected · {reason}"),
        FiscalStatus::Authorized(authorization) => match authorization.source {
            AuthorizationSource::Fake => {
                format!("FAKE TEST APPROVAL {}", authorization.code)
            }
        },
    }
}

/// Show a stored UTC timestamp in the given time zone. If the computer's zone
/// could not be detected, jiff uses UTC, so say so.
pub fn local_time(unix_ms: i64, zone: &TimeZone) -> String {
    Timestamp::from_millisecond(unix_ms).map_or_else(
        |_| format!("Unknown time ({unix_ms})"),
        |time| {
            let format = if zone.is_unknown() {
                "%Y-%m-%d %H:%M:%S UTC"
            } else {
                "%Y-%m-%d %H:%M:%S"
            };
            time.to_zoned_datetime(zone.clone())
                .strftime(format)
                .to_string()
        },
    )
}

/// What a cashier needs to recognize a sale: when, how much and the method.
pub fn order_summary(order: &Order, zone: &TimeZone) -> String {
    format!(
        "{} · {} · {}",
        local_time(order.created_at, zone),
        order.total().map_or_else(|error| error.to_string(), money),
        payment_label(order.payment_method)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use facturox_core::domain::OrderLine;

    #[test]
    fn checkout_only_offers_an_invoice_when_one_will_be_requested() {
        for method in [PaymentMethod::Cash, PaymentMethod::Card, PaymentMethod::Mp] {
            for available in [false, true] {
                let (label, _) = checkout_text(Some(method), available);
                assert_eq!(
                    label.contains("request invoice"),
                    available && sends_automatically(method)
                );
            }
        }
        assert_eq!(checkout_text(None, true).0, "Record sale");
    }

    #[test]
    fn order_summary_shows_local_time_total_and_method() {
        let order = Order {
            id: "o".into(),
            lines: vec![OrderLine {
                product_id: "p".into(),
                name: "Tea".into(),
                unit_price: 1250,
                quantity: 2,
            }],
            payment_method: PaymentMethod::Mp,
            created_at: 1_767_229_200_000,
        };
        // Argentina is three hours behind UTC, so this sale is the day before.
        let argentina = TimeZone::fixed(jiff::tz::offset(-3));
        assert_eq!(
            order_summary(&order, &argentina),
            "2025-12-31 22:00:00 · $ 25.00 · MP"
        );
        assert_eq!(
            local_time(order.created_at, &TimeZone::unknown()),
            "2026-01-01 01:00:00 UTC"
        );
        assert!(local_time(i64::MAX, &TimeZone::UTC).contains("Unknown time"));
    }
}
