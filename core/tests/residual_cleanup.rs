#![cfg(windows)]
use appnest_core::{
    inventory::{App,Report},storage::Store,installer::RegisteredUninstallApp,
    residual_cleanup::{observe_residual,apply_residual},backup_verify::verify_backup,
};
use std::{fs,path::PathBuf};
fn fixture()->(tempfile::TempDir,Store,Report,PathBuf,PathBuf){
    let t=tempfile::tempdir().unwrap();let root=t.path().join("source");let vault=t.path().join("backup");let recycle=t.path().join("recycle");
    for p in [&root,&vault,&recycle]{fs::create_dir(p).unwrap();}
    fs::write(root.join("unchanged"),b"initial ordinary").unwrap();
    fs::write(root.join("changed"),b"initial config").unwrap();
    fs::write(root.join("missing"),b"initial file").unwrap();
    let report=Report{apps:vec![App{name:"Fixture".into(),publisher:"Vendor".into(),version:"1".into(),location:root.display().to_string(),
        sources:vec!["HKLM/64/fixture".into()],kib:None}],warnings:vec![]};
    let mut store=Store::open_path(t.path().join("app.sqlite")).unwrap();
    store.attach_managed_root(&report,"hklm/64/fixture","root",&root,1).unwrap();
    store.capture_app_baseline(&report,"hklm/64/fixture","root",&root,&vault,"initial",2).unwrap();
    let app=RegisteredUninstallApp{registration_id:"hklm/64/fixture".into(),app_name:"Fixture".into(),version:"1".into(),
        publisher:Some("Vendor".into()),location:Some(root.display().to_string()),msi_product_code:None,sources:vec!["hklm/64/fixture".into()]};
    store.prepare_registered_uninstaller_launch("uninstall","D:\\fixture\\uninstall.exe",64,&"a".repeat(64),3,app).unwrap();
    store.record_uninstaller_started("uninstall",12,4).unwrap();
    store.record_uninstaller_exit("uninstall",5,Some(0),true).unwrap();
    fs::write(root.join("changed"),b"modified user config").unwrap();
    fs::write(root.join("extra"),b"unknown user data").unwrap();
    fs::remove_file(root.join("missing")).unwrap(); // synthetic fixture only
    (t,store,report,root,recycle)
}
#[test]
fn historical_app_residual_is_only_unchanged_and_reversible(){
    let (_t,store,_r,root,recycle)=fixture();
    let history=store.uninstall_baseline_history("uninstall").unwrap();assert_eq!(history.len(),1);
    // Simulated exact original registration absence. No real registry write.
    let evidence=observe_residual(&store,"uninstall","initial",6,|_|Ok(())).unwrap();
    let summary=evidence.summary();
    assert_eq!(summary.candidates,vec![("unchanged".into(),16)]);assert_eq!(summary.missing,1);
    assert_eq!(summary.protected_changes,2);
    assert!(evidence.selection(&[], "never",6).is_err());
    assert!(evidence.selection(&[0,0],"repeat",6).is_err());
    assert!(evidence.selection(&[1],"bad",6).is_err());
    assert_eq!(fs::read(root.join("unchanged")).unwrap(),b"initial ordinary");
    let(count,payload)=apply_residual(&store,&evidence,&[0],&recycle,"residual",7,|_|Ok(())).unwrap();
    assert_eq!(count,1);assert!(!root.join("unchanged").exists());
    assert_eq!(fs::read(root.join("changed")).unwrap(),b"modified user config");
    assert_eq!(fs::read(root.join("extra")).unwrap(),b"unknown user data");
    assert_eq!(fs::read(payload.join("files/unchanged")).unwrap(),b"initial ordinary");
    assert!(verify_backup(payload.parent().unwrap(),"payload",20,4096).is_ok());
    assert!(payload.parent().unwrap().join("residual-context.json").is_file());
}
#[test]
fn stale_candidate_reappearing_registration_and_shared_root_refuse_writes(){
    let(_t,mut store,mut r,root,recycle)=fixture();
    assert!(observe_residual(&store,"uninstall","initial",6,|_|Err("registration still exists".into())).is_err());
    let e=observe_residual(&store,"uninstall","initial",6,|_|Ok(())).unwrap();
    assert!(apply_residual(&store,&e,&[0],&recycle,"blocked",7,|_|Err("registration reappeared".into())).is_err());
    fs::write(root.join("unchanged"),b"new user data").unwrap();
    assert!(apply_residual(&store,&e,&[0],&recycle,"stale",7,|_|Ok(())).is_err());
    assert!(!recycle.join("stale").exists());
    r.apps.push(App{name:"Other".into(),publisher:"Other Vendor".into(),version:"1".into(),location:root.display().to_string(),sources:vec!["HKCU/64/other".into()],kib:None});
    store.attach_managed_root(&r,"hkcu/64/other","shared",&root,8).unwrap();
    assert!(store.uninstall_baseline_history("uninstall").unwrap().is_empty());
    assert!(apply_residual(&store,&e,&[0],&recycle,"shared",9,|_|Ok(())).is_err());
    assert_eq!(fs::read(root.join("unchanged")).unwrap(),b"new user data");
}
#[test]
fn legacy_failed_and_special_metadata_are_not_clearance(){
    let(_t,mut store,_r,root,_recycle)=fixture();
    let old=RegisteredUninstallApp{registration_id:"hklm/64/fixture".into(),app_name:"Fixture".into(),version:"1".into(),
        publisher:None,location:None,msi_product_code:None,sources:vec!["hklm/64/fixture".into()]};
    store.prepare_registered_uninstaller_launch("legacy","D:\\fixture\\uninstall.exe",64,&"a".repeat(64),8,old).unwrap();
    store.record_uninstaller_started("legacy",13,9).unwrap();
    store.record_uninstaller_exit("legacy",10,Some(0),true).unwrap();
    assert!(store.uninstall_baseline_history("legacy").is_err());
    let mismatch=RegisteredUninstallApp{registration_id:"hklm/64/fixture".into(),app_name:"Fixture".into(),version:"2".into(),
        publisher:Some("Vendor".into()),location:Some(root.display().to_string()),msi_product_code:None,sources:vec!["hklm/64/fixture".into()]};
    store.prepare_registered_uninstaller_launch("mismatch","D:\\fixture\\uninstall.exe",64,&"a".repeat(64),8,mismatch).unwrap();
    store.record_uninstaller_started("mismatch",13,9).unwrap();
    store.record_uninstaller_exit("mismatch",10,Some(0),true).unwrap();
    assert!(store.uninstall_baseline_history("mismatch").unwrap().is_empty());
    fs::write(root.join("unchanged:residual-test-stream"),b"protect ADS").unwrap(); // isolated NTFS fixture
    let evidence=observe_residual(&store,"uninstall","initial",11,|_|Ok(())).unwrap();
    assert!(evidence.summary().candidates.is_empty());
    assert_eq!(fs::read(root.join("unchanged:residual-test-stream")).unwrap(),b"protect ADS");
}
