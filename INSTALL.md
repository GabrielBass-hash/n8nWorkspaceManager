# Installation — n8n-launcher (usage interne)

n8n-launcher est distribué en **artefacts versionnés** sur le dépôt GitHub interne
(onglet *Releases*). Chaque release taguée `vX.Y.Z` produit :

| Artefact | Plateforme | Usage |
|---|---|---|
| `n8n-launcher-<version>-macos-x64.dmg` | macOS Intel | Double-clic → glisser `n8n-launcher.app` dans `/Applications` |
| `n8n-launcher-<version>-macos-arm64.dmg` | macOS Apple Silicon | Idem |
| `n8n-launcher-<version>-linux-x64` | Linux | Binaire standalone, exécuter directement |
| `n8n-launcher-<version>-windows-x64.exe` | Windows | Double-clic pour lancer |
| `n8n-launcher-<version>-SHA256SUMS.txt` | Toutes | Checksums SHA256 pour vérifier l'intégrité |

## Prérequis : Docker

n8n-launcher pilote des instances n8n via **Docker Compose**. Docker doit être installé et démarré sur la machine hôte.

- **macOS** : Docker Desktop (Docker.inc)
- **Linux** : Docker Engine (`docker.io` / `docker-ce`) + l'utilisateur ajouté au groupe `docker`
- **Windows** : Docker Desktop

L'application vérifie la présence de Docker au démarrage. Si Docker est absent ou arrêté, un message indique comment y remédier ; l'interface s'ouvre néanmoins mais aucun workspace ne peut démarrer.

---

## macOS — installation via .dmg (recommandé)

1. Télécharger `n8n-launcher-<version>-macos-<arch>.dmg` depuis les Releases internes.
2. Vérifier le checksum :
   ```bash
   sha256sum -c n8n-launcher-<version>-SHA256SUMS.txt
   ```
3. Double-cliquer sur le `.dmg`, puis glisser `n8n-launcher.app` dans `/Applications`.
4. Lancer n8n-launcher depuis le Launchpad ou Spotlight.
5. Au premier lancement, suivre l'assistant (email, mot de passe, dossier de workflows).

> Si macOS bloque l'ouverture (« développeur non identifié »), ouvrir les *Réglages Système > Confidentialité et Sécurité* et cliquer sur « Ouvrez quand même » pour n8n-launcher. En environnement géré par MDM, l'application peut être pré-approuvée par l'équipe IT.

---

## Linux — binaire standalone

1. Télécharger `n8n-launcher-<version>-linux-x64`.
2. Vérifier le checksum :
   ```bash
   sha256sum -c n8n-launcher-<version>-SHA256SUMS.txt
   ```
3. Rendre exécutable et déplacer dans le PATH :
   ```bash
   chmod +x n8n-launcher-<version>-linux-x64
   sudo mv n8n-launcher-<version>-linux-x64 /usr/local/bin/n8n-launcher
   ```
4. Lancer : `n8n-launcher`

---

## Windows — .exe

1. Télécharger `n8n-launcher-<version>-windows-x64.exe`.
2. Vérifier le checksum (PowerShell) :
   ```powershell
   Get-FileHash n8n-launcher-<version>-windows-x64.exe -Algorithm SHA256
   ```
   Comparer avec la valeur dans `n8n-launcher-<version>-SHA256SUMS.txt`.
3. Double-cliquer sur l'exécutable pour lancer.
4. Optionnel : créer un raccourci sur le bureau ou dans le menu Démarrer.

---

## Mise à jour

n8n-launcher inclut un flux de mise à jour qui consulte les Releases internes. Lorsqu'une nouvelle version est disponible, une notification propose de télécharger et installer l'artefact pour votre plateforme, puis de redémarrer l'application.

Pour mettre à jour manuellement : télécharger le nouvel artefact, vérifier le checksum, remplacer l'ancien (ou réinstaller le .dmg/.exe).

---

## Dépannage

| Symptôme | Cause probable | Solution |
|---|---|---|
| « Docker non trouvé » | Docker Desktop absent ou arrêté | Installer/démarrer Docker Desktop, puis relancer n8n-launcher |
| Fenêtre ne s'ouvre pas | Pas d'affichage graphique | n8n-launcher nécessite une session graphique (X11/Wayland/Windows/macOS) |
| Checksum ne correspond pas | Artefact corrompu ou modifié | Re-télécharger depuis les Releases internes, ne pas utiliser l'artefact |

---

## Support

En cas de problème d'installation, contacter l'équipe IT interne avec :
- Votre système d'exploitation et version
- Le fichier `n8n-launcher-<version>-SHA256SUMS.txt` utilisé
- Les logs dans `<répertoire de config>/logs/events.db`
