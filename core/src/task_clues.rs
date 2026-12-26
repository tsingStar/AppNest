//! Bounded, local, read-only Task Scheduler executable-path clues.
//! No task execution, changes, XML, arguments, credentials, principals or triggers.
//! https://learn.microsoft.com/windows/win32/api/taskschd/nf-taskschd-itaskservice-connect
//! https://learn.microsoft.com/windows/win32/taskschd/execaction-path
#![cfg(windows)]
use crate::{managed_path::validate_managed_root,process_probe::image_in_scope,registered_uninstaller::parse_standalone_exe};
use serde::Serialize;
use std::path::{Path,PathBuf};
use windows::{core::{BSTR,Interface},Win32::System::{
    Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,CLSCTX_INPROC_SERVER,COINIT_MULTITHREADED},
    TaskScheduler::{IExecAction,IRegisteredTask,ITaskFolder,ITaskService,TaskScheduler,TASK_ACTION_EXEC,TASK_ACTION_TYPE,TASK_ENUM_HIDDEN},
    Variant::VARIANT,
}};
const MAX_FOLDERS:usize=128;
const MAX_DEPTH:usize=8;
const MAX_TASKS:usize=2048;
const MAX_ACTIONS:i32=16;
const MAX_MATCHES:usize=32;
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub struct TaskClue{pub name:String,pub image:String}
#[derive(Clone,Debug,Serialize)]
pub struct TaskClueReport{
    pub supported:bool,pub root_display:String,pub matches:Vec<TaskClue>,pub matched_total:usize,
    pub scanned:usize,pub folders:usize,pub unavailable:usize,pub truncated:bool,pub reason:Option<String>,
}
fn plain_exec(path:&str)->Option<PathBuf>{
    // Exec.Path is a separate property, not a commandline. Do not expand variables.
    if path.is_empty()||path.len()>4094||path.trim()!=path||path.chars().any(char::is_control){return None;}
    let quoted=if path.starts_with('"'){path.to_owned()}else if !path.contains('"'){format!("\"{path}\"")}else{return None;};
    parse_standalone_exe(&quoted).ok()
}
fn bounded_text(s:&BSTR,max:usize)->Option<String>{
    if s.is_empty()||s.len()>max{return None;}
    let value=String::from_utf16(s).ok()?;
    if value.chars().any(char::is_control){return None;}
    Some(value)
}
struct ComApartment;
impl ComApartment{
    fn initialize()->windows::core::Result<Self>{
        unsafe{CoInitializeEx(None,COINIT_MULTITHREADED).ok()?;}
        Ok(Self)
    }
}
impl Drop for ComApartment{fn drop(&mut self){unsafe{CoUninitialize()}}}

// Return at most one candidate per task, and separately record evidence coverage.
fn match_task(task:&IRegisteredTask,root:&str)->windows::core::Result<(Option<String>,bool,bool)>{
    let actions=unsafe{task.Definition()?.Actions()?};
    let mut count=0;unsafe{actions.Count(&mut count)?;}
    let limited=count>MAX_ACTIONS;
    let mut unknown=count<=0||limited;
    for index in 1..=count.clamp(0,MAX_ACTIONS){
        let action=match unsafe{actions.get_Item(index)}{Ok(a)=>a,Err(_)=>{unknown=true;continue;}};
        let mut kind=TASK_ACTION_TYPE(0);
        if unsafe{action.Type(&mut kind)}.is_err(){unknown=true;continue;}
        if kind!=TASK_ACTION_EXEC{unknown=true;continue;}
        let exec=match action.cast::<IExecAction>(){Ok(a)=>a,Err(_)=>{unknown=true;continue;}};
        let mut raw=BSTR::new();
        if unsafe{exec.Path(&mut raw)}.is_err(){unknown=true;continue;}
        let Some(image)=bounded_text(&raw,4094).and_then(|s|plain_exec(&s))else{unknown=true;continue;};
        let Some(image)=image.to_str()else{unknown=true;continue;};
        if image_in_scope(root,image){return Ok((Some(image.to_owned()),unknown,limited));}
    }
    Ok((None,unknown,limited))
}
fn visit(folder:&ITaskFolder,depth:usize,r:&mut TaskClueReport){
    if r.folders>=MAX_FOLDERS||r.scanned>=MAX_TASKS||depth>MAX_DEPTH{r.truncated=true;return;}
    r.folders+=1;
    match unsafe{folder.GetTasks(TASK_ENUM_HIDDEN.0).and_then(|t|Ok((t.Count()?,t)))}{
        Ok((count,tasks)) if count>=0=>{
            let remaining=MAX_TASKS-r.scanned;
            let take=(count as usize).min(remaining);
            if count as usize>take{r.truncated=true;}
            for i in 1..=take{
                r.scanned+=1;
                let task=match unsafe{tasks.get_Item(&VARIANT::from(i as i32))}{Ok(t)=>t,Err(_)=>{r.unavailable+=1;continue;}};
                let (matched,unknown,limited)=match match_task(&task,&r.root_display){Ok(x)=>x,Err(_)=>{r.unavailable+=1;continue;}};
                if unknown{r.unavailable+=1;}
                if limited{r.truncated=true;}
                if let Some(image)=matched{
                    let name=unsafe{task.Path()}.ok().and_then(|s|bounded_text(&s,1024));
                    if let Some(name)=name{
                        r.matched_total+=1;
                        if r.matches.len()<MAX_MATCHES{r.matches.push(TaskClue{name,image});}
                    }else if !unknown{r.unavailable+=1;}
                }
            }
        },
        _=>r.unavailable+=1,
    }
    if r.scanned>=MAX_TASKS{r.truncated=true;return;}
    match unsafe{folder.GetFolders(0).and_then(|f|Ok((f.Count()?,f)))}{
        Ok((count,folders)) if count>=0=>{
            if depth>=MAX_DEPTH{if count>0{r.truncated=true;}return;}
            // Count attempts as well as successful visits so denied siblings cannot exceed the limit.
            for i in 1..=count{
                if r.folders>=MAX_FOLDERS||r.scanned>=MAX_TASKS{r.truncated=true;break;}
                match unsafe{folders.get_Item(&VARIANT::from(i))}{
                    Ok(child)=>visit(&child,depth+1,r),
                    Err(_)=>{r.folders+=1;r.unavailable+=1;}
                }
            }
        },
        _=>r.unavailable+=1,
    }
}
pub fn probe_task_clues(location:&str)->Result<TaskClueReport,String>{
    let mut r=TaskClueReport{supported:false,root_display:String::new(),matches:Vec::new(),matched_total:0,scanned:0,folders:0,unavailable:0,truncated:false,reason:None};
    let root=match validate_managed_root(Path::new(location)){Ok(p)=>p,Err(_)=>{r.reason=Some("安装目录缺失、受保护或不是支持的物理目录".into());return Ok(r);}};
    r.root_display=root.to_str().ok_or("非Unicode安装目录")?.to_owned();
    // COM objects drop before the apartment guard; only the local current identity is used.
    let _com=match ComApartment::initialize(){Ok(v)=>v,Err(_)=>{r.reason=Some("无法初始化当前线程的本机计划任务查询".into());return Ok(r);}};
    let service:ITaskService=match unsafe{CoCreateInstance(&TaskScheduler,None,CLSCTX_INPROC_SERVER)}{Ok(s)=>s,Err(_)=>{r.reason=Some("本机计划任务服务不可用".into());return Ok(r);}};
    let empty=VARIANT::default();
    if unsafe{service.Connect(&empty,&empty,&empty,&empty)}.is_err(){r.reason=Some("当前用户无法连接本机计划任务服务".into());return Ok(r);}
    let folder=match unsafe{service.GetFolder(&BSTR::from("\\"))}{Ok(f)=>f,Err(_)=>{r.reason=Some("当前用户无法读取计划任务根目录".into());return Ok(r);}};
    r.supported=true;
    visit(&folder,0,&mut r);
    r.matches.sort_by_key(|m|m.name.to_lowercase());
    Ok(r)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn plain_exec_path_with_spaces_and_quoted_paths(){
        assert_eq!(plain_exec(r"D:\Program Files\Fixture\worker.exe"),Some(PathBuf::from(r"D:\Program Files\Fixture\worker.exe")));
        assert_eq!(plain_exec(r#""D:\Fixture\worker.exe""#),Some(PathBuf::from(r"D:\Fixture\worker.exe")));
    }
    #[test]fn rejects_unsafe_or_indirect_paths(){
        for s in [r"%WINDIR%\worker.exe",r"\\host\share\test.exe",r"relative.exe",r"D:\Fixture\..\worker.exe",r"D:\Fixture\worker.exe -test",r"D:\Fixture\worker.dll",r#""D:\Fixture\worker.exe" extra"#]{assert!(plain_exec(s).is_none(),"{s}");}
    }
    #[test]fn only_matching_component_paths(){
        for (s,expected) in [(r"D:\Fixture\worker.exe",true),(r"d:\fixture\nested\worker.exe",true),(r"D:\FixtureOther\worker.exe",false)]{
            let p=plain_exec(s).unwrap();assert_eq!(image_in_scope(r"D:\Fixture",p.to_str().unwrap()),expected);
        }
    }
    #[test]fn actual_local_task_scheduler_read_only_fixture_scope(){
        let fixture=tempfile::tempdir().unwrap();let scope=fixture.path().join("no-tasks");std::fs::create_dir(&scope).unwrap();
        let r=probe_task_clues(scope.to_str().unwrap()).unwrap();
        assert!(r.supported,"local scheduler unavailable: {:?}",r.reason);
        assert!(r.folders>0&&r.folders<=MAX_FOLDERS);assert!(r.scanned<=MAX_TASKS);
        assert_eq!(r.matched_total,0);assert!(r.matches.is_empty());
    }
}

