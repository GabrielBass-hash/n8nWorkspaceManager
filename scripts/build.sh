#!/usr/bin/env bash
# Point d'entrée depuis la racine du dépôt : délègue au script de build du
# workspace Rust, qui est la source de vérité (nom versionné, checksums,
# self-test).
#
# Usage: bash scripts/build.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
WORKSPACE_DIR="${ROOT_DIR}/rust/n8n-launcher-workspace"

exec bash "${WORKSPACE_DIR}/scripts/build.sh" "$@"
