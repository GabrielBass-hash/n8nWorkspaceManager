//! Écran **Journal** : recherche + liste d'événements.

use iced::widget::{column, container, row, text, Space};
use iced::{Element, Length};

use crate::app::Message;
use crate::monitoring::events::Event;
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};
use crate::workspaces::status::StatusTone;

/// État propre au Journal.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// Requête de recherche.
    pub query: String,
    /// Événements chargés.
    pub events: Vec<Event>,
}

/// Messages du Journal.
#[derive(Debug, Clone)]
pub enum JournalMessage {
    /// Requête modifiée.
    QueryChanged(String),
    /// Actualiser.
    Refresh,
}

/// Pur.
pub fn update(state: &mut State, message: &JournalMessage) {
    match message {
        JournalMessage::QueryChanged(q) => state.query = q.clone(),
        JournalMessage::Refresh => {}
    }
}

/// Vue Journal.
pub fn view<'a>(state: &'a State) -> Element<'a, Message> {
    let search = row![
        components::icon::<Message>(Icon::Search, FontSize::BASE, theme::MUTED),
        components::input::input("Rechercher dans le journal…", &state.query, |q| {
            Message::Journal(JournalMessage::QueryChanged(q))
        })
        .width(Length::Fixed(360.0))
        .id(crate::ui::ids::wid(crate::ui::ids::SEARCH_JOURNAL)),
    ]
    .spacing(Spacing::SM)
    .align_y(iced::alignment::Vertical::Center);

    let rows: Vec<Element<'a, Message>> = state
        .events
        .iter()
        .map(|event| {
            let is_error =
                event.level.eq_ignore_ascii_case("ERREUR") || event.level.eq_ignore_ascii_case("ERROR");
            let tone = if is_error { StatusTone::Error } else { StatusTone::Active };
            container(
                column![
                    row![
                        text(short_timestamp(&event.timestamp)).size(FontSize::XS).style(theme::muted_text),
                        components::pill::<Message>(event.level.clone(), tone),
                        Space::new().width(Length::Fill),
                        text(event.name.clone()).size(FontSize::XS).style(theme::muted_text),
                    ]
                    .spacing(Spacing::MD - 2.0)
                    .align_y(iced::alignment::Vertical::Center),
                    text(event.message.clone()).size(FontSize::BASE),
                ]
                .spacing(Spacing::SM),
            )
            .padding([Spacing::MD - 1.0, FontSize::BASE])
            .style(theme::surface)
            .into()
        })
        .collect();

    let list: Element<'a, Message> = if rows.is_empty() {
        components::empty_state::<Message>(
            "Journal vide",
            "Les actions du lanceur apparaîtront ici au fur et à mesure.",
        )
    } else {
        column(rows).spacing(Spacing::SM).into()
    };

    column![
        row![search, Space::new().width(Length::Fill)].spacing(Spacing::MD),
        Space::new().height(Spacing::MD),
        list,
    ]
    .spacing(Spacing::XS)
    .into()
}

/// Horodatage court (pur, testé).
pub fn short_timestamp(raw: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.format("%d/%m %H:%M:%S").to_string())
        .unwrap_or_else(|_| raw.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_short_timestamp() {
        assert_eq!(short_timestamp("2026-11-27T10:05:07Z"), "27/11 10:05:07");
        assert_eq!(short_timestamp("pas une date"), "pas une date");
    }
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn test_update_query_changed() {
        let mut state = State::default();
        update(&mut state, &JournalMessage::QueryChanged("x".into()));
        assert_eq!(state.query, "x");
    }
}
