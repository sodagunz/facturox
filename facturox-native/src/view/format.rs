use facturox_core::domain::{Order, PaymentMethod};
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

/// Show a stored UTC timestamp in the given time zone. If the computer's zone
/// could not be detected, jiff uses UTC, so say so.
fn local_time(unix_ms: i64, zone: &TimeZone) -> String {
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
