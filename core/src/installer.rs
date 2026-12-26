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

/// Maximum length of a canonical installer launch operation identifier.
/// Direct invocation of the OS-resolved Windows Installer executable, with
/// only a strict product code and fixed removal/no-restart options. Caller
/// has confirmed the registered product identity and exact executable.
#[cfg(windows)]
pub fn launch_msi_product(candidate:&InstallerCandidate,product_code:&str)->Result<InstallerProcess,String>{
    use crate::msi_product::{fixed_msi_args,product_state,system_installer_candidate};
    let args=fixed_msi_args(product_code)?;
    if system_installer_candidate()?!=*candidate||product_state(product_code)?!=5{
        return Err("Windows Installer 程序或已安装产品状态发生变化，请重新识别".into());
    }
    candidate.verify_unchanged()?;
    let parent=candidate.path().parent().ok_or("missing Windows Installer parent")?;
    let child=std::process::Command::new(candidate.path()).args(args).current_dir(parent).spawn()
        .map_err(|e|format!("MSI 卸载程序启动失败：{e}"))?;
    Ok(InstallerProcess{child})
}
pub const MAX_OPERATION_ID_LEN: usize = 128;
/// Maximum length of an installer display name carried in an audit record.
pub const MAX_INSTALLER_DISPLAY_LEN: usize = 256;
/// Maximum length of a recorded launch failure reason.
pub const MAX_LAUNCH_FAILURE_REASON_LEN: usize = 512;

/// Outcome of an explicit installer launch attempt as last recorded.
///
/// A `Running` outcome records only that a process was started; it is not a live
/// observation and does not imply the child process or installer still runs.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LaunchOutcome {
    Prepared,
    Running { pid: u32, started_unix: i64 },
    Exited { pid: u32, started_unix: i64, finished_unix: i64, exit_code: Option<i32>, succeeded: bool },
    LaunchFailed { finished_unix: i64, reason: String },
}

/// Serializable description of an installer launch attempt.
///
/// This is a record only. It performs no process actions, `installer_display` is
/// never used to execute anything, and no outcome proves installer success.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RegisteredUninstallApp {
    pub registration_id:String,
    pub app_name:String,
    pub version:String,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub publisher:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub location:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub msi_product_code:Option<String>,
    pub sources:Vec<String>,
}
impl RegisteredUninstallApp {
    pub fn validate(&self)->Result<(),String>{
        let valid_text=|s:&str,max:usize|s.chars().count()<=max&&!s.chars().any(char::is_control);
        let valid_key=|s:&str|{
            let mut p=s.splitn(3,'/');
            matches!(p.next(),Some("hklm"|"hkcu"))&&matches!(p.next(),Some("32"|"64"))&&
                p.next().is_some_and(|v|!v.trim().is_empty()&&!v.contains('\\'))&&
                valid_text(s,1024)&&s==s.to_lowercase()
        };
        if !valid_key(&self.registration_id)||!valid_text(&self.app_name,256)||self.app_name.trim().is_empty()||
            !valid_text(&self.version,128)||self.publisher.as_ref().is_some_and(|v|!valid_text(v,512))||self.location.as_ref().is_some_and(|v|!valid_text(v,1024))||self.sources.is_empty()||self.sources.len()>4||
            self.sources.iter().any(|s|!valid_key(s))||self.sources.windows(2).any(|w|w[0]>=w[1])||
            self.sources.first()!=Some(&self.registration_id){
            return Err("invalid registered uninstall app metadata".into());
        }
        if let Some(code)=&self.msi_product_code{
            let canonical=crate::msi_product::canonical_product_code(code)?;
            if &canonical!=code||self.sources.iter().any(|source|{
                source.splitn(3,'/').nth(2).and_then(|key|crate::msi_product::canonical_product_code(key).ok()).as_deref()!=Some(code.as_str())
            }){return Err("invalid MSI product code in uninstall audit".into());}
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InstallerLaunchAudit {
    pub operation_id: String,
    pub installer_display: String,
    pub bytes: u64,
    pub sha256: String,
    pub requested_unix: i64,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub registered_app:Option<RegisteredUninstallApp>,
    pub outcome: LaunchOutcome,
}

fn valid_operation_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_OPERATION_ID_LEN
        && bytes[0].is_ascii_alphanumeric()
        && bytes.last().is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && bytes.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn valid_installer_display(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_INSTALLER_DISPLAY_LEN
        && value.chars().all(|c| !c.is_control())
}

fn valid_failure_reason(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_LAUNCH_FAILURE_REASON_LEN
        && value.chars().all(|c| !c.is_control())
}

fn valid_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_byte_cap(bytes: u64) -> bool {
    bytes > 0 && bytes <= MAX_INSTALLER_BYTES
}

impl InstallerLaunchAudit {
    /// Builds a prepared audit record. The caller must obtain explicit user
    /// confirmation separately; this method does not launch or examine any file.
    pub fn prepare(
        id: &str,
        display: &str,
        bytes: u64,
        sha256: &str,
        requested_unix: i64,
    ) -> Result<Self, String> {
        if !valid_operation_id(id) {
            return Err(format!(
                "operation id must be 1-{MAX_OPERATION_ID_LEN} canonical ASCII characters"
            ));
        }
        let display = display.trim();
        if !valid_installer_display(display) {
            return Err(format!(
                "installer display must be nonempty, control-free, and at most {MAX_INSTALLER_DISPLAY_LEN} characters"
            ));
        }
        if !valid_byte_cap(bytes) {
            return Err("installer byte count outside allowed range".into());
        }
        if !valid_sha256_hex(sha256) {
            return Err("sha256 must be exactly 64 lowercase hex characters".into());
        }
        Ok(Self {
            operation_id: id.to_string(),
            installer_display: display.to_string(),
            bytes,
            sha256: sha256.to_string(),
            requested_unix,
            registered_app:None,
            outcome: LaunchOutcome::Prepared,
        })
    }

    /// Records that a launch attempt started the process. This does not observe
    /// the process, its children, or the installer.
    pub fn started(&mut self, pid: u32, started_unix: i64) -> Result<(), String> {
        if !matches!(self.outcome, LaunchOutcome::Prepared) {
            return Err("installer can only start from the prepared state".into());
        }
        if pid == 0 {
            return Err("installer process id must be nonzero".into());
        }
        if started_unix < self.requested_unix {
            return Err("start time precedes the requested time".into());
        }
        self.outcome = LaunchOutcome::Running { pid, started_unix };
        Ok(())
    }

    /// Records an observed direct-process exit. Success must agree with a zero
    /// exit code; an absent exit code can never be recorded as success.
    pub fn exited(
        &mut self,
        finished_unix: i64,
        exit_code: Option<i32>,
        succeeded: bool,
    ) -> Result<(), String> {
        let (pid, started_unix) = match &self.outcome {
            LaunchOutcome::Running { pid, started_unix } => (*pid, *started_unix),
            _ => return Err("installer can only exit from the running state".into()),
        };
        if finished_unix < started_unix {
            return Err("finish time precedes the start time".into());
        }
        if succeeded != (exit_code == Some(0)) {
            return Err("success flag must match a zero exit code".into());
        }
        self.outcome = LaunchOutcome::Exited { pid, started_unix, finished_unix, exit_code, succeeded };
        Ok(())
    }

    /// Records a launch failure. Only the prepared state is accepted: a launch
    /// failure means no process was started, so it must not replace a recorded
    /// PID. A poll failure after `Running` is not a launch failure; the recorded
    /// `Running` outcome remains the last known status and is unknown until an
    /// actual exit is observed.
    pub fn failed(&mut self, finished_unix: i64, reason: &str) -> Result<(), String> {
        if !matches!(self.outcome, LaunchOutcome::Prepared) {
            return Err("installer launch failure is only allowed before a process is recorded".into());
        }
        let reason = reason.trim();
        if !valid_failure_reason(reason) {
            return Err(format!(
                "launch failure reason must be nonempty, control-free, and at most {MAX_LAUNCH_FAILURE_REASON_LEN} characters"
            ));
        }
        if finished_unix < self.requested_unix {
            return Err("failure time precedes the launch attempt".into());
        }
        self.outcome = LaunchOutcome::LaunchFailed { finished_unix, reason: reason.to_string() };
        Ok(())
    }

    /// Returns the recorded status name, independent of any live process state.
    pub fn status(&self) -> &str {
        match &self.outcome {
            LaunchOutcome::Prepared => "prepared",
            LaunchOutcome::Running { .. } => "running",
            LaunchOutcome::Exited { .. } => "exited",
            LaunchOutcome::LaunchFailed { .. } => "launch_failed",
        }
    }

    /// Checks that a stored audit record is internally consistent.
    pub fn validate(&self) -> Result<(), String> {
        if !valid_operation_id(&self.operation_id) {
            return Err("operation id is not canonical".into());
        }
        if !valid_installer_display(&self.installer_display) || self.installer_display.trim() != self.installer_display {
            return Err("installer display is invalid".into());
        }
        if !valid_byte_cap(self.bytes) {
            return Err("installer byte count outside allowed range".into());
        }
        if !valid_sha256_hex(&self.sha256) {
            return Err("sha256 is not 64 lowercase hex characters".into());
        }
        if let Some(app)=&self.registered_app{app.validate()?;}
        match &self.outcome {
            LaunchOutcome::Prepared => {}
            LaunchOutcome::Running { pid, started_unix } => {
                if *pid == 0 {
                    return Err("installer process id must be nonzero".into());
                }
                if *started_unix < self.requested_unix {
                    return Err("start time precedes the requested time".into());
                }
            }
            LaunchOutcome::Exited { pid, started_unix, finished_unix, exit_code, succeeded } => {
                if *pid == 0 {
                    return Err("installer process id must be nonzero".into());
                }
                if *started_unix < self.requested_unix {
                    return Err("start time precedes the requested time".into());
                }
                if *finished_unix < *started_unix {
                    return Err("finish time precedes the start time".into());
                }
                if *succeeded != (*exit_code == Some(0)) {
                    return Err("success flag must match a zero exit code".into());
                }
            }
            LaunchOutcome::LaunchFailed { finished_unix, reason } => {
                if !valid_failure_reason(reason) || reason.trim() != reason {
                    return Err("launch failure reason is invalid".into());
                }
                if *finished_unix < self.requested_unix {
                    return Err("failure time precedes the launch attempt".into());
                }
            }
        }
        Ok(())
    }
}