//! Harmless install/uninstall audit fixture. This is not a real installer.
//! Refuses to write unless run inside a directory bearing the exact synthetic
//! acceptance marker. Creates a fresh marker file and never removes anything.
use std::{fs,io::Write,path::Path};
fn main(){
    let result=(||->Result<(),Box<dyn std::error::Error>>{
        let exe=std::env::current_exe()?;
        let root=exe.parent().ok_or("missing fixture parent")?;
        let marker=root.join("AppNestAcceptance.marker");
        let meta=fs::symlink_metadata(&marker)?;
        if !meta.is_file()||meta.file_type().is_symlink()||fs::read(&marker)?!=b"AppNest synthetic acceptance fixture v1\n"{
            return Err("not an explicitly created AppNest fixture".into());
        }
        let (file,content):(&str,&[u8])=if cfg!(fixture_uninstaller){
            ("uninstall-complete.txt",b"synthetic uninstaller exited; no data removed\n")
        }else{
            ("runtime-generated.txt",b"synthetic application generated this file\n")
        };
        let name=root.join(Path::new(file));
        let mut out=fs::OpenOptions::new().write(true).create_new(true).open(name)?;
        out.write_all(content)?;out.sync_all()?;
        Ok(())
    })();
    if result.is_err(){std::process::exit(5);}
}