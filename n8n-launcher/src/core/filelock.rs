//! Cross-process advisory locking backed by a local lock file.
//! Port de `src/n8n_launcher/core/filelock.py`.

use std::fs::{File, OpenOptions};
use std::path::Path;

/// Raised when a non-blocking lock cannot be acquired.
#[derive(Debug, thiserror::Error)]
#[error("le verrou {0} est déjà tenu")]
pub struct LockError(pub String);

/// Advisory inter-process lock backed by a file on disk.
///
/// Re-entrant within a single process: re-acquiring increments a depth counter.
/// Different instances pointing at the same file are independent, so a second
/// process genuinely competes for the OS lock.
pub struct FileLock {
    path: Box<Path>,
    file: Option<File>,
    depth: usize,
}

impl FileLock {
    pub fn new<P: AsRef<Path>>(path: P) -> Self {
        Self {
            path: path.as_ref().to_path_buf().into_boxed_path(),
            file: None,
            depth: 0,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn acquire(&mut self, shared: bool, blocking: bool) -> Result<(), LockError> {
        if self.file.is_some() {
            self.depth += 1;
            return Ok(());
        }

        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        // Ensure the file holds at least one byte to lock on Windows.
        {
            let mut f = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&self.path)
                .map_err(|e| {
                    LockError(format!("Impossible d'ouvrir le fichier de verrou : {e}"))
                })?;
            if f.metadata().map(|m| m.len() == 0).unwrap_or(true) {
                use std::io::Write;
                let _ = f.write_all(b"L");
            }
        }

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)
            .map_err(|e| LockError(format!("Impossible d'ouvrir le fichier de verrou : {e}")))?;

        let lock_result = match (blocking, shared) {
            (true, true) => file.lock_shared().map_err(|e| LockError(e.to_string())),
            (true, false) => file.lock().map_err(|e| LockError(e.to_string())),
            (false, true) => file.try_lock_shared().map_err(|e| LockError(e.to_string())),
            (false, false) => file.try_lock().map_err(|e| LockError(e.to_string())),
        };
        lock_result?;

        self.file = Some(file);
        self.depth = 1;
        Ok(())
    }

    pub fn release(&mut self) {
        if self.file.is_none() {
            return;
        }
        self.depth = self.depth.saturating_sub(1);
        if self.depth > 0 {
            return;
        }
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // `release()` appelle explicitement `file.unlock()`. Sur Linux, le
        // noyau libère tout flock associé au descripteur quand celui-ci est
        // fermé (à la drop du `File`), donc un `Drop` vide serait
        // fonctionnellement équivalent sur cette plateforme. Ce mutant est
        // intrinsèquement non détectable sous Linux (Windows uniquement).
        self.release();
    }
}

/// Acquire a non-blocking lock proving "the launcher is already running".
pub fn acquire_single_instance_lock(lock_dir: &Path) -> Result<FileLock, LockError> {
    let mut lock = FileLock::new(lock_dir.join("launcher.lock"));
    lock.acquire(false, false)?;
    Ok(lock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_lock_acquire_release_and_reentrance() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("lockfile");
        let mut lock = FileLock::new(&path);
        assert!(lock.acquire(false, false).is_ok());
        assert_eq!(lock.depth, 1);
        // Réentrance dans le même processus : incrémente la profondeur.
        assert!(lock.acquire(false, false).is_ok());
        assert_eq!(lock.depth, 2);
        lock.release();
        assert_eq!(lock.depth, 1);
        lock.release();
        assert_eq!(lock.depth, 0);
        assert!(lock.file.is_none());
    }

    #[test]
    fn test_lock_drop_releases() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("lockfile");
        {
            let mut lock = FileLock::new(&path);
            assert!(lock.acquire(false, false).is_ok());
        } // drop -> release
        // Un autre verrou sur le même fichier peut être acquis (libéré).
        let mut lock2 = FileLock::new(&path);
        assert!(lock2.acquire(false, false).is_ok());
    }

    #[test]
    fn test_lock_non_blocking_conflict_between_instances() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("lockfile");
        let mut lock1 = FileLock::new(&path);
        assert!(lock1.acquire(false, false).is_ok());
        // Une deuxième instance distincte ne peut pas prendre le verrou en non-bloquant.
        let mut lock2 = FileLock::new(&path);
        assert!(lock2.acquire(false, false).is_err());
        lock1.release();
        // Après libération, la deuxième instance peut l'acquérir.
        assert!(lock2.acquire(false, false).is_ok());
    }

    #[test]
    fn test_lock_creates_parent_and_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sub").join("dir").join("launcher.lock");
        let mut lock = FileLock::new(&path);
        assert!(lock.acquire(false, false).is_ok());
        assert!(path.exists());
    }

    #[test]
    fn test_acquire_single_instance_lock() {
        let dir = tempdir().unwrap();
        let lock = acquire_single_instance_lock(dir.path()).unwrap();
        assert!(lock.path().ends_with("launcher.lock"));
        // Le lock doit encore être détenu (pas de release manuelle).
        assert!(lock.file.is_some());
    }

    #[test]
    fn test_lock_file_contains_marker_byte() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("lockfile");
        assert!(!path.exists());
        let mut lock = FileLock::new(&path);
        assert!(lock.acquire(false, false).is_ok());
        // Le fichier de verrou doit contenir au moins un octet ("L") pour
        // pouvoir être verrouillé sur Windows. Un fichier vide (0 octet)
        // signifie que le marqueur n'a pas été écrit.
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len > 0, "le fichier de verrou doit contenir un marqueur");
    }
}
