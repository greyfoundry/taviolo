//! Fixed installation-local key, used only under the store's root ownership.

use super::AcquisitionError;
use orion::aead;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const NAME: &str = "acquisition.key";
const MAGIC: &[u8] = b"TAVIOLO-SOURCE-KEY-V1\n";
const SIZE: usize = MAGIC.len() + 32;

pub(super) struct KeyFile {
    key: aead::SecretKey,
    file: File,
    path: PathBuf,
}

impl KeyFile {
    pub(super) fn load(root: &Path) -> Result<Self, AcquisitionError> {
        let path = root.join(NAME);
        let mut file = options(false)
            .open(&path)
            .map_err(|_| AcquisitionError::KeyUnavailable)?;
        let key = read_key(&mut file)?;
        Ok(Self { key, file, path })
    }

    /// Only when no registered state or jobs exist. Existing bytes are never replaced.
    pub(super) fn initialize(root: &Path) -> Result<Self, AcquisitionError> {
        let path = root.join(NAME);
        match options(true).open(&path) {
            Ok(mut existing) => {
                read_key(&mut existing)?;
                existing
                    .sync_all()
                    .map_err(|_| AcquisitionError::KeyUnavailable)?;
                sync_parent(root)?;
                drop(existing);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Self::create_with(
                    root,
                    |file, key| {
                        file.write_all(MAGIC)?;
                        file.write_all(key.unprotected_as_ref())
                    },
                    File::sync_all,
                )?;
            }
            Err(_) => return Err(AcquisitionError::KeyUnavailable),
        }
        Self::load(root)
    }

    fn create_with(
        root: &Path,
        write: impl FnOnce(&mut File, &aead::SecretKey) -> std::io::Result<()>,
        sync: impl FnOnce(&File) -> std::io::Result<()>,
    ) -> Result<(), AcquisitionError> {
        let key = aead::SecretKey::generate().map_err(|_| AcquisitionError::KeyUnavailable)?;
        let mut file = options(true)
            .create_new(true)
            .open(root.join(NAME))
            .map_err(|_| AcquisitionError::KeyUnavailable)?;
        validate_metadata(&file)?;
        write(&mut file, &key).map_err(|_| AcquisitionError::KeyUnavailable)?;
        sync(&file).map_err(|_| AcquisitionError::KeyUnavailable)?;
        sync_parent(root)?;
        Ok(())
    }

    pub(super) fn validate(&mut self) -> Result<(), AcquisitionError> {
        let named =
            std::fs::symlink_metadata(&self.path).map_err(|_| AcquisitionError::KeyUnavailable)?;
        if !named.is_file() {
            return Err(AcquisitionError::KeyUnavailable);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let held = self
                .file
                .metadata()
                .map_err(|_| AcquisitionError::KeyUnavailable)?;
            if !named.is_file() || held.dev() != named.dev() || held.ino() != named.ino() {
                return Err(AcquisitionError::KeyUnavailable);
            }
        }
        // On Windows the retained non-reparse handle denies write/delete sharing.
        let current = read_key(&mut self.file)?;
        orion::util::secure_cmp(current.unprotected_as_ref(), self.key.unprotected_as_ref())
            .map_err(|_| AcquisitionError::KeyUnavailable)
    }

    pub(super) fn seal(&mut self, input: &[u8]) -> Result<Vec<u8>, AcquisitionError> {
        self.validate()?;
        if input.is_empty() || input.len() > super::MAX_PLAINTEXT {
            return Err(AcquisitionError::Integrity);
        }
        aead::seal(&self.key, input).map_err(|_| AcquisitionError::Storage)
    }

    pub(super) fn open(&mut self, input: &[u8]) -> Result<Zeroizing<Vec<u8>>, AcquisitionError> {
        self.validate()?;
        if input.len() <= 40 || input.len() > super::MAX_CIPHERTEXT {
            return Err(AcquisitionError::Integrity);
        }
        aead::open(&self.key, input)
            .map(Zeroizing::new)
            .map_err(|_| AcquisitionError::Integrity)
    }
}

fn options(write: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.share_mode(1).custom_flags(OPEN_REPARSE_POINT);
    }
    options
}

fn validate_metadata(file: &File) -> Result<(), AcquisitionError> {
    let metadata = file
        .metadata()
        .map_err(|_| AcquisitionError::KeyUnavailable)?;
    if !metadata.is_file() {
        return Err(AcquisitionError::KeyUnavailable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.nlink() != 1 || metadata.permissions().mode() & 0o177 != 0 {
            return Err(AcquisitionError::KeyUnavailable);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(AcquisitionError::KeyUnavailable);
        }
    }
    Ok(())
}

fn read_key(file: &mut File) -> Result<aead::SecretKey, AcquisitionError> {
    validate_metadata(file)?;
    if file
        .metadata()
        .map_err(|_| AcquisitionError::KeyUnavailable)?
        .len()
        != SIZE as u64
    {
        return Err(AcquisitionError::KeyUnavailable);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| AcquisitionError::KeyUnavailable)?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(SIZE + 1));
    let count = file
        .take((SIZE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| AcquisitionError::KeyUnavailable)?;
    if count != SIZE || &bytes[..MAGIC.len()] != MAGIC {
        return Err(AcquisitionError::KeyUnavailable);
    }
    aead::SecretKey::try_from(&bytes[MAGIC.len()..SIZE])
        .map_err(|_| AcquisitionError::KeyUnavailable)
}

fn sync_parent(root: &Path) -> Result<(), AcquisitionError> {
    #[cfg(unix)]
    File::open(root)
        .and_then(|file| file.sync_all())
        .map_err(|_| AcquisitionError::KeyUnavailable)?;
    #[cfg(not(unix))]
    let _ = root;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::StateAuthority;

    #[test]
    fn failed_partial_creation_stays_invalid_and_is_not_replaced() {
        let root = tempfile::tempdir().unwrap();
        let _authority = StateAuthority::try_acquire(root.path()).unwrap();
        let failed = KeyFile::create_with(
            root.path(),
            |file, _| {
                file.write_all(&MAGIC[..3])?;
                Err(std::io::ErrorKind::StorageFull.into())
            },
            File::sync_all,
        );
        assert!(matches!(failed, Err(AcquisitionError::KeyUnavailable)));
        assert_eq!(std::fs::read(root.path().join(NAME)).unwrap(), &MAGIC[..3]);
        assert!(matches!(
            KeyFile::initialize(root.path()),
            Err(AcquisitionError::KeyUnavailable)
        ));
        assert_eq!(std::fs::read(root.path().join(NAME)).unwrap(), &MAGIC[..3]);
    }

    #[test]
    fn failed_sync_leaves_a_valid_orphan_that_must_sync_before_adoption() {
        let root = tempfile::tempdir().unwrap();
        let _authority = StateAuthority::try_acquire(root.path()).unwrap();
        let failed = KeyFile::create_with(
            root.path(),
            |file, key| {
                file.write_all(MAGIC)?;
                file.write_all(key.unprotected_as_ref())
            },
            |_| Err(std::io::ErrorKind::Other.into()),
        );
        assert!(matches!(failed, Err(AcquisitionError::KeyUnavailable)));
        let before = Zeroizing::new(std::fs::read(root.path().join(NAME)).unwrap());
        let mut adopted = KeyFile::initialize(root.path()).unwrap();
        let sealed = adopted.seal(b"synthetic material").unwrap();
        assert!(adopted.open(&sealed).unwrap().as_slice() == b"synthetic material");
        assert!(std::fs::read(root.path().join(NAME)).unwrap().as_slice() == before.as_slice());
    }

    #[test]
    fn existing_files_are_never_truncated_even_through_a_hard_link() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("installation");
        std::fs::create_dir(&root).unwrap();
        let _authority = StateAuthority::try_acquire(&root).unwrap();
        let foreign = parent.path().join("foreign-fixture");
        std::fs::write(&foreign, b"foreign-content-sentinel").unwrap();
        std::fs::hard_link(&foreign, root.join(NAME)).unwrap();
        assert!(matches!(
            KeyFile::initialize(&root),
            Err(AcquisitionError::KeyUnavailable)
        ));
        assert_eq!(std::fs::read(foreign).unwrap(), b"foreign-content-sentinel");
    }

    #[cfg(unix)]
    #[test]
    fn unix_permissions_and_valid_key_hard_links_are_rejected() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let _authority = StateAuthority::try_acquire(root.path()).unwrap();
        drop(KeyFile::initialize(root.path()).unwrap());
        let path = root.path().join(NAME);
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            KeyFile::load(root.path()),
            Err(AcquisitionError::KeyUnavailable)
        ));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::hard_link(&path, root.path().join("fixture-link")).unwrap();
        assert!(matches!(
            KeyFile::load(root.path()),
            Err(AcquisitionError::KeyUnavailable)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_owned_handle_prevents_write_or_delete_until_drop() {
        let root = tempfile::tempdir().unwrap();
        let _authority = StateAuthority::try_acquire(root.path()).unwrap();
        let key = KeyFile::initialize(root.path()).unwrap();
        let path = root.path().join(NAME);
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        assert!(std::fs::remove_file(&path).is_err());
        drop(key);
        assert!(OpenOptions::new().write(true).open(&path).is_ok());
    }
}
