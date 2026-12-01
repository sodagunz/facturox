//! Native Elm-style composition; persistence is owned exclusively by the core backend.

mod messages;
mod product_search;
mod state;
#[cfg(test)]
mod tests;
mod update;
mod view;
use facturox_core::domain::{OrderLine, PaymentMethod, Product};
use iced::{
    Subscription,
    keyboard::{self, Key, Modifiers, key::Named},
    window,
};
use messages::Message;
use state::App;

/// Frontend-only order editing state; the first add captures the name and price.
#[derive(Debug, Clone, Default)]
struct Draft {
    lines: Vec<OrderLine>,
    /// Chosen for this order only; never defaulted or carried to the next one.
    payment_method: Option<PaymentMethod>,
}

impl Draft {
    fn add(&mut self, product: &Product) -> Result<(), String> {
        if let Some(line) = self
            .lines
            .iter_mut()
            .find(|line| line.product_id == product.id)
        {
            line.quantity = line.quantity.checked_add(1).ok_or("Quantity overflow")?;
        } else {
            self.lines.push(OrderLine {
                product_id: product.id.clone(),
                name: product.name.clone(),
                unit_price: product.price,
                quantity: 1,
            });
        }
        Ok(())
    }
}

/// Payment shortcuts. Buttons cannot take keyboard focus, so these are the
/// keyboard route. Modified keys are left to the operating system.
const fn payment_key(method: PaymentMethod) -> (Named, &'static str) {
    match method {
        PaymentMethod::Cash => (Named::F6, "F6"),
        PaymentMethod::Card => (Named::F7, "F7"),
        PaymentMethod::Mp => (Named::F8, "F8"),
    }
}
const PAYMENT_METHODS: [PaymentMethod; 3] =
    [PaymentMethod::Cash, PaymentMethod::Card, PaymentMethod::Mp];

fn shortcut(key: &Key, modifiers: Modifiers) -> Option<Message> {
    let Key::Named(named) = key else {
        return None;
    };
    if *named == Named::Tab {
        return Some(Message::Focus(modifiers.shift()));
    }
    PAYMENT_METHODS
        .into_iter()
        .find(|method| modifiers.is_empty() && payment_key(*method).0 == *named)
        .map(Message::SelectPayment)
}

fn subscription(_: &App) -> Subscription<Message> {
    Subscription::batch([
        iced::event::listen_with(|event, _, _| match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                shortcut(&key, modifiers)
            }
            _ => None,
        }),
        window::resize_events().map(|(_, size)| Message::Resize(size.width)),
    ])
}
/// Run the native desktop application.
/// # Errors
/// Returns errors from the windowing or rendering backend.
pub fn run() -> iced::Result {
    iced::application(App::boot, App::update, App::view)
        .title(if state::INVOICING_AVAILABLE {
            "Facturox (debug)"
        } else {
            "Facturox"
        })
        .theme(|app: &App| view::palette::theme(app.dark))
        .subscription(subscription)
        .run()
}
