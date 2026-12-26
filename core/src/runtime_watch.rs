//! Bounded session-specific metadata sampling of an explicitly approved app
//! directory. Polling evidence is not process causality or ownership. Persist
//! only first/latest observations, counts and bounded change examples.
use super::{Store,Result,app_baseline::directory_identity,managed_store::{encode_observation,decode_observation}};
use crate::{backup_manifest::validate_capture_id,inventory::{App,Report},managed_path::validate_managed_root,
    managed_resources::{ChangeCounts,summarize_changes},monitor::{scan_directory,ChangeKind,Observation}};
use rusqlite::{params,OptionalExtension};
use serde::{Deserialize,Serialize};
use std::path::{Path,PathBuf};

pub const MAX_WATCH_SECONDS:i64=900;
/// Static terminal reason used when a running watch is closed only because its
/// bounded window lapsed without any terminal update. It states that the
/// interruption was unexpected and that the last observation was retained.
pub const EXPIRED_RUNTIME_WATCH_REASON:&str="观察未在预期时间内正常结束，疑似运行中断；已保留最后一次观察证据，未重新采样或访问目录";
const MAX_SCANS:u32=91;
const MAX_HISTORY:usize=20;
const MAX_RECORD:usize=64*1024;
const MAX_ENTRIES:usize=20_000;

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum RuntimeWatchStatus{Running,Stopped,Completed,Failed}
impl RuntimeWatchStatus{
    fn as_str(&self)->&'static str{match self{Self::Running=>"running",Self::Stopped=>"stopped",Self::Completed=>"completed",Self::Failed=>"failed"}}
}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct RuntimeWatchSummary{
    pub session_id:String,pub registration_id:String,pub root_id:String,pub app_name:String,
    pub root_display:String,pub started_unix:i64,pub deadline_unix:i64,pub last_unix:i64,pub finished_unix:Option<i64>,
    pub scans:u32,pub files:usize,pub bytes:u64,pub baseline:ChangeCounts,pub previous:ChangeCounts,
    pub examples:Vec<(String,ChangeKind)>,pub status:RuntimeWatchStatus,pub reason:Option<String>,
}
#[derive(Debug,Serialize)]
pub struct RuntimeWatchView{
    pub active_id:Option<String>,pub stopping:bool,pub history:Vec<RuntimeWatchSummary>,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
struct Record{
    summary:RuntimeWatchSummary,publisher:String,version:String,location:String,sources:Vec<String>,root_identity:[u32;3],
}
fn text(s:&str,cap:usize,required:bool)->bool{(!required||!s.trim().is_empty())&&s.encode_utf16().count()<=cap&&!s.chars().any(char::is_control)}
fn sources(app:&App)->Vec<String>{let mut s=app.sources.iter().map(|p|p.to_lowercase()).collect::<Vec<_>>();s.sort();s.dedup();s}
fn valid(r:&Record)->Result<()>{
    let s=&r.summary;
    validate_capture_id(&s.session_id)?;validate_capture_id(&s.root_id)?;
    if !text(&s.registration_id,1024,true)||!text(&s.app_name,256,true)||!text(&s.root_display,1024,true)||
        !text(&r.publisher,512,false)||!text(&r.version,128,false)||!text(&r.location,1024,false)||
        r.sources.is_empty()||r.sources.len()>4||r.sources.first()!=Some(&s.registration_id)||
        r.sources.windows(2).any(|x|x[0]>=x[1])||r.sources.iter().any(|x|!text(x,1024,true))||
        !Path::new(&s.root_display).is_absolute()||s.started_unix<0||s.deadline_unix<=s.started_unix||
        s.deadline_unix-s.started_unix>MAX_WATCH_SECONDS||s.last_unix<s.started_unix||s.last_unix>s.deadline_unix||
        s.scans==0||s.scans>MAX_SCANS||s.files>MAX_ENTRIES||s.examples.len()>20||
        s.reason.as_ref().is_some_and(|x|!text(x,512,true))||
        (s.status==RuntimeWatchStatus::Running)!=(s.finished_unix.is_none())||
        s.finished_unix.is_some_and(|x|x<s.last_unix)||r.root_identity[1..]==[0,0]{
        return Err("invalid runtime observation history".into());
    }
    Ok(())
}
fn record_json(r:&Record)->Result<String>{
    valid(r)?;let encoded=serde_json::to_string(r)?;if encoded.len()>MAX_RECORD{return Err("runtime watch audit cap exceeded".into());}Ok(encoded)
}
fn decode_record(id:&str,status:&str,json:&str)->Result<Record>{
    if json.len()>MAX_RECORD{return Err("runtime watch audit cap exceeded".into());}
    let r:Record=serde_json::from_str(json)?;valid(&r)?;
    if r.summary.session_id!=id||r.summary.status.as_str()!=status{return Err("runtime watch row identity mismatch".into());}
    Ok(r)
}
fn current_identity(r:&Record,report:&Report)->Result<()>{
    let app=report.app_by_registration_id(&r.summary.registration_id)?;
    if app.name!=r.summary.app_name||app.publisher!=r.publisher||app.version!=r.version||app.location!=r.location||
        sources(app)!=r.sources{ return Err("运行观察期间应用登记已变化，停止观察".into()); }
    Ok(())
}
fn bytes(o:&Observation)->Result<u64>{
    Ok(o.files.values().try_fold(0u64,|sum,entry|sum.checked_add(entry.bytes).ok_or("runtime byte count overflow"))?)
}
impl Store{
    /// First read-only sample of a user-approved current app and physical root.
    pub fn begin_runtime_watch(&mut self,report:&Report,registration_id:&str,root_id:&str,approved:&Path,session_id:&str,at:i64,duration_seconds:i64)->Result<RuntimeWatchSummary>{
        validate_capture_id(session_id)?;
        if !(1..=MAX_WATCH_SECONDS).contains(&duration_seconds){return Err("runtime watch duration out of bounds".into());}
        let app=report.app_by_registration_id(registration_id)?;
        let root=self.managed_root(root_id)?;
        let path=validate_managed_root(approved)?;
        if root.registration_id!=app.registration_id().ok_or("missing registered app")?||root.app_name!=app.name||
            root.shared||path!=PathBuf::from(&root.root_display)||at<root.approved_unix{
            return Err("运行观察要求当前应用独立关联且物理根一致".into());
        }
        let count:i64=self.0.query_row("SELECT count(*) FROM managed_runtime_watches",[],|r|r.get(0))?;
        if count>=MAX_HISTORY as i64{return Err("运行观察历史已达到20条上限，请保留证据后管理历史".into());}
        let identity=directory_identity(&path)?;
        let initial=scan_directory(&path,MAX_ENTRIES)?;
        if directory_identity(&path)?!=identity{return Err("观察根目录发生变化".into());}
        let encoded=encode_observation(&initial)?;
        let record=Record{summary:RuntimeWatchSummary{session_id:session_id.into(),registration_id:root.registration_id,
            root_id:root.id,app_name:app.name.clone(),root_display:root.root_display,started_unix:at,
            deadline_unix:at.checked_add(duration_seconds).ok_or("runtime time overflow")?,last_unix:at,finished_unix:None,
            scans:1,files:initial.files.len(),bytes:bytes(&initial)?,baseline:ChangeCounts::default(),previous:ChangeCounts::default(),
            examples:Vec::new(),status:RuntimeWatchStatus::Running,reason:None},publisher:app.publisher.clone(),
            version:app.version.clone(),location:app.location.clone(),sources:sources(app),root_identity:identity};
        let json=record_json(&record)?;
        let n=self.0.execute("INSERT INTO managed_runtime_watches(session_id,status,record,baseline,latest) SELECT ?1,'running',?2,?3,?3 WHERE (SELECT count(*) FROM managed_runtime_watches)<20",
            params![session_id,&json,&encoded])?;
        if n!=1{return Err("runtime watch history cap reached".into());}
        Ok(record.summary)
    }
    /// Periodic sample. The identity and directory must still match; the
    /// observed session cannot be resumed after it is marked stopped/failed.
    pub fn tick_runtime_watch(&mut self,report:&Report,session_id:&str,at:i64)->Result<RuntimeWatchSummary>{
        validate_capture_id(session_id)?;
        let (status,json,baseline,latest):(String,String,String,String)=self.0.query_row(
            "SELECT status,record,baseline,latest FROM managed_runtime_watches WHERE session_id=?1",[session_id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?.ok_or("unknown runtime watch")?;
        let mut r=decode_record(session_id,&status,&json)?;
        if r.summary.status!=RuntimeWatchStatus::Running||at<r.summary.last_unix||at>r.summary.deadline_unix||r.summary.scans>=MAX_SCANS{
            return Err("runtime watch no longer permits sampling".into());
        }
        current_identity(&r,report)?;
        let binding=self.managed_root(&r.summary.root_id)?;
        if binding.registration_id!=r.summary.registration_id||binding.root_display!=r.summary.root_display||binding.shared{
            return Err("运行观察期间关联目录或共享状态变化".into());
        }
        let path=validate_managed_root(Path::new(&binding.root_display))?;
        if path!=PathBuf::from(&binding.root_display)||directory_identity(&path)?!=r.root_identity{
            return Err("运行观察目录实体发生变化".into());
        }
        let first=decode_observation(&baseline,&path)?;
        let previous=decode_observation(&latest,&path)?;
        let current=scan_directory(&path,MAX_ENTRIES)?;
        if directory_identity(&path)?!=r.root_identity{return Err("运行观察目录实体发生变化".into());}
        let (base,examples)=summarize_changes(&first,&current)?;let (prev,_)=summarize_changes(&previous,&current)?;
        r.summary.last_unix=at;r.summary.scans+=1;r.summary.files=current.files.len();r.summary.bytes=bytes(&current)?;
        r.summary.baseline=base;r.summary.previous=prev;r.summary.examples=examples;
        let value=record_json(&r)?;let encoded=encode_observation(&current)?;
        if self.0.execute("UPDATE managed_runtime_watches SET record=?2,latest=?3 WHERE session_id=?1 AND status='running' AND record=?4",params![session_id,&value,&encoded,&json])?!=1{
            return Err("runtime watch concurrently changed".into());
        }
        Ok(r.summary)
    }
    pub fn finish_runtime_watch(&mut self,session_id:&str,at:i64,status:RuntimeWatchStatus,reason:Option<String>)->Result<RuntimeWatchSummary>{
        validate_capture_id(session_id)?;
        if status==RuntimeWatchStatus::Running{return Err("runtime watch finish requires terminal state".into());}
        let (old,json):(String,String)=self.0.query_row("SELECT status,record FROM managed_runtime_watches WHERE session_id=?1",[session_id],
            |r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or("unknown runtime watch")?;
        let mut r=decode_record(session_id,&old,&json)?;
        if r.summary.status!=RuntimeWatchStatus::Running{return Err("runtime watch already finished".into());}
        r.summary.finished_unix=Some(at.max(r.summary.last_unix));r.summary.status=status;r.summary.reason=reason;
        let encoded=record_json(&r)?;
        if self.0.execute("UPDATE managed_runtime_watches SET status=?2,record=?3 WHERE session_id=?1 AND status='running' AND record=?4",params![session_id,r.summary.status.as_str(),encoded,json])?!=1{
            return Err("runtime watch concurrently changed".into());
        }
        Ok(r.summary)
    }
    /// Metadata-only recovery for a bounded watch whose window lapsed without a
    /// terminal update, e.g. the sampling thread was interrupted. The trusted
    /// native caller holds its local mutex and independently confirms that no
    /// live worker remains before calling. Only the deadline and grace period
    /// are inspected here: no directory is read or rescanned, no stored
    /// observation is deleted, and retained evidence is left untouched. The
    /// actual transition reuses `finish_runtime_watch`, whose fresh read and
    /// CAS on the original record reject a row that became terminal (or was
    /// otherwise rewritten) after this precheck.
    pub fn finalize_expired_runtime_watch(&mut self,session_id:&str,at:i64)->Result<RuntimeWatchSummary>{
        validate_capture_id(session_id)?;
        let (status,json):(String,String)=self.0.query_row("SELECT status,record FROM managed_runtime_watches WHERE session_id=?1",[session_id],
            |r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or("unknown runtime watch")?;
        let r=decode_record(session_id,&status,&json)?;
        if r.summary.status!=RuntimeWatchStatus::Running{return Err("runtime watch already finished".into());}
        let expired=r.summary.deadline_unix.checked_add(60).ok_or("runtime time overflow")?;
        if at<expired{return Err("runtime watch deadline grace period has not elapsed".into());}
        self.finish_runtime_watch(session_id,at,RuntimeWatchStatus::Failed,Some(EXPIRED_RUNTIME_WATCH_REASON.into()))
    }
    /// Stored running rows are historical metadata, not live process assertions.
    pub fn runtime_watch_history(&self)->Result<Vec<RuntimeWatchSummary>>{
        let mut q=self.0.prepare("SELECT session_id,status,record FROM managed_runtime_watches ORDER BY rowid DESC LIMIT 21")?;
        let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?;
        let mut result=Vec::new();
        for row in rows{let(id,status,json)=row?;if result.len()>=MAX_HISTORY{return Err("runtime watch history cap exceeded".into());}result.push(decode_record(&id,&status,&json)?.summary);}
        Ok(result)
    }
}

impl Store{
    /// Terminal history only; trusted native caller explicitly confirms removing
    /// local metadata. No file data or other watch records are removed.
    pub fn forget_runtime_watch(&mut self,id:&str)->Result<bool>{
        validate_capture_id(id)?;
        let (status,json):(String,String)=self.0.query_row("SELECT status,record FROM managed_runtime_watches WHERE session_id=?1",[id],
            |r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or("unknown runtime watch")?;
        let r=decode_record(id,&status,&json)?;
        if r.summary.status==RuntimeWatchStatus::Running{return Err("不能删除上次记录仍为运行中的观察".into());}
        Ok(self.0.execute("DELETE FROM managed_runtime_watches WHERE session_id=?1 AND record=?2",params![id,json])?==1)
    }
}

pub fn runtime_unix_now()->std::result::Result<i64,String>{
    let secs=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_secs();
    i64::try_from(secs).map_err(|e|e.to_string())
}
/// Actual bounded sampler used by the native in-process worker. Observation
/// provider is read-only and explicit; the test supplies its synthetic report.
/// No catch-up bursts and no attempt to resume automatically after process exit.
pub fn run_runtime_watch_samples<F>(db:&Path,id:&str,deadline:i64,interval:std::time::Duration,
    stop:&std::sync::atomic::AtomicBool,mut report:F)->std::result::Result<RuntimeWatchStatus,String>
where F:FnMut()->std::result::Result<Report,String>{
    use std::{time::{Duration,Instant},sync::atomic::Ordering};
    if interval<Duration::from_secs(1)||interval>Duration::from_secs(60){return Err("runtime interval outside safe bounds".into());}
    let start=Instant::now();
    loop{
        let next=Instant::now()+interval;
        loop{
            if stop.load(Ordering::Acquire){return Ok(RuntimeWatchStatus::Stopped);}
            if start.elapsed()>=Duration::from_secs(MAX_WATCH_SECONDS as u64)||runtime_unix_now()? >= deadline{return Ok(RuntimeWatchStatus::Completed);}
            if Instant::now()>=next{break;}
            std::thread::sleep(Duration::from_millis(200));
        }
        let r=report()?;
        let at=runtime_unix_now()?;
        if stop.load(Ordering::Acquire){return Ok(RuntimeWatchStatus::Stopped);}
        if at>=deadline{return Ok(RuntimeWatchStatus::Completed);}
        let mut store=Store::open_path(db).map_err(|e|e.to_string())?;
        store.tick_runtime_watch(&r,id,at).map_err(|e|e.to_string())?;
    }
}
