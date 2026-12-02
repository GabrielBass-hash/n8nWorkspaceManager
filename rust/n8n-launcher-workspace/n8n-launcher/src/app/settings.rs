//! Mise à jour des réglages (token GitHub, vérification des mises à jour, …).

use crate::app::tasks::blocking;
use crate::platform::browser;
use crate::platform::updater;
use crate::ui::screens::{settings, settings::SettingsMessage};

use super::{LauncherState, Message};

pub(crate) fn update_settings(
    state: &mut LauncherState,
    msg: SettingsMessage,
) -> iced::Task<Message> {
    match msg.clone() {
        SettingsMessage::CheckUpdates => {
            state.settings.checking_updates = true;
            state.settings.update_error = None;
            let current = state.settings.update_current.clone();
            return blocking(move || {
                let result = updater::fetch_latest_release(updater::REPO, None, 10)
                    .map_err(|e| e.to_string())
                    .map(|release| {
                        (
                            release.tag_name.clone(),
                            updater::release_is_newer(&release, &current),
                        )
                    });
                Message::UpdatesChecked(result)
            });
        }
        SettingsMessage::OpenRelease => {
            return blocking(move || {
                match browser::open_url(&updater::release_page_url(updater::REPO)) {
                    Ok(()) => Message::Notice("Lien ouvert dans le navigateur".to_string(), false),
                    Err(err) => Message::Notice(err, true),
                }
            });
        }
        SettingsMessage::SaveToken | SettingsMessage::ClearToken => {
            let (Some(_store), Some(_docker)) = (state.store.clone(), state.docker.clone()) else {
                return iced::Task::none();
            };
            let cleared = matches!(msg, SettingsMessage::ClearToken);
            let token = if cleared {
                None
            } else {
                let value = state.settings.token_input.trim().to_string();
                if value.is_empty() { None } else { Some(value) }
            };
            let manager = state.manager.clone();
            settings::update(&mut state.settings, &msg);
            return blocking(move || {
                let manager = manager.expect("WorkspaceManager initialisé");
                let result = manager
                    .set_github_token(token)
                    .map(|_| cleared)
                    .map_err(|e| e.to_string());
                Message::TokenSaved(result)
            });
        }
        _ => settings::update(&mut state.settings, &msg),
    }
    iced::Task::none()
}
