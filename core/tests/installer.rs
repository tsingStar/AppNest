use appnest_core::installer::InstallerCandidate;
use std::{fs,path::Path};
fn fake_pe()->[u8;128]{let mut data=[0u8;128];data[..2].copy_from_slice(b"MZ");data[60..64].copy_from_slice(&64u32.to_le_bytes());data[64..68].copy_from_slice(b"PE\0\0");data}
#[test]
fn candidate_detects_changed_fingerprint(){
    let temp=tempfile::tempdir().unwrap();let root=fs::canonicalize(temp.path()).unwrap();let p=root.join("fixture.exe");
    let mut data=fake_pe();fs::write(&p,data).unwrap();
    let candidate=InstallerCandidate::from_explicit_file(&p).unwrap();assert_eq!(candidate.path(),fs::canonicalize(&p).unwrap());assert_eq!(candidate.bytes(),128);assert_eq!(candidate.sha256_hex().len(),64);assert!(candidate.sha256_hex().chars().all(|c|c.is_ascii_hexdigit()));candidate.verify_unchanged().unwrap();
    data[100]=5;fs::write(&p,data).unwrap();assert!(candidate.verify_unchanged().is_err());let changed=InstallerCandidate::from_explicit_file(&p).unwrap();assert_ne!(candidate.sha256_hex(),changed.sha256_hex());
}
#[test]
fn rejects_non_exe_and_invalid_header(){
    let temp=tempfile::tempdir().unwrap();let root=fs::canonicalize(temp.path()).unwrap();let txt=root.join("fake.txt");fs::write(&txt,fake_pe()).unwrap();assert!(InstallerCandidate::from_explicit_file(&txt).is_err());
    let bad=root.join("bad.exe");fs::write(&bad,b"short").unwrap();assert!(InstallerCandidate::from_explicit_file(&bad).is_err());let mut wrong=fake_pe();wrong[64]=0;fs::write(&bad,wrong).unwrap();assert!(InstallerCandidate::from_explicit_file(&bad).is_err());
    assert!(InstallerCandidate::from_explicit_file(Path::new("relative.exe")).is_err());let dir=root.join("directory.exe");fs::create_dir(&dir).unwrap();assert!(InstallerCandidate::from_explicit_file(&dir).is_err());
}
#[cfg(windows)]
#[test]
fn runner_tracks_harmless_fixture_exit() {
    use appnest_core::installer::launch_installer;
    use std::{process::Command,time::{Duration,Instant}};
    let temp=tempfile::tempdir().unwrap();
    let root=fs::canonicalize(temp.path()).unwrap();
    let source=root.join("fixture.rs");
    let exe=root.join("fixture.exe");
    fs::write(&source,"fn main() { std::process::exit(7); }").unwrap();
    let compiler=Command::new("rustc").arg("--crate-name").arg("appnest_installer_fixture").arg("--edition=2021").arg("-C").arg("debuginfo=0").arg(&source).arg("-o").arg(&exe).output().unwrap();
    assert!(compiler.status.success(),"fixture compilation: {}",String::from_utf8_lossy(&compiler.stderr));
    let candidate=InstallerCandidate::from_explicit_file(&exe).unwrap();
    let mut process=launch_installer(&candidate).unwrap();
    assert!(process.pid()>0);
    let deadline=Instant::now()+Duration::from_secs(10);
    loop {
        let status=process.poll().unwrap();
        if !status.running { assert_eq!(status.exit_code,Some(7));assert_eq!(status.succeeded,Some(false));break; }
        assert!(Instant::now()<deadline,"fixture did not exit");
        std::thread::sleep(Duration::from_millis(20));
    }
}