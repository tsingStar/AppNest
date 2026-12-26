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
