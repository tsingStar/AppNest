use appnest_core::audit_index::inspect_audit_folder;
use std::fs;
#[test]
fn only_known_receipt_names_are_indexed_and_nonfiles_protected(){
    let tmp=tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("prepared.json"),b"fixture").unwrap();
    fs::write(tmp.path().join("unrelated.secret"),b"don't inspect").unwrap();
    fs::create_dir(tmp.path().join("manifest.json")).unwrap();
    let root=inspect_audit_folder(tmp.path()).unwrap();
    assert_eq!(root.receipts.len(),2);
    assert!(root.receipts.iter().any(|r|r.name=="prepared.json"&&r.bytes==Some(7)&&!r.protected));
    assert!(root.receipts.iter().any(|r|r.name=="manifest.json"&&r.bytes.is_none()&&r.protected));
    assert_eq!(fs::read(tmp.path().join("unrelated.secret")).unwrap(),b"don't inspect");
}