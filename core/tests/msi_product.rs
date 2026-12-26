use appnest_core::{inventory::App,msi_product::{canonical_product_code,validate_msi_registration,validate_msi_identity,MsiProductInfo,fixed_msi_args},installer::RegisteredUninstallApp,storage::Store};
const CODE:&str="{A1234567-1234-ABCD-1111-123456789ABC}";
const OTHER:&str="{B1234567-1234-ABCD-1111-123456789ABC}";
#[test]
fn strict_product_code_and_fixed_non_silent_removal_args(){
    assert_eq!(canonical_product_code(&CODE.to_lowercase()).unwrap(),CODE);
    assert_eq!(validate_msi_registration(CODE,&format!("MsiExec.exe /I{CODE}")).unwrap(),CODE);
    assert_eq!(validate_msi_registration(CODE,&format!("msiexec /x {}",CODE.to_lowercase())).unwrap(),CODE);
    for cmd in [
        format!("msiexec /x {OTHER}"),format!("msiexec /x {CODE} /quiet"),format!("msiexec /x {CODE} REBOOT=Force"),
        format!("C:\\other\\msiexec.exe /x {CODE}"),format!("msiexec /i {CODE} TRANSFORMS=other.mst"),
        "msiexec /x package.msi".into(),"msiexec /x {not-a-guid}".into(),
    ]{assert!(validate_msi_registration(CODE,&cmd).is_err(),"accepted {cmd}");}
    for invalid in ["123","{Z1234567-1234-ABCD-1111-123456789ABC}","{A1234567-1234-ABCD-1111-123456789ABC} /quiet", "A1234567-1234-ABCD-1111-123456789ABC"]{
        assert!(canonical_product_code(invalid).is_err());
        assert!(fixed_msi_args(invalid).is_err());
    }
    let args=fixed_msi_args(CODE).unwrap();
    assert_eq!(args,["/x".to_string(),CODE.to_string(),"/norestart".to_string()]);
}
#[test]
fn msi_installed_identity_and_user_machine_context_must_match(){
    let mut app=App{name:"MSI Fixture".into(),publisher:"Vendor".into(),version:"1.0.0".into(),location:"D:\\Fixture".into(),
        kib:None,sources:vec![format!("HKLM/64/{CODE}")]};
    let mut info=MsiProductInfo{name:app.name.clone(),publisher:app.publisher.clone(),version:app.version.clone(),location:"d:\\fixture\\".into(),assignment:"1".into()};
    let cmd=format!("MsiExec.exe /I{CODE}");
    assert_eq!(validate_msi_identity(&app,&[cmd.clone()],&info).unwrap(),CODE);
    info.assignment="0".into();assert!(validate_msi_identity(&app,&[cmd.clone()],&info).is_err());
    app.sources=vec![format!("HKCU/64/{CODE}")];assert!(validate_msi_identity(&app,&[cmd.clone()],&info).is_ok());
    info.version="2.0.0".into();assert!(validate_msi_identity(&app,&[cmd.clone()],&info).is_err());
    info.version=app.version.clone();info.publisher="Different Vendor".into();assert!(validate_msi_identity(&app,&[cmd.clone()],&info).is_err());
    info.publisher=app.publisher.clone();info.location="D:\\Other".into();assert!(validate_msi_identity(&app,&[cmd],&info).is_err());
}
#[test]
fn msi_audit_retains_product_code_but_rejects_mismatched_guid(){
    let tmp=tempfile::tempdir().unwrap();let mut s=Store::open_path(tmp.path().join("audit.sqlite")).unwrap();
    let id=format!("hklm/64/{}",CODE.to_lowercase());
    let app=RegisteredUninstallApp{registration_id:id.clone(),app_name:"MSI Fixture".into(),version:"1".into(),publisher:Some("Vendor".into()),location:Some("".into()),msi_product_code:Some(CODE.into()),sources:vec![id]};
    let mut bad=app.clone();bad.msi_product_code=Some(OTHER.into());
    assert!(s.prepare_registered_uninstaller_launch("bad","C:\\Windows\\System32\\msiexec.exe",64,&"a".repeat(64),1,bad).is_err());
    s.prepare_registered_uninstaller_launch("msi","C:\\Windows\\System32\\msiexec.exe",64,&"a".repeat(64),1,app.clone()).unwrap();
    s.record_uninstaller_started("msi",12,2).unwrap();
    let exit=s.record_uninstaller_exit("msi",3,Some(3010),false).unwrap();
    assert_eq!(exit.registered_app,Some(app));
    #[cfg(windows)]
    assert!(s.historical_uninstall_app("msi").is_err()); // reboot pending is not verified successful exit
}
