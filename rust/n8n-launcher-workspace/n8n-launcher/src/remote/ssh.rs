//! SSH primitives for remote deployment and observability.
//! Port de `src/n8n_launcher/remote/ssh.rs`.

use crate::core::models::ServerConfig;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const MAX_REMOTE_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// Exécute une commande sur un hôte distant via SSH.
pub fn ssh_run(cfg: &ServerConfig, command: &str) -> Result<String, String> {
    ssh_run_opts(cfg, command, None, 30, true)
}

/// Variante avec stdin, timeout et contrôle du code de retour.
pub fn ssh_run_opts(
    cfg: &ServerConfig,
    command: &str,
    stdin: Option<&str>,
    timeout_secs: u64,
    check: bool,
) -> Result<String, String> {
    let mut argv: Vec<String> = vec![
        "ssh".to_string(),
        "-p".to_string(),
        cfg.ssh_port.to_string(),
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "StrictHostKeyChecking=accept-new".to_string(),
    ];
    if let Some(key) = &cfg.key_path {
        argv.push("-o".to_string());
        argv.push("IdentitiesOnly=yes".to_string());
        argv.push("-i".to_string());
        argv.push(key.clone());
    }
    argv.push(format!("{}@{}", cfg.user, cfg.host));
    argv.push(command.to_string());

    let mut cmd = Command::new(&argv[0]);
    for a in &argv[1..] {
        cmd.arg(a);
    }
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Err(format!("ssh n'a pas pu être exécuté : {e}")),
    };

    if let Some(input) = stdin
        && let Some(mut s) = child.stdin.take()
    {
        let _ = s.write_all(input.as_bytes());
        let _ = s.flush();
        drop(s);
    }

    // Wait with timeout
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= Duration::from_secs(timeout_secs) {
                    let _ = child.kill();
                    return Err(format!(
                        "Connexion SSH à {} expirée (>{}s)",
                        cfg.host, timeout_secs
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("ssh erreur d'attente : {e}")),
        }
    }

    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if check && !output.status.success() {
        let detail = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else if !stdout.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            format!("code {}", output.status.code().unwrap_or(-1))
        };
        return Err(format!(
            "Commande SSH sur {} échouée : {}",
            cfg.host, detail
        ));
    }
    Ok(stdout)
}

/// Crée un répertoire distant.
pub fn mkdir_remote(cfg: &ServerConfig, path: &str, parents: bool) -> Result<(), String> {
    validate_remote_path(path)?;
    let args = if parents { "-p" } else { "" };
    ssh_run(cfg, &format!("mkdir {} {}", args, sh_quote(path))).map(|_| ())
}

/// Écrit un fichier sur un serveur distant de manière atomique.
pub fn write_remote_file(cfg: &ServerConfig, path: &str, content: &str) -> Result<(), String> {
    validate_remote_path(path)?;
    let quoted = sh_quote(path);
    ssh_run_opts(
        cfg,
        &format!("cat > {quoted}.tmp && mv -f {quoted}.tmp {quoted}"),
        Some(content),
        60,
        true,
    )
    .map(|_| ())
}

/// Modifie les permissions d'un fichier distant.
pub fn chmod_remote(cfg: &ServerConfig, path: &str, mode: &str) -> Result<(), String> {
    validate_remote_path(path)?;
    if !valid_mode(mode) {
        return Err("Mode de fichier distant invalide".to_string());
    }
    let quoted = sh_quote(path);
    ssh_run(cfg, &format!("chmod {} {}", mode, quoted)).map(|_| ())
}

/// Sonde les prérequis serveur.
pub fn test_connection(cfg: &ServerConfig) -> Result<String, String> {
    let probe = [
        "command -v docker >/dev/null 2>&1 || { echo 'docker introuvable sur le serveur'; exit 1; }",
        "docker compose version",
        "command -v git >/dev/null 2>&1 || { echo 'git introuvable sur le serveur'; exit 1; }",
        "git --version",
        "command -v python3 >/dev/null 2>&1 || { echo 'python3 introuvable sur le serveur'; exit 1; }",
        "python3 --version",
    ]
    .join("\n");
    ssh_run(cfg, &probe)
}

fn validate_remote_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.contains('\0') {
        return Err("Chemin distant invalide".to_string());
    }
    Ok(())
}

pub fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn valid_mode(mode: &str) -> bool {
    let re_octal = mode.chars().all(|c| c.is_ascii_digit()) && (mode.len() == 3 || mode.len() == 4);
    let re_symbolic = (mode.starts_with('+') || mode.starts_with('-') || mode.starts_with('='))
        && mode[1..].chars().all(|c| c.is_ascii_alphabetic());
    re_octal || re_symbolic
}

/// Seuil au-delà duquel un fichier est envoyé par SCP plutôt que sur stdin SSH.
pub const LARGE_FILE_THRESHOLD: usize = 1024 * 1024;

/// Copie un fichier local vers un hôte distant via SCP (sous-processus).
///
/// `host` doit être de la forme `user@host` ; le port par défaut est 22. Cette
/// variante ne porte ni clé ni port explicite — utilisez [`scp_server`] pour un
/// [`ServerConfig`].
pub fn scp(host: &str, local: &std::path::Path, remote: &str) -> Result<(), String> {
    scp_with(host, 22, None, local, remote)
}

/// Copie un fichier local vers un serveur configuré (port SSH et clé inclus).
pub fn scp_server(cfg: &ServerConfig, local: &std::path::Path, remote: &str) -> Result<(), String> {
    let host = format!("{}@{}", cfg.user, cfg.host);
    scp_with(&host, cfg.ssh_port, cfg.key_path.as_deref(), local, remote)
}

/// Écrit un fichier distant : SCP au-delà de [`LARGE_FILE_THRESHOLD`] (le
/// contenu n'est alors jamais matérialisé en `String` sur le flux SSH), sinon
/// par l'écriture atomique existante.
pub fn write_remote_file_auto(cfg: &ServerConfig, path: &str, content: &str) -> Result<(), String> {
    if content.len() > LARGE_FILE_THRESHOLD {
        use std::io::Write as _;
        let mut tmp = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        tmp.write_all(content.as_bytes())
            .map_err(|e| e.to_string())?;
        tmp.flush().map_err(|e| e.to_string())?;
        scp_server(cfg, tmp.path(), path)
    } else {
        write_remote_file(cfg, path, content)
    }
}

fn scp_with(
    host: &str,
    port: u16,
    key: Option<&str>,
    local: &std::path::Path,
    remote: &str,
) -> Result<(), String> {
    validate_remote_path(remote)?;
    if !local.is_file() {
        return Err(format!("Fichier local introuvable : {}", local.display()));
    }
    let mut cmd = Command::new("scp");
    cmd.arg("-P").arg(port.to_string());
    cmd.arg("-o").arg("BatchMode=yes");
    cmd.arg("-o").arg("StrictHostKeyChecking=accept-new");
    if let Some(key) = key {
        cmd.arg("-o").arg("IdentitiesOnly=yes");
        cmd.arg("-i").arg(key);
    }
    cmd.arg(local);
    cmd.arg(format!("{host}:{remote}"));
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let output = cmd
        .output()
        .map_err(|e| format!("scp n'a pas pu être exécuté : {e}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("scp vers {host} échoué : {detail}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::ServerConfig;

    fn cfg() -> ServerConfig {
        ServerConfig {
            enabled: true,
            host: "localhost".to_string(),
            ssh_port: 22,
            user: "user".to_string(),
            key_path: None,
            base_dir: "base".to_string(),
            n8n_port: 5678,
        }
    }

    #[test]
    fn test_sh_quote() {
        assert_eq!(sh_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn test_valid_mode() {
        assert!(valid_mode("755"));
        assert!(valid_mode("+x"));
        assert!(!valid_mode("abc"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn test_ssh_run_unreachable() {
        // Un faux binaire `ssh` qui échoue garantit que ssh_run renvoie une
        // erreur, indépendamment du réseau et du comportement de ssh sur le
        // runner (un port fermé sur localhost n'est pas fiable, notamment
        // sur macOS-latest).
        with_fake_ssh_failing(|_tmp| {
            let c = cfg();
            let res = ssh_run(&c, "echo hi");
            assert!(res.is_err());
        });
    }

    #[test]
    fn test_scp_fichier_local_absent() {
        let res = scp(
            "user@localhost",
            std::path::Path::new("/nonexistent/xyz"),
            "/tmp/x",
        );
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("introuvable"));
    }

    #[test]
    fn test_scp_chemin_distant_vide_rejete() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, "x").unwrap();
        let res = scp("user@localhost", &file, "");
        assert!(res.is_err());
    }

    #[test]
    fn test_scp_server_fichier_local_absent() {
        let c = cfg();
        let res = scp_server(&c, std::path::Path::new("/nonexistent/xyz"), "/tmp/x");
        assert!(res.is_err());
    }

    #[test]
    fn test_write_remote_file_auto_seuil() {
        assert_eq!(LARGE_FILE_THRESHOLD, 1024 * 1024);
    }

    #[test]
    fn test_validate_remote_path_rejects_empty_and_nul() {
        assert!(validate_remote_path("").is_err());
        assert!(validate_remote_path("a\0b").is_err());
        assert!(validate_remote_path("/ok/path").is_ok());
    }

    #[test]
    fn test_chmod_remote_rejects_invalid_mode() {
        let c = cfg();
        let err = chmod_remote(&c, "/tmp/file", "not-a-mode").unwrap_err();
        assert!(err.contains("invalide"));
    }

    #[test]
    fn test_mkdir_remote_invalid_path() {
        let c = cfg();
        assert!(mkdir_remote(&c, "", true).is_err());
    }

    #[test]
    fn test_write_remote_file_invalid_path() {
        let c = cfg();
        assert!(write_remote_file(&c, "", "content").is_err());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn test_write_remote_file_auto_small_content_fails_on_ssh() {
        // Petit contenu : passe par write_remote_file -> ssh_run. Un faux ssh
        // qui échoue rend l'erreur déterministe sur tout runner, indépendamment
        // du port réseau choisi.
        with_fake_ssh_failing(|_tmp| {
            let c = cfg();
            let res = write_remote_file_auto(&c, "/tmp/test", "small");
            assert!(res.is_err());
        });
    }

    // Verrou commun (défini dans `crate::lib`) sérialisant les tests qui
    // modifient la variable d'env `PATH`. Utilisé au lieu d'un `ENV_LOCK`
    // local pour éviter les courses entre tests parallèles sur `PATH`.
    use crate::TEST_ENV_LOCK as _TEST_ENV_LOCK;

    fn with_fake_ssh<F>(f: F)
    where
        F: FnOnce(&std::path::Path),
    {
        let _guard = _TEST_ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();

        let ssh = bin.join("ssh");
        std::fs::write(
            &ssh,
            "#!/bin/sh\n# fake ssh: just succeed\ncat > /dev/null\nexit 0\n",
        )
        .unwrap();
        let scp = bin.join("scp");
        std::fs::write(&scp, "#!/bin/sh\nexit 0\n").unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&ssh, &scp] {
                let mut perms = std::fs::metadata(p).unwrap().permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(p, perms).unwrap();
            }
        }

        let prev = std::env::var("PATH").unwrap_or_default();
        // `;` sur Windows, `:` ailleurs.
        let sep = if cfg!(target_os = "windows") {
            ";"
        } else {
            ":"
        };
        let new_path = format!("{}{}{}", bin.display(), sep, prev);
        unsafe { std::env::set_var("PATH", &new_path) };
        f(tmp.path());
        unsafe { std::env::set_var("PATH", &prev) };
    }

    /// Faux binaire `ssh` qui échoue (code de sortie 1), pour tester la gestion
    /// d'erreur de `ssh_run` de manière déterministe, indépendamment du runner
    /// et du réseau (un port fermé sur localhost se comporte différemment selon
    /// l'OS, notamment sur macOS-latest).
    fn with_fake_ssh_failing<F>(f: F)
    where
        F: FnOnce(&std::path::Path),
    {
        let _guard = _TEST_ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();

        let ssh = bin.join("ssh");
        std::fs::write(&ssh, "#!/bin/sh\ncat > /dev/null\nexit 1\n").unwrap();
        let scp = bin.join("scp");
        std::fs::write(&scp, "#!/bin/sh\nexit 1\n").unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&ssh, &scp] {
                let mut perms = std::fs::metadata(p).unwrap().permissions();
                perms.set_mode(0o755);
                std::fs::set_permissions(p, perms).unwrap();
            }
        }

        let prev = std::env::var("PATH").unwrap_or_default();
        let sep = if cfg!(target_os = "windows") {
            ";"
        } else {
            ":"
        };
        let new_path = format!("{}{}{}", bin.display(), sep, prev);
        unsafe { std::env::set_var("PATH", &new_path) };
        f(tmp.path());
        unsafe { std::env::set_var("PATH", &prev) };
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn test_ssh_operations_with_fake_binary() {
        with_fake_ssh(|_tmp| {
            let c = cfg();
            assert!(ssh_run(&c, "echo hi").is_ok());
            assert!(mkdir_remote(&c, "/tmp/x", true).is_ok());
            assert!(chmod_remote(&c, "/tmp/x", "755").is_ok());
            assert!(write_remote_file(&c, "/tmp/x", "content").is_ok());
            assert!(test_connection(&c).is_ok());

            // write_remote_file_auto avec petit contenu passe par write_remote_file.
            assert!(write_remote_file_auto(&c, "/tmp/x", "small").is_ok());
        });
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn test_scp_with_fake_binary() {
        with_fake_ssh(|tmp| {
            let local = tmp.join("local.txt");
            std::fs::write(&local, "data").unwrap();
            let c = cfg();
            assert!(scp_server(&c, &local, "/remote/file").is_ok());
            assert!(scp("user@localhost", &local, "/remote/file").is_ok());

            // Gros contenu déclenche le chemin SCP.
            let big = "x".repeat(LARGE_FILE_THRESHOLD + 10);
            assert!(write_remote_file_auto(&c, "/remote/big", &big).is_ok());
        });
    }
}
