pub mod quarantine;
pub mod selected_content;
pub mod conflict_commit;
pub mod conflict_prepare;
mod restore_move;
pub mod restore_missing;
pub mod restore_preview;
#[cfg(windows)]
pub mod reset_apply;
pub mod restore_plan;
pub mod current_content;
pub mod backup_restore;
mod backup_capacity;
pub mod backup_verify;
pub mod backup_capture;
mod backup_io;
pub mod backup_manifest;
pub mod installation;
pub mod installer;
pub mod msi_product;
pub mod installation_flow;
pub mod inventory;
pub mod monitor;
pub mod registration_observation;
pub mod storage;
#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub mod registered_uninstaller;
#[cfg(windows)]
pub mod process_probe;
#[cfg(windows)]
pub mod service_clues;
#[cfg(windows)]
pub mod task_clues;
#[cfg(windows)]
pub mod residual_cleanup;

use serde::{Deserialize, Serialize};
#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
pub enum Ownership {
    Exclusive,
    Shared,
    UserData,
    Unknown,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
pub enum Kind {
    File,
    Config,
    Cache,
    Registry,
    Service,
    Task,
    Runtime,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct Resource {
    pub kind: Kind,
    pub original: String,
    pub actual: Option<String>,
    pub ownership: Ownership,
    pub bytes: Option<u64>,
}
pub mod snapshot {
    use super::*;
    #[derive(Debug, Serialize, Deserialize, PartialEq)]
    pub struct Manifest {
        pub app_id: String,
        pub captured_unix: i64,
        pub resources: Vec<Resource>,
    }
    #[derive(Debug, Serialize)]
    pub struct Preview {
        pub candidates: usize,
        pub protected: usize,
        pub known_bytes: u128,
        pub unknown_sizes: usize,
    }
    pub fn preview(items: &[Resource]) -> Preview {
        let candidates = items
            .iter()
            .filter(|r| r.ownership == Ownership::Exclusive)
            .count();
        Preview {
            candidates,
            protected: items.len() - candidates,
            known_bytes: items.iter().filter_map(|r| r.bytes.map(u128::from)).sum(),
            unknown_sizes: items.iter().filter(|r| r.bytes.is_none()).count(),
        }
    }
}
pub mod migration {
    #[derive(Debug)]
    pub struct Proposal {
        pub original: String,
        pub destination: String,
    }
    pub const REQUIREMENTS: &[&str] = &[
        "本地 NTFS 卷",
        "检查进程占用与重解析点",
        "校验副本与迁回方案",
    ];
}
pub mod uninstaller {
    use super::*;
    pub fn review_candidates(items: &[Resource]) -> impl Iterator<Item = &Resource> {
        items
            .iter()
            .filter(|item| item.ownership == Ownership::Exclusive)
    }
}

#[cfg(windows)]
mod junction;
#[cfg(windows)]
mod junction_move;
#[cfg(all(test,windows))]
mod junction_tests;
#[cfg(windows)]
mod migration_metadata;
#[cfg(windows)]
pub mod migration_tree;
#[cfg(windows)]
mod migration_security;
#[cfg(windows)]
pub mod migration_prepare;
#[cfg(windows)]
pub mod migration_commit;
#[cfg(windows)]
pub mod migration_return;
#[cfg(windows)]
pub mod managed_resources;
#[cfg(windows)]
mod migration_release_io;
#[cfg(windows)]
pub mod migration_release;
#[cfg(windows)]
pub mod managed_path;
#[cfg(windows)]
pub mod managed_candidates;
/// Offline diagnostic for the linked Windows executable. No filesystem reads,
/// real registry, network, program launch, or writes; SQLite is memory-only.
#[cfg(windows)]
pub fn offline_self_check()->Result<(),String>{
    let store=storage::Store::open(rusqlite::Connection::open_in_memory().map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    if !store.managed_root_summaries().map_err(|e|e.to_string())?.is_empty(){
        return Err("fresh in-memory database unexpectedly contains associations".into());
    }
    let manifest=backup_manifest::BackupManifest::new("self-check".into(),1,"synthetic".into(),Vec::new(),1,1024)?;
    if manifest.validate(1,1024)?!=0{return Err("empty backup manifest validation failed".into());}
    Ok(())
}
#[cfg(all(test,windows))]
#[test]
fn offline_diagnostic_works(){offline_self_check().unwrap();}
pub mod audit_index;

#[cfg(windows)]
pub mod data_root;