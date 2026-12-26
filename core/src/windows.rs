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
