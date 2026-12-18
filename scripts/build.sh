#!/usr/bin/env bash
# Build du binaire release n8n-launcher, le copie dans dist/ avec un nom
# versionné, génère le fichier de checksums SHA256 et lance le --self-test.
#
# Usage: bash scripts/build.sh
#
# Artefact produit : dist/n8n-launcher-<version>-<os>-<arch>(.exe)
# Checksum         : dist/n8n-launcher-<version>-SHA256SUMS.txt
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORKSPACE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

cd "${WORKSPACE_DIR}"

# --- Version (single source of truth : workspace Cargo.toml) ---
VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
if [ -z "$VERSION" ]; then
  echo "Impossible de lire la version depuis Cargo.toml" >&2
  exit 1
fi

# --- OS / arch pour le nom de l'artefact ---
SYSTEM="$(uname -s)"
MACHINE="$(uname -m)"
case "${SYSTEM}" in
    Darwin)  ARTIFACT_OS="macos" ;;
    Linux)   ARTIFACT_OS="linux" ;;
    MINGW*|MSYS*|CYGWIN*|Windows*) ARTIFACT_OS="windows" ;;
    *)       echo "Système non reconnu : ${SYSTEM}" >&2; exit 1 ;;
esac

case "${MACHINE}" in
    x86_64|amd64) ARTIFACT_ARCH="x64" ;;
    aarch64|arm64) ARTIFACT_ARCH="arm64" ;;
    *) ARTIFACT_ARCH="${MACHINE}" ;;
esac

EXT=""
if [ "${ARTIFACT_OS}" = "windows" ]; then EXT=".exe"; fi

BINARY_NAME="n8n-launcher-${VERSION}-${ARTIFACT_OS}-${ARTIFACT_ARCH}${EXT}"
CHECKSUM_NAME="n8n-launcher-${VERSION}-SHA256SUMS.txt"

echo "=== Build release n8n-launcher v${VERSION} (${ARTIFACT_OS}/${ARTIFACT_ARCH}) ==="
cargo build --release --locked

echo "=== Copie du binaire versionné dans dist/ ==="
mkdir -p "${WORKSPACE_DIR}/dist"
cp "${WORKSPACE_DIR}/target/release/n8n-launcher" "${WORKSPACE_DIR}/dist/${BINARY_NAME}"
if [[ -f "${WORKSPACE_DIR}/target/release/n8n-launcher.exe" ]]; then
  cp "${WORKSPACE_DIR}/target/release/n8n-launcher.exe" "${WORKSPACE_DIR}/dist/${BINARY_NAME}"
fi

echo "=== Checksum SHA256 ==="
(
  cd "${WORKSPACE_DIR}/dist"
  sha256sum "${BINARY_NAME}" > "${CHECKSUM_NAME}"
  cat "${CHECKSUM_NAME}"
)

# --- .dmg macOS (double-clic pour installation interne) ---
if [ "${ARTIFACT_OS}" = "macos" ]; then
  DMG_NAME="n8n-launcher-${VERSION}-${ARTIFACT_OS}-${ARTIFACT_ARCH}.dmg"
  echo "=== Création du .dmg : ${DMG_NAME} ==="
  TMP_DMG_DIR="${WORKSPACE_DIR}/dist/.dmg-staging"
  rm -rf "${TMP_DMG_DIR}"
  mkdir -p "${TMP_DMG_DIR}/n8n-launcher.app/Contents/MacOS"
  cp "${WORKSPACE_DIR}/dist/${BINARY_NAME}" "${TMP_DMG_DIR}/n8n-launcher.app/Contents/MacOS/n8n-launcher"
  chmod +x "${TMP_DMG_DIR}/n8n-launcher.app/Contents/MacOS/n8n-launcher"
  cat > "${TMP_DMG_DIR}/n8n-launcher.app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>n8n-launcher</string>
  <key>CFBundleDisplayName</key><string>n8n-launcher</string>
  <key>CFBundleIdentifier</key><string>com.n8n.launcher</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>n8n-launcher</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
  hdiutil create -volname "n8n-launcher-${VERSION}" -srcfolder "${TMP_DMG_DIR}" -ov -format UDZO "${WORKSPACE_DIR}/dist/${DMG_NAME}" >/dev/null
  rm -rf "${TMP_DMG_DIR}"
  (
    cd "${WORKSPACE_DIR}/dist"
    sha256sum "${DMG_NAME}" >> "${CHECKSUM_NAME}"
    cat "${CHECKSUM_NAME}"
  )
  echo "=== DMG créé : ${WORKSPACE_DIR}/dist/${DMG_NAME} ==="
fi

echo "=== Smoke test --self-test ==="
if [ "${ARTIFACT_OS}" = "linux" ]; then
  if command -v Xvfb >/dev/null 2>&1; then
    Xvfb :99 -screen 0 1024x768x24 >/dev/null 2>&1 &
    XVFB_PID=$!
    export DISPLAY=:99
    sleep 1
    trap 'kill $XVFB_PID 2>/dev/null || true' EXIT
  else
    echo "Xvfb non disponible, le self-test peut échouer sans affichage." >&2
  fi
fi
"${WORKSPACE_DIR}/dist/${BINARY_NAME}" --self-test

echo "=== Terminé : ${WORKSPACE_DIR}/dist/${BINARY_NAME} ==="
echo "Checksum : ${WORKSPACE_DIR}/dist/${CHECKSUM_NAME}"
if [ "${ARTIFACT_OS}" = "macos" ]; then
  echo "DMG      : ${WORKSPACE_DIR}/dist/n8n-launcher-${VERSION}-macos-${ARTIFACT_ARCH}.dmg"
fi
echo "Vérifier avec : sha256sum -c ${CHECKSUM_NAME}"
