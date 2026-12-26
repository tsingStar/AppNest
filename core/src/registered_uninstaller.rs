//! Conservative registered EXE discovery. Never execute a registry command.
//! Only a standalone absolute local exe within the current application's
//! physical registered install directory may become a fingerprinted candidate.
#![cfg(windows)]
use crate::{backup_manifest::validate_backup_relative,inventory::App,installer::InstallerCandidate,managed_path::validate_managed_root};
use std::path::{Path,PathBuf};

pub fn parse_standalone_exe(command:&str)->Result<PathBuf,String>{
    if command.len()>4096||command.chars().any(char::is_control){return Err("卸载登记命令过长或含控制字符".into());}
    let command=command.trim();
    let path=if let Some(rest)=command.strip_prefix('"'){
        let inner=rest.strip_suffix('"').ok_or("仅支持完整带引号的独立 EXE 路径，不支持参数")?;
        if inner.contains('"'){return Err("不支持带参数或嵌套引号的卸载命令".into());}
        inner
    }else{
        if command.chars().any(char::is_whitespace)||command.contains('"'){return Err("未加引号的空格路径或卸载参数不受支持".into());}
        command
    };
    let raw=path.as_bytes();
    if raw.len()<7||!raw[0].is_ascii_alphabetic()||raw[1]!=b':'||raw[2]!=b'\\'||
        path.contains(['%','/','&','|','<','>','^','\0']){
        return Err("仅支持非展开的本地绝对 EXE 路径".into());
    }
    for part in path[3..].split('\\'){validate_backup_relative(part)?;}
    let result=PathBuf::from(path);
    if !result.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("exe")){
        return Err("卸载登记不指向普通 EXE".into());
    }
    Ok(result)
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct RegisteredUninstaller{
    pub registration_id:String,
    pub app_name:String,
    pub publisher:String,
    pub version:String,
    pub location:String,
    pub sources:Vec<String>,
    pub candidate:InstallerCandidate,
    pub msi_product_code:Option<String>,
}
fn bounded_text(s:&str,max:usize,required:bool)->bool{
    (!required||!s.trim().is_empty())&&s.chars().count()<=max&&!s.chars().any(char::is_control)
}
pub fn registered_candidate(app:&App,standalone_commands:&[String])->Result<RegisteredUninstaller,String>{
    let id=app.registration_id().ok_or("应用缺少稳定登记标识")?;
    if !bounded_text(&id,1024,true)||!bounded_text(&app.name,256,true)||!bounded_text(&app.publisher,512,false)||
        !bounded_text(&app.version,128,false)||!bounded_text(&app.location,1024,true){
        return Err("登记身份或安装位置缺失/过长".into());
    }
    if standalone_commands.is_empty()||standalone_commands.len()!=app.sources.len()||standalone_commands.len()>4{
        return Err("卸载登记来源不完整或不唯一".into());
    }
    let root=validate_managed_root(Path::new(&app.location))?;
    let first=parse_standalone_exe(&standalone_commands[0])?;
    let expected=first.to_str().ok_or("卸载器路径无效")?.to_lowercase();
    for command in &standalone_commands[1..]{
        let path=parse_standalone_exe(command)?;
        if path.to_str().ok_or("卸载器路径无效")?.to_lowercase()!=expected{return Err("多个登记视图的卸载器不一致".into());}
    }
    let parent=validate_managed_root(first.parent().ok_or("卸载器父目录缺失")?)?;
    if !parent.starts_with(&root){return Err("登记 EXE 不在当前应用安装目录内；不读取该文件".into());}
    let candidate=InstallerCandidate::from_explicit_file(&first)?;
    if !candidate.path().starts_with(&root)||candidate.path()==root{
        return Err("登记 EXE 不在当前应用已登记的物理安装目录内；请手工核对".into());
    }
    // Examples: reject broad Windows discovery roots by validate_managed_root,
    // and only return a candidate for explicit user confirmation.
    let mut sources=app.sources.iter().map(|x|x.to_lowercase()).collect::<Vec<_>>();
    sources.sort();sources.dedup();
    if sources.len()!=standalone_commands.len()||sources.iter().any(|s|!bounded_text(s,1024,true)){
        return Err("应用卸载登记来源有歧义".into());
    }
    Ok(RegisteredUninstaller{registration_id:id,app_name:app.name.clone(),publisher:app.publisher.clone(),
        version:app.version.clone(),location:app.location.clone(),sources,candidate,msi_product_code:None})
}

/// Windows Installer itself resolves the selected, currently installed product.
/// Never use the registered string as a command or accept a renderer GUID.
pub fn registered_msi_candidate(app:&App,commands:&[String])->Result<RegisteredUninstaller,String>{
    use crate::msi_product::{canonical_product_code,validate_msi_registration,validate_msi_identity,query_product_info,system_installer_candidate};
    let registration_id=app.registration_id().ok_or("应用缺少稳定登记标识")?;
    if !bounded_text(&registration_id,1024,true)||!bounded_text(&app.name,256,true)||!bounded_text(&app.publisher,512,true)||
        !bounded_text(&app.version,128,true)||!bounded_text(&app.location,1024,false){
        return Err("MSI 登记身份缺失或过长".into());
    }
    if app.sources.is_empty()||commands.len()!=app.sources.len()||commands.len()>4{return Err("MSI 登记视图不完整".into());}
    let key=app.sources[0].splitn(3,'/').nth(2).ok_or("MSI 登记缺少产品代码")?;
    let code=canonical_product_code(key)?;
    // Validate every source/command first, then query the exact installed product.
    for (source,command) in app.sources.iter().zip(commands){
        let this=validate_msi_registration(source.splitn(3,'/').nth(2).ok_or("MSI 登记缺少产品代码")?,command)?;
        if this!=code{return Err("MSI 登记有歧义".into());}
    }
    let product=query_product_info(&code)?;
    if validate_msi_identity(app,commands,&product)?!=code{return Err("MSI 产品代码变化".into());}
    let candidate=system_installer_candidate()?;
    let mut sources=app.sources.iter().map(|s|s.to_lowercase()).collect::<Vec<_>>();
    sources.sort();sources.dedup();
    if sources.len()!=commands.len()||sources.iter().any(|s|!bounded_text(s,1024,true)){return Err("MSI 登记来源歧义".into());}
    Ok(RegisteredUninstaller{registration_id,app_name:app.name.clone(),publisher:app.publisher.clone(),
        version:app.version.clone(),location:app.location.clone(),sources,candidate,msi_product_code:Some(code)})
}
