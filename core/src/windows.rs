use crate::inventory::*;
use std::io::ErrorKind;
use winreg::{enums::*, RegKey};
const ROOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
/// 原始扫描结果：每行只来自单个登记来源，尚未合并。
/// 这些行仅是登记数据中的观察，不代表归属、排他所有权，也不代表完整注册表覆盖。
pub fn scan_raw() -> Report {
    scan_limited(usize::MAX).expect("unbounded inventory cannot reach the entry cap")
}
/// Observe only the existing uninstall views, rejecting an incomplete scan at the cap.
pub fn scan_raw_bounded(max_entries: usize) -> Result<Report, String> {
    if !(1..=crate::registration_observation::MAX_REGISTRY_ENTRIES).contains(&max_entries) {
        return Err("invalid registration scan cap".into());
    }
    scan_limited(max_entries)
}
fn scan_limited(max_entries: usize) -> Result<Report, String> {
    let mut report = Report::default();
    let mut visited = 0usize;
    for (scope, hive) in [("HKLM", HKEY_LOCAL_MACHINE), ("HKCU", HKEY_CURRENT_USER)] {
        for (bits, flag) in [(64, KEY_WOW64_64KEY), (32, KEY_WOW64_32KEY)] {
            let label = format!("{scope}/{bits}");
            let base = match RegKey::predef(hive).open_subkey_with_flags(ROOT, KEY_READ | flag) {
                Ok(k) => k,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => {
                    report.warnings.push(format!("{label}: {e}"));
                    continue;
                }
            };
            for entry in base.enum_keys() {
                if visited == max_entries { return Err("registration scan entry cap exceeded".into()); }
                visited += 1;
                let name = match entry {
                    Ok(n) => n,
                    Err(e) => {
                        report.warnings.push(format!("{label}: {e}"));
                        break;
                    }
                };
                let source = format!("{label}/{name}");
                let key = match base.open_subkey_with_flags(&name, KEY_READ | flag) {
                    Ok(k) => k,
                    Err(e) => {
                        report.warnings.push(format!("{source}: {e}"));
                        continue;
                    }
                };
                if key.get_value::<u32, _>("SystemComponent").ok() == Some(1) {
                    continue;
                }
                let mut field = |f: &str| match key.get_value::<String, _>(f) {
                    Ok(v) => v.trim().to_owned(),
                    Err(e) => {
                        if e.kind() != ErrorKind::NotFound {
                            report.warnings.push(format!("{source}/{f}: {e}"))
                        }
                        String::new()
                    }
                };
                let display = field("DisplayName");
                if display.is_empty() {
                    continue;
                }
                report.apps.push(App {
                    name: display,
                    publisher: field("Publisher"),
                    version: field("DisplayVersion"),
                    location: field("InstallLocation"),
                    kib: key.get_value("EstimatedSize").ok(),
                    sources: vec![source],
                });
            }
        }
    }
    Ok(report)
}

pub fn scan() -> Report {
    let mut report = scan_raw();
    report.normalize();
    report
}
#[cfg(test)]
mod tests {
    #[test]
    fn invalid_registration_scan_caps_fail_before_access() {
        assert!(super::scan_raw_bounded(0).is_err());
        assert!(super::scan_raw_bounded(crate::registration_observation::MAX_REGISTRY_ENTRIES + 1).is_err());
    }
}


/// Read only the exact uninstall registration views selected through current
/// inventory; reject multi-view disagreements and all non-standalone commands.
pub fn registered_uninstaller(registration_id:&str)->Result<crate::registered_uninstaller::RegisteredUninstaller,String>{
    use crate::registered_uninstaller::{registered_candidate,registered_msi_candidate};
    let report=scan();
    let app=report.app_by_registration_id(registration_id).map_err(|e|e.to_string())?;
    let mut commands=Vec::new();
    let mut msi_flags=Vec::new();
    for source in &app.sources{
        let mut parts=source.splitn(3,'/');
        let hive=match parts.next(){Some("HKLM")=>HKEY_LOCAL_MACHINE,Some("HKCU")=>HKEY_CURRENT_USER,_=>return Err("未知卸载登记来源".into())};
        let view=match parts.next(){Some("32")=>KEY_WOW64_32KEY,Some("64")=>KEY_WOW64_64KEY,_=>return Err("未知卸载登记视图".into())};
        let name=parts.next().filter(|s|!s.trim().is_empty()&&!s.contains('\\')&&!s.chars().any(char::is_control)).ok_or("无效卸载登记键")?;
        let base=RegKey::predef(hive).open_subkey_with_flags(ROOT,KEY_READ|view).map_err(|e|e.to_string())?;
        let key=base.open_subkey_with_flags(name,KEY_READ|view).map_err(|e|e.to_string())?;
        let field=|name:&str|->Result<String,String>{
            match key.get_value::<String,_>(name){
                Ok(s)=>Ok(s.trim().to_owned()),
                Err(e) if e.kind()==ErrorKind::NotFound=>Ok(String::new()),
                Err(e)=>Err(e.to_string()),
            }
        };
        if field("DisplayName")?!=app.name||field("Publisher")?!=app.publisher||
            field("DisplayVersion")?!=app.version||field("InstallLocation")?!=app.location{
            return Err("应用登记身份已变化，请刷新应用清单".into());
        }
        for label in ["SystemComponent","NoRemove"]{
            match key.get_value::<u32,_>(label){
                Ok(0)=>{},Ok(_)=>return Err("系统组件或禁止移除的登记不支持自动卸载；请使用系统卸载".into()),
                Err(e) if e.kind()==ErrorKind::NotFound=>{},Err(e)=>return Err(e.to_string()),
            }
        }
        msi_flags.push(match key.get_value::<u32,_>("WindowsInstaller"){
            Ok(0)=>false,Ok(1)=>true,Ok(_)=>return Err("未知 Windows Installer 登记类型".into()),
            Err(e) if e.kind()==ErrorKind::NotFound=>false,Err(e)=>return Err(e.to_string()),
        });
        let raw=key.get_raw_value("UninstallString").map_err(|e|e.to_string())?;
        if raw.vtype!=REG_SZ||raw.bytes.len()>8192{return Err("卸载命令类型或长度不受支持，请手工选择".into());}
        // Decode the same checked REG_SZ read, rather than following a second
        // registry fetch with a different type or expanded environment value.
        if raw.bytes.len()%2!=0{return Err("卸载命令编码无效".into());}
        let mut units=raw.bytes.chunks_exact(2).map(|c|u16::from_le_bytes([c[0],c[1]])).collect::<Vec<_>>();
        if units.last()==Some(&0){units.pop();}
        if units.contains(&0){return Err("卸载命令含内嵌终止字符".into());}
        commands.push(String::from_utf16(&units).map_err(|_|"卸载命令编码无效")?);
    }
    if msi_flags.iter().all(|v|*v)&&!msi_flags.is_empty(){
        // The same GUID in another current application context is ambiguous,
        // even if MSI can currently resolve one of the contexts.
        let code=crate::msi_product::canonical_product_code(app.sources[0].splitn(3,'/').nth(2).ok_or("MSI 登记缺少产品代码")?)?;
        if report.apps.iter().filter(|other|other.registration_id()!=app.registration_id()).any(|other|{
            other.sources.iter().filter_map(|s|s.splitn(3,'/').nth(2))
                .any(|key|crate::msi_product::canonical_product_code(key).ok().as_deref()==Some(code.as_str()))
        }){return Err("MSI 产品代码在多个应用上下文出现，请使用系统卸载".into());}
        registered_msi_candidate(app,&commands)
    }else if msi_flags.iter().any(|v|*v){Err("不同 MSI 登记视图的类型不一致".into())}
    else{registered_candidate(app,&commands)}
}

/// Checks only the exact previously observed registration keys, never
/// deletes them, never treats access failure as absence.
pub fn registered_uninstall_keys_absent(sources:&[String])->Result<bool,String>{
    if sources.is_empty()||sources.len()>4{return Err("卸载登记来源不完整".into());}
    let mut all_absent=true;
    for source in sources{
        let mut parts=source.splitn(3,'/');
        let hive=match parts.next(){Some("hklm")=>HKEY_LOCAL_MACHINE,Some("hkcu")=>HKEY_CURRENT_USER,_=>return Err("无效登记来源".into())};
        let view=match parts.next(){Some("32")=>KEY_WOW64_32KEY,Some("64")=>KEY_WOW64_64KEY,_=>return Err("无效登记视图".into())};
        let name=parts.next().filter(|s|!s.trim().is_empty()&&!s.contains('\\')&&!s.chars().any(char::is_control)).ok_or("无效登记键")?;
        let base=match RegKey::predef(hive).open_subkey_with_flags(ROOT,KEY_READ|view){
            Ok(key)=>key,Err(e) if e.kind()==ErrorKind::NotFound=>continue,Err(e)=>return Err(e.to_string()),
        };
        match base.open_subkey_with_flags(name,KEY_READ|view){
            Ok(_)=>all_absent=false,Err(e) if e.kind()==ErrorKind::NotFound=>{},Err(e)=>return Err(e.to_string()),
        }
    }
    Ok(all_absent)
}
