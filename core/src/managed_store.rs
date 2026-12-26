//! SQLite associations and bounded baseline/latest metadata observations.
//! Associations are user-confirmed clues, never cleanup permission.
use super::{Store,Result};
use crate::{
    backup_manifest::validate_capture_id,inventory::Report,
    managed_resources::{BoundRoot,ChangeCounts,ObservationSummary,roots_overlap,summarize_changes},
    managed_path::validate_managed_root,migration_return::{load_committed_migration,validate_committed},monitor::{scan_directory,diff_observations,Observation},
};
use rusqlite::{params,Connection,OptionalExtension};
use std::path::{Path,PathBuf};

const MAX_BOUND_ROOTS:usize=50;
const MAX_PER_APP:usize=10;
const MAX_ENTRIES:usize=20_000;
const MAX_OBSERVATION_JSON:usize=2*1024*1024;
const MAX_SUMMARY_JSON:usize=32*1024;
fn list_bindings(conn:&Connection)->Result<Vec<BoundRoot>>{
    let mut statement=conn.prepare("SELECT root_id,registration_id,app_name,root_display,path_key,approved_unix FROM managed_roots ORDER BY app_name,root_id LIMIT 51")?;
    let rows=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,
        row.get::<_,String>(3)?,row.get::<_,String>(4)?,row.get::<_,i64>(5)?)))?;
    let mut roots=Vec::new();
    for row in rows{
        let (id,registration_id,app_name,root_display,path_key,approved_unix)=row?;
        validate_capture_id(&id)?;
        if registration_id.is_empty()||registration_id.chars().count()>1024||registration_id.chars().any(char::is_control)||
            app_name.is_empty()||app_name.chars().count()>256||app_name.chars().any(char::is_control)||
            !Path::new(&root_display).is_absolute()||root_display.encode_utf16().count()>1024||
            root_display.chars().any(char::is_control)||path_key!=root_display.to_lowercase()||approved_unix<0{
            return Err("invalid managed root record".into());
        }
        roots.push(BoundRoot{id,registration_id,app_name,root_display,approved_unix,shared:false});
    }
    if roots.len()>MAX_BOUND_ROOTS{return Err("managed root storage cap exceeded".into());}
    for i in 0..roots.len(){
        let shared=roots.iter().enumerate().any(|(j,other)|i!=j&&other.registration_id!=roots[i].registration_id&&
            roots_overlap(&other.root_display,&roots[i].root_display));
        roots[i].shared=shared;
    }
    Ok(roots)
}
fn get_binding(conn:&Connection,id:&str)->Result<BoundRoot>{
    validate_capture_id(id)?;
    list_bindings(conn)?.into_iter().find(|r|r.id==id).ok_or("unknown managed root".into())
}
pub(super) fn encode_observation(o:&Observation)->Result<String>{
    if o.files.len()>MAX_ENTRIES{return Err("managed observation entry cap exceeded".into());}
    // Validate relative keys without granting path authority.
    diff_observations(o,o)?;
    let encoded=serde_json::to_string(o)?;
    if encoded.len()>MAX_OBSERVATION_JSON{return Err("managed observation exceeds local metadata cap".into());}
    Ok(encoded)
}
pub(super) fn decode_observation(encoded:&str,expected:&Path)->Result<Observation>{
    if encoded.len()>MAX_OBSERVATION_JSON{return Err("managed observation exceeds local metadata cap".into());}
    let o:Observation=serde_json::from_str(encoded)?;
    if o.root!=expected{return Err("managed observation root mismatch".into());}
    encode_observation(&o)?;
    Ok(o)
}
fn empty_summary(root:BoundRoot)->ObservationSummary{
    ObservationSummary{root,scans:0,last_unix:None,actual_root:None,files:0,bytes:0,baseline:ChangeCounts::default(),previous:ChangeCounts::default(),examples:Vec::new()}
}
fn read_summary(conn:&Connection,root:BoundRoot)->Result<ObservationSummary>{
    let row:Option<(i64,i64,String)>=conn.query_row(
        "SELECT scan_count,last_unix,summary FROM managed_root_scans WHERE root_id=?1",[&root.id],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let Some((count,at,encoded))=row else{return Ok(empty_summary(root));};
    if count<=0||at<root.approved_unix||encoded.len()>MAX_SUMMARY_JSON{return Err("invalid managed scan summary".into());}
    let mut result:ObservationSummary=serde_json::from_str(&encoded)?;
    if result.scans!=count as u64||result.last_unix!=Some(at)||result.root.id!=root.id||
        result.root.registration_id!=root.registration_id||result.root.root_display!=root.root_display||
        result.examples.len()>20||result.files>MAX_ENTRIES{return Err("managed summary mismatch".into());}
    result.root=root;
    Ok(result)
}
impl Store{
    /// The caller explicitly selected and confirmed a root for a current known
    /// application. Only the binding is stored; no files are read or moved.
    pub fn attach_managed_root(&mut self,report:&Report,registration_id:&str,id:&str,root:&Path,at:i64)->Result<BoundRoot>{
        validate_capture_id(id)?;
        if at<0{return Err("invalid approval time".into());}
        let app=report.app_by_registration_id(registration_id)?;
        let registration_id=app.registration_id().ok_or("missing stable registration")?;
        if registration_id.chars().count()>1024||registration_id.chars().any(char::is_control){return Err("invalid registration identity".into());}
        let app_name:String=app.name.chars().filter(|c|!c.is_control()).take(256).collect();
        if app_name.trim().is_empty(){return Err("missing app display name".into());}
        let root=validate_managed_root(root)?;
        let root_display=root.to_str().ok_or("non-Unicode managed root")?.to_owned();
        if root_display.encode_utf16().count()>1024{return Err("managed root path is too long".into());}
        let path_key=root_display.to_lowercase();
        let tx=self.0.transaction()?;
        let roots=list_bindings(&tx)?;
        if roots.len()>=MAX_BOUND_ROOTS||roots.iter().filter(|r|r.registration_id==registration_id).count()>=MAX_PER_APP{
            return Err("managed root limit reached".into());
        }
        if roots.iter().any(|r|r.registration_id==registration_id&&roots_overlap(&r.root_display,&root_display)){
            return Err("same application already has an overlapping managed root".into());
        }
        tx.execute("INSERT INTO managed_roots(root_id,registration_id,app_name,root_display,path_key,approved_unix) VALUES(?1,?2,?3,?4,?5,?6)",
            params![id,&registration_id,&app_name,&root_display,&path_key,at])?;
        let binding=get_binding(&tx,id)?;
        tx.commit()?;
        Ok(binding)
    }
    pub fn managed_root(&self,id:&str)->Result<BoundRoot>{get_binding(&self.0,id)}
    pub fn managed_root_summaries(&self)->Result<Vec<ObservationSummary>>{
        list_bindings(&self.0)?.into_iter().map(|root|read_summary(&self.0,root)).collect()
    }
    /// Summaries for one exact application only. Cross-app overlap is still
    /// computed by list_bindings before filtering, and examples are cleared to
    /// keep this narrow view minimal. No scanning or writes occur here.
    pub fn managed_root_summaries_for(&self,registration_id:&str)->Result<Vec<ObservationSummary>>{
        let mut summaries:Vec<ObservationSummary>=list_bindings(&self.0)?.into_iter()
            .filter(|root|root.registration_id==registration_id)
            .map(|root|read_summary(&self.0,root)).collect::<Result<_>>()?;
        for summary in &mut summaries{summary.examples.clear();}
        Ok(summaries)
    }
    /// The user explicitly confirmed the exact stored root for this scan. Only
    /// metadata evidence is captured. Baseline is immutable, latest is bounded
    /// and replaced; unknown/shared files never become exclusive resources.
    pub fn capture_managed_root(&mut self,id:&str,approved_path:&Path,at:i64,max_entries:usize)->Result<ObservationSummary>{
        if max_entries==0||max_entries>MAX_ENTRIES{return Err("invalid managed scan cap".into());}
        let binding=get_binding(&self.0,id)?;
        let root=validate_managed_root(approved_path)?;
        if root!=PathBuf::from(&binding.root_display)||at<binding.approved_unix{return Err("managed scan path or time does not match approval".into());}
        let current=scan_directory(&root,max_entries)?;
        self.persist_managed_observation(id,&root,at,current,None)
    }
    /// A migrated directory is scanned only through an explicitly chosen,
    /// verified AppNest migration audit. Keep the bound original path as
    /// logical observation identity, never follow arbitrary junctions.
    pub fn capture_migrated_managed_root(&mut self,id:&str,audit:&Path,at:i64,max_entries:usize)->Result<ObservationSummary>{
        if max_entries==0||max_entries>MAX_ENTRIES{return Err("invalid managed scan cap".into());}
        let binding=get_binding(&self.0,id)?;
        let original=PathBuf::from(&binding.root_display);
        if at<binding.approved_unix{return Err("managed scan time does not match approval".into());}
        let committed=load_committed_migration(&original,audit)?;
        let target=committed.record().target.clone();
        let current=scan_directory(&target,max_entries)?;
        validate_committed(&committed)?;
        let target=target.to_str().ok_or("non-Unicode migration target")?.to_owned();
        let logical=Observation{root:original.clone(),files:current.files};
        self.persist_managed_observation(id,&original,at,logical,Some(target))
    }
    fn persist_managed_observation(&mut self,id:&str,root:&Path,at:i64,current:Observation,actual_root:Option<String>)->Result<ObservationSummary>{
        let encoded=encode_observation(&current)?;
        let tx=self.0.transaction()?;
        let binding=get_binding(&tx,id)?;
        if root!=PathBuf::from(&binding.root_display){return Err("managed scan binding changed".into());}
        let previous:Option<(String,String,i64,i64)>=tx.query_row(
            "SELECT baseline,latest,last_unix,scan_count FROM managed_root_scans WHERE root_id=?1",[id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        let (baseline,latest,scan_count)=if let Some((b,l,last,count))=previous{
            if at<last||count<=0{return Err("managed scan chronology invalid".into());}
            (decode_observation(&b,&root)?,decode_observation(&l,&root)?,count.checked_add(1).ok_or("managed scan counter overflow")?)
        }else{(current.clone(),current.clone(),1)};
        let (baseline_counts,examples)=summarize_changes(&baseline,&current)?;
        let (previous_counts,_)=summarize_changes(&latest,&current)?;
        let bytes=current.files.values().try_fold(0u64,|total,f|total.checked_add(f.bytes).ok_or("managed byte count overflow"))?;
        let summary=ObservationSummary{root:binding,scans:scan_count as u64,last_unix:Some(at),actual_root,files:current.files.len(),
            bytes,baseline:baseline_counts,previous:previous_counts,examples};
        let result=serde_json::to_string(&summary)?;
        if result.len()>MAX_SUMMARY_JSON{return Err("managed summary cap exceeded".into());}
        let baseline=encode_observation(&baseline)?;
        tx.execute("INSERT INTO managed_root_scans(root_id,baseline,latest,last_unix,scan_count,summary) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(root_id) DO UPDATE SET latest=excluded.latest,last_unix=excluded.last_unix,scan_count=excluded.scan_count,summary=excluded.summary",
            params![id,&baseline,&encoded,at,scan_count,&result])?;
        tx.commit()?;
        Ok(summary)
    }
}