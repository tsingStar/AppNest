use appnest_core::{backup_capture::capture_backup,backup_restore::restore_to_new,backup_verify::verify_backup};
use std::fs;

#[test]
fn verified_restore_writes_new_folder_and_never_overwrites(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");
    let vault=temp.path().join("vault");
    let destination=temp.path().join("restores");
    for folder in [&source,&vault,&destination]{fs::create_dir(folder).unwrap();}
    fs::create_dir(source.join("sub")).unwrap();
    fs::write(source.join("sub/a.bin"),b"initial fixture").unwrap();
    fs::write(source.join("b.txt"),[]).unwrap();
    let m=capture_backup(&source,&vault,"snapshot",100,20,1024).unwrap();
    fs::write(source.join("sub/a.bin"),b"updated fixture").unwrap();
    let restored=restore_to_new(&vault,"snapshot",&destination,"restore1",20,1024).unwrap();
    assert_eq!(fs::canonicalize(destination.join("restore1/files")).unwrap(),restored);
    assert_eq!(fs::read(restored.join("sub/a.bin")).unwrap(),b"initial fixture");
    assert_eq!(fs::read(restored.join("b.txt")).unwrap(),b"");
    assert_eq!(fs::read(source.join("sub/a.bin")).unwrap(),b"updated fixture");
    assert!(destination.join("restore1/restore_receipt.json").is_file());
    assert!(restore_to_new(&vault,"snapshot",&destination,"restore1",20,1024).is_err());
    assert_eq!(verify_backup(&vault,"snapshot",20,1024).unwrap(),m);
    assert_eq!(fs::read(restored.join("sub/a.bin")).unwrap(),b"initial fixture");
}

#[test]
fn damaged_backup_or_overlapping_destination_is_rejected_before_creation(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");
    let vault=temp.path().join("vault");
    let destination=temp.path().join("restores");
    for folder in [&source,&vault,&destination]{fs::create_dir(folder).unwrap();}
    fs::write(source.join("a.txt"),b"xx").unwrap();
    capture_backup(&source,&vault,"snapshot",100,20,1024).unwrap();
    assert!(restore_to_new(&vault,"snapshot",&vault,"overlap",20,1024).is_err());
    assert!(!vault.join("overlap").exists());
    assert!(restore_to_new(&vault,"snapshot",&destination,"../escape",20,1024).is_err());
    fs::write(vault.join("snapshot/files/a.txt"),b"yy").unwrap();
    assert!(restore_to_new(&vault,"snapshot",&destination,"tampered",20,1024).is_err());
    assert!(!destination.join("tampered").exists());
}
