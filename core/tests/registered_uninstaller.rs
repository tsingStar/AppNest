#![cfg(windows)]
use appnest_core::{registered_uninstaller::{parse_standalone_exe,registered_candidate},inventory::App};
use std::{fs,path::Path};

#[test]
fn only_complete_local_exe_paths_without_arguments_are_parsed(){
    assert_eq!(parse_standalone_exe(r#""D:\Program Files\Fixture\uninstall.exe""#).unwrap(),Path::new(r"D:\Program Files\Fixture\uninstall.exe"));
    assert_eq!(parse_standalone_exe(r"D:\Fixture\uninstall.EXE").unwrap(),Path::new(r"D:\Fixture\uninstall.EXE"));
    for rejected in [
        r#""D:\Fixture\uninstall.exe" /quiet"#,r"D:\Program Files\Fixture\uninstall.exe",r"D:\Fixture\uninstall.exe /S",
        r"msiexec.exe /X {11111111-1111-1111-1111-111111111111}",r"%LOCALAPPDATA%\uninstall.exe",r"\\server\share\uninstall.exe",
        r"D:\Fixture\..\other.exe",r"D:\Fixture\a.exe:stream",r"D:\Fixture\CON.exe",r"D:\Fixture\a.cmd",
        r"\\?\D:\Fixture\uninstall.exe",r"D:/Fixture/uninstall.exe",r#"D:\Fixture\a.exe & cmd.exe"#,
    ]{assert!(parse_standalone_exe(rejected).is_err(),"accepted {rejected}");}
}
fn fake_pe()->[u8;128]{
    let mut d=[0u8;128];d[..2].copy_from_slice(b"MZ");d[60..64].copy_from_slice(&64u32.to_le_bytes());d[64..68].copy_from_slice(b"PE\0\0");d
}
#[test]
fn candidate_is_scoped_to_exact_physical_install_root_and_detects_changes(){
    let t=tempfile::tempdir().unwrap();let root=t.path().join("fixture");let other=t.path().join("other");
    fs::create_dir(&root).unwrap();fs::create_dir(&other).unwrap();
    let exe=root.join("uninstall.exe");let outside=other.join("outside.exe");
    let mut d=fake_pe();fs::write(&exe,d).unwrap();fs::write(&outside,d).unwrap();
    let mut app=App{name:"Fixture".into(),publisher:"Vendor".into(),version:"1".into(),location:root.display().to_string(),kib:None,sources:vec!["HKLM/64/fixture".into()]};
    let command=format!("\"{}\"",exe.display());let outsider=format!("\"{}\"",outside.display());
    let fetched=registered_candidate(&app,&[command.clone()]).unwrap();
    assert_eq!(fetched.registration_id,"hklm/64/fixture");
    assert_eq!(fetched.candidate.bytes(),128);
    assert!(registered_candidate(&app,&[outsider.clone()]).is_err());
    app.sources.push("HKLM/32/fixture".into());
    assert!(registered_candidate(&app,&[command.clone()]).is_err());
    assert!(registered_candidate(&app,&[command.clone(),outsider]).is_err());
    let both=registered_candidate(&app,&[command.clone(),command.clone()]).unwrap();
    d[100]=12;fs::write(&exe,d).unwrap();
    let changed=registered_candidate(&app,&[command.clone(),command]).unwrap();
    assert_ne!(changed,both);
    assert!(both.candidate.verify_unchanged().is_err());
}
