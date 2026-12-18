//! Écran **Réglages** : identité, token GitHub, mises à jour.

use iced::widget::{button, checkbox, column, row, text};
use iced::{Element, Length};

use crate::app::Message;
use crate::platform::updater;
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};

/// État propre aux Réglages.
#[derive(Debug, Clone)]
pub struct State {
    /// Saisie token GitHub.
    pub token_input: String,
    /// Un token est enregistré.
    pub token_present: bool,
    /// Email propriétaire (lu une fois, pas dans la vue).
    pub owner_email: String,
    /// Version installée.
    pub update_current: String,
    /// Dernière version connue.
    pub update_latest: Option<String>,
    /// Erreur de vérification.
    pub update_error: Option<String>,
    /// Vérification en cours.
    pub checking_updates: bool,
    /// Version pinned signée (informatif).
    pub signed_only: bool,
    /// Panneau « Mises à jour » déplié par défaut (progressive disclosure).
    pub updates_open: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            token_input: String::new(),
            token_present: false,
            owner_email: "—".to_string(),
            update_current: updater::current_version(),
            update_latest: None,
            update_error: None,
            checking_updates: false,
            signed_only: true,
            updates_open: true,
        }
    }
}

/// Messages des Réglages.
#[derive(Debug, Clone)]
pub enum SettingsMessage {
    /// Token modifié.
    TokenChanged(String),
    /// Enregistrer token.
    SaveToken,
    /// Effacer token.
    ClearToken,
    /// Vérifier les mises à jour.
    CheckUpdates,
    /// Ouvrir la page release.
    OpenRelease,
    /// Toggle release signée (informatif).
    SignedOnly(bool),
    /// Basculer l'affichage du panneau mises à jour.
    ToggleUpdates,
}

/// Pur.
pub fn update(state: &mut State, message: &SettingsMessage) {
    match message {
        SettingsMessage::TokenChanged(v) => state.token_input = v.clone(),
        SettingsMessage::SaveToken => {}
        SettingsMessage::ClearToken => state.token_input.clear(),
        SettingsMessage::CheckUpdates => {}
        SettingsMessage::OpenRelease => {}
        SettingsMessage::SignedOnly(v) => state.signed_only = *v,
        SettingsMessage::ToggleUpdates => state.updates_open = !state.updates_open,
    }
}

/// Vue Réglages.
pub fn view<'a>(state: &'a State) -> Element<'a, Message> {
    let token_hint = if state.token_present {
        "Un token GitHub est enregistré (masqué). Modifiez-le ci-dessous si nécessaire."
    } else {
        "Aucun token GitHub enregistré. Saisissez votre token personnel ci-dessous pour activer la publication vers vos dépôts distants."
    };

    let token_row = row![
        components::input::input("Token GitHub (ghp_…)", &state.token_input, |v| {
            Message::Settings(SettingsMessage::TokenChanged(v))
        })
        .secure(true)
        .width(Length::Fill)
        .id(crate::ui::ids::wid(crate::ui::ids::TOKEN_INPUT)),
        button(text("Enregistrer").size(FontSize::MD))
            .on_press(Message::Settings(SettingsMessage::SaveToken))
            .padding([Spacing::SM + 3.0, FontSize::BASE])
            .style(theme::primary_button),
        button(text("Effacer").size(FontSize::MD))
            .on_press(Message::Settings(SettingsMessage::ClearToken))
            .padding([Spacing::SM + 3.0, FontSize::BASE])
            .style(theme::ghost_button),
    ]
    .spacing(Spacing::SM)
    .align_y(iced::alignment::Vertical::Center);

    let latest = state
        .update_latest
        .clone()
        .unwrap_or_else(|| "—".to_string());
    let update_status = if let Some(err) = &state.update_error {
        format!("Vérification impossible : {err}")
    } else if state.update_latest.is_some() {
        format!("Dernière version connue : {latest}")
    } else {
        "Aucune vérification effectuée.".to_string()
    };

    column![
        components::section::<Message>(
            "Identité",
            column![
                components::labeled::<Message>("Email propriétaire", state.owner_email.clone()),
                components::labeled::<Message>("Version", state.update_current.clone()),
            ]
            .spacing(Spacing::SM)
            .into(),
        ),
        components::section::<Message>(
            "GitHub",
            column![
                text(token_hint)
                    .size(FontSize::SM - 1.0)
                    .style(theme::muted_text),
                token_row,
            ]
            .spacing(Spacing::MD - 2.0)
            .into(),
        ),
        components::collapsible_section::<Message>(
            "Mises à jour",
            state.updates_open,
            column![
                components::labeled::<Message>("Version installée", state.update_current.clone()),
                components::labeled::<Message>("Dernière version", latest),
                text(update_status)
                    .size(FontSize::SM - 1.0)
                    .style(theme::muted_text),
                row![
                    components::button::icon_action::<Message>(
                        Icon::Update,
                        if state.checking_updates {
                            "Vérification…"
                        } else {
                            "Vérifier"
                        },
                        Message::Settings(SettingsMessage::CheckUpdates),
                        components::button::ButtonKind::Primary,
                        theme::ON_ACCENT,
                    ),
                    components::button::icon_action::<Message>(
                        Icon::External,
                        "Voir la release",
                        Message::Settings(SettingsMessage::OpenRelease),
                        components::button::ButtonKind::Ghost,
                        theme::ACCENT,
                    ),
                ]
                .spacing(Spacing::SM),
                checkbox(state.signed_only)
                    .label("Installer uniquement depuis une release signée par le projet")
                    .on_toggle(|v| Message::Settings(SettingsMessage::SignedOnly(v)))
                    .size(FontSize::MD),
            ]
            .spacing(Spacing::MD - 2.0)
            .into(),
            Message::Settings(SettingsMessage::ToggleUpdates),
        ),
    ]
    .spacing(Spacing::LG - 2.0)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings_view_smoke() {
        let state = State::default();
        let _ = view(&state);
    }

    #[test]
    fn test_settings_view_with_error_and_latest() {
        let state = State {
            token_present: true,
            update_latest: Some("v9.9.9".to_string()),
            update_error: Some("network".to_string()),
            updates_open: false,
            ..Default::default()
        };
        let _ = view(&state);
    }

    #[test]
    fn test_settings_update_messages() {
        let mut state = State::default();
        update(&mut state, &SettingsMessage::TokenChanged("abc".into()));
        assert_eq!(state.token_input, "abc");
        update(&mut state, &SettingsMessage::ClearToken);
        assert!(state.token_input.is_empty());
        update(&mut state, &SettingsMessage::SignedOnly(false));
        assert!(!state.signed_only);
        let open = state.updates_open;
        update(&mut state, &SettingsMessage::ToggleUpdates);
        assert_eq!(state.updates_open, !open);
    }
}
