//! Bounded service registry clues. Read only the local service database Type,
//! ImagePath and (only for matching entries) Start. No configuration changes,
//! runtime status claims, service control, ownership inference or file reads.
//! https://learn.microsoft.com/windows/win32/services/database-of-installed-services
//! https://learn.microsoft.com/windows/win32/api/winreg/nf-winreg-regqueryvalueexw
#![cfg(windows)]
use crate::{managed_path::validate_managed_root,process_probe::image_in_scope,registered_uninstaller::parse_standalone_exe};
use serde::Serialize;
use std::{ffi::c_void,path::{Path,PathBuf}};
use winreg::{enums::{HKEY_LOCAL_MACHINE,KEY_READ},RegKey};
const MAX_ENTRIES:usize=4096;
const MAX_MATCHES:usize=32;
const ROOT:&str=r"SYSTEM\CurrentControlSet\Services";
#[derive(Clone,Debug,Serialize,PartialEq,Eq)]
pub struct ServiceClue{pub name:String,pub image:String,pub start_type:Option<u32>,pub shared_process:bool}
#[derive(Clone,Debug,Serialize)]
pub struct ServiceClueReport{
    pub supported:bool,pub root_display:String,pub matches:Vec<ServiceClue>,pub matched_total:usize,
    pub scanned:usize,pub unavailable:usize,pub truncated:bool,pub reason:Option<String>,
}
fn win32_type(kind:u32)->Option<bool>{
    if kind&0x0f!=0||kind&!0x1f0!=0{return None;}
    match kind&0x30{0x10=>Some(false),0x20=>Some(true),_=>None}
}
/// Only parse an unambiguous first executable token; never execute or expand
/// a command, and never return its remaining arguments.
fn service_image(command:&str)->Option<PathBuf>{
    if command.encode_utf16().count()>4096||command.chars().any(char::is_control){return None;}
    let command=command.trim();
    let token=if let Some(rest)=command.strip_prefix('"'){
        let end=rest.find('"')?+2;
        if command.get(end..)?.chars().next().is_some_and(|ch|!ch.is_whitespace()){return None;}
        command.get(..end)?
    }else{command.split_whitespace().next()?};
    parse_standalone_exe(token).ok()
}
#[link(name="advapi32")]
extern "system"{
    fn RegQueryValueExW(key:*mut c_void,name:*const u16,reserved:*mut u32,kind:*mut u32,data:*mut u8,size:*mut u32)->i32;
}
fn bounded_value<const N:usize>(key:&RegKey,name:&str)->Option<(u32,Vec<u8>)>{
    let name:Vec<u16>=name.encode_utf16().chain(Some(0)).collect();
    let mut buf=[0u8;N];let mut size=N as u32;let mut kind=0u32;
    let rc=unsafe{RegQueryValueExW(key.raw_handle() as *mut c_void,name.as_ptr(),std::ptr::null_mut(),&mut kind,buf.as_mut_ptr(),&mut size)};
    // ERROR_MORE_DATA and any other error are incomplete: never fetch a larger buffer.
    if rc!=0||size as usize>N{return None;}
    Some((kind,buf[..size as usize].to_vec()))
}
fn decode_dword(kind:u32,bytes:&[u8])->Option<u32>{if kind!=4{return None;}Some(u32::from_le_bytes(bytes.try_into().ok()?))}
fn dword(key:&RegKey,name:&str)->Option<u32>{let(kind,bytes)=bounded_value::<4>(key,name)?;decode_dword(kind,&bytes)}
fn decode_service_text(kind:u32,bytes:&[u8])->Option<String>{
    if !matches!(kind,1|2)||bytes.is_empty()||bytes.len()%2!=0||bytes.len()>8192{return None;}
    let words:Vec<u16>=bytes.chunks_exact(2).map(|x|u16::from_le_bytes([x[0],x[1]])).collect();
    // Require one ordinary terminator and no embedded NUL.
    let text=words.strip_suffix(&[0])?;
    if text.contains(&0){return None;}
    String::from_utf16(text).ok()
}
fn is_match(root:&str,image:&Path)->bool{image.to_str().is_some_and(|p|image_in_scope(root,p))}
fn safe_name(s:&str)->bool{!s.trim().is_empty()&&s.encode_utf16().count()<=256&&!s.chars().any(char::is_control)}
/// Only returns explicit path matches and bounded aggregate coverage counts.
/// The service executable itself is not accessed; aliases, other service hosts,
/// indirect DLLs, inaccessible values and later changes can be missed.
pub fn probe_service_clues(location:&str)->Result<ServiceClueReport,String>{
    let mut result=ServiceClueReport{supported:false,root_display:String::new(),matches:Vec::new(),matched_total:0,scanned:0,unavailable:0,truncated:false,reason:None};
    let root=match validate_managed_root(Path::new(location)){
        Ok(root)=>root,
        Err(_)=>{result.reason=Some("安装目录缺失、过宽或不是受支持的物理目录".into());return Ok(result);}
    };
    result.root_display=root.to_str().ok_or("非Unicode安装目录")?.to_owned();
    let base=match RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(ROOT,KEY_READ){
        Ok(k)=>k,
        Err(_)=>{result.reason=Some("当前用户无法读取本机服务登记".into());return Ok(result);}
    };
    result.supported=true;
    for entry in base.enum_keys(){
        if result.scanned>=MAX_ENTRIES{result.truncated=true;break;}
        result.scanned+=1;
        let name=match entry{Ok(n) if safe_name(&n)=>n,Ok(_)=>{result.unavailable+=1;continue;},Err(_)=>{result.unavailable+=1;result.truncated=true;break;}};
        let key=match base.open_subkey_with_flags(&name,KEY_READ){Ok(k)=>k,Err(_)=>{result.unavailable+=1;continue;}};
        let Some(kind)=dword(&key,"Type")else{result.unavailable+=1;continue;};
        let Some(shared_process)=win32_type(kind)else{continue;};
        let Some((kind,bytes))=bounded_value::<8192>(&key,"ImagePath")else{result.unavailable+=1;continue;};
        let Some(image)=decode_service_text(kind,&bytes).and_then(|s|service_image(&s))else{result.unavailable+=1;continue;};
        if !is_match(&result.root_display,&image){continue;}
        result.matched_total+=1;
        if result.matches.len()<MAX_MATCHES{
            let start_type=dword(&key,"Start").filter(|x|*x<=4);
            result.matches.push(ServiceClue{name,image:image.to_str().ok_or("非Unicode服务路径")?.to_owned(),start_type,shared_process});
        }
    }
    result.matches.sort_by_key(|r|r.name.to_lowercase());
    Ok(result)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn quoted_executable_only_ignores_arguments(){
        assert_eq!(service_image(r#""D:\Program Files\Fixture\service.exe" --secret argument"#),Some(PathBuf::from(r"D:\Program Files\Fixture\service.exe")));
        assert_eq!(service_image(r"D:\Fixture\service.exe -run"),Some(PathBuf::from(r"D:\Fixture\service.exe")));
    }
    #[test]fn ambiguous_or_special_paths_are_not_candidates(){
        for s in [r"D:\Program Files\Fixture\service.exe -run",r"%SYSTEMROOT%\service.exe",r"\\host\share\service.exe",r"D:\Fixture\..\service.exe",r#""D:\Fixture\a.exe"extra"#,r"D:\Fixture\a.dll",r"relative.exe"]{assert!(service_image(s).is_none(),"{s}");}
    }
    #[test]fn matching_is_component_scoped_and_does_not_infer_ownership(){
        let root=r"D:\Fixture";
        assert!(is_match(root,&PathBuf::from(r"d:\fixture\bin\svc.exe")));
        assert!(!is_match(root,&PathBuf::from(r"D:\FixtureOther\svc.exe")));
        assert!(!is_match(root,&PathBuf::from(root)));
    }
    #[test]fn only_win32_service_types_and_no_drivers(){
        assert_eq!(win32_type(0x10),Some(false));assert_eq!(win32_type(0x20),Some(true));assert_eq!(win32_type(0xd0),Some(false));
        for k in [0,1,2,4,0x11,0x30,0x1010]{assert_eq!(win32_type(k),None);}
    }
    #[test]fn registry_decoding_is_bounded_and_no_expansion(){
        assert_eq!(decode_dword(4,&[2,0,0,0]),Some(2));assert_eq!(decode_dword(1,&[2,0,0,0]),None);
        let data:Vec<u8>=r"%WINDIR%\svc.exe".encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
        assert!(decode_service_text(2,&data).and_then(|x|service_image(&x)).is_none());
        assert!(decode_service_text(1,&[65,0]).is_none());
        assert!(decode_service_text(1,&[65,0,0,0,66,0,0,0]).is_none());
        assert!(decode_service_text(1,&vec![0u8;8194]).is_none());
    }

    #[test]fn actual_read_only_service_database_probe_of_new_fixture_scope(){
        let fixture=tempfile::tempdir().unwrap();let scope=fixture.path().join("no-services");std::fs::create_dir(&scope).unwrap();
        let result=probe_service_clues(scope.to_str().unwrap()).unwrap();
        assert!(result.supported,"local service database should be readable for the test: {:?}",result.reason);
        assert!(result.scanned>0);assert!(result.scanned<=MAX_ENTRIES);
        assert_eq!(result.matched_total,0);assert!(result.matches.is_empty());
        // No service key is changed or created; only the synthetic directory is used.
    }
}
