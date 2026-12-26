use crate::{
    inventory::{RegistrationLookupError, Report},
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
 CREATE TABLE IF NOT EXISTS snapshots(id INTEGER PRIMARY KEY,app TEXT NOT NULL,captured INTEGER NOT NULL,resources TEXT NOT NULL);")?;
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
}
