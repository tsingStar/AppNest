//! Immutable, application-bound file-content reference points, not ownership
//! evidence. Caller must obtain native approval of the exact roots. A baseline
//! describes the confirmed capture time and cannot synthesize an earlier state.
use super::{Store,Result};
use crate::{
    backup_capture::capture_backup,
    backup_manifest::{BackupManifest,validate_capture_id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},
    backup_verify::verify_backup,
    inventory::{App,Report},
    installer::{RegisteredUninstallApp,LaunchOutcome},
    managed_path::validate_managed_root,
    managed_resources::{BoundRoot,roots_overlap},
};
use rusqlite::{params,OptionalExtension};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::path::{Path,Component,Prefix};

const MAX_RECORD:usize=32*1024;
const MAX_TOTAL:i64=100;
const MAX_PER_ROOT:i64=10;

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct AppContentBaseline{
    pub capture_id:String,
    pub root_id:String,
    pub registration_id:String,
    pub app_name:String,
    pub publisher:String,
    pub version:String,
    pub location:String,
    pub sources:Vec<String>,
    pub root_display:String,
    pub vault_display:String,
    pub captured_unix:i64,
    root_identity:[u32;3],
    vault_identity:[u32;3],
    pub manifest_sha256:String,
    pub files:usize,
    pub bytes:u64,
}

fn valid_text(value:&str,limit:usize,required:bool)->bool{
    (!required||!value.trim().is_empty())&&value.encode_utf16().count()<=limit&&!value.chars().any(char::is_control)
}
fn valid_id(id:&str)->bool{
    let mut parts=id.splitn(3,'/');
    matches!(parts.next(),Some("hklm"|"hkcu"))&&matches!(parts.next(),Some("32"|"64"))&&
        parts.next().is_some_and(|s|!s.trim().is_empty())&&valid_text(id,1024,true)&&id==id.to_lowercase()
}
fn path_display(p:&Path)->Result<String>{
    let s=p.to_str().ok_or("non-Unicode baseline path")?;
    if !p.is_absolute()||!valid_text(s,1024,true){return Err("invalid baseline path".into());}
    Ok(s.into())
}
fn source_keys(app:&App)->Result<Vec<String>>{
    let mut keys:Vec<_>=app.sources.iter().map(|s|s.to_lowercase()).collect();
    keys.sort();keys.dedup();
    if keys.is_empty()||keys.len()>4||keys.iter().any(|s|!valid_id(s)){return Err("invalid registration sources".into());}
    Ok(keys)
}
fn manifest_digest(m:&BackupManifest)->Result<String>{
    m.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
    Ok(Sha256::digest(serde_json::to_vec(m)?).iter().map(|b|format!("{b:02x}")).collect())
}
fn validate(record:&AppContentBaseline)->Result<()>{
    validate_capture_id(&record.capture_id)?;validate_capture_id(&record.root_id)?;
    if !valid_id(&record.registration_id)||!valid_text(&record.app_name,256,true)||
        !valid_text(&record.publisher,512,false)||!valid_text(&record.version,128,false)||
        !valid_text(&record.location,1024,false)||record.sources.is_empty()||record.sources.len()>4||
        record.sources.iter().any(|s|!valid_id(s))||
        record.sources.windows(2).any(|p|p[0]>=p[1])||record.sources.first()!=Some(&record.registration_id)||
        record.captured_unix<0||record.files>MAX_BACKUP_ENTRIES||record.bytes>MAX_BACKUP_BYTES||
        record.manifest_sha256.len()!=64||!record.manifest_sha256.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){
        return Err("invalid application baseline record".into());
    }
    path_display(Path::new(&record.root_display))?;
    path_display(Path::new(&record.vault_display))?;
    if roots_overlap(&record.root_display,&record.vault_display){return Err("overlapping baseline roots".into());}
    Ok(())
}
fn decode(id:String,root:String,app:String,json:String)->Result<AppContentBaseline>{
    if json.len()>MAX_RECORD{return Err("baseline record exceeds cap".into());}
    let record:AppContentBaseline=serde_json::from_str(&json)?;
    validate(&record)?;
    if record.capture_id!=id||record.root_id!=root||record.registration_id!=app{
        return Err("baseline record/row mismatch".into());
    }
    Ok(record)
}
fn check_identity(record:&AppContentBaseline,app:&App,binding:&BoundRoot)->Result<()>{
    if app.registration_id().as_deref()!=Some(record.registration_id.as_str())||
        app.name!=record.app_name||app.publisher!=record.publisher||app.version!=record.version||
        app.location!=record.location||source_keys(app)?!=record.sources||
        binding.id!=record.root_id||binding.registration_id!=record.registration_id||
        binding.root_display!=record.root_display||binding.app_name!=record.app_name||binding.shared||
        record.captured_unix<binding.approved_unix{
        return Err("application identity or managed root changed; baseline not eligible".into());
    }
    Ok(())
}
/// Physical file identity from a no-follow directory handle. NTFS file IDs
/// detect replacement/recreation at the same path; this does not hold a lock
/// against all hostile parent-path races across a later business operation.
pub(super) fn directory_identity(path:&Path)->Result<[u32;3]>{
    use std::{fs::OpenOptions,os::windows::{fs::OpenOptionsExt,io::AsRawHandle},ffi::c_void};
    #[repr(C)] struct FileTime{low:u32,high:u32}
    #[repr(C)] struct FileInfo {
        attrs:u32,creation:FileTime,access:FileTime,write:FileTime,
        volume:u32,size_high:u32,size_low:u32,links:u32,index_high:u32,index_low:u32,
    }
    #[link(name="kernel32")]
    extern "system"{fn GetFileInformationByHandle(file:*mut c_void,info:*mut FileInfo)->i32;}
    let file=OpenOptions::new().access_mode(0).share_mode(7).custom_flags(0x02000000|0x00200000).open(path)?;
    // Valid directory handle and ABI-compatible plain data out-parameter.
    let mut info:FileInfo=unsafe{std::mem::zeroed()};
    if unsafe{GetFileInformationByHandle(file.as_raw_handle(),&mut info)}==0{return Err(std::io::Error::last_os_error().into());}
    if info.attrs&0x10==0||info.attrs&0x400!=0||(info.index_high==0&&info.index_low==0){
        return Err("baseline path is not a physical directory with stable identity".into());
    }
    Ok([info.volume,info.index_high,info.index_low])
}
fn check_directories(record:&AppContentBaseline,root:&Path,vault:&Path)->Result<()>{
    if directory_identity(root)?!=record.root_identity||directory_identity(vault)?!=record.vault_identity{
        return Err("baseline original directory or vault identity changed".into());
    }
    Ok(())
}
fn require_non_system_vault(vault:&Path)->Result<()>{
    let letter=match vault.components().next(){
        Some(Component::Prefix(p))=>match p.kind(){Prefix::Disk(c)|Prefix::VerbatimDisk(c)=>c,_=>return Err("local backup volume required".into())},
        _=>return Err("local backup volume required".into()),
    };
    let system=std::env::var("SystemDrive").ok().and_then(|s|s.as_bytes().first().copied()).unwrap_or(b'C');
    if letter.eq_ignore_ascii_case(&system){return Err("应用基线备份库必须位于非系统盘".into());}
    Ok(())
}
impl Store{
    /// Native caller confirms the exact bound root and separate vault. Do not
    /// label this record installation-time unless the user captures it then.
    pub fn capture_app_baseline(&mut self,report:&Report,registration_id:&str,root_id:&str,approved_source:&Path,vault:&Path,id:&str,at:i64)->Result<AppContentBaseline>{
        validate_capture_id(id)?;
        let app=report.app_by_registration_id(registration_id)?;
        let binding=self.managed_root(root_id)?;
        let root=validate_managed_root(approved_source)?;
        let vault=validate_managed_root(vault)?;
        let vault_display=path_display(&vault)?;
        require_non_system_vault(&vault)?;
        // A backup library must not be placed within any associated data root
        // nor contain one; the explicit vault remains separate.
        if self.managed_root_summaries()?.iter().any(|r|roots_overlap(&r.root.root_display,&vault_display)){
            return Err("baseline vault overlaps a managed application root".into());
        }
        let mut record=AppContentBaseline{
            capture_id:id.into(),root_id:root_id.into(),registration_id:app.registration_id().ok_or("missing app identity")?,
            app_name:app.name.clone(),publisher:app.publisher.clone(),version:app.version.clone(),location:app.location.clone(),
            sources:source_keys(app)?,root_display:path_display(&root)?,vault_display,captured_unix:at,
            manifest_sha256:"0".repeat(64),files:0,bytes:0,root_identity:directory_identity(&root)?,vault_identity:directory_identity(&vault)?,
        };
        validate(&record)?;
        check_identity(&record,app,&binding)?;
        let total:i64=self.0.query_row("SELECT count(*) FROM app_content_baselines",[],|r|r.get(0))?;
        let per:i64=self.0.query_row("SELECT count(*) FROM app_content_baselines WHERE root_id=?1",[root_id],|r|r.get(0))?;
        let duplicate:bool=self.0.query_row("SELECT EXISTS(SELECT 1 FROM app_content_baselines WHERE capture_id=?1)",[id],|r|r.get(0))?;
        if duplicate||total>=MAX_TOTAL||per>=MAX_PER_ROOT{return Err("duplicate or baseline history limit reached".into());}
        let captured=capture_backup(&root,&vault,id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        let verified=verify_backup(&vault,id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        if captured!=verified||verified.root_display!=record.root_display||verified.captured_unix!=at{
            return Err("captured baseline differs from verified backup".into());
        }
        check_directories(&record,&root,&vault)?;
        record.files=verified.entries.len();
        record.bytes=verified.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        record.manifest_sha256=manifest_digest(&verified)?;
        validate(&record)?;
        // Recheck current binding, enforce counts in the atomic INSERT.
        // If insertion fails, verified backup remains independently recoverable.
        let current=self.managed_root(root_id)?;
        check_identity(&record,app,&current)?;
        let encoded=serde_json::to_string(&record)?;
        if encoded.len()>MAX_RECORD{return Err("baseline record exceeds cap".into());}
        let n=self.0.execute("INSERT INTO app_content_baselines(capture_id,root_id,registration_id,record) SELECT ?1,?2,?3,?4 WHERE (SELECT count(*) FROM app_content_baselines)<100 AND (SELECT count(*) FROM app_content_baselines WHERE root_id=?2)<10",
            params![&record.capture_id,&record.root_id,&record.registration_id,&encoded])?;
        if n!=1{return Err("baseline history limit reached".into());}
        Ok(record)
    }
    /// Historical metadata only; no filesystem or registry access.
    pub fn app_baseline_history(&self,registration_id:&str)->Result<Vec<AppContentBaseline>>{
        let app=registration_id.to_lowercase();
        if !valid_id(&app){return Err("invalid baseline application id".into());}
        let mut q=self.0.prepare("SELECT capture_id,root_id,registration_id,record FROM app_content_baselines WHERE registration_id=?1 ORDER BY rowid DESC LIMIT 101")?;
        let rows=q.query_map([&app],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?;
        let mut out=Vec::new();
        for row in rows{
            let (id,root,app,json)=row?;
            if out.len()>=MAX_TOTAL as usize{return Err("baseline history exceeds cap".into());}
            out.push(decode(id,root,app,json)?);
        }
        Ok(out)
    }
    /// Metadata and current registration checks only, before native consent.
    pub fn app_baseline_for_app(&self,report:&Report,registration_id:&str,id:&str)->Result<AppContentBaseline>{
        validate_capture_id(id)?;
        let app=report.app_by_registration_id(registration_id)?;
        let canonical=app.registration_id().ok_or("missing app identity")?;
        let row=self.0.query_row(
            "SELECT capture_id,root_id,registration_id,record FROM app_content_baselines WHERE capture_id=?1 AND registration_id=?2",
            params![id,&canonical],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).optional()?.ok_or("application baseline not found")?;
        let record=decode(row.0,row.1,row.2,row.3)?;
        let binding=self.managed_root(&record.root_id)?;
        check_identity(&record,app,&binding)?;
        Ok(record)
    }
    /// Explicitly approved recorded paths are revalidated. The digest ties the
    /// currently verified manifest to the recorded capture, not just its marker.
    pub fn verify_app_baseline(&self,report:&Report,registration_id:&str,id:&str)->Result<AppContentBaseline>{
        let record=self.app_baseline_for_app(report,registration_id,id)?;
        let root=validate_managed_root(Path::new(&record.root_display))?;
        let vault=validate_managed_root(Path::new(&record.vault_display))?;
        if path_display(&root)?!=record.root_display||path_display(&vault)?!=record.vault_display{
            return Err("baseline physical path changed".into());
        }
        require_non_system_vault(&vault)?;
        check_directories(&record,&root,&vault)?;
        if self.managed_root_summaries()?.iter().any(|r|roots_overlap(&r.root.root_display,&record.vault_display)){
            return Err("baseline vault now overlaps a managed root".into());
        }
        let m=verify_backup(&vault,id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        if m.root_display!=record.root_display||m.captured_unix!=record.captured_unix||
            m.entries.len()!=record.files||m.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?!=record.bytes||
            manifest_digest(&m)?!=record.manifest_sha256{
            return Err("backup differs from recorded application baseline".into());
        }
        check_directories(&record,&root,&vault)?;
        if self.app_baseline_for_app(report,registration_id,id)?!=record{return Err("baseline changed during verification".into());}
        Ok(record)
    }
}

impl Store{
    /// Historical app identity from a persisted successful direct-parent exit.
    /// This is NOT evidence of complete uninstallation or absence of keys.
    pub fn historical_uninstall_app(&self,operation_id:&str)->Result<(RegisteredUninstallApp,i64)>{
        validate_capture_id(operation_id)?;
        let audit=self.uninstaller_launch(operation_id)?.ok_or("unknown uninstall audit")?;
        if !matches!(audit.outcome,LaunchOutcome::Exited{exit_code:Some(0),succeeded:true,..}){
            return Err("卸载器父进程尚无成功退出记录".into());
        }
        let app=audit.registered_app.ok_or("手动卸载记录未绑定应用身份")?;
        app.validate()?;
        if app.publisher.is_none()||app.location.is_none(){
            return Err("早期审计缺少完整应用身份，请手动核对隔离".into());
        }
        Ok((app,audit.requested_unix))
    }
    fn historical_uninstall_report(&self,operation:&str)->Result<(Report,String,i64)>{
        let (app,requested)=self.historical_uninstall_app(operation)?;
        let id=app.registration_id.clone();
        Ok((Report{apps:vec![App{name:app.app_name,publisher:app.publisher.ok_or("missing publisher")?,
            version:app.version,location:app.location.ok_or("missing location")?,kib:None,sources:app.sources}],
            warnings:Vec::new()},id,requested))
    }
    /// Display-only eligible pre-uninstall baseline metadata. Native caller
    /// separately rechecks exact registry keys and obtains path approval.
    pub fn uninstall_baseline_history(&self,operation:&str)->Result<Vec<AppContentBaseline>>{
        let (report,id,requested)=self.historical_uninstall_report(operation)?;
        let rows=self.app_baseline_history(&id)?;
        Ok(rows.into_iter().filter(|r|r.captured_unix<=requested&&
            self.app_baseline_for_app(&report,&id,&r.capture_id).is_ok()).collect())
    }
    pub fn uninstall_baseline_metadata(&self,operation:&str,capture_id:&str)->Result<AppContentBaseline>{
        let (report,id,requested)=self.historical_uninstall_report(operation)?;
        let record=self.app_baseline_for_app(&report,&id,capture_id)?;
        if record.captured_unix>requested{return Err("基线创建时间晚于卸载尝试，拒绝关联".into());}
        Ok(record)
    }
    /// Filesystem verification of a historical binding ONLY after trusted
    /// caller confirms exact old registration absence and native paths.
    pub fn verify_uninstall_baseline(&self,operation:&str,capture_id:&str)->Result<AppContentBaseline>{
        let before=self.uninstall_baseline_metadata(operation,capture_id)?;
        let (report,id,_)=self.historical_uninstall_report(operation)?;
        let after=self.verify_app_baseline(&report,&id,capture_id)?;
        if before!=after||self.uninstall_baseline_metadata(operation,capture_id)?!=after{
            return Err("historical uninstall binding changed".into());
        }
        Ok(after)
    }
}
