//! Exclusive ownership for cooperating installation processes.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

// Keep this coordination name stable across versions; never rotate or unlink it.
const LOCK_NAME: &str = "instance.lock";

/// Why exclusive state-directory ownership could not be established.
#[derive(Debug)]
pub enum OwnershipError {
    /// Another independently opened handle already holds the lock.
    AlreadyOwned,
    /// The opened lock object is not a regular file or is a reparse point.
    InvalidLockFile,
    /// Opening, inspecting or locking failed, including unsupported locking.
    Io(io::Error),
}

impl fmt::Display for OwnershipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AlreadyOwned => "state directory is already owned",
            Self::InvalidLockFile => "state lock must be a regular, non-reparse file",
            Self::Io(_) => "state directory ownership I/O failed",
        })
    }
}

impl std::error::Error for OwnershipError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for OwnershipError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl OwnershipError {
    fn from_lock_error(error: TryLockError) -> Self {
        match error {
            TryLockError::WouldBlock => Self::AlreadyOwned,
            TryLockError::Error(error) => Self::Io(error),
        }
    }
}

/// A private exclusive-lock handle held for the state-store lifetime.
///
/// This coordinates cooperating processes on an operator-controlled local
/// filesystem. The canonical directory, its relevant parents and its contents
/// must remain stable and protected from untrusted writers. This guard does not
/// audit or repair permissions, certify network filesystems, detect arbitrary
/// hard links or protect against a process bypassing the ownership protocol.
///
/// Dropping the guard closes its handle, explicitly unlocking first on Unix so
/// a descriptor inherited during process spawning cannot prolong ownership.
/// The persistent `instance.lock` file is never deleted or treated as a PID file.
/// Keep the guard alive until every associated state-store user has closed.
///
/// The guard cannot be cloned:
///
/// ```compile_fail,E0277
/// use taviolo_runtime::persistence::StateAuthority;
///
/// fn require_clone<T: Clone>() {}
/// require_clone::<StateAuthority>();
/// ```
///
/// Its borrowed root cannot escape the guard's lifetime:
///
/// ```compile_fail,E0515
/// use std::path::Path;
/// use taviolo_runtime::persistence::StateAuthority;
///
/// fn escape(root: &Path) -> &Path {
///     let guard = StateAuthority::try_acquire(root).unwrap();
///     guard.root()
/// }
/// ```
#[must_use = "keep this guard alive for the entire state-store lifetime"]
pub struct StateAuthority {
    _lock: File,
    root: PathBuf,
}

#[cfg(unix)]
impl Drop for StateAuthority {
    fn drop(&mut self) {
        // fork can share the file description until exec; close remains fallback.
        let _ = self._lock.unlock();
    }
}

impl StateAuthority {
    /// Attempts exclusive ownership of a pre-existing trusted local directory.
    ///
    /// Root symlink/junction aliases are canonicalised. The final lock component
    /// is opened without following links, then validated using its open handle.
    /// Existing lock-file bytes are preserved.
    ///
    /// # Errors
    ///
    /// Returns [`OwnershipError::AlreadyOwned`] for actual lock contention.
    /// Every other resolution, open, metadata or lock error fails closed; no
    /// missing directory is created and no unlocked fallback is returned.
    pub fn try_acquire(root: &Path) -> Result<Self, OwnershipError> {
        let root = std::fs::canonicalize(root)?;
        let file = open_lock_file(&root.join(LOCK_NAME))?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(OwnershipError::InvalidLockFile);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(OwnershipError::InvalidLockFile);
            }
        }
        file.try_lock().map_err(OwnershipError::from_lock_error)?;
        Ok(Self { _lock: file, root })
    }

    /// Returns the canonical root borrowed from this guard.
    ///
    /// The path itself is not ownership authority. Store operations must retain
    /// the guard rather than treating a copied path as permission to proceed.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    if !cfg!(any(unix, windows)) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW).mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ_WRITE: u32 = 0x0000_0003;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options
            .share_mode(FILE_SHARE_READ_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn guard_drop_releases_a_duplicated_open_file_description() {
        let root = tempfile::tempdir().unwrap();
        let guard = StateAuthority::try_acquire(root.path()).unwrap();
        // Models the shared file description inherited between fork and exec.
        let inherited = guard._lock.try_clone().unwrap();
        drop(guard);
        let next = StateAuthority::try_acquire(root.path())
            .expect("an inherited description must not prolong dropped ownership");
        drop(inherited);
        assert!(matches!(
            StateAuthority::try_acquire(root.path()),
            Err(OwnershipError::AlreadyOwned)
        ));
        drop(next);
        let _last = StateAuthority::try_acquire(root.path()).unwrap();
    }

    #[test]
    fn only_actual_contention_becomes_already_owned() {
        assert!(matches!(
            OwnershipError::from_lock_error(TryLockError::WouldBlock),
            OwnershipError::AlreadyOwned
        ));
        for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::Unsupported] {
            let error = OwnershipError::from_lock_error(TryLockError::Error(kind.into()));
            match error {
                OwnershipError::Io(source) => assert_eq!(source.kind(), kind),
                _ => panic!("I/O failure must never become ownership or contention"),
            }
        }
    }
}
