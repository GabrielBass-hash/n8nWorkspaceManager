//! Écran **Journal** : recherche + liste d'événements.

use iced::widget::{Space, button, column, container, row, text};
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
    /// Filtre de niveau (None = tous).
    pub level: Option<String>,
    /// Événements chargés.
    pub events: Vec<Event>,
}

/// Messages du Journal.
#[derive(Debug, Clone)]
pub enum JournalMessage {
    /// Requête modifiée.
    QueryChanged(String),
    /// Niveau de gravité filtré (None = tous).
    LevelChanged(Option<String>),
    /// Actualiser.
    Refresh,
}

/// Pur.
pub fn update(state: &mut State, message: &JournalMessage) {
    match message {
        JournalMessage::QueryChanged(q) => state.query = q.clone(),
        JournalMessage::LevelChanged(l) => state.level = l.clone(),
        JournalMessage::Refresh => {}
    }
}

/// Niveaux proposés pour le filtre (libellé humain, valeur stockée dans l'événement).
const LEVEL_FILTERS: &[(&str, &str)] = &[
    ("Tous", ""),
    ("Info", "INFO"),
    ("Warning", "WARNING"),
    ("Erreur", "ERREUR"),
];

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

    // Filtres de niveau (chips) — progressive disclosure, un clic.
    let mut filters = row![]
        .spacing(Spacing::SM)
        .align_y(iced::alignment::Vertical::Center);
    for (label, value) in LEVEL_FILTERS {
        let active = state.level.as_deref() == Some(*value);
        let id = match *value {
            "" => crate::ui::ids::wid(crate::ui::ids::JOURNAL_LEVEL_ALL),
            "INFO" => crate::ui::ids::wid(crate::ui::ids::JOURNAL_LEVEL_INFO),
            "WARNING" => crate::ui::ids::wid(crate::ui::ids::JOURNAL_LEVEL_WARN),
            "ERREUR" => crate::ui::ids::wid(crate::ui::ids::JOURNAL_LEVEL_ERROR),
            _ => continue,
        };
        let btn = button(text(*label).size(FontSize::SM - 1.0))
            .on_press(Message::Journal(JournalMessage::LevelChanged(
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_string())
                },
            )))
            .padding([Spacing::SM - 1.0, Spacing::MD])
            .style(components::button::filter_style(active));
        filters = filters.push(container(btn).id(id));
    }

    // Événements filtrés par niveau (côté vue, réponse immédiate).
    let filtered: Vec<&Event> = state
        .events
        .iter()
        .filter(|e| {
            state
                .level
                .as_deref()
                .is_none_or(|l| e.level.eq_ignore_ascii_case(l))
        })
        .collect();

    let rows: Vec<Element<'a, Message>> = filtered
        .iter()
        .map(|event| {
            let is_error = event.level.eq_ignore_ascii_case("ERREUR")
                || event.level.eq_ignore_ascii_case("ERROR");
            let tone = if is_error {
                StatusTone::Error
            } else {
                StatusTone::Active
            };
            container(
                column![
                    row![
                        text(short_timestamp(&event.timestamp))
                            .size(FontSize::XS)
                            .style(theme::muted_text),
                        components::pill::<Message>(event.level.clone(), tone),
                        Space::new().width(Length::Fill),
                        text(event.name.clone())
                            .size(FontSize::XS)
                            .style(theme::muted_text),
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
            "Effectuez une action (démarrer, arrêter, créer…) pour voir les événements ici.",
            Some(("Actualiser", Message::Journal(JournalMessage::Refresh))),
        )
    } else {
        column(rows).spacing(Spacing::SM).into()
    };

    column![
        row![search, Space::new().width(Length::Fill)].spacing(Spacing::MD),
        filters,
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

    #[test]
    fn test_level_filter() {
        let mut state = State {
            events: vec![
                Event::new("a".into(), "INFO".into(), "m".into()),
                Event::new("b".into(), "ERREUR".into(), "m".into()),
            ],
            ..Default::default()
        };
        update(
            &mut state,
            &JournalMessage::LevelChanged(Some("ERREUR".into())),
        );
        assert_eq!(state.level, Some("ERREUR".into()));
        let kept: Vec<_> = state
            .events
            .iter()
            .filter(|e| {
                state
                    .level
                    .as_deref()
                    .map(|l| e.level.eq_ignore_ascii_case(l))
                    .unwrap_or(true)
            })
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].name, "b");
    }

    #[test]
    fn test_journal_view_smoke() {
        let mut state = State {
            events: vec![
                crate::monitoring::events::Event::new("a".into(), "info".into(), "msg".into()),
                crate::monitoring::events::Event::new("b".into(), "error".into(), "msg".into()),
            ],
            ..Default::default()
        };
        let _ = view(&state);
        state.level = Some("error".to_string());
        let _ = view(&state);
    }
}
