# n8n-launcher — Agent Instructions

## Quick Reference

| Command | Purpose |
|---------|---------|
| `cargo test --workspace --all-features` | Run all 142 unit tests |
| `cargo test --test docker_integration` | Run 3 Docker integration tests (needs Docker daemon) |
| `cargo build --release` | Release build (default `gui` feature enabled) |
| `bash scripts/build.sh` | Build + versioned binary in `dist/` + SHA256 + `--self-test` |
| `cargo fmt --check && cargo clippy --workspace --all-features -- -D warnings` | Lint (matches CI) |
| `cargo nextest run --workspace --all-features` | Tests (nextest, isole chaque test, exclut les intégrations Docker) |
| `cargo deny check` | Licences, doublons, sources, advisories (cargo-deny) |
| `cargo machete` | Dépendances déclarées mais inutilisées |
| `bacon` | Boucle locale alignée sur le gate CI (clippy / nextest / deny) |
| `dist/n8n-launcher --self-test` | Smoke-test built binary (needs display/Xvfb on Linux) |
| `bash scripts/dev-visual.sh [--workspaces N] [--fresh]` | Banc d'essai visuel isolé (sandbox, docker stub, git+CI/CD prêt, ICED_MCP=1) |

## Project Structure

```
n8n-launcher/                   # Single crate, single binary
├── Cargo.toml                  # version.workspace = true, publish = false
├── assets/
│   ├── icons/*.svg
│   └── browser/n8n-theme.css
├── src/
│   ├── app/                    # iced shell, signals, first-launch wizard
│   ├── core/                   # config, models, paths, filelock, templates
│   ├── database/               # credentials, migrations, layout
│   ├── docker/                 # compose rendering, CLI wrapper
│   ├── git/                    # per-workspace git ops (dev branch, reentrant lock)
│   ├── github/                 # REST client, token resolution (stub)
│   ├── monitoring/             # EventStore (SQLite), redaction, bootstrap
│   ├── n8n/                    # HTTP client, owner bootstrap, scopes, import/export
│   ├── platform/               # ports, updater, update_flow (injected callbacks)
│   ├── remote/                 # SSH, generated hook/deploy.py, server status
│   ├── ui/                     # iced components, screens, theme, icons
│   └── workspaces/             # lifecycle controller, status, close, CI harness
├── examples/
│   └── seed_dev_config.rs      # Générateur de données de démo (bare repo git, workflows, CI)
├── tests/
│   └── docker_integration.rs   # 3 tests; auto-skips without Docker daemon
Cargo.toml                      # version = "6.0.0" (workspace, single source of truth)
Cargo.lock
deny.toml
bacon.toml
fuzz/
scripts/
└── build.sh
.github/
└── workflows/
    ├── rust.yml
    └── release.yml
```

## Key Conventions

- **Single workspace crate** — `n8n-launcher` is both library and binary; `default = ["gui"]` so `cargo build` produces runnable GUI
- **Version lives in** `Cargo.toml` `[workspace.package]` — bump by hand; release.yml compares to last `v<version>` tag
- **All paths are relative to workspace root** (repo root) in CI and scripts
- **Pre-commit runs from repo root** but executes inside workspace directory (see `.pre-commit-config.yaml`)
- **French labels** in status/enum strings (`workspaces/status.rs`, CI rationale) — intentional for target audience
- **Generated files are marker-commented** — CI harness (`.github/workflows/n8n-ci.yml`), remote hook/deploy.py, templates — do not edit by hand

## 🔴 Règle impérative — réflexe visuel automatique sur toute modif UI/UX

Toute modification qui touche à l'interface utilisateur (`src/ui/`,
`src/app/` côté présentation, cartes, flips, aspects, boutons, notices,
filtres, palette, taille de carte, …) doit déclencher systématiquement,
**avant de considérer la modification comme terminée** :

1. **Lancer le bac à sable visuel** :
   ```bash
   bash scripts/dev-visual.sh --fresh
   ```
2. **Reproduire le flux utilisateur concerné** (création, démarrage, flip
   d'aspect, filtre, erreur, …) dans le bac à sable isolé.
3. **Vérifier visuellement** (via `snapshot` / `screenshot` / `state` du pont
   `iced-mcp`) qu'aucune page, modal ou overlay n'apparaît, et que la carte
   garde une taille fixe à chaque flip.
4. **Confirmer que les contraintes UI/UX (§1–5) sont respectées.**

Si la vérification visuelle n'a pas été effectuée ou échoue, la modification
n'est pas terminée : il faut corriger et re-tester dans le bac à sable.

Détail complet de la procédure : voir section
"Tests visuels par IA — banc d'essai UI/UX" plus bas dans ce document.

## Testing

- **Unit tests** (`cargo test --lib --workspace --all-features`): 142 tests, fast, no external deps
- **Integration tests** (`cargo test --test docker_integration`): 3 tests, require Docker daemon; auto-skip if unavailable; Windows skipped for lifecycle test
- **CI order**: `lint` → `test` (matrix ubuntu/macos/windows) → `integration` (ubuntu) → `release-smoke` (matrix)
- **`--self-test`** proves iced window can open; CI runs it on built binary on all three OS (Xvfb on Linux)
- **Tests visuels** (`bash scripts/dev-visual.sh`): banc d'essai isolé avec `ICED_MCP=1` + feature `dev-mcp` (alias `agent`) pour vérifier l'UI sans Docker ni config réelle (voir section ci-dessous).

## Common Gotchas

| Issue | Explanation |
|-------|-------------|
| `gui` feature is default | Binary without `--features gui` fails with "GUI feature not enabled" |
| `--self-test` needs display | Linux headless CI uses Xvfb; local Linux may need `export DISPLAY=:99` |
| Config unreadable → backup + exit | `ConfigStore::backup_unreadable()` renames to `launcher.db.corrupt-<ts>`; never treated as first launch |
| Single-instance lock | Second process prints message and exits cleanly (ExitCode::SUCCESS) |
| `github/auth.rs::resolve_github_token()` returns `None` | Stub — no `gh auth token` fallback yet |
| `remote/ssh.rs::scp()` returns `"Not implemented"` | SSH exec + atomic write work; SCP copy does not |
| Two scope lists diverge | `n8n/scopes.rs` (legacy) vs `remote/deploy.rs` (injected six scopes) — must match per comment |
| `workspaces/manager.rs::server_execution_status()` returns `""` | Remote script vocab exists; launcher read not implemented |
| `monitoring/bootstrap.rs::capture_exceptions()` is no-op | Uncaught exceptions not funnelled to journal |
| First-launch wizard writes nothing | `app::prompt_first_launch()` returns `Ok(false)` without config; toolkit-free rules exist in `core/first_launch.rs` |

## Development Workflow

1. **Edit code** in `n8n-launcher/src/`
2. **Run tests**: `cargo nextest run --workspace --all-features` (ou `cargo test --workspace --all-features` si nextest absent). Les intégrations Docker/SSH sont exclues du run standard et passent dans le job CI `integration`.
3. **Lint**: `cargo fmt --check && cargo clippy --workspace --all-features --all-targets -- -D warnings`
4. **Dépendances**: `cargo machete` (aucune dépendance déclarée mais inutilisée)
5. **Licences/sécurité**: `cargo deny check`
6. **Boucle locale** (optionnel): `bacon` rejoue exactement le gate CI (clippy → nextest → deny). Désactiver `rust-analyzer.checkOnSave` quand bacon tourne (verrou `target/` partagé).
7. **Build release**: `cargo build --release` (or `bash scripts/build.sh` for versioned artifact)
8. **Verify**: `dist/n8n-launcher --self-test`

## CI Notes

- **Rust toolchain**: stable via `dtolnay/rust-toolchain@stable` (auto-updates)
- **Cache keys** include `Cargo.lock` hash
- **Jobs CI**: `lint` (fmt + clippy + machete), `test` (nextest, 3 OS), `integration` (Docker, ubuntu), `deny` (licences/sources/advisories), `msrv` (rust-version 1.92), `coverage` (llvm-cov, lib), `release-smoke` (build + --self-test, 3 OS)
- **Release gate**: `cargo audit` must pass (job `audit` in release.yml)
- **Artifacts**: versioned binary per OS + `SHA256SUMS.txt` uploaded to GitHub Release on tag `v<version>`
- **Branch strategy**: `dev` is work/CI branch; `main` only on server bare repo (publish pushes `dev → main`)

## Useful Entrypoints

- `main.rs` — full startup/shutdown sequence
- `app/mod.rs` — iced shell, signal handlers, `close_session()`
- `workspaces/manager.rs` — workspace lifecycle controller
- `workspaces/status.rs` — toolkit-free status decisions (can_start/stop/open, primary_action, card_actions)
- `core/config.rs` — `ConfigStore` (SQLite), `AppConfig`, `Workspace` models
- `docker/manager.rs` — `DockerManager`, `resolve_docker_command()`
- `platform/update_flow.rs` — `UpdateController` (injected callbacks for check/offer/download/install)


## UI/UX Constraints — Single-Page Launcher + State-Driven Flip Cards

**Mandatory** design rule for the entire iced GUI, and in particular for any
new feature tied to an n8n workspace (git, DB, CI/CD, auto-server, monitoring,
credentials, remote/deploy, …).

### 1. Single page: the launcher

- The main view is the **only** persistent screen. Workspaces, global settings,
  errors, first-launch, updates, logs — everything is reachable from it.
- No navigation stack, no secondary routes, no "settings" / "about" / "logs" /
  "db" / "ci" pages. No placeholder / "coming soon" screens either: a
  not-yet-ready feature is either absent or rendered as an explicit empty
  state inside the relevant card.
- **No overlays. No modals. No compromises.** Nothing is allowed to "fall back"
  to a scrollable overlay, a popup, or a separate screen — not even long logs
  or raw dumps. All information **must** fit inside the card, even if that
  requires a multi-step flow within the card face (see §3).

### 2. The workspace card is the single container

Each workspace is rendered as a **multi-face card**:

- **Front face (default)**: workspace identity, status, primary action, and a
  row of **aspect buttons** (`Git`, `DB`, `CI/CD`, `Server`, `Monitoring`, …).
- **Aspect faces**: clicking an aspect button **flips the card** to the matching
  face. That face holds **both state and configuration** for the aspect.
  Configuration happens *inside* the face — the user never leaves the card.
- **Back**: explicit button (+ Escape) to return to the front face. Flip is
  **explicit**, never hover-only, and flip state is **local per card**.
- **Fixed size on flip**: a card keeps the same dimensions whatever face is
  shown. Flipping must **not** resize the card — the front face, every aspect
  face, and the back all share one fixed width/height (plus identical padding,
  border and radius), so there is **no layout jump** when the user flips.
- **Frozen card design**: the card design (size, spacing, borders, colors,
  font sizes, aspect-button row) is locked. Do not change it without updating
  this section; every aspect face must reuse the same card shell.

### 3. Aspect faces are state-driven, multi-step if needed

An aspect face is **not** a single static view. It is a small state machine
whose current step is derived from the workspace state. Same button, several
possible faces — all rendered inside the card, no navigation, no overlay.

Normative example — the **Git** aspect:

| Workspace state | Git face shows |
|---|---|
| No remote access (missing token / `gh` / SSH) | Prompt to configure credentials **inside the face** |
| Credentials OK, but no repo | Offer to **create/init the repo**, inline |
| Repo present, credentials OK | **Full Git state**: branch, remote, dirty/clean, ahead/behind, and action buttons (commit / push / pull / …) |

Aspect faces may chain multiple inline steps (e.g. *missing token → token form →
token saved → back to repo state*) without ever leaving the card. Long content
(logs, diffs, raw output) is paginated or windowed **within the face**, not
escaped to an overlay.

### 4. Normative rule for any future aspect

Any new workspace-bound feature **must**:

1. Add an **aspect button** on the front face of the relevant card.
2. Implement a **dedicated face** (a small state machine as in §3) holding
   state + config + actions for that aspect.
3. **Never** introduce a page, a full-screen modal, a separate wizard, or an
   overlay for that aspect — no matter how complex. If it doesn't fit, the
   design is wrong, not the rule.

### 5. First-launch inline

`app::prompt_first_launch()` renders its steps **directly on the launcher page**
(inline banner / inline card), never as a separate screen or wizard.

---

## Tests visuels par IA — banc d'essai UI/UX (`scripts/dev-visual.sh`)

**Objectif** : vérifier le flux UI/UX utilisateur (double-clic, flips de carte,
aspects, états de chargement, erreurs, filtres) sans Docker, sans config
réelle et sans fenêtre persistante. Le banc tourne dans un bac à sable isolé
(XDG_*, work dir) et expose le pont `iced-mcp` pour qu'un agent puisse
inspecter et piloter l'application.

### Prérequis

- `ICED_MCP=1` est forcé par le script ; la feature `dev-mcp` (alias `agent`)
  est activée au build (`cargo build --features dev-mcp`).
- Le binaire `iced-mcp` du pont est déjà présent à
  `.opencode/mcp/iced-mcp/bin/iced-mcp`.
- Sur Linux headless : un display est nécessaire (`export DISPLAY=:99` ou Xvfb),
  comme pour `--self-test`.

### Flux d'une vérification visuelle

1. **Lancer le banc** :
   ```bash
   bash scripts/dev-visual.sh --workspaces 2 --fresh
   ```
   - Crée un sandbox `${TMPDIR}/n8n-launcher-visual` (ou `SANDBOX`).
   - Installe un bouchon `docker` qui simule des conteneurs **running** via `docker compose ps --format json` (pas de vrai daemon, `up`/`down`/`exec` réussissent).
   - Seme 2 workspaces STOPPED avec git initialisé, bare repo distant, token GitHub factice, 3 workflows d’exemple et harness CI généré via `examples/seed_dev_config.rs`.
   - Ouvre le launcher avec `ICED_MCP=1`.

2. **Inspecter l'écran** (via `iced-mcp` / le pont iced) :
   - `snapshot` : liste ce qui est à l'écran (ref, kind, texte, id, position,
     taille) — cartes, boutons d'aspect, filtres, notices.
   - `screenshot` / `inspect_point` : pour le canvas et les zones non textuelles
     (icônes SVG, palette de couleurs, bordures).
   - `state` : vérifie l'état interne du `LauncherState` (écran actif,
     workspaces occupés, filtre, recherche…).

3. **Piloter l'UI** (par `text`, `id` ou `ref` — préférer `id`) :
   - `text` : clic sur un libellé visible.
   - `id` : clic sur un bouton d'aspect ou un contrôle par son id.
   - `ref` : clic par référence de snapshot.
   - `wait_for` / `expect_message` : attendre qu'un message d'état apparaisse
     après une action (chargement, erreur, succès).

4. **Vérifier les contraintes UI/UX** (section ci-dessus, §1–5) :
   - Pas de page/modal/overlay : tout doit rester dans la carte.
   - Taille fixe au flip : pas de saut de layout entre les faces.
   - État déduit du workspace (pas de vue statique unique).

5. **Reprendre sur une fixture connue** (feature `dev-mcp`, côté code) :
   `app/mod.rs` expose 5 fixtures réutilisables :
   - `workspaces-vides` — grille vide, aucun workspace.
   - `cartes-demo` — workspaces arrêtés (semailles `dev-visual.sh`).
   - `carte-occupee` — première carte en opération (double-clic inerte).
   - `filtre-en-marche` — filtre « En marche » + recherche non vide.
   - `git-ci-pret` — workspaces avec git initialisé, bare repo distant, token GitHub factice, 3 workflows d'exemple et harness CI prêt (idéal pour tester les flips Git et CI/CD).

6. **Tester les flips Git et CI/CD** (aspect faces) :
   - Cliquer sur le bouton aspect `Git` d'une carte → la carte se retourne sur la face Git montrant : `Token GitHub`, `Dépôt initialisé`, `Remote`, `Branche dev`, `Fichiers propres`.
   - Cliquer sur le bouton aspect `CI/CD` d'une carte → la carte se retourne sur la face CI/CD montrant : `CI active`, `Repo prêt pour CI`, `Harness CI actif`, `Pipelines sélectionnés (3)` avec la liste des 3 workflows (`manual-transform.json`, `schedule-to-email.json`, `webhook-to-db.json`).
   - Cliquer sur `←` (retour) pour revenir à la face avant.
   - Confirmer que la taille de carte reste identique à chaque flip (pas de saut de layout).
   - Confirmer qu'aucune page, modal ou overlay n'apparaît : tout reste dans la carte.

### Ce qui n'est pas couvert (gaps connus)

- `monitoring/bootstrap.rs::capture_exceptions()` est un no-op : les exceptions
  non capturées n'alimentent pas le journal visuel.
- `remote/ssh.rs::scp()` retourne `"Not implemented"` : le flux SCP ne peut pas
  être vérifié visuellement.

### Règles à respecter pour toute modif visuelle

Toute modification de l'interface doit passer par ce banc **avant** d'être
considérée terminée :

1. Ouvrir le banc avec `--fresh` (état propre).
2. Reproduire le flux utilisateur concerné (création, démarrage, flip
   d'aspect, filtre, erreur…).
3. Confirmer qu'aucune page/modal/overlay n'apparaît et que la taille de carte
   reste fixe à chaque flip.
4. Lancer `cargo fmt --check` et `cargo clippy` sur la zone modifiée.
5. Ne pas éditer à la main les artefacts générés (`.github/workflows/n8n-ci.yml`,
   `post-receive`, `deploy.py`, `core/templates.rs`).