#![cfg(windows)]
use appnest_core::{inventory::{App,Report},storage::{Store,RuntimeWatchStatus}};
use std::fs;
fn report()->Report{
    Report{apps:vec![
        App{name:"Fixture".into(),publisher:"Vendor".into(),version:"1".into(),location:"".into(),sources:vec!["HKCU/64/fixture".into()],kib:None},
        App{name:"Other".into(),publisher:"Vendor".into(),version:"1".into(),location:"".into(),sources:vec!["HKCU/64/other".into()],kib:None}
    ],warnings:vec![]}
}
#[test]
fn runtime_watch_persists_session_specific_differences_and_stops(){
    let t=tempfile::tempdir().unwrap();let root=t.path().join("root");fs::create_dir(&root).unwrap();
    fs::write(root.join("initial"),b"initial config").unwrap();
    let r=report();let db=t.path().join("app.sqlite");let mut s=Store::open_path(&db).unwrap();
    s.attach_managed_root(&r,"hkcu/64/fixture","root",&root,1).unwrap();
    let first=s.begin_runtime_watch(&r,"hkcu/64/fixture","root",&root,"watch-1",10,60).unwrap();
    assert_eq!(first.scans,1);assert_eq!(first.files,1);assert_eq!(first.deadline_unix,70);
    fs::write(root.join("initial"),b"changed").unwrap();fs::write(root.join("runtime"),b"runtime file").unwrap();
    let next=s.tick_runtime_watch(&r,"watch-1",20).unwrap();
    assert_eq!(next.scans,2);assert_eq!(next.baseline.created,1);assert_eq!(next.baseline.changed,1);
    fs::remove_file(root.join("runtime")).unwrap(); // explicitly synthetic
    let last=s.tick_runtime_watch(&r,"watch-1",30).unwrap();
    assert_eq!(last.baseline.created,0);assert_eq!(last.baseline.changed,1);assert_eq!(last.previous.missing,1);
    assert!(s.forget_runtime_watch("watch-1").is_err());
    let ended=s.finish_runtime_watch("watch-1",31,RuntimeWatchStatus::Stopped,None).unwrap();
    assert_eq!(ended.status,RuntimeWatchStatus::Stopped);assert_eq!(ended.finished_unix,Some(31));
    assert!(s.tick_runtime_watch(&r,"watch-1",32).is_err());
    drop(s);let mut s=Store::open_path(db).unwrap();
    assert_eq!(s.runtime_watch_history().unwrap(),vec![ended]);assert!(s.forget_runtime_watch("watch-1").unwrap());assert!(s.runtime_watch_history().unwrap().is_empty());assert_eq!(fs::read(root.join("initial")).unwrap(),b"changed");
}
#[test]
fn runtime_watch_rejects_identity_changes_shared_roots_recreation_and_deadline(){
    let t=tempfile::tempdir().unwrap();let root=t.path().join("root");fs::create_dir(&root).unwrap();
    fs::write(root.join("initial"),b"initial").unwrap();
    let r=report();let mut s=Store::open_path(t.path().join("app.sqlite")).unwrap();
    s.attach_managed_root(&r,"hkcu/64/fixture","root",&root,1).unwrap();
    assert!(s.begin_runtime_watch(&r,"hkcu/64/other","root",&root,"wrong",2,10).is_err());
    assert!(s.begin_runtime_watch(&r,"hkcu/64/fixture","root",&root,"long",2,901).is_err());
    s.begin_runtime_watch(&r,"hkcu/64/fixture","root",&root,"watch",2,10).unwrap();
    let mut changed=report();changed.apps[0].version="2".into();
    assert!(s.tick_runtime_watch(&changed,"watch",3).is_err());
    assert!(s.tick_runtime_watch(&r,"watch",13).is_err());
    fs::rename(&root,t.path().join("retained-root")).unwrap();fs::create_dir(&root).unwrap();
    fs::write(root.join("initial"),b"new data").unwrap();
    assert!(s.tick_runtime_watch(&r,"watch",4).is_err());
    s.finish_runtime_watch("watch",4,RuntimeWatchStatus::Failed,Some("fixture root replaced".into())).unwrap();
    assert_eq!(fs::read(root.join("initial")).unwrap(),b"new data");
    assert_eq!(fs::read(t.path().join("retained-root/initial")).unwrap(),b"initial");
    s.attach_managed_root(&r,"hkcu/64/other","shared",&root,5).unwrap();
    assert!(s.begin_runtime_watch(&r,"hkcu/64/fixture","root",&root,"shared-watch",6,10).is_err());
}

#[test]
fn actual_periodic_worker_observes_fixture_then_stops_without_touching_files(){
    use appnest_core::storage::run_runtime_watch_samples;
    use std::{sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
    let unix=||SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    let t=tempfile::tempdir().unwrap();let root=t.path().join("runtime");fs::create_dir(&root).unwrap();
    fs::write(root.join("original"),b"initial").unwrap();
    let db=t.path().join("app.sqlite");let mut s=Store::open_path(&db).unwrap();let r=report();
    let now=unix();s.attach_managed_root(&r,"hkcu/64/fixture","root",&root,now).unwrap();
    let first=s.begin_runtime_watch(&r,"hkcu/64/fixture","root",&root,"worker",now,10).unwrap();
    let signal=Arc::new(AtomicBool::new(false));let thread_signal=signal.clone();let thread_db=db.clone();
    let thread=std::thread::spawn(move||run_runtime_watch_samples(&thread_db,"worker",first.deadline_unix,Duration::from_secs(1),&thread_signal,||Ok(report())));
    fs::write(root.join("during-run"),b"runtime content").unwrap();
    let deadline=Instant::now()+Duration::from_secs(5);
    let observed=loop{
        let row=s.runtime_watch_history().unwrap().remove(0);
        if row.scans>=2{break Some(row);}
        if Instant::now()>=deadline{break None;}
        std::thread::sleep(Duration::from_millis(100));
    };
    signal.store(true,Ordering::Release);
    let status=thread.join().unwrap().unwrap();let end=s.finish_runtime_watch("worker",unix(),status,None).unwrap();
    assert_eq!(end.status,RuntimeWatchStatus::Stopped);
    assert_eq!(observed.unwrap().baseline.created,1);
    assert_eq!(fs::read(root.join("during-run")).unwrap(),b"runtime content");
}
