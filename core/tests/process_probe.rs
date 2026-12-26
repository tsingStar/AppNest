#![cfg(windows)]
use appnest_core::process_probe::{image_in_scope,probe_application,guard_known_running};
use std::{fs,os::windows::process::CommandExt,process::{Child,Command},time::{Instant,Duration}};
#[test]
fn process_scope_comparison_uses_components_and_normalizes_local_paths(){
    assert!(image_in_scope(r"D:\Apps\Fixture",r"d:\apps\fixture\bin\worker.exe"));
    assert!(image_in_scope(r"\\?\D:\Apps\Fixture",r"D:\Apps\Fixture\worker.exe"));
    assert!(!image_in_scope(r"D:\Apps\Fixture",r"D:\Apps\FixtureOther\worker.exe"));
    assert!(!image_in_scope(r"D:\Apps\Fixture",r"D:\Apps\Fixture\..\other.exe"));
    assert!(!image_in_scope(r"D:\",r"D:\Apps\Fixture\worker.exe"));
    assert!(!image_in_scope(r"\\server\share",r"\\server\share\worker.exe"));
    assert!(!probe_application("").unwrap().supported);
}
struct OwnFixture(Child);
impl Drop for OwnFixture{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
#[test]
fn detects_only_harmless_running_fixture_and_blocks_known_running(){
    let t=tempfile::tempdir().unwrap();let root=fs::canonicalize(t.path()).unwrap();
    let source=root.join("fixture.rs");let exe=root.join("fixture.exe");
    fs::write(&source,"fn main(){std::thread::sleep(std::time::Duration::from_secs(8));}").unwrap();
    let compiler=Command::new("rustc").arg("--crate-name").arg("appnest_process_fixture").arg("--edition=2021").arg("-C").arg("debuginfo=0").arg(&source).arg("-o").arg(&exe).output().unwrap();
    assert!(compiler.status.success(),"fixture build: {}",String::from_utf8_lossy(&compiler.stderr));
    let child=OwnFixture(Command::new(&exe).creation_flags(0x08000000).spawn().unwrap());
    let pid=child.0.id();let text=root.to_str().unwrap();
    let deadline=Instant::now()+Duration::from_secs(4);
    loop{
        let status=probe_application(text).unwrap();
        if status.matches.iter().any(|m|m.pid==pid){
            assert!(status.matches.iter().all(|m|image_in_scope(text,&m.image)));assert!(guard_known_running(text).is_err());break;
        }
        assert!(Instant::now()<deadline,"synthetic process not visible; scanned {}, unavailable {}",status.scanned,status.unavailable);
        std::thread::sleep(Duration::from_millis(100));
    }
    // Drop terminates and waits for only our explicitly spawned synthetic child.
}
