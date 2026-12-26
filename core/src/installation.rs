//! Bounded, pure-data install-session state for the AppNest monitor.
//!
//! A session records an operation identifier, an optional registration
//! identifier, a start time, a baseline observation, and an outcome. It is
//! strictly in-memory bookkeeping over already-collected [`Observation`] values:
//! it performs no filesystem or operating-system operations and never claims
//! installer causality, ownership, or permission to delete anything.
//!
//! A `Completed` session only means that a second observation was taken after
//! the baseline and differed as recorded by [`diff_observations`]. That diff is
//! advisory, exactly like the monitor's diff: it does not prove the installer
//! created or removed anything, does not prove exclusive ownership, and is
//! never authority to clean up or delete files. A `Failed` or `Cancelled`
//! session carries nothing but a reason and a timestamp.

use crate::monitor::{diff_observations, ChangeKind, FileChange, Observation};

use serde::{Deserialize, Serialize};

use std::path::Component;

/// Maximum accepted byte length of an operation identifier.
pub const MAX_OPERATION_ID_LEN: usize = 128;

/// Maximum accepted character count of a failure or cancellation reason.
pub const MAX_REASON_LEN: usize = 512;

/// Lifecycle state of one install session.
///
/// The state is observational only. It never proves that an installer caused
/// any observed change, that any resource is exclusively owned, or that any
/// observed path may be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallSession {
    pub operation_id: String,
    pub registration_id: Option<String>,
    pub started_unix: i64,
    pub baseline: Observation,
    pub outcome: InstallOutcome,
}

/// A flat, serializable summary of one install session's observable outcome.
///
/// The summary is advisory, exactly like the session it is derived from. In
/// particular `root_display` is a lossy, display-only rendering of the root and
/// must never be used to scan or access the filesystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallObservationSummary {
    pub operation_id: String,
    pub registration_id: Option<String>,
    pub root_display: String,
    pub status: String,
    pub started_unix: i64,
    pub finished_unix: Option<i64>,
    pub created: usize,
    pub metadata_changed: usize,
    pub missing: usize,
    pub reason: Option<String>,
}

/// Terminal or pending state of an install session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallOutcome {
    Pending,
    Completed {
        finished_unix: i64,
        after: Observation,
        changes: Vec<FileChange>,
    },
    Failed {
        finished_unix: i64,
        reason: String,
    },
    Cancelled {
        finished_unix: i64,
        reason: String,
    },
}

/// Validates a bounded operation identifier made only of ASCII letters,
/// digits, underscore, dash, or dot.
fn validate_operation_id(operation_id: &str) -> Result<(), String> {
    if operation_id.is_empty() {
        return Err("operation id must not be empty".to_string());
    }
    if operation_id.len() > MAX_OPERATION_ID_LEN {
        return Err(format!(
            "operation id must be at most {} bytes: {} bytes given",
            MAX_OPERATION_ID_LEN,
            operation_id.len()
        ));
    }
    if !operation_id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte == b'.')
    {
        return Err(
            "operation id may only contain ASCII letters, digits, underscore, dash, or dot"
                .to_string(),
        );
    }
    Ok(())
}

/// Validates an optional registration identifier in the canonical lowercase
/// `hive/view/key` form used by the inventory (`hkcu` or `hklm`, `32` or `64`,
/// then a nonempty key whose canonical spelling is lowercase).
fn validate_registration_id(registration_id: &str) -> Result<(), String> {
    let mut parts = registration_id.splitn(3, '/');
    let hive = parts.next().unwrap_or("");
    let view = parts
        .next()
        .ok_or_else(|| format!("registration id must be hive/view/key: {:?}", registration_id))?;
    let key = parts
        .next()
        .ok_or_else(|| format!("registration id must be hive/view/key: {:?}", registration_id))?;

    if hive != "hkcu" && hive != "hklm" {
        return Err(format!(
            "registration id hive must be hkcu or hklm: {:?}",
            registration_id
        ));
    }
    if view != "32" && view != "64" {
        return Err(format!(
            "registration id view must be 32 or 64: {:?}",
            registration_id
        ));
    }
    if key.trim().is_empty() {
        return Err(format!(
            "registration id key must not be empty: {:?}",
            registration_id
        ));
    }
    let canonical = format!("{hive}/{view}/{}", key.to_lowercase());
    if canonical != registration_id {
        return Err(format!(
            "registration id must be in canonical lowercase form: {:?} (expected {:?})",
            registration_id, canonical
        ));
    }
    Ok(())
}

/// Validates that an observation has a nonempty absolute root and only valid
/// purely relative keys, by running a self-diff.
fn validate_observation(observation: &Observation) -> Result<(), String> {
    let root = &observation.root;
    if root.as_os_str().is_empty() {
        return Err("observation root must not be empty".to_string());
    }
    if !root.is_absolute() {
        return Err(format!(
            "observation root must be an absolute path: {:?}",
            root
        ));
    }
    if root
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "observation root must not contain parent-directory components: {:?}",
            root
        ));
    }
    diff_observations(observation, observation)?;
    Ok(())
}

/// Validates a nonempty, bounded failure or cancellation reason.
fn validate_reason(reason: &str) -> Result<(), String> {
    if reason.trim().is_empty() {
        return Err("reason must not be empty".to_string());
    }
    let length = reason.chars().count();
    if length > MAX_REASON_LEN {
        return Err(format!(
            "reason must be at most {} characters: {} given",
            MAX_REASON_LEN, length
        ));
    }
    Ok(())
}

/// Validates that the finish time does not precede the start time.
fn validate_finish_time(started_unix: i64, finished_unix: i64) -> Result<(), String> {
    if finished_unix < started_unix {
        return Err(format!(
            "finish time {} must not precede start time {}",
            finished_unix, started_unix
        ));
    }
    Ok(())
}

impl InstallSession {
    /// Creates a pending session after validating the operation identifier, the
    /// optional registration identifier, and the baseline observation.
    ///
    /// A registration identifier here is only a label copied from inventory
    /// data; supplying one does not claim ownership of the corresponding
    /// registry key.
    pub fn begin(
        operation_id: &str,
        registration_id: Option<&str>,
        started_unix: i64,
        baseline: Observation,
    ) -> Result<Self, String> {
        validate_operation_id(operation_id)?;
        if let Some(id) = registration_id {
            validate_registration_id(id)?;
        }
        validate_observation(&baseline)?;
        Ok(Self {
            operation_id: operation_id.to_string(),
            registration_id: registration_id.map(|id| id.to_string()),
            started_unix,
            baseline,
            outcome: InstallOutcome::Pending,
        })
    }

    /// Completes a pending session with a post-install observation.
    ///
    /// The finish time must not precede the start time, the post observation
    /// must share the baseline root and have valid relative keys, and the diff
    /// is recorded as advisory change data only. An existing registration
    /// identifier is preserved when `registration_id` is `None` and may not be
    /// replaced by a different identifier; a session that began unbound may be
    /// bound here by passing `Some`.
    ///
    /// All validation happens before any field is mutated, so a failed call
    /// leaves the session untouched.
    pub fn complete(
        &mut self,
        finished_unix: i64,
        after: Observation,
        registration_id: Option<&str>,
    ) -> Result<(), String> {
        if self.outcome != InstallOutcome::Pending {
            return Err(format!(
                "cannot complete a session whose status is {}",
                self.status()
            ));
        }
        validate_finish_time(self.started_unix, finished_unix)?;
        if let Some(id) = registration_id {
            validate_registration_id(id)?;
        }
        let changes = diff_observations(&self.baseline, &after)?;
        let bound_registration = match (&self.registration_id, registration_id) {
            (Some(existing), Some(new)) if existing != new => {
                return Err(format!(
                    "cannot replace registration id {:?} with {:?}",
                    existing, new
                ));
            }
            (Some(existing), _) => Some(existing.clone()),
            (None, Some(new)) => Some(new.to_string()),
            (None, None) => None,
        };

        self.registration_id = bound_registration;
        self.outcome = InstallOutcome::Completed {
            finished_unix,
            after,
            changes,
        };
        Ok(())
    }

    /// Marks a pending session as failed with a nonempty bounded reason.
    ///
    /// No post observation or change data is recorded. All validation happens
    /// before mutation.
    pub fn fail(&mut self, finished_unix: i64, reason: &str) -> Result<(), String> {
        if self.outcome != InstallOutcome::Pending {
            return Err(format!(
                "cannot fail a session whose status is {}",
                self.status()
            ));
        }
        validate_finish_time(self.started_unix, finished_unix)?;
        validate_reason(reason)?;
        self.outcome = InstallOutcome::Failed {
            finished_unix,
            reason: reason.to_string(),
        };
        Ok(())
    }

    /// Marks a pending session as cancelled with a nonempty bounded reason.
    ///
    /// No post observation or change data is recorded. All validation happens
    /// before mutation.
    pub fn cancel(&mut self, finished_unix: i64, reason: &str) -> Result<(), String> {
        if self.outcome != InstallOutcome::Pending {
            return Err(format!(
                "cannot cancel a session whose status is {}",
                self.status()
            ));
        }
        validate_finish_time(self.started_unix, finished_unix)?;
        validate_reason(reason)?;
        self.outcome = InstallOutcome::Cancelled {
            finished_unix,
            reason: reason.to_string(),
        };
        Ok(())
    }

    /// Checks that this session is internally consistent using the same
    /// validators applied during construction and transition.
    ///
    /// The operation identifier, the optional registration identifier, and the
    /// baseline observation must all be valid. A `Pending` outcome is always
    /// consistent. A `Completed` outcome must have a finish time not preceding
    /// the start, and its recorded `changes` must exactly equal a fresh
    /// [`diff_observations`] of the baseline against the stored `after`
    /// observation. `Failed` and `Cancelled` outcomes must have a finish time
    /// not preceding the start and a valid reason.
    ///
    /// This performs no filesystem or operating-system work and reads nothing
    /// from disk: it only re-checks already-collected data. It establishes
    /// internal consistency, not tamper-proof auditing, and carries the same
    /// advisory-only meaning as the rest of this module.
    pub fn validate(&self) -> Result<(), String> {
        validate_operation_id(&self.operation_id)?;
        if let Some(id) = &self.registration_id {
            validate_registration_id(id)?;
        }
        validate_observation(&self.baseline)?;
        match &self.outcome {
            InstallOutcome::Pending => Ok(()),
            InstallOutcome::Completed {
                finished_unix,
                after,
                changes,
            } => {
                validate_finish_time(self.started_unix, *finished_unix)?;
                let expected = diff_observations(&self.baseline, after)?;
                if &expected != changes {
                    return Err(format!(
                        "completed session {} has changes inconsistent with its observations",
                        self.operation_id
                    ));
                }
                Ok(())
            }
            InstallOutcome::Failed {
                finished_unix,
                reason,
            }
            | InstallOutcome::Cancelled {
                finished_unix,
                reason,
            } => {
                validate_finish_time(self.started_unix, *finished_unix)?;
                validate_reason(reason)?;
                Ok(())
            }
        }
    }

    /// Builds a flat summary of this session's observable outcome.
    ///
    /// change counts are derived only from a `Completed` session's recorded
    /// changes and are zero otherwise. `root_display` is the lossy
    /// `to_string_lossy` rendering of the baseline root, for display only; it
    /// is never used to scan or access the filesystem.
    pub fn summary(&self) -> InstallObservationSummary {
        let mut created = 0;
        let mut metadata_changed = 0;
        let mut missing = 0;
        let (finished_unix, reason) = match &self.outcome {
            InstallOutcome::Pending => (None, None),
            InstallOutcome::Completed {
                finished_unix,
                changes,
                ..
            } => {
                for change in changes {
                    match change.kind {
                        ChangeKind::Created => created += 1,
                        ChangeKind::MetadataChanged => metadata_changed += 1,
                        ChangeKind::Missing => missing += 1,
                    }
                }
                (Some(*finished_unix), None)
            }
            InstallOutcome::Failed {
                finished_unix,
                reason,
            }
            | InstallOutcome::Cancelled {
                finished_unix,
                reason,
            } => (Some(*finished_unix), Some(reason.clone())),
        };
        InstallObservationSummary {
            operation_id: self.operation_id.clone(),
            registration_id: self.registration_id.clone(),
            root_display: self.baseline.root.to_string_lossy().into_owned(),
            status: self.status().to_string(),
            started_unix: self.started_unix,
            finished_unix,
            created,
            metadata_changed,
            missing,
            reason,
        }
    }

    /// Returns the current status as one of `pending`, `completed`, `failed`,
    /// or `cancelled`.
    pub fn status(&self) -> &'static str {
        match self.outcome {
            InstallOutcome::Pending => "pending",
            InstallOutcome::Completed { .. } => "completed",
            InstallOutcome::Failed { .. } => "failed",
            InstallOutcome::Cancelled { .. } => "cancelled",
        }
    }
}
