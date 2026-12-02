#!/usr/bin/env bash
# Build du binaire release et s'assure que Chromium est disponible pour le
# mode "application de bureau" (fenêtre n8n sans barre de recherche).
#
# Usage: bash scripts/build.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORKSPACE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

cd "${WORKSPACE_DIR}"

echo "=== Build release n8n-launcher ==="
cargo build --release --locked

echo "=== Vérification / installation de Chromium ==="
SYSTEM="$(uname -s)"

ensure_chromium_macos() {
    # Emplacements connus de Chromium sur macOS.
    local candidates=(
        "/Applications/Chromium.app/Contents/MacOS/Chromium"
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    )
    for c in "${candidates[@]}"; do
        if [[ -x "${c}" ]]; then
            echo "Chromium/Chrome trouvé : ${c}"
            return 0
        fi
    done

    if command -v brew >/dev/null 2>&1; then
        echo "Installation de Chromium via Homebrew..."
        brew install --cask chromium || {
            echo "Échec de l'installation Homebrew, tentative de téléchargement direct..." >&2
            return 1
        }
    else
        echo "Homebrew non installé. Installez Chromium manuellement : https://www.chromium.org/getting-involved/download-chromium" >&2
        return 1
    fi
}

ensure_chromium_linux() {
    if command -v chromium >/dev/null 2>&1 || command -v chromium-browser >/dev/null 2>&1; then
        echo "Chromium trouvé dans le PATH."
        return 0
    fi

    if command -v apt-get >/dev/null 2>&1; then
        echo "Installation de Chromium via apt..."
        sudo apt-get update -qq && sudo apt-get install -y -qq chromium-browser
    elif command -v dnf >/dev/null 2>&1; then
        sudo dnf install -y chromium
    elif command -v pacman >/dev/null 2>&1; then
        sudo pacman -S --noconfirm chromium
    else
        echo "Aucun gestionnaire de paquet reconnu. Installez Chromium manuellement." >&2
        return 1
    fi
}

ensure_chromium_windows() {
    if command -v chrome >/dev/null 2>&1 || command -v chromium >/dev/null 2>&1; then
        echo "Chrome/Chromium trouvé dans le PATH."
        return 0
    fi
    echo "Chromium non trouvé sur Windows. Installez-le manuellement : https://www.chromium.org/getting-involved/download-chromium" >&2
    return 1
}

case "${SYSTEM}" in
    Darwin) ensure_chromium_macos ;;
    Linux)  ensure_chromium_linux ;;
    MINGW*|MSYS*|CYGWIN*|Windows*) ensure_chromium_windows ;;
    *)      echo "Système non reconnu : ${SYSTEM}" ;;
esac

echo "=== Copie du binaire dans dist/ ==="
mkdir -p "${WORKSPACE_DIR}/dist"
cp "${WORKSPACE_DIR}/target/release/n8n-launcher" "${WORKSPACE_DIR}/dist/n8n-launcher"

echo "=== Terminé : ${WORKSPACE_DIR}/dist/n8n-launcher ==="
