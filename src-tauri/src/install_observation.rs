//! Tauri command surface for choosing and beginning read-only install
//! observations.
//!
//! The desktop UI never supplies a filesystem path over IPC and never asks this
//! module to launch a process or a shell. The only way a root enters the system
//! is through the native folder picker shown by `observation_choose_root`, and
//! that root is then validated by
//! [`appnest_core::installation_flow::ObservationScope::from_explicit_root`].
//! Everything afterwards is the bounded, read-only metadata observation
//! provided by `appnest_core::installation_flow`; its results are advisory and
//! never authority to claim ownership of, clean up, or delete anything.
//!
//! [`ObservationUiState`] keeps just enough desktop state to enforce the
//! lifecycle rules of this stage: at most one selected scope and at most one
//! active (begun but not yet finished/cancelled) session at a time.
#![cfg(windows)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use appnest_core::installation::InstallObservationSummary;
use appnest_core::installation_flow::{
    begin_observation, finish_observation, ObservationScope,
};
use appnest_core::storage::Store;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

/// Entry cap passed to every observation scope created by this UI surface.
const OBSERVATION_ENTRY_CAP: usize = 20_000;

/// Desktop-side observation state registered with the Tauri app.
///
/// The inner selection is guarded by a mutex so the "one selected scope, one
/// active session" invariant holds even though commands run concurrently.
#[derive(Default)]
pub struct ObservationUiState(Mutex<Selection>);

#[derive(Default)]
struct Selection {
    scope: Option<ObservationScope>,
    active_id: Option<String>,
}

/// Locks the selection, mapping a poisoned mutex to a user-facing error.
fn lock_selection(state: &ObservationUiState) -> Result<MutexGuard<'_, Selection>, String> {
    state
        .0
        .lock()
        .map_err(|_| "observation state is unavailable".to_string())
}

/// Current wall-clock time as Unix seconds.
fn unix_now() -> Result<i64, String> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("system clock: {e}"))?
        .as_secs();
    i64::try_from(secs).map_err(|e| format!("system clock: {e}"))
}

/// Per-process sequence keeping operation IDs unique within the same nanosecond.
static OPERATION_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Builds an operation ID from Unix nanoseconds, the process ID, and an atomic
/// counter. The result contains only characters accepted by the core's
/// operation-ID validator and stays well below its length limit.
fn next_operation_id() -> Result<String, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("system clock: {e}"))?
        .as_nanos();
    let pid = std::process::id();
    let seq = OPERATION_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(format!("obs-{nanos}-{pid}-{seq}"))
}

/// Opens the application database, creating its parent directory only when the
/// caller explicitly asks for it.
///
/// When `create_parent` is false the database must already exist: this surface
/// never creates a database as a side effect of reading observation state.
fn open_store(app: &AppHandle, create_parent: bool) -> Result<Store, String> {
    let path = super::database_path(app)?;
    if create_parent {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
    } else {
        match path.try_exists() {
            Ok(true) => {}
            Ok(false) => {
                return Err(format!("database {} does not exist", path.display()));
            }
            Err(e) => return Err(format!("check {}: {e}", path.display())),
        }
    }
    Store::open_path(&path).map_err(|e| format!("open {}: {e}", path.display()))
}

/// Lets the user pick the directory to observe with the native folder picker.
///
/// The picker runs on a blocking worker thread, never on the main thread. No
/// path is accepted from the caller: the only way to set a scope is through
/// this native dialog. Cancelling (`None`) leaves the current state unchanged.
/// An active observation pins the scope, so choosing a new root is rejected
/// while a session is in progress.
#[tauri::command]
pub async fn observation_choose_root(app: AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>, String> {
        let state = app.state::<ObservationUiState>();
        let mut selection = lock_selection(&state)?;
        if selection.active_id.is_some() {
            return Err(
                "cannot change the observation root while an observation is active".to_string(),
            );
        }

        let picked = app
            .dialog()
            .file()
            .set_title("选择要观察的目录")
            .blocking_pick_folder();

        let Some(file_path) = picked else {
            return Ok(None);
        };

        let path = file_path
            .into_path()
            .map_err(|e| format!("chosen directory is not a local path: {e}"))?;
        let scope = ObservationScope::from_explicit_root(&path, OBSERVATION_ENTRY_CAP)?;
        let root_display = scope.root().to_string_lossy().into_owned();
        selection.scope = Some(scope);
        Ok(Some(root_display))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Begins a read-only install observation over the selected scope.
///
/// A scope must already be selected and no other observation may be active.
/// The operation ID is generated here; nothing about it comes from the caller.
/// `active_id` is recorded only after `begin_observation` succeeds, so a failed
/// baseline scan leaves the state able to retry.
#[tauri::command]
pub async fn observation_begin(app: AppHandle) -> Result<InstallObservationSummary, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<InstallObservationSummary, String> {
        let started_unix = unix_now()?;
        let operation_id = next_operation_id()?;

        let state = app.state::<ObservationUiState>();
        let mut selection = lock_selection(&state)?;
        if selection.active_id.is_some() {
            return Err("an observation is already active".to_string());
        }
        let scope = selection
            .scope
            .as_ref()
            .ok_or_else(|| "choose an observation root first".to_string())?;

        let confirmed = app
            .dialog()
            .message(format!(
                "仅扫描此目录的文件元数据，不读取文件内容：\n{}\n是否开始观察？",
                scope.root().display()
            ))
            .title("AppNest 安装观察")
            .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
            .blocking_show();
        if !confirmed {
            return Err("已取消开始观察".into());
        }

        let store = open_store(&app, true)?;
        let session = begin_observation(&store, scope, &operation_id, None, started_unix)?;

        let summary = session.summary();
        selection.active_id = Some(operation_id);
        Ok(summary)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Finishes the active observation and records its terminal state.
///
/// An active session and its selected scope are required. The database is
/// opened in existing-only mode, so a missing database is an error rather than
/// something this command creates. `active_id` is cleared only after the core
/// completes the terminal database transition; if that transition fails the
/// session stays active and can be retried or cancelled. A terminal outcome that
/// reports the observation as failed is still returned as a summary, not as an
/// error.
#[tauri::command]
pub async fn observation_finish(app: AppHandle) -> Result<InstallObservationSummary, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<InstallObservationSummary, String> {
        let finished_unix = unix_now()?;

        let state = app.state::<ObservationUiState>();
        let mut selection = lock_selection(&state)?;
        let id = selection
            .active_id
            .clone()
            .ok_or_else(|| "no observation is active".to_string())?;
        let scope = selection
            .scope
            .as_ref()
            .ok_or_else(|| "choose an observation root first".to_string())?;

        let mut store = open_store(&app, false)?;
        let session = finish_observation(&mut store, scope, &id, None, finished_unix)?;

        selection.active_id = None;
        Ok(session.summary())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Cancels the active observation on user request.
///
/// Only the desktop-held active operation ID is used; no identifier is accepted
/// from the front end. `active_id` is cleared only after the core successfully
/// records the cancelled terminal state, so a failed database transition leaves
/// the session active.
#[tauri::command]
pub async fn observation_cancel(app: AppHandle) -> Result<InstallObservationSummary, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<InstallObservationSummary, String> {
        let cancelled_unix = unix_now()?;

        let state = app.state::<ObservationUiState>();
        let mut selection = lock_selection(&state)?;
        let id = selection
            .active_id
            .clone()
            .ok_or_else(|| "no observation is active".to_string())?;

        let mut store = open_store(&app, false)?;
        let session = store
            .cancel_install_observation(&id, cancelled_unix, "user cancelled observation")
            .map_err(|e| e.to_string())?;

        selection.active_id = None;
        Ok(session.summary())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reports the summary of the active observation, if any.
///
/// Returns `None` when no observation is active, without touching the database.
/// Otherwise the active operation ID is looked up in the existing database and
/// its session summary returned; a session that is missing from the database is
/// an error, since the desktop state claims it is active.
#[tauri::command]
pub async fn observation_active(
    app: AppHandle,
) -> Result<Option<InstallObservationSummary>, String> {
    tauri::async_runtime::spawn_blocking(
        move || -> Result<Option<InstallObservationSummary>, String> {
            let state = app.state::<ObservationUiState>();
            let selection = lock_selection(&state)?;
            let Some(id) = selection.active_id.clone() else {
                return Ok(None);
            };

            let store = open_store(&app, false)?;
            let session = store
                .installation_observation(&id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("active observation {id} was not found"))?;
            Ok(Some(session.summary()))
        },
    )
    .await
    .map_err(|e| e.to_string())?
}

/// Returns the most recent observation summaries, newest first.
///
/// A missing database is treated as an empty history: reading history never
/// creates a database. Otherwise the database is opened in existing-only mode
/// and up to 100 recent summaries are returned.
#[tauri::command]
pub async fn observation_history(
    app: AppHandle,
) -> Result<Vec<InstallObservationSummary>, String> {
    tauri::async_runtime::spawn_blocking(
        move || -> Result<Vec<InstallObservationSummary>, String> {
            let path = super::database_path(&app)?;
            match path.try_exists() {
                Ok(true) => {}
                Ok(false) => return Ok(Vec::new()),
                Err(e) => return Err(format!("check {}: {e}", path.display())),
            }

            let store = open_store(&app, false)?;
            store
                .recent_install_observations(100)
                .map_err(|e| e.to_string())
        },
    )
    .await
    .map_err(|e| e.to_string())?
}
