use super::palette::tokens;
use crate::{messages::Message, state::Field};
use iced::{
    Border, Element, Theme,
    widget::{column, text, text_input},
};

/// What Enter does in a field: the same as its card's button. Search fields do
/// nothing, because barcode scanners often send Enter after a scan.
const fn submit_message(field: Field) -> Option<Message> {
    match field {
        Field::CatalogSearch | Field::InventorySearch => None,
        Field::Name | Field::Barcode | Field::Price | Field::Opening => Some(Message::Create),
        Field::Delta | Field::Reason => Some(Message::Adjust),
        Field::Business | Field::Tax | Field::Address | Field::Contact => {
            Some(Message::SaveCompany)
        }
    }
}

pub fn input<'a>(
    label: &'a str,
    value: &'a str,
    field: Field,
    enabled: bool,
) -> Element<'a, Message> {
    let input = text_input(label, value)
        .padding([11, 12])
        .size(14)
        .style(style);
    column![
        text(label).size(13),
        if enabled {
            input
                .on_input(move |value| Message::Edit(field, value))
                .on_submit_maybe(submit_message(field))
        } else {
            input
        }
    ]
    .spacing(7)
    .into()
}

fn style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = tokens(theme);
    let disabled = matches!(status, text_input::Status::Disabled);
    text_input::Style {
        background: if disabled { p.inset } else { p.surface }.into(),
        border: Border {
            color: match status {
                text_input::Status::Focused { .. } => p.text,
                text_input::Status::Hovered => p.muted,
                _ => p.border,
            },
            width: if matches!(status, text_input::Status::Focused { .. }) {
                2.0
            } else {
                1.0
            },
            radius: 7.0.into(),
        },
        icon: p.muted,
        placeholder: p.muted,
        value: if disabled { p.muted } else { p.text },
        selection: p.hover,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_submits_the_fields_own_card_but_never_a_search() {
        for field in [Field::Name, Field::Barcode, Field::Price, Field::Opening] {
            assert!(matches!(submit_message(field), Some(Message::Create)));
        }
        for field in [Field::Delta, Field::Reason] {
            assert!(matches!(submit_message(field), Some(Message::Adjust)));
        }
        for field in [Field::Business, Field::Tax, Field::Address, Field::Contact] {
            assert!(matches!(submit_message(field), Some(Message::SaveCompany)));
        }
        for field in [Field::CatalogSearch, Field::InventorySearch] {
            assert!(submit_message(field).is_none());
        }
    }

    #[test]
    fn inputs_use_neutral_focus_and_disabled_colors() {
        for theme in [Theme::Light, Theme::Dark] {
            let p = tokens(&theme);
            let focused = style(&theme, text_input::Status::Focused { is_hovered: false });
            assert_eq!(focused.border.color, p.text);
            let disabled = style(&theme, text_input::Status::Disabled);
            assert_eq!(disabled.value, p.muted);
            assert_eq!(disabled.background, p.inset.into());
        }
    }
}
