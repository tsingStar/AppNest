use appnest_core::{storage::Store,installer::LaunchOutcome};
#[test]
fn standalone_uninstaller_audit_is_durable_and_separate_from_installation(){
    let temp=tempfile::tempdir().unwrap();
    let path=temp.path().join("audit.sqlite");
    let mut s=Store::open_path(&path).unwrap();
    let sha="a".repeat(64);
    let first=s.prepare_uninstaller_launch("uninstall-fixture","D:\\fixture\\uninstall.exe",128,&sha,10).unwrap();
    assert!(matches!(first.outcome,LaunchOutcome::Prepared));
    assert!(s.installer_launch("uninstall-fixture").unwrap().is_none());
    assert!(s.prepare_uninstaller_launch("uninstall-fixture","D:\\fixture\\other.exe",128,&sha,11).is_err());
    assert!(s.record_uninstaller_exit("uninstall-fixture",11,Some(0),true).is_err());
    s.record_uninstaller_started("uninstall-fixture",123,11).unwrap();
    assert!(s.record_uninstaller_launch_failure("uninstall-fixture",12,"not a launch failure").is_err());
    drop(s);
    let mut s=Store::open_path(&path).unwrap();
    assert!(matches!(s.uninstaller_launch("uninstall-fixture").unwrap().unwrap().outcome,LaunchOutcome::Running{pid:123,..}));
    assert!(s.record_uninstaller_exit("uninstall-fixture",12,Some(7),true).is_err());
    let exit=s.record_uninstaller_exit("uninstall-fixture",12,Some(7),false).unwrap();
    assert!(matches!(exit.outcome,LaunchOutcome::Exited{exit_code:Some(7),succeeded:false,..}));
    assert!(s.record_uninstaller_started("uninstall-fixture",123,13).is_err());
    s.prepare_uninstaller_launch("uninstall-failed","D:\\fixture\\uninstall.exe",128,&sha,14).unwrap();
    assert!(matches!(s.record_uninstaller_launch_failure("uninstall-failed",15,"fixture error").unwrap().outcome,LaunchOutcome::LaunchFailed{..}));
    assert!(s.uninstaller_launch("missing").unwrap().is_none());
    assert_eq!(s.latest_uninstaller_launch().unwrap().unwrap().operation_id,"uninstall-failed");
    assert_eq!(s.recent_uninstaller_launches(2).unwrap().len(),2);
    assert_eq!(s.recent_uninstaller_launches(1).unwrap()[0].operation_id,"uninstall-failed");
    assert!(s.recent_installer_launches(10).unwrap().is_empty());
    assert!(s.recent_uninstaller_launches(0).is_err());
}

#[test]
fn registered_uninstaller_audit_persists_exact_application_through_exit(){
    use appnest_core::installer::RegisteredUninstallApp;
    let dir=tempfile::tempdir().unwrap();let db=dir.path().join("uninstall.sqlite");
    let app=RegisteredUninstallApp{registration_id:"hklm/32/fixture".into(),app_name:"Fixture".into(),version:"1".into(),publisher:Some("Vendor".into()),location:Some("D:\\fixture".into()),msi_product_code:None,sources:vec!["hklm/32/fixture".into(),"hklm/64/fixture".into()]};
    let mut s=Store::open_path(&db).unwrap();
    let mut bad=app.clone();bad.sources.reverse();
    assert!(s.prepare_registered_uninstaller_launch("bad","D:\\fixture\\uninstall.exe",64,&"a".repeat(64),1,bad).is_err());
    let a=s.prepare_registered_uninstaller_launch("registered","D:\\fixture\\uninstall.exe",64,&"a".repeat(64),1,app.clone()).unwrap();
    assert_eq!(a.registered_app,Some(app.clone()));
    s.record_uninstaller_started("registered",12,2).unwrap();
    drop(s);
    let mut s=Store::open_path(db).unwrap();
    let ended=s.record_uninstaller_exit("registered",3,Some(0),true).unwrap();
    assert_eq!(ended.registered_app,Some(app));
    assert!(s.installer_launch("registered").unwrap().is_none());
}
