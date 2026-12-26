use crate::{
    installation::{InstallObservationSummary, InstallSession},
    installer::InstallerLaunchAudit,
    inventory::{RegistrationLookupError, Report},
    monitor::Observation,
    registration_observation::RegistryEvidence,
    snapshot::Manifest,
    Resource,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub struct Store(Connection);
impl Store {
    /// 由调用方提供数据库路径；不创建目录，也不接受报告中的路径。
    pub fn open_path(path: impl AsRef<Path>) -> Result<Self> {
        Self::open(Connection::open(path)?)
    }
    pub fn open(db: Connection) -> Result<Self> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS inventory(app TEXT PRIMARY KEY, resources TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS snapshots(id INTEGER PRIMARY KEY,app TEXT NOT NULL,captured INTEGER NOT NULL,resources TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS install_observations(operation_id TEXT PRIMARY KEY NOT NULL,status TEXT NOT NULL,record TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS install_launches(operation_id TEXT PRIMARY KEY NOT NULL,status TEXT NOT NULL,record TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS uninstall_launches(operation_id TEXT PRIMARY KEY NOT NULL,status TEXT NOT NULL,record TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS managed_roots(root_id TEXT PRIMARY KEY NOT NULL,registration_id TEXT NOT NULL,app_name TEXT NOT NULL,root_display TEXT NOT NULL,path_key TEXT NOT NULL,approved_unix INTEGER NOT NULL,UNIQUE(registration_id,path_key));
 CREATE TABLE IF NOT EXISTS managed_root_scans(root_id TEXT PRIMARY KEY NOT NULL,baseline TEXT NOT NULL,latest TEXT NOT NULL,last_unix INTEGER NOT NULL,scan_count INTEGER NOT NULL,summary TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS managed_runtime_watches(session_id TEXT PRIMARY KEY NOT NULL,status TEXT NOT NULL,record TEXT NOT NULL,baseline TEXT NOT NULL,latest TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS app_content_baselines(capture_id TEXT PRIMARY KEY NOT NULL,root_id TEXT NOT NULL,registration_id TEXT NOT NULL,record TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS install_registration_evidence(operation_id TEXT PRIMARY KEY NOT NULL,baseline TEXT NOT NULL,baseline_unix INTEGER NOT NULL,after TEXT,after_unix INTEGER);")?;
        Ok(Self(db))
    }
    pub fn record(&self, app: &str, items: &[Resource]) -> Result<()> {
        self.0.execute("INSERT INTO inventory VALUES(?1,?2) ON CONFLICT(app) DO UPDATE SET resources=excluded.resources",params![app,serde_json::to_string(items)?])?;
        Ok(())
    }
    pub fn resources(&self, app: &str) -> Result<Option<Vec<Resource>>> {
        let json: Option<String> = self
            .0
            .query_row("SELECT resources FROM inventory WHERE app=?1", [app], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(json.map(|v| serde_json::from_str(&v)).transpose()?)
    }
    /// 从报告中按唯一登记标识选取应用，在同一事务内更新当前清单并追加不可变快照。
    /// 资源线索只来自登记位置与来源，且从不访问任何路径。
    pub fn capture_registered(
        &mut self,
        report: &Report,
        registration_id: &str,
        unix: i64,
    ) -> Result<i64> {
        let app = report.app_by_registration_id(registration_id)?;
        let app_id = app
            .registration_id()
            .ok_or(RegistrationLookupError::Missing)?;
        let resources = serde_json::to_string(&app.registration_clues())?;
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO inventory VALUES(?1,?2) ON CONFLICT(app) DO UPDATE SET resources=excluded.resources",
            params![&app_id, &resources],
        )?;
        tx.execute(
            "INSERT INTO snapshots(app,captured,resources) VALUES(?1,?2,?3)",
            params![&app_id, unix, &resources],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }
    pub fn capture_metadata(&self, app: &str, unix: i64) -> Result<i64> {
        if self.0.execute("INSERT INTO snapshots(app,captured,resources) SELECT app,?2,resources FROM inventory WHERE app=?1",params![app,unix])?==0{return Err("missing inventory".into())}
        Ok(self.0.last_insert_rowid())
    }
    pub fn snapshot_history(&self, app: &str) -> Result<Vec<(i64, i64)>> {
        let mut q = self.0.prepare(
            "SELECT id,captured FROM snapshots WHERE app=?1 ORDER BY captured DESC,id DESC",
        )?;
        let rows = q.query_map([app], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn snapshot(&self, app: &str, id: i64) -> Result<Manifest> {
        let (captured_unix, json): (i64, String) = self.0.query_row(
            "SELECT captured,resources FROM snapshots WHERE id=?1 AND app=?2",
            params![id, app],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Manifest {
            app_id: app.into(),
            captured_unix,
            resources: serde_json::from_str(&json)?,
        })
    }
    /// 开始一次安装观察；重复的操作标识由主键拒绝，绝不覆盖已有记录。
    pub fn begin_install_observation(
        &self,
        id: &str,
        registration_id: Option<&str>,
        started: i64,
        baseline: Observation,
    ) -> Result<InstallSession> {
        let session = InstallSession::begin(id, registration_id, started, baseline)?;
        let record = serde_json::to_string(&session)?;
        self.0.execute(
            "INSERT INTO install_observations(operation_id,status,record) VALUES(?1,?2,?3)",
            params![&session.operation_id, session.status(), &record],
        )?;
        Ok(session)
    }
    /// 读取已存储的安装观察；记录中的标识与状态必须与行一致。
    pub fn installation_observation(&self, id: &str) -> Result<Option<InstallSession>> {
        let row: Option<(String, String)> = self
            .0
            .query_row(
                "SELECT status,record FROM install_observations WHERE operation_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((status, record)) = row else {
            return Ok(None);
        };
        let session: InstallSession = serde_json::from_str(&record)?;
        session.validate()?;
        if session.operation_id != id || session.status() != status {
            return Err(format!("install observation {} has inconsistent state", id).into());
        }
        Ok(Some(session))
    }
    /// 返回最近插入的安装观察摘要，按插入顺序（rowid）从新到旧，最多 `limit` 条。
    ///
    /// 每条记录都会被反序列化并完整校验，且其存储的操作标识与状态必须与行一致；
    /// 任何损坏或不一致的记录都会返回错误而不是被跳过。返回的摘要只包含显示用的
    /// 根路径文本，绝不从中取路径做任何文件系统访问。
    pub fn recent_install_observations(
        &self,
        limit: usize,
    ) -> Result<Vec<InstallObservationSummary>> {
        if !(1..=100).contains(&limit) {
            return Err(format!("limit must be between 1 and 100: {} given", limit).into());
        }
        let mut statement = self.0.prepare(
            "SELECT operation_id,status,record FROM install_observations ORDER BY rowid DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut summaries = Vec::new();
        for row in rows {
            let (operation_id, status, record) = row?;
            let session: InstallSession = serde_json::from_str(&record)?;
            session.validate()?;
            if session.operation_id != operation_id || session.status() != status {
                return Err(
                    format!("install observation {} has inconsistent state", operation_id)
                        .into(),
                );
            }
            summaries.push(session.summary());
        }
        Ok(summaries)
    }
    pub fn complete_install_observation(
        &mut self,
        id: &str,
        finished: i64,
        after: Observation,
        registration_id: Option<&str>,
    ) -> Result<InstallSession> {
        self.transition_install_observation(id, |s| s.complete(finished, after, registration_id))
    }
    pub fn fail_install_observation(
        &mut self,
        id: &str,
        finished: i64,
        reason: &str,
    ) -> Result<InstallSession> {
        self.transition_install_observation(id, |s| s.fail(finished, reason))
    }
    pub fn cancel_install_observation(
        &mut self,
        id: &str,
        finished: i64,
        reason: &str,
    ) -> Result<InstallSession> {
        self.transition_install_observation(id, |s| s.cancel(finished, reason))
    }
    /// 在事务内读取现有行、应用领域状态转换、序列化并以 pending 为条件更新。
    fn transition_install_observation<F>(&mut self, id: &str, apply: F) -> Result<InstallSession>
    where
        F: FnOnce(&mut InstallSession) -> std::result::Result<(), String>,
    {
        let tx = self.0.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT status,record FROM install_observations WHERE operation_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((status, record)) = row else {
            return Err(format!("unknown install observation: {}", id).into());
        };
        let mut session: InstallSession = serde_json::from_str(&record)?;
        session.validate()?;
        if session.operation_id != id || session.status() != status {
            return Err(format!("install observation {} has inconsistent state", id).into());
        }
        if status != "pending" {
            return Err(format!("install observation {} is not pending", id).into());
        }
        apply(&mut session)?;
        validate_registration_times(&tx, &session)?;
        let status = session.status();
        let record = serde_json::to_string(&session)?;
        let updated = tx.execute(
            "UPDATE install_observations SET status=?2,record=?3 WHERE operation_id=?1 AND status='pending'",
            params![id, status, &record],
        )?;
        if updated != 1 {
            return Err(format!("install observation {} was not pending", id).into());
        }
        tx.commit()?;
        Ok(session)
    }
    /// Prepares a launch audit for an existing pending install observation.
    ///
    /// In one transaction the matching `install_observations` row is loaded,
    /// its session is validated and confirmed to be the same pending operation
    /// whose start does not postdate `requested_unix`. A duplicate operation
    /// identifier is rejected by the primary key; existing rows are never
    /// replaced. The recorded display text and digests are stored only as data
    /// and are never used for filesystem access.
    pub fn prepare_installer_launch(
        &mut self,
        id: &str,
        display: &str,
        bytes: u64,
        sha256: &str,
        requested_unix: i64,
    ) -> Result<InstallerLaunchAudit> {
        let tx = self.0.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT status,record FROM install_observations WHERE operation_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((status, record)) = row else {
            return Err(format!("unknown install observation: {}", id).into());
        };
        let session: InstallSession = serde_json::from_str(&record)?;
        session.validate()?;
        if session.operation_id != id || session.status() != status {
            return Err(format!("install observation {} has inconsistent state", id).into());
        }
        if status != "pending" {
            return Err(format!("install observation {} is not pending", id).into());
        }
        if requested_unix < session.started_unix {
            return Err(format!(
                "installer launch {} requested before install session start",
                id
            )
            .into());
        }
        let audit = InstallerLaunchAudit::prepare(id, display, bytes, sha256, requested_unix)?;
        let record = serde_json::to_string(&audit)?;
        tx.execute(
            "INSERT INTO install_launches(operation_id,status,record) VALUES(?1,?2,?3)",
            params![&audit.operation_id, audit.status(), &record],
        )?;
        tx.commit()?;
        Ok(audit)
    }
    /// Reads a stored launch audit; the record's identifier and status must
    /// match the row and the audit must fully validate.
    pub fn installer_launch(&self, id: &str) -> Result<Option<InstallerLaunchAudit>> {
        self.read_launch_audit(id,false)
    }
    pub fn prepare_uninstaller_launch(&mut self,id:&str,display:&str,bytes:u64,sha256:&str,requested_unix:i64)->Result<InstallerLaunchAudit>{
        let audit=InstallerLaunchAudit::prepare(id,display,bytes,sha256,requested_unix)?;
        let record=serde_json::to_string(&audit)?;
        self.0.execute(
            "INSERT INTO uninstall_launches(operation_id,status,record) VALUES(?1,?2,?3)",
            params![&audit.operation_id,audit.status(),&record],
        )?;
        Ok(audit)
    }
    pub fn prepare_registered_uninstaller_launch(&mut self,id:&str,display:&str,bytes:u64,sha256:&str,requested_unix:i64,registered_app:crate::installer::RegisteredUninstallApp)->Result<InstallerLaunchAudit>{
        let mut audit=InstallerLaunchAudit::prepare(id,display,bytes,sha256,requested_unix)?;
        audit.registered_app=Some(registered_app);audit.validate()?;
        let record=serde_json::to_string(&audit)?;
        self.0.execute("INSERT INTO uninstall_launches(operation_id,status,record) VALUES(?1,?2,?3)",
            params![&audit.operation_id,audit.status(),&record])?;
        Ok(audit)
    }
    pub fn uninstaller_launch(&self,id:&str)->Result<Option<InstallerLaunchAudit>>{
        self.read_launch_audit(id,true)
    }
    pub fn latest_uninstaller_launch(&self)->Result<Option<InstallerLaunchAudit>>{
        let id:Option<String>=self.0.query_row(
            "SELECT operation_id FROM uninstall_launches ORDER BY rowid DESC LIMIT 1",[],|r|r.get(0)
        ).optional()?;
        match id{Some(id)=>self.uninstaller_launch(&id),None=>Ok(None)}
    }
    /// Bounded read-only audit listings. Recorded running states after restart
    /// are never assertions about live processes.
    pub fn recent_installer_launches(&self,limit:usize)->Result<Vec<InstallerLaunchAudit>>{
        self.recent_launches(limit,false)
    }
    pub fn recent_uninstaller_launches(&self,limit:usize)->Result<Vec<InstallerLaunchAudit>>{
        self.recent_launches(limit,true)
    }
    fn recent_launches(&self,limit:usize,uninstaller:bool)->Result<Vec<InstallerLaunchAudit>>{
        if !(1..=100).contains(&limit){return Err("launch audit limit must be 1 to 100".into());}
        let sql=if uninstaller{"SELECT operation_id FROM uninstall_launches ORDER BY rowid DESC LIMIT ?1"}
            else{"SELECT operation_id FROM install_launches ORDER BY rowid DESC LIMIT ?1"};
        let mut statement=self.0.prepare(sql)?;
        let ids=statement.query_map([limit as i64],|r|r.get::<_,String>(0))?.collect::<std::result::Result<Vec<_>,_>>()?;
        ids.into_iter().map(|id|self.read_launch_audit(&id,uninstaller)?.ok_or("launch audit disappeared".into())).collect()
    }
    pub fn record_uninstaller_started(&mut self,id:&str,pid:u32,started_unix:i64)->Result<InstallerLaunchAudit>{
        self.transition_launch(id,true,|a|a.started(pid,started_unix))
    }
    pub fn record_uninstaller_exit(&mut self,id:&str,finished_unix:i64,exit_code:Option<i32>,succeeded:bool)->Result<InstallerLaunchAudit>{
        self.transition_launch(id,true,|a|a.exited(finished_unix,exit_code,succeeded))
    }
    pub fn record_uninstaller_launch_failure(&mut self,id:&str,finished_unix:i64,reason:&str)->Result<InstallerLaunchAudit>{
        self.transition_launch(id,true,|a|a.failed(finished_unix,reason))
    }
    fn read_launch_audit(&self,id:&str,uninstaller:bool)->Result<Option<InstallerLaunchAudit>>{
        let sql=if uninstaller{"SELECT status,record FROM uninstall_launches WHERE operation_id=?1"}
            else{"SELECT status,record FROM install_launches WHERE operation_id=?1"};
        let row: Option<(String, String)> = self
            .0
            .query_row(
                sql,
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((status, record)) = row else {
            return Ok(None);
        };
        let audit: InstallerLaunchAudit = serde_json::from_str(&record)?;
        audit.validate()?;
        if audit.operation_id != id || audit.status() != status {
            return Err(format!("installer launch {} has inconsistent state", id).into());
        }
        Ok(Some(audit))
    }
    pub fn record_installer_started(
        &mut self,
        id: &str,
        pid: u32,
        started_unix: i64,
    ) -> Result<InstallerLaunchAudit> {
        self.transition_launch(id,false, |a| a.started(pid, started_unix))
    }
    pub fn record_installer_exit(
        &mut self,
        id: &str,
        finished_unix: i64,
        exit_code: Option<i32>,
        succeeded: bool,
    ) -> Result<InstallerLaunchAudit> {
        self.transition_launch(id,false, |a| a.exited(finished_unix, exit_code, succeeded))
    }
    pub fn record_installer_launch_failure(
        &mut self,
        id: &str,
        finished_unix: i64,
        reason: &str,
    ) -> Result<InstallerLaunchAudit> {
        self.transition_launch(id,false, |a| a.failed(finished_unix, reason))
    }
    /// In one transaction loads the stored launch audit, validates it, applies
    /// a domain transition, and updates the row conditioned on its prior status.
    /// Exactly one row must change or the transaction fails.
    fn transition_launch<F>(
        &mut self,
        id: &str,
        uninstaller: bool,
        apply: F,
    ) -> Result<InstallerLaunchAudit>
    where
        F: FnOnce(&mut InstallerLaunchAudit) -> std::result::Result<(), String>,
    {
        let sql=if uninstaller{"SELECT status,record FROM uninstall_launches WHERE operation_id=?1"}
            else{"SELECT status,record FROM install_launches WHERE operation_id=?1"};
        let update=if uninstaller{"UPDATE uninstall_launches SET status=?2,record=?3 WHERE operation_id=?1 AND status=?4"}
            else{"UPDATE install_launches SET status=?2,record=?3 WHERE operation_id=?1 AND status=?4"};
        let tx = self.0.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                sql,
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((status, record)) = row else {
            return Err(format!("unknown installer launch: {}", id).into());
        };
        let mut audit: InstallerLaunchAudit = serde_json::from_str(&record)?;
        audit.validate()?;
        if audit.operation_id != id || audit.status() != status {
            return Err(format!("installer launch {} has inconsistent state", id).into());
        }
        apply(&mut audit)?;
        let new_status = audit.status().to_string();
        let record = serde_json::to_string(&audit)?;
        let updated = tx.execute(
            update,
            params![id, &new_status, &record, &status],
        )?;
        if updated != 1 {
            return Err(format!("installer launch {} was not updated", id).into());
        }
        tx.commit()?;
        Ok(audit)
    }
}

const MAX_REGISTRATION_JSON_BYTES: usize = 16 * 1024 * 1024;
type RegistrationPair = (i64, RegistryEvidence, Option<(i64, RegistryEvidence)>);

fn checked_evidence(value: &str) -> Result<RegistryEvidence> {
    if value.len() > MAX_REGISTRATION_JSON_BYTES {
        return Err("registration evidence exceeds storage limit".into());
    }
    let evidence: RegistryEvidence = serde_json::from_str(value)?;
    evidence.validate()?;
    Ok(evidence)
}

fn encode_evidence(evidence: &RegistryEvidence) -> Result<String> {
    evidence.validate()?;
    let value = serde_json::to_string(evidence)?;
    if value.len() > MAX_REGISTRATION_JSON_BYTES {
        return Err("registration evidence exceeds storage limit".into());
    }
    Ok(value)
}

fn registration_session(conn: &Connection, id: &str) -> Result<InstallSession> {
    let (status, record): (String, String) = conn.query_row(
        "SELECT status,record FROM install_observations WHERE operation_id=?1", [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let session: InstallSession = serde_json::from_str(&record)?;
    session.validate()?;
    if session.operation_id != id || session.status() != status {
        return Err("inconsistent installation session".into());
    }
    Ok(session)
}

fn registration_pair(conn: &Connection, id: &str) -> Result<Option<RegistrationPair>> {
    let row: Option<(i64, String, Option<i64>, Option<String>)> = conn.query_row(
        "SELECT baseline_unix,baseline,after_unix,after FROM install_registration_evidence WHERE operation_id=?1",
        [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional()?;
    let Some((at, baseline, end, after)) = row else { return Ok(None); };
    let after = match (end, after) {
        (None, None) => None,
        (Some(end), Some(value)) if end >= at => Some((end, checked_evidence(&value)?)),
        _ => return Err("inconsistent registration evidence after record".into()),
    };
    Ok(Some((at, checked_evidence(&baseline)?, after)))
}

fn check_registration_times(session: &InstallSession, pair: &RegistrationPair) -> Result<()> {
    let last = pair.2.as_ref().map(|(at, _)| *at).unwrap_or(pair.0);
    if pair.0 < session.started_unix || session.summary().finished_unix.is_some_and(|end| end < last) {
        return Err("registration evidence timestamps are outside installation observation".into());
    }
    Ok(())
}

fn validate_registration_times(conn: &Connection, session: &InstallSession) -> Result<()> {
    if let Some(pair) = registration_pair(conn, &session.operation_id)? {
        check_registration_times(session, &pair)?;
    }
    Ok(())
}

impl Store {
    /// Store a read-only baseline for exactly one pending observation.
    pub fn record_registration_baseline(&mut self, id: &str, at: i64, evidence: RegistryEvidence) -> Result<()> {
        let value = encode_evidence(&evidence)?;
        let tx = self.0.transaction()?;
        let session = registration_session(&tx, id)?;
        if session.status() != "pending" || at < session.started_unix {
            return Err("registration baseline requires pending observation and valid timestamp".into());
        }
        tx.execute(
            "INSERT INTO install_registration_evidence(operation_id,baseline,baseline_unix) VALUES(?1,?2,?3)",
            params![id, &value, at],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Record at most one subsequent complete evidence map, never overwrite.
    pub fn record_registration_after(&mut self, id: &str, at: i64, evidence: RegistryEvidence) -> Result<()> {
        let value = encode_evidence(&evidence)?;
        let tx = self.0.transaction()?;
        let session = registration_session(&tx, id)?;
        let pair = registration_pair(&tx, id)?.ok_or("no registration baseline")?;
        check_registration_times(&session, &pair)?;
        if session.status() != "pending" || at < pair.0 || pair.2.is_some() {
            return Err("registration after requires pending observation and uncompleted baseline".into());
        }
        if tx.execute("UPDATE install_registration_evidence SET after=?2,after_unix=?3 WHERE operation_id=?1 AND after IS NULL AND after_unix IS NULL", params![id, &value, at])? != 1 {
            return Err("registration evidence after already recorded".into());
        }
        tx.commit()?;
        Ok(())
    }

    /// Historical evidence only: no causal or exclusive ownership assertion.
    pub fn registration_evidence(&self, id: &str) -> Result<Option<RegistrationPair>> {
        let tx = self.0.unchecked_transaction()?;
        let pair = registration_pair(&tx, id)?;
        if let Some(ref pair) = pair {
            check_registration_times(&registration_session(&tx, id)?, pair)?;
        }
        tx.commit()?;
        Ok(pair)
    }
}

#[cfg(windows)]
#[path = "managed_store.rs"]
mod managed_store;
#[cfg(windows)]
#[path = "app_baseline.rs"]
mod app_baseline;
#[cfg(windows)]
pub use app_baseline::AppContentBaseline;

#[cfg(windows)]
#[path = "runtime_watch.rs"]
mod runtime_watch;
#[cfg(windows)]
pub use runtime_watch::{RuntimeWatchSummary,RuntimeWatchStatus,RuntimeWatchView,MAX_WATCH_SECONDS,run_runtime_watch_samples};
