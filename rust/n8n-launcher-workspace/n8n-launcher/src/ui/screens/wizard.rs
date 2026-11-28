//! Écran **Wizard** (premier lancement), TEA séparé.
//!
//! Les règles (email, mot de passe, Docker, persistance) viennent de
//! `core::first_launch` ; cet écran ne possède que le dialogue et son cycle.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{Element, Length, Task};

use crate::core::config::ConfigStore;
use crate::core::first_launch;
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
        WizardMessage::EmailChanged(v) => state.email = v,
        WizardMessage::PasswordChanged(v) => state.password = v,
        WizardMessage::DirChanged(v) => state.work_dir = v,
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
                    first_launch::run_first_launch(&store, &docker, &email, &password, Path::new(&dir))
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

/// Vue wizard.
pub fn view(state: &State) -> Element<'_, WizardMessage> {
    let error = if let Some(err) = &state.error {
        container(
            row![
                components::icon::<WizardMessage>(Icon::Warning, FontSize::BASE, theme::DANGER),
                text(err).size(FontSize::MD).style(theme::colored_text(theme::DANGER)),
            ]
            .spacing(Spacing::SM),
        )
        .padding(Spacing::MD)
        .style(theme::surface)
        .into()
    } else {
        Element::from(Space::new().height(0))
    };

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
            field("Email propriétaire", &state.email, "vous@exemple.com", false, WizardMessage::EmailChanged),
            field("Mot de passe n8n", &state.password, "8 caractères minimum, chiffre et majuscule", true, WizardMessage::PasswordChanged),
            field("Dossier de travail", &state.work_dir, "~/.n8n-launcher/work", false, WizardMessage::DirChanged),
            Space::new().height(Spacing::SM - 2.0),
            error,
            button(text(if state.busy { "Vérification…" } else { "Terminer la configuration" }).size(FontSize::BASE))
                .on_press_maybe(if state.busy { None } else { Some(WizardMessage::Submit) })
                .padding([Spacing::MD, Spacing::XL - 4.0])
                .style(theme::primary_button),
        ]
        .spacing(FontSize::BASE),
    )
    .padding(Spacing::XXL)
    .width(Length::Fixed(520.0))
    .style(theme::modal_card);

    container(scrollable(
        container(card).width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill),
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
) -> Element<'a, WizardMessage> {
    column![
        text(label).size(FontSize::MD).style(theme::muted_text),
        iced::widget::text_input(placeholder, value)
            .on_input(on_input)
            .secure(secure)
            .size(FontSize::BASE + 1.0)
            .padding(Spacing::MD)
            .style(theme::input_style),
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
            "Aucun affichage disponible : lancez le launcher dans une session graphique.".to_string(),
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

    iced::application(
        move || {
            let state = State {
                store: wizard_store.clone(),
                docker: wizard_docker.clone(),
                email: String::new(),
                password: String::new(),
                work_dir: work_dir.clone(),
                error: None,
                busy: false,
                completed: wizard_completed.clone(),
                window_id: None,
            };
            (state, iced::window::latest().map(WizardMessage::WindowReady))
        },
        update,
        view,
    )
    .title("n8n-launcher — configuration")
    .theme(|_: &State| theme::theme())
    .window(window)
    .run()
    .map_err(|e| anyhow::anyhow!("wizard failed: {e}"))?;

    Ok(completed.load(Ordering::SeqCst))
}
