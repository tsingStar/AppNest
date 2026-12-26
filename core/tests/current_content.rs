use appnest_core::current_content::observe_current_content;
use sha2::{Digest,Sha256};
use std::fs;

#[test]
fn current_manifest_hashes_only_explicit_fixture_without_writing(){
    let temp=tempfile::tempdir().unwrap();
    let root=temp.path().join("current");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/file.txt"),b"hello").unwrap();
    let observed=observe_current_content(&root,"current1",100,10,100).unwrap();
    let entry=&observed.entries[0];
    let expected:String=Sha256::digest(b"hello").iter().map(|b|format!("{b:02x}")).collect();
    assert_eq!(entry.relative,"nested/file.txt");
    assert_eq!(entry.sha256,expected);assert_eq!(entry.bytes,5);
    assert_eq!(fs::read(root.join("nested/file.txt")).unwrap(),b"hello");
    assert_eq!(fs::read_dir(&root).unwrap().count(),1);
    assert!(observe_current_content(&root,"current2",100,10,1).is_err());
    assert!(observe_current_content(&root,"current3",100,1,100).is_err());
    assert!(observe_current_content(&root,"../escape",100,10,100).is_err());
}
