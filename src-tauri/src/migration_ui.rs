//! Native-only path selection and separately confirmed migration stages.
#![cfg(windows)]
use appnest_core::{
    backup_manifest::{MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},
    migration_tree::{MigrationEvidence,observe_migration_tree},
    migration_prepare::{PreparedMigration,prepare_migration,validate_migration_roots},
    migration_commit::commit_migration,
    migration_release::{PreparedOldRelease,preview_old_release,prepare_old_release,commit_old_release},
    migration_return::{CommittedMigration,PreparedReturn,return_original_candidate,load_committed_migration,preview_return,prepare_return,commit_return},
};
use std::{path::PathBuf,sync::{Mutex,atomic::{AtomicU64,Ordering}},time::{SystemTime,UNIX_EPOCH}};
use tauri::{AppHandle,Manager};
use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};

#[derive(Default)]
pub struct MigrationUiState(Mutex<Selection>);
#[derive(Default)]
struct Selection{
    source:Option<PathBuf>,destination:Option<PathBuf>,
    preview:Option<MigrationEvidence>,prepared:Option<PreparedMigration>,
    return_audit:Option<PathBuf>,return_parent:Option<PathBuf>,
    return_preview:Option<(CommittedMigration,MigrationEvidence)>,return_prepared:Option<PreparedReturn>,
    release_preview:Option<(CommittedMigration,MigrationEvidence)>,release_prepared:Option<PreparedOldRelease>,
}
enum Slot{Source,Destination,ReturnAudit,ReturnParent}
type Preview=(String,String,usize,usize,u64,Vec<String>);
type Prepared=(String,String,String,String,usize);
type Committed=(String,String,String,String);
static NEXT:AtomicU64=AtomicU64::new(0);
fn identifier(prefix:&str)->Result<(String,i64),String>{
    let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?;
    Ok((format!("{prefix}-{}-{}-{}",now.as_nanos(),std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)),
        i64::try_from(now.as_secs()).map_err(|e|e.to_string())?))
}
fn confirm(app:&AppHandle,title:&str,message:String)->Result<(),String>{
    if !app.dialog().message(message).title(title).buttons(MessageDialogButtons::OkCancel).blocking_show(){
        return Err("用户取消操作，需要重新预览或准备".into());
    }
    Ok(())
}
fn preview_summary(src:String,dst:String,e:&MigrationEvidence)->Result<Preview,String>{
    let bytes=e.manifest.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
    Ok((src,dst,e.manifest.entries.len(),e.directories.len(),bytes,
        e.manifest.entries.iter().take(20).map(|x|x.relative.clone()).collect()))
}
async fn choose(app:AppHandle,slot:Slot)->Result<Option<String>,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        let title=match slot{Slot::Source=>"选择专属应用数据原目录",Slot::Destination=>"选择独立 NTFS 目标库目录",
            Slot::ReturnAudit=>"选择已完成迁移的审计目录",Slot::ReturnParent=>"选择原链接所在的物理父目录"};
        let Some(picked)=app.dialog().file().set_title(title).blocking_pick_folder()else{return Ok(None);};
        let path=picked.into_path().map_err(|e|e.to_string())?;
        let display=path.display().to_string();
        match slot{
            Slot::Source=>{s.source=Some(path);s.preview=None;s.prepared=None;}
            Slot::Destination=>{s.destination=Some(path);s.preview=None;s.prepared=None;}
            Slot::ReturnAudit=>{s.return_audit=Some(path);s.return_preview=None;s.return_prepared=None;s.release_preview=None;s.release_prepared=None;}
            Slot::ReturnParent=>{s.return_parent=Some(path);s.return_preview=None;s.return_prepared=None;s.release_preview=None;s.release_prepared=None;}
        }
        Ok(Some(display))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_choose_source(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Source).await}
#[tauri::command]
pub async fn migration_choose_destination(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::Destination).await}
#[tauri::command]
pub async fn migration_choose_return_audit(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::ReturnAudit).await}
#[tauri::command]
pub async fn migration_choose_return_parent(app:AppHandle)->Result<Option<String>,String>{choose(app,Slot::ReturnParent).await}

#[tauri::command]
pub async fn migration_preview(app:AppHandle)->Result<Preview,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        s.preview=None;s.prepared=None;
        let (source,destination)=validate_migration_roots(s.source.as_deref().ok_or("先选择专属数据原目录")?,
            s.destination.as_deref().ok_or("先选择独立 NTFS 目标库")?)?;
        confirm(&app,"AppNest 只读迁移预览",format!("将读取指定应用专属目录的文件内容、目录形状及普通权限元数据。只读，不移动文件。限制 20,000 项、4 GiB。请勿选择共享目录；将拒绝受保护系统目录、链接、命名数据流和不支持的文件属性（不自动推定所有权）。\n\n源：{}\n目标库：{}\n\n确认预览？",source.display(),destination.display()))?;
        let (id,at)=identifier("preview")?;
        let evidence=observe_migration_tree(&source,&id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let result=preview_summary(source.display().to_string(),destination.display().to_string(),&evidence)?;
        s.preview=Some(evidence);Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_prepare(app:AppHandle)->Result<Prepared,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        s.prepared=None;let preview=s.preview.take().ok_or("需要新的完整迁移预览")?;
        let (source,destination)=validate_migration_roots(s.source.as_deref().ok_or("先选择数据原目录")?,
            s.destination.as_deref().ok_or("先选择目标库")?)?;
        let (id,at)=identifier("m")?;
        let exact=destination.join(format!("appnest-migration-{id}")).join("data");
        let bytes=preview.manifest.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        confirm(&app,"AppNest 准备迁移",format!("请关闭相关应用。将在新目录复制并核验 {} 个文件（{} 字节）、{} 个目录，权限不匹配即停止。原目录不改动；不覆盖任何文件。未保留 SACL、创建或访问时间。\n\n源：{}\n新目标：{}\n\n确认创建校验副本？",preview.manifest.entries.len(),bytes,preview.directories.len(),source.display(),exact.display()))?;
        let prepared=prepare_migration(&source,&destination,&id,at,&preview,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let summary=(prepared.source().display().to_string(),prepared.target().display().to_string(),
            prepared.retained_original_hint()?.display().to_string(),prepared.audit().display().to_string(),prepared.file_count());
        s.prepared=Some(prepared);
        Ok(summary)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_commit(app:AppHandle)->Result<Committed,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        let prepared=s.prepared.take().ok_or("需要已校验的迁移准备")?;
        confirm(&app,"AppNest 确认迁移切换",format!("请确保相关程序关闭。重新核验复制结果后，原目录将无覆盖改名保留，并将其原路径切换为指向目标的 NTFS Junction。不会永久删除原件或释放旧卷空间；失败保留审计并尝试安全回退。\n\n原路径：{}\n目标：{}\n保留原件：{}\n审计：{}\n\n确认切换？",prepared.source().display(),prepared.target().display(),prepared.retained_original_hint()?.display(),prepared.audit().display()))?;
        let (_,at)=identifier("commit")?;
        let r=commit_migration(&prepared,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        Ok((r.original.display().to_string(),r.target.display().to_string(),r.retained_original.display().to_string(),r.audit.display().to_string()))
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_return_preview(app:AppHandle)->Result<Preview,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        s.return_preview=None;s.return_prepared=None;s.release_preview=None;s.release_prepared=None;
        let audit=s.return_audit.as_deref().ok_or("先选择迁移审计目录")?;
        let parent=s.return_parent.as_deref().ok_or("先选择原链接所在的父目录")?;
        // Only fixed child name from the explicitly chosen audit and parent.
        let original=return_original_candidate(audit,parent)?;
        confirm(&app,"AppNest 只读迁回预览",format!("核对您明确选择的审计与原链接子名称；仅检查该链接是否仍指向记录的固定 data 子目录并读取实时文件内容。不会切换或删除文件。\n\n原链接：{}\n审计：{}\n\n确认预览当前迁回数据？",original.display(),audit.display()))?;
        let committed=load_committed_migration(&original,audit)?;
        let (id,at)=identifier("rpreview")?;
        let evidence=preview_return(&committed,&id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let result=preview_summary(committed.record().target.display().to_string(),original.display().to_string(),&evidence)?;
        s.return_preview=Some((committed,evidence));Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_return_prepare(app:AppHandle)->Result<Prepared,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        s.return_prepared=None;let (committed,evidence)=s.return_preview.take().ok_or("需要新的迁回预览")?;
        let (id,at)=identifier("r")?;
        let original=&committed.record().original;
        let exact=original.parent().ok_or("missing original parent")?.join(format!("appnest-migration-return-{id}")).join("data");
        let bytes=evidence.manifest.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        confirm(&app,"AppNest 准备迁回",format!("复制当前实时目标的 {} 个文件（{} 字节）和全部目录到原卷新目录，保留运行后新数据。原链接、实时目标和旧原件暂不变更。权限和容量不满足即停止。\n\n实时目标：{}\n新副本：{}\n原路径：{}\n\n确认准备迁回？",evidence.manifest.entries.len(),bytes,committed.record().target.display(),exact.display(),original.display()))?;
        let prepared=prepare_return(committed,&id,at,&evidence,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let result=(prepared.original().display().to_string(),prepared.target().display().to_string(),
            prepared.archived_link_hint()?.display().to_string(),prepared.audit().display().to_string(),prepared.file_count());
        s.return_prepared=Some(prepared);Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_return_commit(app:AppHandle)->Result<(String,String),String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        let prepared=s.return_prepared.take().ok_or("需要已校验的迁回准备")?;
        confirm(&app,"AppNest 确认迁回",format!("请关闭相关程序。将验证实时内容和原链接，先归档精确链接后把已校验副本无覆盖改名为原物理目录。保留目标、旧原件及归档链接，不永久删除。\n\n原路径：{}\n实时目标：{}\n归档链接：{}\n审计：{}\n\n确认迁回切换？",prepared.original().display(),prepared.target().display(),prepared.archived_link_hint()?.display(),prepared.audit().display()))?;
        let (_,at)=identifier("return")?;
        let restored=commit_return(&prepared,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        Ok((restored.display().to_string(),prepared.audit().display().to_string()))
    }).await.map_err(|e|e.to_string())?
}
type ReleasePrepared=(String,String,String,usize,u64);
type ReleaseReceipt=(usize,u64,String,String);
#[tauri::command]
pub async fn migration_release_preview(app:AppHandle)->Result<Preview,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        s.return_preview=None;s.return_prepared=None;s.release_preview=None;s.release_prepared=None;
        let audit=s.return_audit.as_deref().ok_or("先选择迁移审计目录")?;
        let parent=s.return_parent.as_deref().ok_or("先选择原链接所在的父目录")?;
        let original=return_original_candidate(audit,parent)?;
        confirm(&app,"AppNest 只读检查旧副本",format!("将核对明确选择的迁移记录、原链接以及旧保留原件。仅检查初始旧副本及其内容；必须存在不同 NTFS 卷的归档目标。不修改或删除文件。\n\n原链接：{}\n迁移审计：{}\n\n确认预览空间释放？",original.display(),audit.display()))?;
        let committed=load_committed_migration(&original,audit)?;
        let (id,at)=identifier("oldpreview")?;
        let evidence=preview_old_release(&committed,&id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let result=preview_summary(committed.record().retained_original.display().to_string(),committed.record().audit.display().to_string(),&evidence)?;
        s.release_preview=Some((committed,evidence));Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_release_prepare(app:AppHandle)->Result<ReleasePrepared,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        s.release_prepared=None;
        let (committed,evidence)=s.release_preview.take().ok_or("需要新的旧副本预览")?;
        let (id,at)=identifier("archive")?;
        let archive=committed.record().audit.join(format!("appnest-migration-archive-{id}")).join("data");
        let bytes=evidence.manifest.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        confirm(&app,"AppNest 独立归档旧副本",format!("先在另一 NTFS 卷建立 {} 个文件（{} 字节）及全部目录的安全归档，逐项验证内容、普通属性及权限。不是用当前实时目标代替原件。尚不删除任何文件。\n\n旧副本：{}\n新归档：{}\n\n确认准备归档？",evidence.manifest.entries.len(),bytes,committed.record().retained_original.display(),archive.display()))?;
        let prepared=prepare_old_release(committed,&id,at,&evidence,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let result=(prepared.old_root().display().to_string(),prepared.archive().display().to_string(),prepared.audit().display().to_string(),prepared.file_count(),prepared.bytes());
        s.release_prepared=Some(prepared);Ok(result)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn migration_release_commit(app:AppHandle)->Result<ReleaseReceipt,String>{
    tauri::async_runtime::spawn_blocking(move||{
        let state=app.state::<MigrationUiState>();let mut s=state.0.lock().map_err(|_|"migration state unavailable")?;
        let prepared=s.release_prepared.take().ok_or("需要已完整校验的独立旧副本归档")?;
        confirm(&app,"AppNest 确认释放已归档旧副本",format!("这一步将从原卷保留旧副本删除 {} 个已独立归档并再次核验的普通文件（{} 逻辑字节）和已验证的空子目录。原卷文件删除后无法从原位置直接恢复，但另一卷完整归档保留。不会删除实时目标、原链接、旧副本根、未知或变化的文件。失败可能保留部分已释放及审计。\n\n仅处理旧副本：{}\n保留完整归档：{}\n审计：{}\n\n确认释放旧副本空间？",prepared.file_count(),prepared.bytes(),prepared.old_root().display(),prepared.archive().display(),prepared.audit().display()))?;
        let (_,at)=identifier("release")?;
        let (count,bytes,archive)=commit_old_release(&prepared,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        Ok((count,bytes,archive.display().to_string(),prepared.audit().display().to_string()))
    }).await.map_err(|e|e.to_string())?
}