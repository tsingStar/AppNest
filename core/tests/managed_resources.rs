#![cfg(windows)]
use appnest_core::{inventory::{App,Report},storage::Store};
use std::fs;

fn report()->Report{
    Report{apps:vec![
        App{name:"App A".into(),publisher:"Fixture".into(),version:"1".into(),location:"".into(),kib:None,sources:vec!["HKLM/64/app-a".into()]},
        App{name:"App B".into(),publisher:"Fixture".into(),version:"1".into(),location:"".into(),kib:None,sources:vec!["HKCU/32/app-b".into()]},
    ],warnings:Vec::new()}
}
#[test]
fn managed_root_observation_is_durable_and_keeps_unknown_shared_data(){
    let temp=tempfile::tempdir().unwrap();
    let root=temp.path().join("root");let nested=root.join("nested");let other=temp.path().join("root-other");
    fs::create_dir(&root).unwrap();fs::create_dir(&nested).unwrap();fs::create_dir(&other).unwrap();
    fs::write(root.join("existing"),b"initial").unwrap();
    let db=temp.path().join("managed.sqlite");
    let mut s=Store::open_path(&db).unwrap();
    let report=report();let a=report.apps[0].registration_id().unwrap();let b=report.apps[1].registration_id().unwrap();
    assert!(s.attach_managed_root(&report,&a,"a-root",&root,10).is_ok());
    assert!(s.attach_managed_root(&report,&a,"a-nested",&nested,11).is_err());
    assert!(s.attach_managed_root(&report,&b,"b-root",&nested,11).unwrap().shared);
    assert!(!s.attach_managed_root(&report,&a,"a-other",&other,11).unwrap().shared);
    assert!(s.managed_root("a-root").unwrap().shared);
    let baseline=s.capture_managed_root("a-root",&root,12,20).unwrap();
    assert_eq!(baseline.files,1);assert_eq!(baseline.baseline.created,0);
    fs::write(root.join("existing"),b"changed data").unwrap();
    fs::write(root.join("runtime"),b"new").unwrap();
    let second=s.capture_managed_root("a-root",&root,13,20).unwrap();
    assert_eq!(second.baseline.created,1);assert_eq!(second.baseline.changed,1);
    assert_eq!(second.previous.created,1);
    assert_eq!(second.scans,2);
    assert!(s.capture_managed_root("a-root",&other,14,20).is_err());
    assert!(s.capture_managed_root("a-root",&root,11,20).is_err());
    fs::remove_file(root.join("runtime")).unwrap(); // synthetic only
    let third=s.capture_managed_root("a-root",&root,15,20).unwrap();
    assert_eq!(third.baseline.created,0);assert_eq!(third.baseline.changed,1);assert_eq!(third.previous.missing,1);
    drop(s);
    let s=Store::open_path(&db).unwrap();let rows=s.managed_root_summaries().unwrap();
    let row=rows.iter().find(|r|r.root.id=="a-root").unwrap();
    assert_eq!(row.scans,3);assert_eq!(row.last_unix,Some(15));assert!(row.root.shared);
    assert_eq!(fs::read(root.join("existing")).unwrap(),b"changed data");
}