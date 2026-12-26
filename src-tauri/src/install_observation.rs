//! Tauri command surface for choosing and beginning read-only install
//! observations.
//!
//! The desktop UI never supplies a filesystem path or command arguments over IPC.
//! A user-selected EXE can be launched only after a second native confirmation.
//! A root enters through the native folder picker shown by `observation_choose_root`, and
//! that root is then validated by
//! [`appnest_core::installation_flow::ObservationScope::from_explicit_root`].
//! The directory scan remains a bounded, read-only metadata observation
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

use appnest_core::installation::{InstallObservationSummary,InstallOutcome};
use appnest_core::installer::{launch_installer, InstallerCandidate, InstallerLaunchAudit, InstallerProcess, LaunchOutcome};
use appnest_core::installation_flow::{
    begin_observation, finish_observation, ObservationScope,
};
use appnest_core::registration_observation::{diff_evidence, RegistryEvidence, RegistryChangeKind, MAX_REGISTRY_ENTRIES,InstallRegistrationCandidate,newly_registered_candidates};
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
    selected_installer: Option<InstallerCandidate>,
    active_process: Option<TrackedProcess>,
    launch_failure: Option<(i64, String)>,
    install_candidates:Option<(String,Vec<InstallRegistrationCandidate>)>,
}

struct TrackedProcess {
    process: InstallerProcess,
    started_unix: i64,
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
        selection.selected_installer = None;
        selection.active_id = Some(operation_id);
        selection.install_candidates=None;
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
        if selection.active_process.is_some() || selection.launch_failure.is_some() {
            return Err("poll the installer until its recorded outcome is available before finishing or cancelling".into());
        }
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
        selection.selected_installer = None;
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
        if selection.active_process.is_some() || selection.launch_failure.is_some() {
            return Err("poll the installer until its recorded outcome is available before finishing or cancelling".into());
        }
        let id = selection
            .active_id
            .clone()
            .ok_or_else(|| "no observation is active".to_string())?;

        let mut store = open_store(&app, false)?;
        let session = store
            .cancel_install_observation(&id, cancelled_unix, "user cancelled observation")
            .map_err(|e| e.to_string())?;

        selection.active_id = None;
        selection.selected_installer = None;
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


/// Select an EXE only through a native dialog. No renderer paths or arguments.
#[tauri::command]
pub async fn installer_choose(app: AppHandle) -> Result<Option<(String,u64,String)>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ObservationUiState>();
        let mut selection = lock_selection(&state)?;
        let id = selection.active_id.as_deref().ok_or("begin an observation first")?;
        let store = open_store(&app,false)?;
        if store.installer_launch(id).map_err(|e| e.to_string())?.is_some() {
            return Err("an installer launch has already been attempted".into());
        }
        let Some(file) = app.dialog().file().set_title("Choose installer EXE").add_filter("Windows EXE",&["exe"]).blocking_pick_file() else { return Ok(None); };
        let path = file.into_path().map_err(|e| e.to_string())?;
        let candidate = InstallerCandidate::from_explicit_file(&path)?;
        let display = candidate.path().to_string_lossy().into_owned();
        if display.chars().count() > 256 { return Err("installer path exceeds audit display limit".into()); }
        let result = (display,candidate.bytes(),candidate.sha256_hex());
        selection.selected_installer = Some(candidate);
        Ok(Some(result))
    }).await.map_err(|e| e.to_string())?
}

/// User must confirm the exact candidate. Audit preparation precedes execution.
#[tauri::command]
pub async fn installer_launch_selected(app: AppHandle) -> Result<InstallerLaunchAudit,String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<ObservationUiState>();
        let mut selection = lock_selection(&state)?;
        let id = selection.active_id.clone().ok_or("begin an observation first")?;
        if selection.active_process.is_some() || selection.launch_failure.is_some() {
            return Err("an installer launch is already being tracked".into());
        }
        let candidate = selection.selected_installer.clone().ok_or("choose an installer first")?;
        let display = candidate.path().to_string_lossy().into_owned();
        let hash = candidate.sha256_hex();
        let mut store = open_store(&app,false)?;
        if store.installer_launch(&id).map_err(|e|e.to_string())?.is_some() {
            return Err("an installer launch has already been attempted".into());
        }
        let confirmed = app.dialog().message(format!("即将真正运行这个安装器，使用当前用户权限，不自动提权。它可能修改观察目录以外的系统内容。只跟踪直接父进程，退出不代表安装完成。\n\n{}\nSHA-256: {}\n\n是否继续？",display,hash))
            .title("AppNest 安装器确认")
            .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed { return Err("user cancelled launch".into()); }
        let requested = unix_now()?;
        store.prepare_installer_launch(&id,&display,candidate.bytes(),&hash,requested).map_err(|e|e.to_string())?;
        selection.selected_installer = None;
        match launch_installer(&candidate) {
            Ok(process) => {
                let pid = process.pid();
                let started = unix_now().unwrap_or(requested).max(requested);
                selection.active_process = Some(TrackedProcess{process,started_unix:started});
                store.record_installer_started(&id,pid,started).map_err(|e|e.to_string())
            }
            Err(e) => {
                let mut reason:String = e.chars().filter(|c|!c.is_control()).take(512).collect();
                if reason.trim().is_empty(){reason="installer launch failed".into();}
                let reason=reason.trim().to_owned();
                let finished=unix_now().unwrap_or(requested).max(requested);
                selection.launch_failure=Some((finished,reason.clone()));
                let record=store.record_installer_launch_failure(&id,finished,&reason).map_err(|e|e.to_string())?;
                selection.launch_failure=None;
                Ok(record)
            }
        }
    }).await.map_err(|e|e.to_string())?
}

/// Poll the actual child handle only while the current desktop process owns it.
/// A prior persisted Running state is not a live PID assertion after restart.
#[tauri::command]
pub async fn installer_poll(app: AppHandle) -> Result<Option<InstallerLaunchAudit>,String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<ObservationUiState>();
        let mut selection=lock_selection(&state)?;
        let Some(id)=selection.active_id.clone() else {return Ok(None);};
        let mut store=open_store(&app,false)?;
        let mut audit=store.installer_launch(&id).map_err(|e|e.to_string())?;
        if let Some((finished,reason))=selection.launch_failure.clone(){
            let row=store.record_installer_launch_failure(&id,finished,&reason).map_err(|e|e.to_string())?;
            selection.launch_failure=None;
            return Ok(Some(row));
        }
        if let Some(tracked)=selection.active_process.as_mut(){
            let row=audit.as_ref().ok_or("launch audit missing")?;
            if matches!(row.outcome,LaunchOutcome::Prepared){
                audit=Some(store.record_installer_started(&id,tracked.process.pid(),tracked.started_unix).map_err(|e|e.to_string())?);
            }
            let status=tracked.process.poll()?;
            if !status.running {
                let finished=unix_now().unwrap_or(tracked.started_unix).max(tracked.started_unix);
                let row=store.record_installer_exit(&id,finished,status.exit_code,status.succeeded.unwrap_or(false)).map_err(|e|e.to_string())?;
                selection.active_process=None;
                audit=Some(row);
            }
        }
        Ok(audit)
    }).await.map_err(|e|e.to_string())?
}

type RegistrationSummary = (i64, usize, Option<(i64, usize, usize, usize, usize)>);

fn registration_summary(store: &Store, id: &str) -> Result<Option<RegistrationSummary>, String> {
    let Some((at, baseline, after)) = store.registration_evidence(id).map_err(|e| e.to_string())? else { return Ok(None); };
    let counts = if let Some((end, evidence)) = after {
        let changes = diff_evidence(&baseline, &evidence)?;
        let mut added=0; let mut changed=0; let mut missing=0;
        for change in changes {
            match change.kind {
                RegistryChangeKind::Added => added+=1,
                RegistryChangeKind::Changed => changed+=1,
                RegistryChangeKind::Missing => missing+=1,
            }
        }
        Some((end,evidence.entries.len(),added,changed,missing))
    } else { None };
    Ok(Some((at,baseline.entries.len(),counts)))
}

/// Read-only summary of already stored evidence; never scans the registry.
#[tauri::command]
pub async fn registration_observation_status(app: AppHandle) -> Result<Option<RegistrationSummary>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<ObservationUiState>();
        let selection=lock_selection(&state)?;
        let Some(id)=selection.active_id.as_deref() else {return Ok(None);};
        registration_summary(&open_store(&app,false)?,id)
    }).await.map_err(|e|e.to_string())?
}

fn capture_registration(app: &AppHandle, after: bool) -> Result<RegistrationSummary,String> {
    let state=app.state::<ObservationUiState>();
    let selection=lock_selection(&state)?;
    let id=selection.active_id.as_deref().ok_or("begin an observation first")?;
    if selection.active_process.is_some() || selection.launch_failure.is_some() {
        return Err("poll installer until a recorded terminal outcome before capturing registration evidence".into());
    }
    let mut store=open_store(app,false)?;
    let existing=registration_summary(&store,id)?;
    let launch=store.installer_launch(id).map_err(|e|e.to_string())?;
    if after {
        if existing.as_ref().is_none_or(|r|r.2.is_some()) {
            return Err("registration after requires an uncompleted baseline".into());
        }
        if launch.as_ref().is_some_and(|a|matches!(a.outcome,LaunchOutcome::Prepared|LaunchOutcome::Running{..})) {
            return Err("installer launch outcome is not terminal".into());
        }
    } else if existing.is_some() || launch.is_some() {
        return Err("capture registration baseline before any installer launch".into());
    }
    let phase=if after {"确认已结束安装（如有），采集后置登记证据？"} else {"请在安装之前采集基线。现在开始？"};
    let confirmed=app.dialog().message(format!(
        "只读扫描 HKLM/HKCU 的卸载登记（32/64 位视图），最多 20,000 条枚举项，将登记元数据保存在 AppNest 本地数据库。不是全注册表扫描，不证明归属，不会修改或删除注册表。\n\n{}",phase))
        .title("AppNest 卸载登记观察")
        .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel).blocking_show();
    if !confirmed { return Err("用户取消登记观察".into()); }
    let report=appnest_core::windows::scan_raw_bounded(MAX_REGISTRY_ENTRIES)?;
    let evidence=RegistryEvidence::from_raw_report(&report,MAX_REGISTRY_ENTRIES)?;
    let at=unix_now()?;
    if after {store.record_registration_after(id,at,evidence)} else {store.record_registration_baseline(id,at,evidence)}
        .map_err(|e|e.to_string())?;
    registration_summary(&store,id)?.ok_or("registration evidence was not recorded".into())
}

#[tauri::command]
pub async fn registration_observation_baseline(app: AppHandle) -> Result<RegistrationSummary,String> {
    tauri::async_runtime::spawn_blocking(move || capture_registration(&app,false)).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn registration_observation_after(app: AppHandle) -> Result<RegistrationSummary,String> {
    tauri::async_runtime::spawn_blocking(move || capture_registration(&app,true)).await.map_err(|e|e.to_string())?
}

// Candidate evidence never authorizes access or implies installer causality.
fn read_install_candidates(store:&Store,operation_id:&str)->Result<(std::path::PathBuf,appnest_core::inventory::Report,Vec<InstallRegistrationCandidate>),String>{
    let session=store.installation_observation(operation_id).map_err(|e|e.to_string())?.ok_or("观察记录不存在")?;
    if !matches!(session.outcome,InstallOutcome::Completed{..}){return Err("仅可查看已完成的观察".into());}
    let (_,before,after)=store.registration_evidence(operation_id).map_err(|e|e.to_string())?.ok_or("没有安装前登记证据")?;
    let (_,after)=after.ok_or("没有安装后登记证据")?;
    let raw=appnest_core::windows::scan_raw_bounded(MAX_REGISTRY_ENTRIES)?;
    let (report,mut candidates)=newly_registered_candidates(&before,&after,raw)?;
    if let Some(bound)=session.registration_id.as_ref(){candidates.retain(|c|&c.registration_id==bound);}
    Ok((session.baseline.root,report,candidates))
}

#[tauri::command]
pub async fn registration_install_candidates(app:AppHandle,operation_id:String)->Result<Vec<InstallRegistrationCandidate>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<ObservationUiState>();let mut selection=lock_selection(&state)?;
        selection.install_candidates=None;
        if selection.active_id.is_some(){return Err("先结束当前安装观察".into());}
        let (_,_,candidates)=read_install_candidates(&open_store(&app,false)?,&operation_id)?;
        selection.install_candidates=Some((operation_id,candidates.clone()));
        Ok(candidates)
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn registration_attach_install_candidate(app:AppHandle,operation_id:String,registration_id:String)->Result<Option<appnest_core::managed_resources::BoundRoot>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<ObservationUiState>();let mut selection=lock_selection(&state)?;
        let (preview_id,preview)=selection.install_candidates.take().ok_or("请先刷新安装登记候选")?;
        if selection.active_id.is_some()||preview_id!=operation_id{return Err("观察上下文已变化，请刷新候选".into());}
        let registration_id=super::canonical_registration_id(&registration_id)?;
        let expected=preview.iter().find(|c|c.registration_id==registration_id).ok_or("未预览此登记候选")?;
        let mut store=open_store(&app,false)?;
        let (observed,_,current)=read_install_candidates(&store,&operation_id)?;
        if !current.contains(expected){return Err("登记候选已变化，请刷新".into());}
        let Some(picked)=app.dialog().file().set_title("选择与原观察完全相同的应用专用目录").blocking_pick_folder()else{return Ok(None);};
        let root=appnest_core::managed_path::validate_managed_root(&picked.into_path().map_err(|e|e.to_string())?)?;
        if root!=observed{return Err("所选目录与原观察目录不一致".into());}
        if !app.dialog().message(format!("建立明确选择的应用与原观察目录的本地关联。新增登记仅是时间上的观察线索，不证明安装程序造成变化、目录独占或初始备份完成；不会扫描、移动或删除文件。\n\n应用：{} {}\n发布者：{}\n登记：{}\n目录：{}\n\n确认建立关联？",expected.name,expected.version,expected.publisher,expected.registration_id,root.display())).title("AppNest 安装后关联目录").buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel).blocking_show(){return Ok(None);}
        let (fresh_root,report,fresh)=read_install_candidates(&store,&operation_id)?;
        if fresh_root!=root||!fresh.contains(expected){return Err("确认期间观察或登记变化，请刷新候选".into());}
        store.attach_managed_root(&report,&registration_id,&next_operation_id()?,&root,unix_now()?).map(Some).map_err(|e|e.to_string())
    }).await.map_err(|e|e.to_string())?
}
