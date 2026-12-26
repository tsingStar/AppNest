#![cfg(windows)]
use appnest_core::{inventory::App,managed_candidates::suggest_for_bases};
use std::fs;
#[test]
fn only_existing_exact_name_or_registered_directories_are_suggested(){
    let temp=tempfile::tempdir().unwrap();
    let local=temp.path().join("local");let install=temp.path().join("install");
    fs::create_dir(&local).unwrap();fs::create_dir(&install).unwrap();
    fs::create_dir(local.join("Fixture")).unwrap();fs::create_dir(local.join("Vendor")).unwrap();
    fs::create_dir(local.join("Vendor").join("Fixture")).unwrap();
    fs::create_dir(local.join("unrelated")).unwrap();
    let app=App{name:"Fixture".into(),publisher:"Vendor".into(),version:"1".into(),location:install.display().to_string(),kib:None,sources:vec![]};
    let hints=suggest_for_bases(&app,&[("Local".into(),local.clone()),("Duplicate".into(),local)]);
    assert_eq!(hints.len(),3);
    assert!(hints[0].reason.contains("登记"));
    assert!(hints.iter().all(|h|!h.path_display.contains("unrelated")));
    assert!(hints.iter().any(|h|h.path_display.ends_with("Vendor\\Fixture")));
}
#[test]
fn unsafe_names_do_not_escape_known_base(){
    let temp=tempfile::tempdir().unwrap();
    let base=temp.path().join("base");let outside=temp.path().join("outside");
    fs::create_dir(&base).unwrap();fs::create_dir(&outside).unwrap();
    let app=App{name:"..\\outside".into(),publisher:"../../outside".into(),version:"1".into(),location:"relative.exe".into(),kib:None,sources:vec![]};
    assert!(suggest_for_bases(&app,&[("Local".into(),base)]).is_empty());
}