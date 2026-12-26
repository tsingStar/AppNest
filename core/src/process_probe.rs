//! Bounded, read-only current process image observation. No termination,
//! command-line reading, background service, or ownership inference.
//! https://learn.microsoft.com/windows/win32/api/tlhelp32/ns-tlhelp32-processentry32w
//! https://learn.microsoft.com/windows/win32/api/tlhelp32/nf-tlhelp32-createtoolhelp32snapshot
#![cfg(windows)]
use serde::Serialize;
use std::{ffi::c_void,path::{PathBuf,Component,Prefix}};

const MAX_PROCESSES:usize=4096;
const MAX_MATCHES:usize=32;
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub struct ProcessMatch{
    pub pid:u32,pub parent_pid:u32,pub image:String,
}
#[derive(Clone,Debug,Serialize)]
pub struct ProcessProbe{
    pub supported:bool,pub root_display:String,pub matches:Vec<ProcessMatch>,
    pub matched_total:usize,pub scanned:usize,pub unavailable:usize,pub truncated:bool,pub reason:Option<String>,
}
fn normalized_local(value:&str)->Option<PathBuf>{
    if value.trim().is_empty()||value.encode_utf16().count()>4096||value.chars().any(char::is_control){return None;}
    let raw=value.trim().trim_matches('"');
    let raw=raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let path=PathBuf::from(raw.replace('/',"\\").to_lowercase());
    if !path.is_absolute()||!matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))||
        path.components().any(|c|matches!(c,Component::ParentDir))||path.parent().is_none(){return None;}
    Some(path)
}
/// Pure component comparison; lexical only, never follows user-supplied paths.
pub fn image_in_scope(root:&str,image:&str)->bool{
    match(normalized_local(root),normalized_local(image)){
        (Some(root),Some(image))=>image!=root&&image.starts_with(root),
        _=>false
    }
}
fn scoped_root(value:&str)->Option<PathBuf>{
    let candidate=normalized_local(value)?;
    for (key,block_descendants) in [("WINDIR",true),("SystemRoot",true),("ProgramFiles",false),
        ("ProgramFiles(x86)",false),("ProgramData",false),("USERPROFILE",false),("APPDATA",false),("LOCALAPPDATA",false)]{
        if let Ok(s)=std::env::var(key){
            if let Some(p)=normalized_local(&s){
                if p.starts_with(&candidate)||(block_descendants&&candidate.starts_with(&p)){return None;}
            }
        }
    }
    Some(candidate)
}
#[repr(C)]
struct Entry{
    size:u32,usage:u32,pid:u32,heap:usize,module:u32,threads:u32,parent:u32,priority:i32,flags:u32,exe:[u16;260],
}
#[link(name="kernel32")]
extern "system"{
    fn CreateToolhelp32Snapshot(flags:u32,pid:u32)->*mut c_void;
    fn Process32FirstW(snapshot:*mut c_void,entry:*mut Entry)->i32;
    fn Process32NextW(snapshot:*mut c_void,entry:*mut Entry)->i32;
    fn OpenProcess(access:u32,inherit:i32,pid:u32)->*mut c_void;
    fn QueryFullProcessImageNameW(process:*mut c_void,flags:u32,buffer:*mut u16,size:*mut u32)->i32;
    fn CloseHandle(handle:*mut c_void)->i32;
}
struct Handle(*mut c_void);
impl Drop for Handle {fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
fn query_image(pid:u32)->Option<String>{
    if pid==0{return None;}
    let h=unsafe{OpenProcess(0x1000,0,pid)}; // PROCESS_QUERY_LIMITED_INFORMATION
    if h.is_null(){return None;}
    let h=Handle(h);
    let mut buffer=vec![0u16;4097];
    let mut size=buffer.len() as u32;
    if unsafe{QueryFullProcessImageNameW(h.0,0,buffer.as_mut_ptr(),&mut size)}==0||size as usize>=buffer.len(){return None;}
    String::from_utf16(&buffer[..size as usize]).ok()
}
/// Only returns paths of observed matching processes. Inaccessible processes
/// are counted but never exposed. A negative observation cannot prove absence:
/// child/system processes, races and alternate paths remain possible.
pub fn probe_application(location:&str)->Result<ProcessProbe,String>{
    let mut result=ProcessProbe{supported:false,root_display:String::new(),matches:Vec::new(),matched_total:0,
        scanned:0,unavailable:0,truncated:false,reason:None};
    let Some(root)=scoped_root(location)else{
        result.reason=Some("登记安装目录缺失、过宽或不支持；无法可靠检查运行状态".into());return Ok(result);
    };
    result.root_display=root.to_string_lossy().into_owned();result.supported=true;
    // A process snapshot contains names and PIDs, never command lines.
    let snapshot=unsafe{CreateToolhelp32Snapshot(0x00000002,0)};
    if snapshot as isize == -1||snapshot.is_null(){return Err(std::io::Error::last_os_error().to_string());}
    let snapshot=Handle(snapshot);
    let mut entry:Entry=unsafe{std::mem::zeroed()};entry.size=std::mem::size_of::<Entry>() as u32;
    if unsafe{Process32FirstW(snapshot.0,&mut entry)}==0{
        let error=std::io::Error::last_os_error();
        if error.raw_os_error()==Some(18){return Ok(result);}
        return Err(error.to_string());
    }
    loop{
        if result.scanned>=MAX_PROCESSES{result.truncated=true;break;}
        result.scanned+=1;
        if let Some(image)=query_image(entry.pid){
            if let Some(path)=normalized_local(&image){
                if path!=root&&path.starts_with(&root){
                    result.matched_total+=1;
                    if result.matches.len()<MAX_MATCHES{result.matches.push(ProcessMatch{pid:entry.pid,parent_pid:entry.parent,image});}
                }
            }else{result.unavailable+=1;}
        }else{result.unavailable+=1;}
        if unsafe{Process32NextW(snapshot.0,&mut entry)}==0{
            let error=std::io::Error::last_os_error();
            if error.raw_os_error()!=Some(18){return Err(error.to_string());}
            break;
        }
    }
    Ok(result)
}
/// Block on a positive path observation. Missing/unsupported scope and
/// inaccessible paths never establish that all software or children are closed;
/// independent native confirmation remains required.
pub fn guard_known_running(location:&str)->Result<(),String>{
    let status=probe_application(location)?;
    if status.matched_total>0{
        let ids=status.matches.iter().take(10).map(|p|p.pid.to_string()).collect::<Vec<_>>().join(", ");
        return Err(format!("检测到登记安装目录内仍有 {} 个进程（PID {}）。请先关闭相关软件；AppNest 不自动结束进程。",status.matched_total,ids));
    }
    Ok(())
}
