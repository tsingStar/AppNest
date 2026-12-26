use appnest_core::backup_capture::capture_backup;
use appnest_core::backup_manifest::MAX_BACKUP_BYTES;
use sha2::{Digest, Sha256};
use std::fs;

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect()
}

#[test]
fn verified_file_backup_into_new_capture_only() {
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");
    let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&vault).unwrap();
    fs::create_dir(source.join("nested")).unwrap();
    let bytes=b"isolated fixture\0content";
    fs::write(source.join("nested").join("payload.bin"),bytes).unwrap();
    fs::write(source.join("empty.txt"),[]).unwrap();
    let m=capture_backup(&source,&vault,"capture1",100,20,4096).unwrap();
    assert_eq!(m.entries.len(),2);
    let e=m.entries.iter().find(|e|e.relative=="nested/payload.bin").unwrap();
    assert_eq!(e.bytes,bytes.len() as u64);
    assert_eq!(e.sha256,sha(bytes));
    let target=vault.join("capture1");
    assert_eq!(fs::read(target.join("files/nested/payload.bin")).unwrap(),bytes);
    assert_eq!(fs::read(source.join("nested/payload.bin")).unwrap(),bytes);
    assert!(target.join("manifest.json").is_file());
    assert_eq!(fs::read_to_string(target.join("complete")).unwrap(),sha(&fs::read(target.join("manifest.json")).unwrap()));
    assert!(capture_backup(&source,&vault,"capture1",101,20,4096).is_err());
    assert_eq!(fs::read(target.join("files/nested/payload.bin")).unwrap(),bytes);
}

#[test]
fn preflight_refuses_wrong_roots_and_caps_without_creating_capture() {
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");
    let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&vault).unwrap();
    fs::write(source.join("file.txt"),b"fixture").unwrap();
    assert!(capture_backup(&source,&vault,"tiny",100,20,1).is_err());
    assert!(!vault.join("tiny").exists());
    assert!(capture_backup(&source,&vault,"bad-limit",100,0,MAX_BACKUP_BYTES).is_err());
    assert!(!vault.join("bad-limit").exists());
    assert!(capture_backup(&source,&vault,"../escape",100,20,4096).is_err());
    let nested=source.join("nested-vault");
    fs::create_dir(&nested).unwrap();
    assert!(capture_backup(&source,&nested,"overlap",100,20,4096).is_err());
    assert!(!nested.join("overlap").exists());
    assert!(capture_backup(&source,&source,"same",100,20,4096).is_err());
    assert!(!source.join("same").exists());
}
