# Architecture

Module map of the Rust launcher. Read this when you need to know **which file
owns a behaviour** before opening it. `AGENTS.md` stays the source of truth for
conventions, commands and known gaps; this file only describes structure.

- Crate: `rust/n8n-launcher-workspace/n8n-launcher` (library + binary, `default = ["gui"]`).
- Version: `rust/n8n-launcher-workspace/Cargo.toml` → `[workspace.package]`.
- Runtime: edition 2024, `rust-version = 1.90`, iced 0.14, rusqlite (bundled), reqwest.

## Layering

```
main.rs ──► app/            orchestration, root state, tasks, shutdown
              │
              ├─► ui/       iced presentation only (no business logic)
              └─► workspaces/, docker/, git/, n8n/, …   domain services
                        │
                        └─► core/   config, models, paths, locks, templates
```

Strict rule: **business logic never lives in `ui/`**, and **presentation never
lives in `app/` or the domain modules**. `ui/screens/*` are self-contained TEA
units (`State` + `Message` + `update` + `view`); `app/` routes messages and owns
services.

## Startup / shutdown

`main.rs` is the only entry sequence:

1. `core/filelock.rs::acquire_single_instance_lock()` — a second instance prints
   a message and exits `SUCCESS`.
2. `docker/manager.rs::resolve_docker_command()` — locate the Docker CLI.
3. `monitoring/bootstrap.rs::bootstrap_logging()` — tracing + event journal.
4. `core/config.rs::ConfigStore::new(paths::launcher_db())` — open/migrate
   `launcher.db`. An unreadable file is renamed `launcher.db.corrupt-<ts>` and
   the run stops (never treated as first launch).
5. `app::prompt_first_launch()` when the config is empty (inline, on the
   launcher page), then the iced application opens.
6. Shutdown — window close, Ctrl-C or `close_session()` — runs
   `workspaces/close.rs::stop_with_sync()` for every running workspace
   (export → git push → `docker compose down`), logs the closing bracket, closes
   the store.

`--self-test` proves the iced window can open: it builds a throwaway config in a
temp dir and exits without touching real state.

## Module map

| Path | Owns |
|------|------|
| `main.rs` | Entry sequence above; CLI flags. |
| `app/mod.rs` | Root `LauncherState`, message routing, service wiring, signal handlers. |
| `app/lifecycle.rs` | Ordered shutdown, GUI availability, session duration. |
| `app/tasks.rs` | Every blocking call (`spawn_blocking`), async ops, `workspace_op`. |
| `app/settings.rs` | Inline settings state (no separate screen). |
| `core/config.rs` | `ConfigStore` over SQLite: `AppConfig`, `Workspace` CRUD, transactions, backups. |
| `core/models.rs` | Domain types: `Workspace`, `WorkspaceState`, `DbMode`, `GitConfig`, constants. |
| `core/paths.rs` | Platform dirs: `config_dir()`, `launcher_db()`, `logs_dir()`, `workspace_runtime_dir()`. |
| `core/filelock.rs` | Single-instance lock (`launcher.lock`). |
| `core/first_launch.rs` | Toolkit-free first-launch decision rules. |
| `core/templates.rs` | Embedded template rendering (`include_str!` assets). |
| `docker/compose.rs` | Compose rendering: `render_compose()`, `render_remote_compose()`, `n8n-ws-<id>`. |
| `docker/manager.rs` | `DockerManager`, `docker compose` wrapper, CLI resolution. |
| `git/manager.rs` | `dev` branch convention, per-workspace reentrant lock, add/commit/push/pull, `sync_git()`. |
| `github/api.rs` | REST client for repos, workflow runs (CI status). |
| `github/auth.rs` | Token resolution (**stub**: always `None`). |
| `n8n/api.rs` | Public/private API calls, cookie session, readiness polling. |
| `n8n/owner.rs` | Owner bootstrap via `/rest/owner/setup`, `/rest/login`, `/rest/api-keys`. |
| `n8n/workflows.rs` | `import_all()` (dir → instance). |
| `n8n/exports.rs` | `export_all()` payload whitelist, `n8nPipelines/<name>-<id>.json`, root mirror, cleanup regex. |
| `n8n/scopes.rs` | API scopes for the legacy path. |
| `database/layout.rs` | Detect `db/migrations/` or `db/schema.sql`; pick `MANAGED`/`NONE`. |
| `database/migrations.rs` | Create data DB, apply SQL through `compose exec` (idempotent). |
| `database/credentials.rs` | Generated DB credentials. |
| `monitoring/store.rs` | `EventStore` (SQLite journal in `logs_dir()`). |
| `monitoring/events.rs` | `Event` types. |
| `monitoring/redaction.rs` | Secret redaction (`Regex`) before anything is logged. |
| `monitoring/layer.rs` | tracing layer feeding the journal. |
| `monitoring/bootstrap.rs` | Logging bootstrap (**known gap**: `capture_exceptions()` is a no-op). |
| `platform/ports.rs` | Free-port suggestion/check. |
| `platform/browser.rs` | Open the instance URL. |
| `platform/updater.rs` | Release check/download. |
| `platform/update_flow.rs` | `UpdateController`, injected callbacks (check → offer → install). |
| `remote/ssh.rs` | SSH exec + atomic remote write (`.tmp` + `mv -f`); **`scp()` returns "Not implemented"**. |
| `remote/deploy.rs` | `install_server()`, generated `post-receive` hook + `deploy.py`, six injected scopes. |
| `workspaces/manager.rs` | `WorkspaceManager`: lifecycle controller (`create`/`start`/`stop`/`publish`, `ensure_running`, status). |
| `workspaces/status.rs` | Toolkit-free card rules: `can_start`/`can_stop`/`can_open`, `primary_action`, `card_actions`, French labels, `StatusTone`. |
| `workspaces/status_data.rs` | Aggregated `GitStatus` / `CiStatus` / DB / server structs; hand-written `Debug` so tokens never leak. |
| `workspaces/ci.rs` | CI harness for a workspace repo (generated `.github/workflows/n8n-ci.yml`). |
| `workspaces/close.rs` | `stop_with_sync()`: export → git push → stop, plus shutdown reporting. |
| `workspaces/dialogs.rs`, `workspaces/errors.rs` | In-card dialog state, error mapping. |
| `ui/mod.rs` | iced presentation root: components, icons, ids, screens, shell, theme. |
| `ui/shell.rs` | Header/content/footer frame. Pure presentation. |
| `ui/screens/*` | `workspaces`, `settings`, `journal`, `wizard` — one TEA module per face. |
| `ui/theme/` | Tokens (`Spacing`, `FontSize`) and palette. |

## Data flow for one workspace action

```
ui message ──► app::update ──► app/tasks.rs::workspace_op (spawn_blocking)
                                     │
                                     ├─► workspaces/manager.rs (lifecycle)
                                     │      ├─► docker/manager.rs (compose)
                                     │      ├─► n8n/* (import/export/owner)
                                     │      ├─► git/manager.rs (sync)
                                     │      └─► database/migrations.rs
                                     └─► monitoring/store.rs (event)
       ◄── status_data / status::card_actions ── ui/screens/workspaces
```

State is written to `launcher.db` through `ConfigStore`; the UI never touches
SQLite directly. All logging goes through tracing + `monitoring`, where
`redaction.rs` scrubs secrets first.

## Invariants to respect when changing code

- **Single page UI.** No route, no full-screen modal, no overlay: every aspect
  (git, DB, CI, server, monitoring) is a face of the workspace card, driven by
  state. See the UI/UX section of `AGENTS.md`.
- **Blocking work goes through `spawn_blocking`** (`app/tasks.rs::blocking`).
- **`dev` is the work/CI branch**; `main` only exists on the server bare repo.
- **Generated artefacts are marker-commented and must not be hand-edited**:
  `.github/workflows/n8n-ci.yml`, the remote `post-receive` hook, `deploy.py`,
  and anything produced from `core/templates.rs`.
- **Compose project names are pinned** as `n8n-ws-<id>` on every lifecycle call.
- **Cleanup of exported workflow files is restricted** to
  `EXPORT_NAME_RE = .+-\d+\.json$`.
- **Secrets never reach logs**: use `status_data`'s hand-written `Debug` and
  `redaction.rs`.

## Tests

| Command | Scope |
|---------|-------|
| `cargo test --workspace --all-features` | 142 unit tests, no external deps |
| `cargo test --test docker_integration` | 3 tests, needs a Docker daemon (auto-skip) |
| `cargo fmt --check && cargo clippy --workspace --all-features -- -D warnings` | lint gate (matches CI) |
| `dist/n8n-launcher --self-test` | iced window smoke test (Xvfb on Linux CI) |

Run everything from `rust/n8n-launcher-workspace/`.
