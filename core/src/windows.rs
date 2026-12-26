use crate::inventory::*;
use std::io::ErrorKind;
use winreg::{enums::*, RegKey};
const ROOT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
pub fn scan() -> Report {
    let mut report = Report::default();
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
    report.normalize();
    report
}
