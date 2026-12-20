//! Authenticated cleanup journal. Only signed, identity-matched owned directories
//! with no active shared lease may be removed. This is not benchmark history.
use crate::{Error, Result};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Serialize, Deserialize)]
struct Claim {
    version: u32,
    path: PathBuf,
    identity: Vec<u64>,
    nonce: [u8; 32],
}
#[derive(Serialize, Deserialize)]
struct Envelope {
    claim: Claim,
    signature: Vec<u8>,
}
pub struct OwnedDirectory {
    path: PathBuf,
    record: PathBuf,
    key: [u8; 32],
    lease: Option<File>,
    closed: bool,
}
#[derive(Default)]
pub struct RecoverySummary {
    pub removed: usize,
    pub active: usize,
    pub rejected: usize,
}
fn private_file(path: &Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}
fn key(root: &Path) -> Result<[u8; 32]> {
    fs::create_dir_all(root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
    }
    let path = root.join("ownership.key");
    if !path.exists() {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        if let Err(e) = file.persist_noclobber(&path)
            && e.error.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e.error.into());
        }
    }
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() != 32 {
        return Err(Error::Safety(
            "invalid recovery authentication key; nothing removed".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o077 != 0 {
            return Err(Error::Safety(
                "recovery key permissions are not private".into(),
            ));
        }
    }
    let mut key = [0; 32];
    File::open(path)?.read_exact(&mut key)?;
    Ok(key)
}
fn identity(path: &Path) -> Result<Vec<u64>> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_dir() || m.file_type().is_symlink() {
        return Err(Error::Safety("owned directory identity changed".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(vec![m.dev(), m.ino()])
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(Error::Safety(
                "reparse points are not recoverable owned directories".into(),
            ));
        }
        Ok(vec![m.creation_time()])
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err(Error::Unsupported("directory identity unavailable".into()))
    }
}
fn signature(claim: &Claim, key: &[u8; 32]) -> Result<Vec<u8>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key)
        .map_err(|_| Error::Safety("invalid ownership key".into()))?;
    mac.update(&serde_json::to_vec(claim)?);
    Ok(mac.finalize().into_bytes().to_vec())
}
fn read_claim(record: &Path, key: &[u8; 32]) -> Result<Claim> {
    let m = fs::symlink_metadata(record)?;
    if !m.is_file() || m.file_type().is_symlink() || m.len() > 16384 {
        return Err(Error::Safety("invalid ownership record".into()));
    }
    let envelope: Envelope = serde_json::from_reader(File::open(record)?.take(16384))?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key)
        .map_err(|_| Error::Safety("invalid ownership key".into()))?;
    mac.update(&serde_json::to_vec(&envelope.claim)?);
    mac.verify_slice(&envelope.signature).map_err(|_| {
        Error::Safety("ownership authentication failed; directory untouched".into())
    })?;
    if envelope.claim.version != 1 {
        return Err(Error::Safety("unknown ownership journal version".into()));
    }
    Ok(envelope.claim)
}
fn cleanup(record: &Path, key: &[u8; 32]) -> Result<bool> {
    let claim = read_claim(record, key)?;
    if !claim.path.exists() {
        fs::remove_file(record)?;
        return Ok(true);
    }
    if claim.path.canonicalize()? != claim.path || identity(&claim.path)? != claim.identity {
        return Err(Error::Safety(
            "owned directory was replaced or relocated; untouched".into(),
        ));
    }
    let marker = claim.path.join(".flashtruth-owner");
    let m = fs::symlink_metadata(&marker)?;
    if !m.is_file() || m.file_type().is_symlink() || m.len() != 32 {
        return Err(Error::Safety("ownership marker changed".into()));
    }
    let mut nonce = [0; 32];
    File::open(marker)?.read_exact(&mut nonce)?;
    if nonce != claim.nonce {
        return Err(Error::Safety("ownership marker mismatch".into()));
    }
    let lease = OpenOptions::new()
        .read(true)
        .write(true)
        .open(claim.path.join(".flashtruth-lease"))?;
    match lease.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(false),
        Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
    }
    // Revalidate after taking the exclusive lease, before any recursive deletion.
    if identity(&claim.path)? != claim.identity {
        return Err(Error::Safety(
            "owned directory changed during recovery".into(),
        ));
    }
    fs::remove_dir_all(&claim.path)?;
    drop(lease);
    fs::remove_file(record)?;
    Ok(true)
}
impl OwnedDirectory {
    pub fn create(base: &Path, journal: &Path) -> Result<Self> {
        let key = key(journal)?;
        let directory = tempfile::Builder::new()
            .prefix("flashtruth-session-")
            .tempdir_in(base)?;
        let path = directory.path().canonicalize()?;
        let mut nonce = [0; 32];
        getrandom::fill(&mut nonce).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        let mut marker = private_file(&path.join(".flashtruth-owner"))?;
        marker.write_all(&nonce)?;
        marker.sync_all()?;
        drop(marker);
        let lease = private_file(&path.join(".flashtruth-lease"))?;
        lease.lock_shared()?;
        let claim = Claim {
            version: 1,
            path: path.clone(),
            identity: identity(&path)?,
            nonce,
        };
        let signature = signature(&claim, &key)?;
        let name = nonce.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let record = journal.join(format!("{name}.json"));
        let mut f = private_file(&record)?;
        serde_json::to_writer(&mut f, &Envelope { claim, signature })?;
        f.sync_all()?;
        drop(f);
        let _ = directory.keep();
        Ok(Self {
            path,
            record,
            key,
            lease: Some(lease),
            closed: false,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn worker_lease(path: &Path) -> Result<Option<File>> {
        let path = path.join(".flashtruth-lease");
        if !path.exists() {
            return Ok(None);
        }
        let f = OpenOptions::new().read(true).write(true).open(path)?;
        f.lock_shared()?;
        Ok(Some(f))
    }
    pub fn close(mut self) -> Result<()> {
        self.lease.take();
        if cleanup(&self.record, &self.key)? {
            self.closed = true;
            Ok(())
        } else {
            Err(Error::Safety(
                "active worker still holds its cleanup lease".into(),
            ))
        }
    }
    pub fn recover(journal: &Path) -> Result<RecoverySummary> {
        let key = key(journal)?;
        let mut summary = RecoverySummary::default();
        for entry in fs::read_dir(journal)? {
            let path = entry?.path();
            if path.extension().is_some_and(|s| s == "json") {
                match cleanup(&path, &key) {
                    Ok(true) => summary.removed += 1,
                    Ok(false) => summary.active += 1,
                    Err(_) => summary.rejected += 1,
                }
            }
        }
        Ok(summary)
    }
}
impl Drop for OwnedDirectory {
    fn drop(&mut self) {
        self.lease.take();
        if !self.closed {
            let _ = cleanup(&self.record, &self.key);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recover_only_owned() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let keep = d.path().join("keep");
        fs::write(&keep, "user").unwrap();
        let mut owned = OwnedDirectory::create(d.path(), j.path()).unwrap();
        let p = owned.path.clone();
        fs::write(p.join("data"), "temporary").unwrap();
        assert_eq!(OwnedDirectory::recover(j.path()).unwrap().active, 1);
        owned.lease.take();
        owned.closed = true;
        drop(owned);
        assert_eq!(OwnedDirectory::recover(j.path()).unwrap().removed, 1);
        assert!(!p.exists());
        assert_eq!(fs::read_to_string(keep).unwrap(), "user");
    }
    #[test]
    fn rejects_forged_claim() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let mut owned = OwnedDirectory::create(d.path(), j.path()).unwrap();
        let p = owned.path.clone();
        let mut e: Envelope = serde_json::from_reader(File::open(&owned.record).unwrap()).unwrap();
        e.signature[0] ^= 1;
        serde_json::to_writer(File::create(&owned.record).unwrap(), &e).unwrap();
        owned.lease.take();
        owned.closed = true;
        drop(owned);
        assert_eq!(OwnedDirectory::recover(j.path()).unwrap().rejected, 1);
        assert!(p.exists());
    }
    #[test]
    fn worker_lease_blocks_recovery() {
        let d = tempfile::tempdir().unwrap();
        let j = tempfile::tempdir().unwrap();
        let mut owned = OwnedDirectory::create(d.path(), j.path()).unwrap();
        let lease = OwnedDirectory::worker_lease(owned.path()).unwrap();
        owned.lease.take();
        owned.closed = true;
        drop(owned);
        assert_eq!(OwnedDirectory::recover(j.path()).unwrap().active, 1);
        drop(lease);
        assert_eq!(OwnedDirectory::recover(j.path()).unwrap().removed, 1);
    }
    #[test]
    fn replaced_marker_is_never_deleted() {
        let d = tempfile::tempdir().unwrap();
        let journal = tempfile::tempdir().unwrap();
        let mut owned = OwnedDirectory::create(d.path(), journal.path()).unwrap();
        let path = owned.path.clone();
        fs::write(path.join(".flashtruth-owner"), [0u8; 32]).unwrap();
        owned.lease.take();
        owned.closed = true;
        drop(owned);
        assert_eq!(OwnedDirectory::recover(journal.path()).unwrap().rejected, 1);
        assert!(path.exists());
    }
    #[cfg(unix)]
    #[test]
    fn recovery_rejects_a_replaced_directory_symlink() {
        let d = tempfile::tempdir().unwrap();
        let journal = tempfile::tempdir().unwrap();
        let mut owned = OwnedDirectory::create(d.path(), journal.path()).unwrap();
        let path = owned.path.clone();
        owned.lease.take();
        owned.closed = true;
        drop(owned);
        let moved = d.path().join("moved");
        fs::rename(&path, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &path).unwrap();
        assert_eq!(OwnedDirectory::recover(journal.path()).unwrap().rejected, 1);
        assert!(moved.join(".flashtruth-owner").exists());
    }
}
