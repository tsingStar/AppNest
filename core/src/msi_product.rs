//! Strict Windows Installer product identity, never registry command execution.
//! Microsoft: https://learn.microsoft.com/windows/win32/api/msi/nf-msi-msiqueryproductstatew
//! https://learn.microsoft.com/windows/win32/api/msi/nf-msi-msigetproductinfow
//! https://learn.microsoft.com/windows/win32/msi/standard-installer-command-line-options
use crate::inventory::App;

pub fn canonical_product_code(value:&str)->Result<String,String>{
    let b=value.as_bytes();
    if b.len()!=38||b[0]!=b'{'||b[37]!=b'}'{
        return Err("MSI 产品代码必须为完整 GUID".into());
    }
    for (i,&ch) in b.iter().enumerate().skip(1).take(36){
        if if [9,14,19,24].contains(&i){ch!=b'-'}else{!ch.is_ascii_hexdigit()}{
            return Err("MSI 产品代码格式无效".into());
        }
    }
    Ok(value.to_ascii_uppercase())
}
/// Accept only the conventional MSI registration token and /I or /X product
/// code (joined or separately spaced), including no other properties or args.
/// Its verb is never used for execution; our fixed removal args are built anew.
pub fn validate_msi_registration(key:&str,command:&str)->Result<String,String>{
    let key=canonical_product_code(key)?;
    if command.len()>256||command.chars().any(char::is_control){return Err("MSI 登记命令无效".into());}
    let mut parts=command.split_whitespace();
    let exe=parts.next().ok_or("缺少 MSI 登记命令")?.to_ascii_lowercase();
    if exe!="msiexec.exe"&&exe!="msiexec"{return Err("仅支持标准 MSI 登记命令".into());}
    let switch=parts.next().ok_or("缺少 MSI 登记产品代码")?;
    if switch.len()<2||!switch.is_ascii()||!matches!(&switch[..2].to_ascii_lowercase()[..],"/i"|"/x"){
        return Err("不支持 MSI 登记开关".into());
    }
    let raw=if switch.len()==2{parts.next().ok_or("缺少 MSI 产品代码")?}else{&switch[2..]};
    if parts.next().is_some()||canonical_product_code(raw)?!=key{
        return Err("MSI 登记包含额外参数或产品代码不匹配".into());
    }
    Ok(key)
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct MsiProductInfo{
    pub name:String,pub publisher:String,pub version:String,pub location:String,pub assignment:String,
}
/// Pure validation of current inventory and Windows Installer identity.
/// Per-user and per-machine contexts are kept distinct.
pub fn validate_msi_identity(app:&App,commands:&[String],product:&MsiProductInfo)->Result<String,String>{
    if app.sources.is_empty()||app.sources.len()!=commands.len()||app.sources.len()>4{
        return Err("MSI 登记来源不完整".into());
    }
    if app.name.trim().is_empty()||app.publisher.trim().is_empty()||app.version.trim().is_empty()||
        app.name!=product.name||app.publisher!=product.publisher||app.version!=product.version||
        app.location.trim_end_matches(['\\','/']).to_lowercase()!=product.location.trim_end_matches(['\\','/']).to_lowercase(){
        return Err("Windows Installer 与应用登记身份不一致".into());
    }
    let mut code=None;
    for (source,command) in app.sources.iter().zip(commands){
        let mut parts=source.splitn(3,'/');
        let context=match parts.next(){Some("HKLM")=>"1",Some("HKCU")=>"0",_=>return Err("未知 MSI 安装上下文".into())};
        if product.assignment!=context||!matches!(parts.next(),Some("32"|"64")){
            return Err("MSI 安装用户/机器上下文不一致".into());
        }
        let this=validate_msi_registration(parts.next().ok_or("MSI 登记缺少产品代码")?,command)?;
        if code.as_ref().is_some_and(|old|old!=&this){return Err("多个 MSI 登记引用不同产品".into());}
        code=Some(this);
    }
    code.ok_or("MSI 产品代码缺失".into())
}

/// Fixed non-silent removal, explicitly suppress the standard reboot.
pub fn fixed_msi_args(code:&str)->Result<[String;3],String>{
    Ok(["/x".into(),canonical_product_code(code)?,"/norestart".into()])
}
#[cfg(windows)]
mod native{
    use super::*;
    use crate::installer::InstallerCandidate;
    use std::path::PathBuf;
    #[link(name="msi")]
    extern "system"{
        fn MsiQueryProductStateW(product:*const u16)->i32;
        fn MsiGetProductInfoW(product:*const u16,property:*const u16,value:*mut u16,size:*mut u32)->u32;
    }
    #[link(name="kernel32")]
    extern "system"{fn GetSystemDirectoryW(buffer:*mut u16,size:u32)->u32;}
    fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
    pub fn product_state(code:&str)->Result<i32,String>{
        let code=wide(&canonical_product_code(code)?);
        Ok(unsafe{MsiQueryProductStateW(code.as_ptr())})
    }
    fn property(code:&[u16],name:&str)->Result<String,String>{
        let name_w=wide(name);let mut buffer=[0u16;1025];let mut len=buffer.len() as u32;
        let result=unsafe{MsiGetProductInfoW(code.as_ptr(),name_w.as_ptr(),buffer.as_mut_ptr(),&mut len)};
        if result!=0||len as usize>=buffer.len(){return Err(format!("Windows Installer 无法核对属性 {name}（{result}）"));}
        let value=String::from_utf16(&buffer[..len as usize]).map_err(|_|"invalid MSI property encoding")?;
        if value.chars().any(char::is_control){return Err("Windows Installer 属性含控制字符".into());}
        Ok(value.trim().to_owned())
    }
    pub fn query_product_info(code:&str)->Result<MsiProductInfo,String>{
        let code=canonical_product_code(code)?;
        // INSTALLSTATE_DEFAULT==5: installed for the current product context.
        if product_state(&code)?!=5{return Err("Windows Installer 未确认该产品当前已安装".into());}
        let code_w=wide(&code);
        let info=MsiProductInfo{name:property(&code_w,"InstalledProductName")?,publisher:property(&code_w,"Publisher")?,
            version:property(&code_w,"VersionString")?,location:property(&code_w,"InstallLocation")?,assignment:property(&code_w,"AssignmentType")?};
        if product_state(&code)?!=5{return Err("MSI 产品在核验期间变化".into());}
        Ok(info)
    }
    pub fn system_installer_candidate()->Result<InstallerCandidate,String>{
        let mut buffer=[0u16;1024];
        let len=unsafe{GetSystemDirectoryW(buffer.as_mut_ptr(),buffer.len() as u32)};
        if len==0||len as usize>=buffer.len(){return Err("无法获得 Windows 系统目录".into());}
        let dir=PathBuf::from(String::from_utf16(&buffer[..len as usize]).map_err(|_|"invalid system directory")?);
        InstallerCandidate::from_explicit_file(&dir.join("msiexec.exe"))
    }
}
#[cfg(windows)]
pub use native::{product_state,query_product_info,system_installer_candidate};
