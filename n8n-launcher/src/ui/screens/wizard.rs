//! Écran **Wizard** (premier lancement), TEA séparé.
//!
//! Les règles (email, mot de passe, Docker, persistance) viennent de
//! `core::first_launch` ; cet écran ne possède que le dialogue et son cycle.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::widget::{Space, button, column, container, row, scrollable, text};
use iced::{Element, Length, Task};

use crate::core::config::ConfigStore;
use crate::core::first_launch::{self, validate_password};
use crate::docker::manager::DockerManager;
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};

/// État du wizard.
pub struct State {
    /// Store partagé.
    pub store: Arc<ConfigStore>,
    /// Docker partagé.
    pub docker: Arc<DockerManager>,
    /// Email saisi.
    pub email: String,
    /// Mot de passe saisi.
    pub password: String,
    /// Dossier de travail.
    pub work_dir: String,
    /// Erreur affichée.
    pub error: Option<String>,
    /// Opération en cours.
    pub busy: bool,
    /// Le formulaire est-il actuellement valide (calculé à chaque saisie).
    pub form_valid: bool,
    /// Drapeau de complétion (lu après `run()`).
    pub completed: Arc<AtomicBool>,
    /// Fenêtre.
    pub window_id: Option<iced::window::Id>,
}

/// Messages du wizard.
#[derive(Debug, Clone)]
pub enum WizardMessage {
    /// Email modifié.
    EmailChanged(String),
    /// Mot de passe modifié.
    PasswordChanged(String),
    /// Dossier modifié.
    DirChanged(String),
    /// Soumettre.
    Submit,
    /// Résultat soumission.
    Submitted(Result<(), String>),
    /// Fenêtre prête.
    WindowReady(Option<iced::window::Id>),
}

/// Met à jour le wizard.
pub fn update(state: &mut State, message: WizardMessage) -> Task<WizardMessage> {
    match message {
        WizardMessage::EmailChanged(v) => {
            state.email = v;
            state.form_valid = compute_form_valid(&state.email, &state.password, &state.work_dir);
        }
        WizardMessage::PasswordChanged(v) => {
            state.password = v;
            state.form_valid = compute_form_valid(&state.email, &state.password, &state.work_dir);
        }
        WizardMessage::DirChanged(v) => {
            state.work_dir = v;
            state.form_valid = compute_form_valid(&state.email, &state.password, &state.work_dir);
        }
        WizardMessage::WindowReady(id) => state.window_id = id,
        WizardMessage::Submit => {
            if state.busy {
                return Task::none();
            }
            state.error = None;
            state.busy = true;
            let store = state.store.clone();
            let docker = state.docker.clone();
            let email = state.email.clone();
            let password = state.password.clone();
            let dir = state.work_dir.clone();
            return Task::future(async move {
                let result = tokio::task::spawn_blocking(move || {
                    first_launch::run_first_launch(
                        &store,
                        &docker,
                        &email,
                        &password,
                        Path::new(&dir),
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                })
                .await;
                WizardMessage::Submitted(match result {
                    Ok(v) => v,
                    Err(e) => Err(format!("Tâche interrompue : {e}")),
                })
            });
        }
        WizardMessage::Submitted(result) => {
            state.busy = false;
            match result {
                Ok(()) => {
                    state.completed.store(true, Ordering::SeqCst);
                    if let Some(id) = state.window_id {
                        return iced::window::close(id);
                    }
                }
                Err(e) => state.error = Some(e),
            }
        }
    }
    Task::none()
}

/// Le formulaire est-il actuellement prêt à être soumis ?
fn compute_form_valid(email: &str, password: &str, work_dir: &str) -> bool {
    !email.trim().is_empty()
        && email.contains('@')
        && validate_password(password).is_ok()
        && !work_dir.trim().is_empty()
}

/// Les règles du mot de passe, évaluées pour l'affichage inline (coches dynamiques).
fn password_rules(password: &str) -> [bool; 3] {
    [
        (8..=64).contains(&password.len()),
        password.chars().any(|c| c.is_ascii_digit()),
        password.chars().any(|c| c.is_ascii_uppercase()),
    ]
}

/// Une règle de mot de passe affichée avec une coche dynamique.
fn rule_line<'a>(label: &'a str, ok: bool) -> Element<'a, WizardMessage> {
    let icon = if ok { Icon::Check } else { Icon::Clock };
    let color = if ok { theme::SUCCESS } else { theme::MUTED };
    row![
        components::icon::<WizardMessage>(icon, FontSize::SM - 1.0, color),
        text(label)
            .size(FontSize::SM - 1.0)
            .style(theme::colored_text(color)),
    ]
    .spacing(Spacing::XS)
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

/// Vue wizard.
pub fn view(state: &State) -> Element<'_, WizardMessage> {
    let error = if let Some(err) = &state.error {
        container(
            row![
                components::icon::<WizardMessage>(Icon::Warning, FontSize::BASE, theme::DANGER),
                text(err)
                    .size(FontSize::MD)
                    .style(theme::colored_text(theme::DANGER)),
            ]
            .spacing(Spacing::SM),
        )
        .padding(Spacing::MD)
        .style(theme::surface)
        .into()
    } else {
        Element::from(Space::new().height(0))
    };

    let rules = password_rules(&state.password);
    let password_hints = column![
        rule_line("8 à 64 caractères", rules[0]),
        rule_line("Au moins un chiffre", rules[1]),
        rule_line("Au moins une majuscule", rules[2]),
    ]
    .spacing(Spacing::XS);

    let finish_label = if state.busy {
        "Vérification…"
    } else {
        "Terminer la configuration"
    };
    let finish_enabled = !state.busy && state.form_valid;

    let card = container(
        column![
            row![
                components::icon::<WizardMessage>(Icon::Logo, FontSize::TITLE + 7.0, theme::ACCENT),
                column![
                    text("Bienvenue dans n8n-launcher").size(FontSize::TITLE + 1.0),
                    text("Quelques informations pour créer votre espace de travail.")
                        .size(FontSize::MD)
                        .style(theme::muted_text),
                ]
                .spacing(Spacing::XS - 1.0),
            ]
            .spacing(FontSize::BASE)
            .align_y(iced::alignment::Vertical::Center),
            Space::new().height(Spacing::LG),
            field(
                "Email propriétaire",
                &state.email,
                "vous@exemple.com",
                false,
                WizardMessage::EmailChanged,
                Some(crate::ui::ids::WIZARD_EMAIL),
            ),
            field(
                "Mot de passe n8n",
                &state.password,
                "8 caractères minimum, chiffre et majuscule",
                true,
                WizardMessage::PasswordChanged,
                Some(crate::ui::ids::WIZARD_PASSWORD),
            ),
            password_hints,
            field(
                "Dossier de travail",
                &state.work_dir,
                "~/.n8n-launcher/work",
                false,
                WizardMessage::DirChanged,
                Some(crate::ui::ids::WIZARD_DIR),
            ),
            Space::new().height(Spacing::SM - 2.0),
            error,
            button(text(finish_label).size(FontSize::BASE))
                .on_press_maybe(if finish_enabled {
                    Some(WizardMessage::Submit)
                } else {
                    None
                })
                .padding([Spacing::MD, Spacing::XL - 4.0])
                .style(theme::primary_button),
        ]
        .spacing(FontSize::BASE),
    )
    .padding(Spacing::XXL)
    .width(Length::Fixed(520.0))
    .style(theme::modal_card);

    container(scrollable(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .style(theme::app_background)
    .into()
}

fn field<'a>(
    label: &'a str,
    value: &'a str,
    placeholder: &'a str,
    secure: bool,
    on_input: fn(String) -> WizardMessage,
    id: Option<&'static str>,
) -> Element<'a, WizardMessage> {
    let input = iced::widget::text_input(placeholder, value)
        .on_input(on_input)
        .secure(secure)
        .size(FontSize::BASE + 1.0)
        .padding(Spacing::MD)
        .style(theme::input_style);
    let input: Element<'a, WizardMessage> = match id {
        Some(id) => container(input).id(id).into(),
        None => input.into(),
    };
    column![
        text(label).size(FontSize::MD).style(theme::muted_text),
        input,
    ]
    .spacing(Spacing::SM - 2.0)
    .into()
}

// ---------------------------------------------------------------------------
// Construction de l'application wizard (Phase first-launch)
// ---------------------------------------------------------------------------

/// Lance le wizard en fenêtre séparée, renvoie `true` si complété.
pub fn prompt(
    store: &ConfigStore,
    docker: &DockerManager,
    window: iced::window::Settings,
) -> anyhow::Result<bool> {
    if !crate::app::display_available() {
        return Err(crate::app::GuiUnavailable(
            "Aucun affichage disponible : lancez le launcher dans une session graphique."
                .to_string(),
        )
        .into());
    }

    let completed = Arc::new(AtomicBool::new(false));
    let wizard_store = Arc::new(store.clone());
    let wizard_docker = Arc::new(docker.clone());
    let wizard_completed = completed.clone();
    let work_dir = crate::core::paths::config_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join("work")
        .to_string_lossy()
        .to_string();

    let app = iced::application(
        move || {
            let state = State {
                store: wizard_store.clone(),
                docker: wizard_docker.clone(),
                email: String::new(),
                password: String::new(),
                work_dir: work_dir.clone(),
                error: None,
                busy: false,
                form_valid: false,
                completed: wizard_completed.clone(),
                window_id: None,
            };
            (
                state,
                iced::window::latest().map(WizardMessage::WindowReady),
            )
        },
        update,
        view,
    )
    .title("n8n-launcher — configuration")
    .theme(|_: &State| theme::theme())
    .window(window);

    app.run()
        .map_err(|e| anyhow::anyhow!("wizard failed: {e}"))?;

    Ok(completed.load(Ordering::SeqCst))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_form_valid() {
        // Tout vide → invalide.
        assert!(!compute_form_valid("", "", ""));
        // Email invalide → invalide même si le reste est bon.
        assert!(!compute_form_valid("pasunemail", "Abcdef12", "/tmp"));
        // Mot de passe trop court → invalide.
        assert!(!compute_form_valid("a@b.c", "Ab1", "/tmp"));
        // Mot de passe sans chiffre → invalide.
        assert!(!compute_form_valid("a@b.c", "Abcdefgh", "/tmp"));
        // Mot de passe sans majuscule → invalide.
        assert!(!compute_form_valid("a@b.c", "abcdef12", "/tmp"));
        // Tout valide → valide.
        assert!(compute_form_valid("a@b.c", "Abcdef12", "/tmp"));
        // Dossier vide → invalide.
        assert!(!compute_form_valid("a@b.c", "Abcdef12", ""));
    }

    #[test]
    fn test_password_rules() {
        assert_eq!(password_rules(""), [false, false, false]);
        assert_eq!(password_rules("Ab1"), [false, true, true]); // trop court
        assert_eq!(password_rules("abcdef12"), [true, true, false]); // pas de majuscule
        assert_eq!(password_rules("Abcdefgh"), [true, false, true]); // pas de chiffre
        assert_eq!(password_rules("Abcdef12"), [true, true, true]); // tout bon
    }

    #[test]
    fn test_wizard_view_smoke() {
        use crate::core::config::ConfigStore;
        use crate::docker::manager::DockerManager;
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        let tmp = tempfile::tempdir().unwrap();
        let store = Arc::new(ConfigStore::new(tmp.path().join("launcher.db")));
        let docker = Arc::new(DockerManager::new("docker"));
        let state = State {
            store,
            docker,
            email: "a@b.c".to_string(),
            password: "Password123".to_string(),
            work_dir: "/tmp".to_string(),
            error: Some("boom".to_string()),
            busy: false,
            form_valid: true,
            completed: Arc::new(AtomicBool::new(false)),
            window_id: None,
        };
        let _ = view(&state);
    }
}
