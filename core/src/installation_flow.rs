//! Bounded orchestration of read-only install observations.
//!
//! This module connects an explicitly caller-authorized observation scope to
//! the storage layer's install-session bookkeeping. It performs only the
//! bounded, read-only metadata scan provided by [`crate::monitor`]; it never
//! writes to the observed filesystem (its only writes are to its own [`Store`]
//! audit records), never launches a process, and never exposes any IPC surface.
//!
//! [`ObservationScope`] is not a consent or security mechanism. A trusted
//! caller must explicitly choose and authorize the root it passes to
//! [`ObservationScope::from_explicit_root`]; the type merely records that
//! already-authorized choice together with an entry cap. Paths are never taken
//! from an untrusted persisted record and used for scanning: observations are
//! always taken from the scope root supplied by the caller.
//!
//! Observations and sessions are advisory only. A completed session means a
//! second read-only observation differed from the baseline; it makes no claim
//! that an installer caused the change, that any resource is exclusively
//! owned, or that any observed path may be deleted.

use crate::installation::{InstallOutcome, InstallSession, MAX_REASON_LEN};
use crate::monitor::{self, Observation};
use crate::storage::Store;

use std::path::{Path, PathBuf};

/// Hard upper bound on the number of entries accepted by an observation scope.
pub const MAX_OBSERVATION_ENTRIES: usize = 100_000;

/// A caller-authorized, canonical observation root and its entry cap.
///
/// The fields are private so a scope can only be produced by
/// [`ObservationScope::from_explicit_root`], which validates the root before
/// canonicalizing it. Constructing a scope still requires a trusted caller to
/// explicitly authorize the root: the type is not a consent mechanism, grants
/// no permissions, and is never derived from untrusted input or IPC.
#[derive(Clone, Debug)]
pub struct ObservationScope {
    root: PathBuf,
    max_entries: usize,
}

impl ObservationScope {
    /// Creates a scope from a caller-authorized explicit root.
    ///
    /// `max_entries` must lie in `1..=MAX_OBSERVATION_ENTRIES`. The root is
    /// passed through the monitor's fixed-drive/reparse/ancestor validation and
    /// stored in canonical form; the caller is responsible for having
    /// explicitly authorized that root before calling this function.
    pub fn from_explicit_root(root: &Path, max_entries: usize) -> Result<Self, String> {
        if max_entries == 0 || max_entries > MAX_OBSERVATION_ENTRIES {
            return Err(format!(
                "observation entry cap must be between 1 and {}: {} given",
                MAX_OBSERVATION_ENTRIES, max_entries
            ));
        }
        let canonical = monitor::validate_scan_root(root)?;
        Ok(Self {
            root: canonical,
            max_entries,
        })
    }

    /// Returns the validated canonical root of this scope.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the maximum number of entries accepted by this scope.
    pub fn max_entries(&self) -> usize {
        self.max_entries
    }

    /// Revalidates the canonical root, then performs one bounded read-only scan.
    ///
    /// The root is validated again before scanning so a detectable canonical
    /// root change (for example, the path now resolving elsewhere) is rejected
    /// rather than scanned. This revalidation does not defend against
    /// same-path substitution or time-of-check/time-of-use races between
    /// validation and traversal. The returned observation must report the same
    /// canonical root as the scope; anything else is treated as an error rather
    /// than a partial result.
    fn scan(&self) -> Result<Observation, String> {
        let revalidated = monitor::validate_scan_root(&self.root)?;
        if revalidated != self.root {
            return Err(format!(
                "observation root changed since the scope was created: {:?} vs {:?}",
                revalidated, self.root
            ));
        }
        let observation = monitor::scan_directory(&revalidated, self.max_entries)?;
        if observation.root != self.root {
            return Err(format!(
                "observation returned an unexpected root: {:?} (expected {:?})",
                observation.root, self.root
            ));
        }
        Ok(observation)
    }

    /// Returns whether the given canonical root matches this scope's root.
    fn matches_root(&self, root: &Path) -> bool {
        root == self.root.as_path()
    }
}

/// Builds a bounded, nonempty failure reason from a scan error.
fn bounded_failure_reason(error: &str) -> String {
    const PREFIX: &str = "observation scan failed: ";
    let budget = MAX_REASON_LEN.saturating_sub(PREFIX.chars().count());
    let mut reason = String::from(PREFIX);
    reason.extend(error.chars().take(budget));
    if reason.trim().is_empty() {
        return "observation scan failed".to_string();
    }
    reason
}

/// Begins an install observation over an explicitly authorized scope.
///
/// An operation identifier that already exists is rejected before any scan, so
/// an existing session is never overwritten. Otherwise the scope is scanned
/// once and the resulting baseline is stored through
/// [`Store::begin_install_observation`]. If the baseline scan fails, no pending
/// session is created and the scan error is returned.
pub fn begin_observation(
    store: &Store,
    scope: &ObservationScope,
    id: &str,
    registration_id: Option<&str>,
    started_unix: i64,
) -> Result<InstallSession, String> {
    if store
        .installation_observation(id)
        .map_err(|error| error.to_string())?
        .is_some()
    {
        return Err(format!("install observation already exists: {}", id));
    }

    // Validate the request identifier and registration before any traversal.
    // The probe session is discarded; storage is not touched here.
    InstallSession::begin(
        id,
        registration_id,
        started_unix,
        Observation {
            root: scope.root().to_path_buf(),
            files: std::collections::BTreeMap::new(),
        },
    )?;

    let baseline = scope.scan()?;

    store
        .begin_install_observation(id, registration_id, started_unix, baseline)
        .map_err(|error| error.to_string())
}

/// Finishes a pending install observation over an explicitly authorized scope.
///
/// The stored session is loaded first. A missing or already-terminal session,
/// a different scope root, an earlier finish time, or an invalid or conflicting
/// registration identifier are all rejected before any scan. Those finish
/// invariants are probed on a clone of the session against its own baseline, so
/// the stored session is never mutated before a successful transition.
///
/// On a successful scan the session is completed through
/// [`Store::complete_install_observation`]. On a scan failure the session is
/// marked failed through [`Store::fail_install_observation`] with a bounded,
/// nonempty reason.
///
/// On a scan failure this function returns the `Ok` value that is the failed
/// [`InstallSession`]; the caller must inspect [`InstallSession::status`] and
/// must not treat a successful `Result` as a successful observation. The
/// observation is read-only and makes no installer-causality claim.
pub fn finish_observation(
    store: &mut Store,
    scope: &ObservationScope,
    id: &str,
    registration_id: Option<&str>,
    finished_unix: i64,
) -> Result<InstallSession, String> {
    let stored = store
        .installation_observation(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("unknown install observation: {}", id))?;

    if stored.outcome != InstallOutcome::Pending {
        return Err(format!(
            "install observation {} is not pending: {}",
            id,
            stored.status()
        ));
    }

    if !scope.matches_root(stored.baseline.root.as_path()) {
        return Err(format!(
            "observation scope root {:?} does not match the stored baseline root {:?}",
            scope.root(),
            stored.baseline.root
        ));
    }

    // Probe the finish invariants (finish time, registration validity and
    // conflicts) on a clone against its own baseline without touching storage.
    let mut probe = stored.clone();
    let probe_baseline = probe.baseline.clone();
    probe
        .complete(finished_unix, probe_baseline, registration_id)
        .map_err(|error| {
            format!(
                "install observation {} cannot be finished as requested: {}",
                id, error
            )
        })?;

    // Only the explicitly authorized scope root is ever scanned; no path is
    // taken from the persisted record.
    match scope.scan() {
        Ok(after) => store
            .complete_install_observation(id, finished_unix, after, registration_id)
            .map_err(|error| error.to_string()),
        Err(scan_error) => {
            let reason = bounded_failure_reason(&scan_error);
            store
                .fail_install_observation(id, finished_unix, &reason)
                .map_err(|error| error.to_string())
        }
    }
}
