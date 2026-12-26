//! Explicitly selected installer candidate validation, not trust or an execution grant.
use crate::monitor::validate_scan_root;
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

pub const MAX_INSTALLER_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallerCandidate {
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
    digest: [u8; 32],
}

fn regular_metadata(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return false; }
    }
    meta.file_type().is_file() && !meta.file_type().is_symlink()
}

impl InstallerCandidate {
    /// Caller must explicitly select the file. This detects changes, not signer
    /// identity or trustworthiness; concurrent path substitution is still possible.
    pub fn from_explicit_file(path: &Path) -> Result<Self, String> {
        if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err("installer must be an absolute path without parent traversal".into());
        }
        if !path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("exe")) || path.file_name().is_some_and(|s| s.to_string_lossy().contains(':')) {
            return Err("choose a regular .exe file, not an alternate stream".into());
        }
        let parent = validate_scan_root(path.parent().ok_or("missing parent directory")?)?;
        let raw = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !regular_metadata(&raw) { return Err("installer must be a regular non-link file".into()); }
        let canonical = fs::canonicalize(path).map_err(|e| e.to_string())?;
        if canonical.parent() != Some(parent.as_path()) { return Err("installer parent changed".into()); }
        let meta = fs::symlink_metadata(&canonical).map_err(|e| e.to_string())?;
        if !regular_metadata(&meta) { return Err("installer must be a regular non-link file".into()); }
        let bytes = meta.len();
        let modified = meta.modified().map_err(|e| e.to_string())?;
        if !(64..=MAX_INSTALLER_BYTES).contains(&bytes) { return Err("installer size outside allowed range".into()); }
        let mut file = File::open(&canonical).map_err(|e| e.to_string())?;
        let opened = file.metadata().map_err(|e| e.to_string())?;
        if !regular_metadata(&opened) || opened.len() != bytes || opened.modified().map_err(|e| e.to_string())? != modified { return Err("installer changed during selection".into()); }
        let mut dos = [0u8; 64];
        file.read_exact(&mut dos).map_err(|e| e.to_string())?;
        if &dos[..2] != b"MZ" { return Err("missing DOS header".into()); }
        let offset = u32::from_le_bytes(dos[60..64].try_into().map_err(|_| "invalid header")?) as u64;
        if offset < 64 || offset + 4 > bytes { return Err("invalid PE header offset".into()); }
        file.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        let mut pe = [0u8; 4];
        file.read_exact(&mut pe).map_err(|e| e.to_string())?;
        if &pe != b"PE\0\0" { return Err("missing PE header signature".into()); }
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let mut total = 0u64;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let count = file.read(&mut buf).map_err(|e| e.to_string())?;
            if count == 0 { break; }
            total += count as u64;
            if total > bytes || total > MAX_INSTALLER_BYTES { return Err("installer grew during read".into()); }
            hash.update(&buf[..count]);
        }
        let after = fs::symlink_metadata(&canonical).map_err(|e| e.to_string())?;
        let opened_after = file.metadata().map_err(|e| e.to_string())?;
        if total != bytes || !regular_metadata(&after) || !regular_metadata(&opened_after) || after.len() != bytes || opened_after.len() != bytes || after.modified().map_err(|e| e.to_string())? != modified || opened_after.modified().map_err(|e| e.to_string())? != modified { return Err("installer changed during fingerprint".into()); }
        Ok(Self { path: canonical, bytes, modified, digest: hash.finalize().into() })
    }
    pub fn path(&self) -> &Path { &self.path }
    pub fn bytes(&self) -> u64 { self.bytes }
    pub fn sha256_hex(&self) -> String { self.digest.iter().map(|b| format!("{b:02x}")).collect() }
    pub fn verify_unchanged(&self) -> Result<(), String> {
        let current = Self::from_explicit_file(&self.path)?;
        if &current != self { return Err("installer changed since selection".into()); }
        Ok(())
    }
}

/// Observes only the directly launched process, not its children or installer success.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct InstallerProcessStatus {
    pub running: bool,
    pub exit_code: Option<i32>,
    pub succeeded: Option<bool>,
}

#[cfg(windows)]
pub struct InstallerProcess {
    child: std::process::Child,
}

#[cfg(windows)]
impl InstallerProcess {
    pub fn pid(&self) -> u32 { self.child.id() }
    pub fn poll(&mut self) -> Result<InstallerProcessStatus, String> {
        let exit = self.child.try_wait().map_err(|e| e.to_string())?;
        Ok(match exit {
            None => InstallerProcessStatus { running: true, exit_code: None, succeeded: None },
            Some(status) => InstallerProcessStatus { running: false, exit_code: status.code(), succeeded: Some(status.success()) },
        })
    }
}

/// Trusted caller MUST obtain explicit user confirmation for this exact candidate.
/// Revalidates the file fingerprint, then directly launches the exe without a shell,
/// arguments, or elevation. TOCTOU and child process limitations remain; exit 0
/// does not prove installation finished or that any observed file belongs to it.
#[cfg(windows)]
pub fn launch_installer(candidate: &InstallerCandidate) -> Result<InstallerProcess, String> {
    candidate.verify_unchanged()?;
    let parent = candidate.path().parent().ok_or("missing installer parent")?;
    let child = std::process::Command::new(candidate.path()).current_dir(parent).spawn().map_err(|e| format!("installer launch failed: {e}"))?;
    Ok(InstallerProcess { child })
}