#!/usr/bin/env bash
# Banc d'essai visuel du launcher (dev only).
#
# Lance le binaire debug avec le pont iced-mcp dans un bac à sable complet :
#   - config SQLite, workspaces et journaux isolés dans $SANDBOX (XDG_*) ;
#   - `docker` remplacé par un bouchon qui n'appelle jamais le vrai daemon ;
#   - config pré-remplie par `examples/seed_dev_config.rs` (N workspaces STOPPED).
#
# Pourquoi : vérifier l'UI (double-clic, flips de carte, captures d'écran) sans
# toucher à la configuration réelle, aux vrais workspaces ni à Docker.
#
# Usage :
#   scripts/dev-visual.sh [--workspaces N] [--fresh] [--] [args du launcher]
#
# Variables :
#   SANDBOX   racine du bac à sable (défaut : ${TMPDIR:-/tmp}/n8n-launcher-visual)
#   ICED_MCP  forcé à 1 (le pont doit être joignable par l'agent)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORKSPACE_DIR="$ROOT/rust/n8n-launcher-workspace"
CRATE_DIR="$WORKSPACE_DIR/n8n-launcher"
SANDBOX="${SANDBOX:-${TMPDIR:-/tmp}/n8n-launcher-visual}"
COUNT=2
FRESH=0

while [ $# -gt 0 ]; do
  case "$1" in
    --workspaces) COUNT="${2:?--workspaces attend un nombre}"; shift 2 ;;
    --fresh) FRESH=1; shift ;;
    --) shift; break ;;
    *) break ;;
  esac
done

# Garde-fou : on ne supprime que dans un dossier explicitement nommé bac à sable.
case "$SANDBOX" in
  ""|"/"|"$HOME") echo "SANDBOX refusé : $SANDBOX" >&2; exit 2 ;;
esac
if [ "$FRESH" = "1" ]; then
  rm -rf "$SANDBOX"
fi

export XDG_CONFIG_HOME="$SANDBOX/config"
export XDG_DATA_HOME="$SANDBOX/data"
export XDG_CACHE_HOME="$SANDBOX/cache"
export N8N_LAUNCHER_VISUAL_WORK_DIR="$SANDBOX/work"
mkdir -p "$SANDBOX/bin" "$N8N_LAUNCHER_VISUAL_WORK_DIR" \
  "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"

# --- Bouchon `docker` : aucun effet, jamais le vrai daemon -------------------
# `up` échoue volontairement : une « Ouverture » de workspace ne démarre donc
# aucun conteneur et n'ouvre aucun navigateur, mais l'erreur reste visible.
cat > "$SANDBOX/bin/docker" <<EOF
#!/bin/sh
echo "\$@" >> "$SANDBOX/docker-calls.log"
case "\$1" in
  --version) echo "Docker version 0.0.0 (bouchon bac à sable)"; exit 0 ;;
  info) exit 0 ;;
  ps) exit 0 ;;
  compose)
    shift
    while [ \$# -gt 0 ]; do
      case "\$1" in
        -f|-p|--format) shift 2 ;;
        *) break ;;
      esac
    done
    case "\$1" in
      ps) exit 0 ;;
      config) exit 0 ;;
      up) echo "bac à sable : docker désactivé" >&2; exit 1 ;;
      down) exit 0 ;;
      exec) cat > /dev/null; exit 0 ;;
    esac
    ;;
esac
exit 1
EOF
chmod +x "$SANDBOX/bin/docker"
export PATH="$SANDBOX/bin:$PATH"

# --- Config de départ -------------------------------------------------------
LAUNCHER_DB="$XDG_CONFIG_HOME/n8n-launcher/launcher.db"
if [ ! -f "$LAUNCHER_DB" ]; then
  ( cd "$CRATE_DIR" && cargo run --quiet --example seed_dev_config -- "$COUNT" )
fi

# --- Lancement --------------------------------------------------------------
( cd "$WORKSPACE_DIR" && cargo build --quiet --features dev-mcp )
export ICED_MCP=1
exec "$WORKSPACE_DIR/target/debug/n8n-launcher" "$@"
