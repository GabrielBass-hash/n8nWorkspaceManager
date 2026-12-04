# n8n-launcher — Agent Instructions

## Quick Reference

| Command | Purpose |
|---------|---------|
| `cd rust/n8n-launcher-workspace && cargo test --workspace --all-features` | Run all 142 unit tests |
| `cd rust/n8n-launcher-workspace && cargo test --test docker_integration` | Run 3 Docker integration tests (needs Docker daemon) |
| `cd rust/n8n-launcher-workspace && cargo build --release` | Release build (default `gui` feature enabled) |
| `bash scripts/build.sh` | Build + versioned binary in `dist/` + SHA256 + `--self-test` |
| `cargo fmt --check && cargo clippy --workspace --all-features -- -D warnings` | Lint (matches CI) |
| `dist/n8n-launcher --self-test` | Smoke-test built binary (needs display/Xvfb on Linux) |

## Project Structure

```
n8n-launcher/
├── rust/n8n-launcher-workspace/        # Cargo workspace (resolver=2, edition=2024)
│   ├── Cargo.toml                      # version = "6.0.0" (single source of truth)
│   ├── n8n-launcher/                   # Single crate, single binary
│   │   ├── Cargo.toml                  # version.workspace = true, publish = false
│   │   ├── src/
│   │   │   ├── main.rs                 # Entry: lock → journal → config → GUI → shutdown
│   │   │   ├── app/                    # iced shell, signals, first-launch wizard
│   │   │   ├── core/                   # config, models, paths, filelock, templates
│   │   │   ├── database/               # credentials, migrations, layout
│   │   │   ├── docker/                 # compose rendering, CLI wrapper
│   │   │   ├── git/                    # per-workspace git ops (dev branch, reentrant lock)
│   │   │   ├── github/                 # REST client, token resolution (stub)
│   │   │   ├── monitoring/             # EventStore (SQLite), redaction, bootstrap
│   │   │   ├── n8n/                    # HTTP client, owner bootstrap, scopes, import/export
│   │   │   ├── platform/               # ports, updater, update_flow (injected callbacks)
│   │   │   ├── remote/                 # SSH, generated hook/deploy.py, server status
│   │   │   ├── ui/                     # iced components, screens, theme, icons
│   │   │   └── workspaces/             # lifecycle controller, status, close, CI harness
│   │   └── tests/
│   │       └── docker_integration.rs   # 3 tests; auto-skips without Docker daemon
│   └── scripts/build.sh                # Called by root scripts/build.sh
├── scripts/build.sh                    # Root entry → delegates to workspace script
├── .github/workflows/
│   ├── rust.yml                        # CI: lint → test (matrix) → integration → release-smoke
│   └── release.yml                     # Release: version-check → audit → build → checksum → GH Release
├── .pre-commit-config.yaml             # cargo-fmt, cargo-clippy, cargo-test-lib
└── opencode.json                       # MCP servers, watcher ignores, instructions = ["AGENTS.md"]
```

## Key Conventions

- **Single workspace crate** — `n8n-launcher` is both library and binary; `default = ["gui"]` so `cargo build` produces runnable GUI
- **Version lives in** `rust/n8n-launcher-workspace/Cargo.toml` `[workspace.package]` — bump by hand; release.yml compares to last `v<version>` tag
- **All paths are relative to workspace root** (`rust/n8n-launcher-workspace/`) in CI and scripts
- **Pre-commit runs from repo root** but executes inside workspace directory (see `.pre-commit-config.yaml`)
- **French labels** in status/enum strings (`workspaces/status.rs`, CI rationale) — intentional for target audience
- **Generated files are marker-commented** — CI harness (`.github/workflows/n8n-ci.yml`), remote hook/deploy.py, templates — do not edit by hand

## Testing

- **Unit tests** (`cargo test --lib --workspace --all-features`): 142 tests, fast, no external deps
- **Integration tests** (`cargo test --test docker_integration`): 3 tests, require Docker daemon; auto-skip if unavailable; Windows skipped for lifecycle test
- **CI order**: `lint` → `test` (matrix ubuntu/macos/windows) → `integration` (ubuntu) → `release-smoke` (matrix)
- **`--self-test`** proves iced window can open; CI runs it on built binary on all three OS (Xvfb on Linux)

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

1. **Edit code** in `rust/n8n-launcher-workspace/n8n-launcher/src/`
2. **Run tests**: `cargo test --workspace --all-features`
3. **Lint**: `cargo fmt --check && cargo clippy --workspace --all-features -- -D warnings`
4. **Build release**: `cargo build --release` (or `bash scripts/build.sh` for versioned artifact)
5. **Verify**: `dist/n8n-launcher-<version>-<os>-<arch> --self-test`

## CI Notes

- **Rust toolchain**: stable via `dtolnay/rust-toolchain@stable` (auto-updates)
- **Cache keys** include `Cargo.lock` hash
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