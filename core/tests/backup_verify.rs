use appnest_core::backup_capture::capture_backup;
use appnest_core::backup_verify::verify_backup;
use std::fs;

#[test]
fn completed_backup_is_reverified_and_tampering_is_rejected(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");
    let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("a.txt"),b"alpha").unwrap();
    fs::write(source.join("b.txt"),b"beta").unwrap();
    let expected=capture_backup(&source,&vault,"verified",100,20,1024).unwrap();
    assert_eq!(verify_backup(&vault,"verified",20,1024).unwrap(),expected);
    let target=vault.join("verified");
    assert!(verify_backup(&vault,"verified",1,1024).is_err());
    let file=target.join("files/a.txt");
    fs::write(&file,b"omega").unwrap();  // same-size tampering in isolated fixture
    assert!(verify_backup(&vault,"verified",20,1024).is_err());
    fs::write(&file,b"alpha").unwrap();
    fs::write(target.join("files/extra.txt"),b"extra").unwrap();
    assert!(verify_backup(&vault,"verified",20,1024).is_err());
    fs::remove_file(target.join("files/extra.txt")).unwrap(); // only created fixture
    assert_eq!(verify_backup(&vault,"verified",20,1024).unwrap(),expected);
    fs::write(target.join("complete"),"0".repeat(64)).unwrap();
    assert!(verify_backup(&vault,"verified",20,1024).is_err());
}

#[test]
fn incomplete_capture_and_forged_manifest_are_not_restorable(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");
    let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("fixture"),b"x").unwrap();
    let m=capture_backup(&source,&vault,"capture2",100,20,1024).unwrap();
    let target=vault.join("capture2");
    fs::remove_file(target.join("complete")).unwrap();
    assert!(verify_backup(&vault,"capture2",20,1024).is_err());
    fs::write(target.join("complete"),"bad").unwrap();
    let mut manifest=m;manifest.capture_id="different".into();
    use sha2::{Digest,Sha256};
    let forged=serde_json::to_vec(&manifest).unwrap();
    fs::write(target.join("manifest.json"),&forged).unwrap();
    let digest:String=Sha256::digest(&forged).iter().map(|b|format!("{b:02x}")).collect();
    fs::write(target.join("complete"),digest).unwrap();
    assert!(verify_backup(&vault,"capture2",20,1024).is_err());
}
