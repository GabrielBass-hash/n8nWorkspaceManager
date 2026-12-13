#!/usr/bin/env python3
"""Shim de compatibilité MCP pour `rust-mcp-server` 0.4.1.

Problème
--------
`rust-mcp-server` 0.4.1 (rmcp 3.1) ne renvoie pas les champs de cache
`ttlMs` / `cacheScope` (SEP-2549) dans les résultats `tools/list`,
`resources/list`, `resources/templates/list` et `prompts/list`.

opencode v2 les valide comme **requis** et rejette la connexion avec :

    Invalid result for tools/list:
      ttlMs     expected number, received undefined
      cacheScope expected one of "public"|"private"

Les serveurs récents (rmcp >= 3.8, ex. `iced-mcp`) les émettent
systématiquement (`ttlMs: 0`, `cacheScope: "private"`), d'où la différence.

Ce que fait ce shim
-------------------
Il se place entre le client MCP et le vrai serveur (stdio → stdio) et ajoute
`ttlMs: 0` et `cacheScope: "private"` aux seuls résultats de listage qui les
omettent. Il ne touche à rien d'autre : ni les ids, ni les schémas d'outils,
ni les notifications, ni le stderr du serveur.

Usage
-----
    rust-tools-shim.py <commande> [arguments...]

Exemple (voir `.vscode/mcp.json`) :

    python3 scripts/mcp/rust-tools-shim.py \
        .opencode/mcp/rust-mcp-server/bin/rust-mcp-server \
        --workspace rust/n8n-launcher-workspace

À supprimer dès que `rust-mcp-server` embarque rmcp >= 3.8.
"""

from __future__ import annotations

import json
import subprocess
import sys
import threading

# Clés de listage dont le schéma MCP exige les indications de cache.
LIST_KEYS = ("tools", "resources", "resourceTemplates", "prompts")
CACHE_HINTS = {"ttlMs": 0, "cacheScope": "private"}


def inject(message: dict) -> dict:
    """Ajoute les indications de cache manquantes à un résultat de listage."""
    result = message.get("result")
    if not isinstance(result, dict):
        return message
    if not any(key in result for key in LIST_KEYS):
        return message

    changed = False
    for key, value in CACHE_HINTS.items():
        if key not in result:
            result[key] = value
            changed = True
    return message if changed else message


def pump_server_to_client(stream_in, stream_out) -> None:
    """Serveur → client : réécrit les réponses, laisse tout le reste intact."""
    try:
        for raw in stream_in:
            line = raw.rstrip(b"\r\n")
            if not line.strip():
                continue
            try:
                message = json.loads(line)
            except json.JSONDecodeError:
                # Ce n'est pas du JSON-RPC (log sauvage) : on relaie tel quel.
                stream_out.write(raw)
                stream_out.flush()
                continue

            if isinstance(message, dict):
                message = inject(message)

            stream_out.write(
                json.dumps(message, separators=(",", ":")).encode() + b"\n"
            )
            stream_out.flush()
    except (BrokenPipeError, ValueError):
        # Le client a fermé le tube : plus rien à relayer.
        pass


def pump_client_to_server(stream_in, stream_out) -> None:
    """Client → serveur : relais brut, sans réécriture."""
    try:
        for raw in stream_in:
            stream_out.write(raw)
            stream_out.flush()
    except (BrokenPipeError, ValueError):
        # Le serveur est mort : le thread de sortie signalera la fin.
        pass


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2

    child = subprocess.Popen(
        argv[1:],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=None,  # hérité : les logs du serveur restent visibles
        bufsize=0,
    )

    upstream = threading.Thread(
        target=pump_server_to_client,
        args=(child.stdout, sys.stdout.buffer),
        daemon=True,
    )
    downstream = threading.Thread(
        target=pump_client_to_server,
        args=(sys.stdin.buffer, child.stdin),
        daemon=True,
    )
    upstream.start()
    downstream.start()

    try:
        # Cas normal : le client garde stdin ouvert, on attend son EOF.
        downstream.join()
    except KeyboardInterrupt:
        child.terminate()

    # EOF côté client = fin de session : on ferme stdin de l'enfant (arrêt
    # propre prévu par le protocole), puis on escalade s'il ne sort pas.
    try:
        child.stdin.close()
    except (BrokenPipeError, ValueError, OSError):
        pass

    try:
        code = child.wait(timeout=5)
    except subprocess.TimeoutExpired:
        child.terminate()
        try:
            code = child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            code = child.wait()

    upstream.join(timeout=2)
    return code if isinstance(code, int) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
