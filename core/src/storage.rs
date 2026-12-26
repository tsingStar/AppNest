use crate::{snapshot::Manifest, Resource};
use rusqlite::{params, Connection, OptionalExtension};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub struct Store(Connection);
impl Store {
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
