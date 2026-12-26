use serde::Serialize;
#[derive(Debug, Serialize, Default)]
pub struct App {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub location: String,
    pub kib: Option<u32>,
    pub sources: Vec<String>,
}
impl App {
    /// 保守的稳定登记标识：只依据来源，与名称、发布者、版本、位置无关。
    /// 不表示归属、排他所有权或永久应用身份；来源消失/复用与 Wow64 歧义会削弱稳定性。
    pub fn registration_id(&self) -> Option<String> {
        self.sources
            .iter()
            .filter_map(|source| {
                let mut parts = source.splitn(3, '/');
                let hive = parts.next()?;
                let view = parts.next()?;
                let key = parts.next()?;
                let hive = hive.to_lowercase();
                if hive != "hkcu" && hive != "hklm" {
                    return None;
                }
                if view != "32" && view != "64" {
                    return None;
                }
                if key.trim().is_empty() {
                    return None;
                }
                Some(format!("{hive}/{view}/{}", key.to_lowercase()))
            })
            .min()
    }
}
#[derive(Default, Serialize)]
pub struct Report {
    pub apps: Vec<App>,
    pub warnings: Vec<String>,
}
impl Report {
    pub fn normalize(&mut self) {
        let key = |a: &App| {
            (
                a.name.to_lowercase(),
                a.publisher.to_lowercase(),
                a.version.to_lowercase(),
                a.location.to_lowercase(),
                a.sources
                    .first()
                    .cloned()
                    .unwrap_or_default()
                    .replace("/32/", "/64/")
                    .to_lowercase(),
            )
        };
        self.apps.retain(|a| !a.name.trim().is_empty());
        self.apps.sort_by_cached_key(key);
        self.apps.dedup_by(|next, prev| {
            if key(next) != key(prev) {
                return false;
            }
            prev.sources.append(&mut next.sources);
            prev.kib = prev.kib.or(next.kib);
            true
        });
    }
}
