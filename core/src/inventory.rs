use crate::{Kind, Ownership, Resource};
use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
#[derive(Debug, Default)]
pub struct App {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub location: String,
    pub kib: Option<u32>,
    pub sources: Vec<String>,
}
impl Serialize for App {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("App", 7)?;
        state.serialize_field("name", &self.name)?;
        state.serialize_field("publisher", &self.publisher)?;
        state.serialize_field("version", &self.version)?;
        state.serialize_field("location", &self.location)?;
        state.serialize_field("kib", &self.kib)?;
        state.serialize_field("sources", &self.sources)?;
        state.serialize_field("registration_id", &self.registration_id())?;
        state.end()
    }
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

    /// 仅根据登记数据派生的资源线索：位置与来源原样保留，不解析、不访问文件系统。
    /// 归属一律未知，大小一律未知，绝不从估算总量推断字节数。
    pub fn registration_clues(&self) -> Vec<Resource> {
        let mut clues = Vec::new();
        if !self.location.trim().is_empty() {
            clues.push(Resource {
                kind: Kind::File,
                original: self.location.clone(),
                actual: None,
                ownership: Ownership::Unknown,
                bytes: None,
            });
        }
        clues.extend(
            self.sources
                .iter()
                .filter(|source| !source.trim().is_empty())
                .map(|source| Resource {
                    kind: Kind::Registry,
                    original: source.clone(),
                    actual: None,
                    ownership: Ownership::Unknown,
                    bytes: None,
                }),
        );
        clues
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationLookupError {
    Missing,
    Ambiguous,
}
impl std::fmt::Display for RegistrationLookupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "missing registration id",
            Self::Ambiguous => "ambiguous registration id",
        })
    }
}
impl std::error::Error for RegistrationLookupError {}
#[derive(Default, Serialize)]
pub struct Report {
    pub apps: Vec<App>,
    pub warnings: Vec<String>,
}
impl Report {
    /// 按规范化登记标识查找唯一应用。标识只来自来源登记数据，
    /// 不匹配显示名称等描述字段；缺失或不唯一时拒绝。
    pub fn app_by_registration_id(
        &self,
        id: &str,
    ) -> std::result::Result<&App, RegistrationLookupError> {
        let wanted = id.to_lowercase();
        let mut matches = self
            .apps
            .iter()
            .filter(|app| app.registration_id().as_deref() == Some(wanted.as_str()));
        let first = matches.next().ok_or(RegistrationLookupError::Missing)?;
        if matches.next().is_some() {
            return Err(RegistrationLookupError::Ambiguous);
        }
        Ok(first)
    }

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
