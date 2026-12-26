//! Trusted native picker/confirmation boundary for backup and new-folder restore.
#![cfg(windows)]
use appnest_core::{
    backup_capture::capture_backup,
    backup_manifest::{validate_capture_id, BackupManifest, MAX_BACKUP_ENTRIES, MAX_BACKUP_BYTES},
    backup_restore::restore_to_new,
    backup_verify::verify_backup,
    restore_plan::{RestoreDisposition,RestoreChange},
    restore_missing::restore_missing,
    conflict_prepare::{prepare_conflicts,select_exact_conflicts,PreparedConflicts},
    conflict_commit::commit_prepared_conflicts,
    restore_preview::preview_original_location,
};
use std::{path::{Path,PathBuf},sync::{Mutex,atomic::{AtomicU64,Ordering}},time::{SystemTime,UNIX_EPOCH}};
use tauri::{AppHandle,Manager};
use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};

#[derive(Default)]
pub struct BackupUiState(Mutex<Selection>);
#[derive(Default)]
struct Selection{
    source:Option<PathBuf>,vault:Option<PathBuf>,capture:Option<PathBuf>,destination:Option<PathBuf>,original:Option<PathBuf>,preview:Option<Vec<RestoreChange>>,prepared:Option<PreparedConflicts>,
}
enum Slot{Source,Vault,Capture,Destination,Original}
type Summary=(String,String,usize,u64);
static NEXT_ID:AtomicU64=AtomicU64::new(0);

fn identifier(prefix:&str)->Result<(String,i64),String>{
    let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?;
    let at=i64::try_from(now.as_secs()).map_err(|e|e.to_string())?;
    Ok((format!("{prefix}-{}-{}-{}",now.as_nanos(),std::process::id(),NEXT_ID.fetch_add(1,Ordering::Relaxed)),at))
}
fn capture_parts(path:&Path)->Result<(&Path,&str),String>{
    let id=path.file_name().and_then(|s|s.to_str()).ok_or("invalid capture folder name")?;
    validate_capture_id(id)?;
    Ok((path.parent().ok_or("capture folder must have a parent")?,id))
}
fn summary(path:&Path,m:BackupManifest)->Result<Summary,String>{
    let bytes=m.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
    Ok((m.capture_id,path.display().to_string(),m.entries.len(),bytes))
}
async fn choose(app:AppHandle,slot:Slot)->Result<Option<String>,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let title=match slot{Slot::Source=>"选择要备份的源目录",Slot::Vault=>"选择备份库目录（优先非系统盘）",Slot::Capture=>"选择已有备份ID目录",Slot::Destination=>"选择还原的新目录所在位置",Slot::Original=>"选择要预览的现有原位置目录"};
        let Some(picked)=app.dialog().file().set_title(title).blocking_pick_folder() else {return Ok(None);};
        let path=picked.into_path().map_err(|e|e.to_string())?;
        if matches!(slot,Slot::Capture){capture_parts(&path)?;}
        let display=path.display().to_string();
        match slot{Slot::Source=>selection.source=Some(path),Slot::Vault=>selection.vault=Some(path),Slot::Capture=>{selection.capture=Some(path);selection.preview=None;selection.prepared=None;},Slot::Destination=>selection.destination=Some(path),Slot::Original=>{selection.original=Some(path);selection.preview=None;selection.prepared=None;}}
        Ok(Some(display))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn backup_choose_source(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Source).await}
#[tauri::command]
pub async fn backup_choose_vault(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Vault).await}
#[tauri::command]
pub async fn backup_choose_capture(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Capture).await}
#[tauri::command]
pub async fn backup_choose_restore_destination(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Destination).await}

#[tauri::command]
pub async fn backup_create(app:AppHandle)->Result<Summary,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let source=selection.source.clone().ok_or("选择备份源目录")?;
        let vault=selection.vault.clone().ok_or("选择备份库目录")?;
        let (id,at)=identifier("backup")?;
        let target=vault.join(&id);
        let confirmed=app.dialog().message(format!(
            "将实际读取并复制所选源目录内的普通文件。最多20,000个条目、4GiB文件内容，系统盘保留10GiB，禁止覆盖。请先关闭正在写入源目录的软件。仅文件内容，不保留ACL、ADS、空目录或硬链接结构，不证明归属。\n\n源：{}\n新备份目录：{}\n\n确认创建内容备份？",
            source.display(),target.display()))
            .title("AppNest 内容备份").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err("用户取消备份".into());}
        let m=capture_backup(&source,&vault,&id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
            .map_err(|e|format!("备份失败：{e}；若已创建目录，将其视为未完成：{}",target.display()))?;
        let result=summary(&target,m)?;
        selection.capture=Some(target);
        selection.preview=None;selection.prepared=None;
        Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn backup_verify(app:AppHandle)->Result<Summary,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let capture=selection.capture.as_deref().ok_or("选择已有备份")?;
        let (vault,id)=capture_parts(capture)?;
        summary(capture,verify_backup(vault,id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn backup_restore(app:AppHandle)->Result<String,String>{
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<BackupUiState>();
        let selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let capture=selection.capture.as_deref().ok_or("选择已有备份")?;
        let destination=selection.destination.as_deref().ok_or("选择还原目标根")?;
        let (vault,id)=capture_parts(capture)?;
        let m=verify_backup(vault,id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let bytes=m.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let (restore_id,_)=identifier("restore")?;
        let target=destination.join(&restore_id);
        let confirmed=app.dialog().message(format!(
            "再次验证备份后，实际将 {} 个文件（{} 字节）恢复到全新目录。不覆盖任何现有文件，不修改原位置，不执行恢复出的程序。系统盘保留10GiB。\n\n备份：{}\n新目录：{}\n\n确认还原到新目录？",
            m.entries.len(),bytes,capture.display(),target.display()))
            .title("AppNest 新目录还原").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err("用户取消还原".into());}
        restore_to_new(vault,id,destination,&restore_id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
            .map(|p|p.display().to_string())
            .map_err(|e|format!("还原失败：{e}；若已创建目录，将其视为未完成：{}",target.display()))
    }).await.map_err(|e|e.to_string())?
}

type PreviewSummary=(String,usize,usize,usize,usize,Vec<(String,String)>,usize,Vec<String>);

#[tauri::command]
pub async fn backup_choose_original_target(app:AppHandle)->Result<Option<String>,String>{
    choose(app,Slot::Original).await
}

/// Preview only. A new explicit target is chosen; recorded source paths are not
/// used to access files. No overwrite, add or delete is performed by this command.
#[tauri::command]
pub async fn backup_preview_original(app:AppHandle)->Result<PreviewSummary,String>{
    tauri::async_runtime::spawn_blocking(move ||{
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        selection.preview=None;selection.prepared=None;
        let capture=selection.capture.as_deref().ok_or("选择已有备份")?;
        let target=selection.original.as_deref().ok_or("选择现有目标目录")?;
        let (vault,id)=capture_parts(capture)?;
        let confirmed=app.dialog().message(format!(
            "将只读验证备份及目标目录的普通文件内容SHA256，最多20,000个条目、4GiB。只生成差分预览，不修改、覆盖或删除任何文件，不证明资源归属。\n\n备份：{}\n显式选择的目标：{}\n\n确认生成预览？",
            capture.display(),target.display()))
            .title("AppNest 原位置还原预览").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err("用户取消预览".into());}
        let (observation,at)=identifier("preview")?;
        let changes=preview_original_location(vault,id,target,&observation,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let (mut same,mut missing,mut conflict,mut extra)=(0,0,0,0);
        let mut missing_examples=Vec::new();
        let mut protected_examples=Vec::new();
        for change in &changes{
            let label=match change.disposition{
                RestoreDisposition::Unchanged=>{same+=1;continue;},
                RestoreDisposition::MissingCandidate=>{missing+=1;"MissingCandidate"},
                RestoreDisposition::Conflict=>{conflict+=1;"Conflict"},
                RestoreDisposition::ExtraProtected=>{extra+=1;"ExtraProtected"},
            };
            if change.disposition==RestoreDisposition::MissingCandidate {
                if missing_examples.len()<100{missing_examples.push((change.relative.clone(),label.into()));}
            }else if protected_examples.len()<100{protected_examples.push((change.relative.clone(),label.into()));}
        }
        let mut eligible=Vec::new();let mut eligible_count=0usize;
        for row in &changes{if row.disposition==RestoreDisposition::Conflict {
            if let (Some(want),Some(old))=(&row.backup,&row.current){if row.relative==want.relative && want.relative==old.relative && want!=old {eligible_count+=1;if eligible.len()<20{eligible.push(row.relative.clone());}}}
        }}
        let display=target.display().to_string();
        let remaining=100usize.saturating_sub(missing_examples.len());
        missing_examples.extend(protected_examples.into_iter().take(remaining));
        selection.preview=Some(changes);
        Ok((display,same,missing,conflict,extra,missing_examples,eligible_count,eligible))
    }).await.map_err(|e|e.to_string())?
}

/// Apply only absent files from a fresh, trusted native preview. Renderer cannot
/// supply paths, plan, filenames or hashes. Existing files are never replaced.
#[tauri::command]
pub async fn backup_restore_missing(app:AppHandle)->Result<(usize,String),String>{
    tauri::async_runtime::spawn_blocking(move ||{
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let expected=selection.preview.take().ok_or("请先生成新的原位置预览")?;
        let capture=selection.capture.as_deref().ok_or("选择已有备份")?;
        let target=selection.original.as_deref().ok_or("选择现有目标目录")?;
        let (vault,id)=capture_parts(capture)?;
        let count=expected.iter().filter(|r|r.disposition==RestoreDisposition::MissingCandidate).count();
        if count==0||count>100{return Err("仅支持一次恢复1至100个已预览缺失候选".into());}
        let (operation,at)=identifier("missing")?;
        let audit=target.join(format!("appnest-restore-{operation}"));
        let confirmed=app.dialog().message(format!(
            "将重新验证备份和目标内容，仅尝试恢复预览中的 {} 个缺失文件。冲突与额外文件均保留，不覆盖或删除现有文件，不代表完整重置；将在目标目录新增暂存与审计目录。请先关闭相关应用。\n\n备份：{}\n目标：{}\n暂存/审计：{}\n\n确认只恢复缺失文件？",
            count,capture.display(),target.display(),audit.display()))
            .title("AppNest 缺失文件恢复").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err("用户取消恢复，请重新生成预览".into());}
        restore_missing(vault,id,target,&operation,at,&expected,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
            .map(|(count,path)|(count,path.display().to_string()))
    }).await.map_err(|e|e.to_string())?
}

/// Explicit staging of current and desired content, no replacement during preparation.
#[tauri::command]
pub async fn backup_prepare_conflicts(app:AppHandle)->Result<(usize,String),String>{
    tauri::async_runtime::spawn_blocking(move ||{
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let expected=selection.preview.take().ok_or("请先生成新的原位置预览")?;
        selection.prepared=None;
        let capture=selection.capture.as_deref().ok_or("选择已有备份")?;
        let target=selection.original.as_deref().ok_or("选择现有目标目录")?;
        let (vault,id)=capture_parts(capture)?;
        let eligible=select_exact_conflicts(&expected)?;
        let (operation,at)=identifier("conflict")?;
        let confirmed=app.dialog().message(format!(
            "准备 {} 个同路径内容冲突：在目标中新建审计目录，分别保存并校验当前原件及备份版本。此阶段不会替换、移动或删除目标文件。不处理大小写别名/路径冲突/未知额外文件。请先关闭相关应用。\n\n备份：{}\n目标：{}\n确认准备替换？",eligible.len(),capture.display(),target.display()))
            .title("AppNest 冲突文件双份备份").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err("用户取消准备，请重新生成预览".into());}
        let prepared=prepare_conflicts(vault,id,target,&operation,at,&expected,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let summary=(prepared.count(),prepared.audit_directory().display().to_string());
        selection.prepared=Some(prepared);
        Ok(summary)
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn backup_commit_conflicts(app:AppHandle)->Result<(usize,String),String>{
    tauri::async_runtime::spawn_blocking(move ||{
        let state=app.state::<BackupUiState>();
        let mut selection=state.0.lock().map_err(|_|"backup state unavailable")?;
        let prepared=selection.prepared.take().ok_or("先完成冲突文件准备")?;
        let audit=prepared.audit_directory().display().to_string();
        let confirmed=app.dialog().message(format!(
            "将重新验证 {} 个已准备同路径冲突文件，先把现有文件移动至审计目录保留原件，再将验证的备份版本移入空位，拒绝覆盖其他现有文件。其他冲突及额外文件保留。非原子完整重置，不保证ACL/ADS；发生失败可能部分完成，保留原件与审计。请确认应用已关闭。\n\n目标：{}\n审计目录：{}\n\n确认执行冲突文件替换？",
            prepared.count(),prepared.target_directory().display(),audit))
            .title("AppNest 确认受控冲突替换").buttons(MessageDialogButtons::OkCancel).blocking_show();
        if !confirmed{return Err(format!("用户取消替换，已准备备份仍保留：{audit}；如需操作请重新预览和准备"));}
        commit_prepared_conflicts(prepared,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
            .map(|(n,p)|(n,p.display().to_string()))
    }).await.map_err(|e|e.to_string())?
}
