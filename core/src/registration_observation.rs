//! Bounded, read-only registry evidence derived purely from an inventory
//! report.
//!
//! This module performs no registry access and no mutation. It converts an
//! already-collected, *raw* [`Report`] — one that has not been normalized yet,
//! so every app carries exactly one registration source — into a deterministic
//! map of canonical registry keys to registration metadata, and diffs two such
//! maps purely as data.
//!
//! An entry and any reported change are observations only. They do not assert
//! that an installer created or removed a key, that an app is currently
//! installed, that any key is exclusively owned, or that anything may be
//! deleted. A `Missing` entry is only the absence of a key in the later
//! observation and is never authority to remove it.

use crate::inventory::Report;

use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

/// Hard upper bound on the number of registry entries accepted by one evidence
/// map.
pub const MAX_REGISTRY_ENTRIES: usize = 20_000;

/// Maximum accepted character count of a canonical `hive/view/key` identifier.
pub const MAX_REGISTRY_KEY_LEN: usize = 1_024;

/// Maximum accepted character count of a registration display name.
pub const MAX_NAME_LEN: usize = 512;

/// Maximum accepted character count of a registration publisher.
pub const MAX_PUBLISHER_LEN: usize = 512;

/// Maximum accepted character count of a registration version string.
pub const MAX_VERSION_LEN: usize = 256;

/// Maximum accepted character count of a registration install location.
pub const MAX_LOCATION_LEN: usize = 1_024;

/// Registration metadata recorded for one canonical registry key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrationMetadata {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub location: String,
    pub kib: Option<u32>,
}

fn check_len(label: &str, value: &str, max: usize) -> Result<(), String> {
    let count = value.chars().count();
    if count > max {
        return Err(format!(
            "{label} must be at most {max} characters: {count} given"
        ));
    }
    Ok(())
}

impl RegistrationMetadata {
    fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("registration name must not be empty".to_string());
        }
        check_len("registration name", &self.name, MAX_NAME_LEN)?;
        check_len("registration publisher", &self.publisher, MAX_PUBLISHER_LEN)?;
        check_len("registration version", &self.version, MAX_VERSION_LEN)?;
        check_len("registration location", &self.location, MAX_LOCATION_LEN)?;
        Ok(())
    }
}

/// Converts one raw inventory source into a canonical lowercase
/// `hive/view/key` string.
///
/// `hive` is case-insensitive and must name HKCU or HKLM, `view` must be `32`
/// or `64`, and the key must be nonempty without surrounding whitespace. The
/// key portion may itself contain slashes.
fn canonical_key(source: &str) -> Result<String, String> {
    let mut parts = source.splitn(3, '/');
    let hive = parts.next().unwrap_or("");
    let view = parts
        .next()
        .ok_or_else(|| format!("registry source must be hive/view/key: {source:?}"))?;
    let key = parts
        .next()
        .ok_or_else(|| format!("registry source must be hive/view/key: {source:?}"))?;

    let hive = hive.to_lowercase();
    if hive != "hkcu" && hive != "hklm" {
        return Err(format!(
            "registry source hive must be HKCU or HKLM: {source:?}"
        ));
    }
    if view != "32" && view != "64" {
        return Err(format!(
            "registry source view must be 32 or 64: {source:?}"
        ));
    }
    if key.trim().is_empty() {
        return Err(format!("registry source key must not be empty: {source:?}"));
    }
    if key.trim() != key {
        return Err(format!(
            "registry source key must not have surrounding whitespace: {source:?}"
        ));
    }

    let canonical = format!("{hive}/{view}/{}", key.to_lowercase());
    check_len("canonical registry key", &canonical, MAX_REGISTRY_KEY_LEN)?;
    Ok(canonical)
}

/// Validates a stored key is already in the canonical lowercase
/// `hive/view/key` form and within bounds.
fn validate_canonical_key(key: &str) -> Result<(), String> {
    if canonical_key(key)? != key {
        return Err("registry key must be canonical lowercase".into());
    }
    Ok(())
}

/// Deterministic registry evidence: canonical key to registration metadata.
///
/// Entries are sorted by key because the map is a [`BTreeMap`]. The evidence is
/// a pure value; it holds no handles, performs no lookups, and grants no
/// ownership.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryEvidence {
    pub entries: BTreeMap<String, RegistrationMetadata>,
}

impl RegistryEvidence {
    /// Converts a *raw* inventory report into registry evidence.
    ///
    /// The report must not have been normalized: every app must carry exactly
    /// one registration source. Any report warning is rejected because it means
    /// the report may be incomplete, and duplicate canonical keys are rejected
    /// case-insensitively. Invalid hives, views, or empty keys, overlong fields,
    /// an overlong key, and more apps than `max_entries` are all rejected.
    ///
    /// `max_entries` must lie in `1..=MAX_REGISTRY_ENTRIES`; no partial evidence
    /// is ever returned on error.
    pub fn from_raw_report(report: &Report, max_entries: usize) -> Result<Self, String> {
        if max_entries == 0 || max_entries > MAX_REGISTRY_ENTRIES {
            return Err(format!(
                "registry entry cap must be between 1 and {MAX_REGISTRY_ENTRIES}: {max_entries} given"
            ));
        }
        if !report.warnings.is_empty() {
            return Err(format!(
                "raw report contains {} warning(s); refusing to derive partial registry evidence",
                report.warnings.len()
            ));
        }
        if report.apps.len() > max_entries {
            return Err(format!(
                "raw report has {} app(s), exceeding the registry entry cap of {max_entries}",
                report.apps.len()
            ));
        }

        let mut entries = BTreeMap::new();
        for app in &report.apps {
            if app.sources.len() != 1 {
                return Err(format!(
                    "app {:?} must have exactly one registry source in a raw report: {} given",
                    app.name,
                    app.sources.len()
                ));
            }
            let key = canonical_key(&app.sources[0])?;
            let metadata = RegistrationMetadata {
                name: app.name.clone(),
                publisher: app.publisher.clone(),
                version: app.version.clone(),
                location: app.location.clone(),
                kib: app.kib,
            };
            metadata.validate()?;
            if entries.insert(key.clone(), metadata).is_some() {
                return Err(format!(
                    "duplicate canonical registry key (case-insensitive): {key}"
                ));
            }
        }
        Ok(Self { entries })
    }

    /// Re-checks that every key is canonical and within bounds and that the
    /// entry count respects the hard limit.
    ///
    /// This only inspects already-collected data; it performs no registry
    /// access.
    pub fn validate(&self) -> Result<(), String> {
        if self.entries.len() > MAX_REGISTRY_ENTRIES {
            return Err(format!(
                "registry evidence has {} entries, exceeding the limit of {MAX_REGISTRY_ENTRIES}",
                self.entries.len()
            ));
        }
        for (key, metadata) in &self.entries {
            validate_canonical_key(key)?;
            metadata.validate()?;
        }
        Ok(())
    }
}

/// The kind of difference observed for a canonical registry key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegistryChangeKind {
    Added,
    Changed,
    Missing,
}

/// A single observed difference between two registry evidence maps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryChange {
    pub key: String,
    pub kind: RegistryChangeKind,
    pub before: Option<RegistrationMetadata>,
    pub after: Option<RegistrationMetadata>,
}

/// Compares two registry evidence maps purely as data.
///
/// Both inputs are validated before comparison, so noncanonical keys, invalid
/// metadata, or an oversized map produce an error rather than a partial result.
/// Changes are sorted deterministically by canonical key. The diff is advisory:
/// it records only that stored metadata differed between two observations and
/// never claims installer causality or registry ownership.
pub fn diff_evidence(
    before: &RegistryEvidence,
    after: &RegistryEvidence,
) -> Result<Vec<RegistryChange>, String> {
    before.validate()?;
    after.validate()?;

    let mut changes = Vec::new();

    for (key, before_metadata) in &before.entries {
        match after.entries.get(key) {
            Some(after_metadata) if after_metadata == before_metadata => {}
            Some(after_metadata) => changes.push(RegistryChange {
                key: key.clone(),
                kind: RegistryChangeKind::Changed,
                before: Some(before_metadata.clone()),
                after: Some(after_metadata.clone()),
            }),
            None => changes.push(RegistryChange {
                key: key.clone(),
                kind: RegistryChangeKind::Missing,
                before: Some(before_metadata.clone()),
                after: None,
            }),
        }
    }

    for (key, after_metadata) in &after.entries {
        if !before.entries.contains_key(key) {
            changes.push(RegistryChange {
                key: key.clone(),
                kind: RegistryChangeKind::Added,
                before: None,
                after: Some(after_metadata.clone()),
            });
        }
    }

    changes.sort_by(|left, right| left.key.cmp(&right.key));
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::App;

    fn app(name: &str, source: &str) -> App {
        App {
            name: name.to_string(),
            publisher: "Example Publisher".to_string(),
            version: "1.2.3".to_string(),
            location: r"C:\Synthetic\App".to_string(),
            kib: Some(42),
            sources: vec![source.to_string()],
        }
    }

    fn raw_report(apps: Vec<App>) -> Report {
        Report {
            apps,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn canonicalizes_casing_and_keeps_views_separate() {
        let report = raw_report(vec![
            app("Alpha", "HKLM/64/Software/Alpha"),
            app("Alpha32", "hkcu/32/Software/Alpha"),
            app("Mixed", "HKCU/64/Software/MixedCase/Key"),
        ]);

        let evidence = RegistryEvidence::from_raw_report(&report, MAX_REGISTRY_ENTRIES)
            .expect("valid raw report");

        let keys: Vec<&str> = evidence.entries.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            vec![
                "hkcu/32/software/alpha",
                "hkcu/64/software/mixedcase/key",
                "hklm/64/software/alpha",
            ]
        );
        assert_eq!(evidence.entries["hklm/64/software/alpha"].name, "Alpha");
        assert_eq!(
            evidence.entries["hkcu/32/software/alpha"].name,
            "Alpha32",
            "the same key in a different hive/view must be a separate entry"
        );
        assert_ne!(
            evidence.entries["hklm/64/software/alpha"],
            evidence.entries["hkcu/32/software/alpha"]
        );
    }

    #[test]
    fn diffs_added_changed_and_missing_sorted_by_key() {
        let before = RegistryEvidence::from_raw_report(
            &raw_report(vec![
                app("Keep", "HKLM/64/Software/Keep"),
                app("B", "HKCU/32/Software/B"),
            ]),
            MAX_REGISTRY_ENTRIES,
        )
        .expect("valid before evidence");

        let mut after_app = app("Keep", "HKLM/64/Software/Keep");
        after_app.version = "9.9.9".to_string();
        let after = RegistryEvidence::from_raw_report(
            &raw_report(vec![
                after_app,
                app("Added", "HKLM/64/Software/Added"),
            ]),
            MAX_REGISTRY_ENTRIES,
        )
        .expect("valid after evidence");

        let changes = diff_evidence(&before, &after).expect("valid evidence should diff");
        let summary: Vec<(&str, &RegistryChangeKind)> = changes
            .iter()
            .map(|change| (change.key.as_str(), &change.kind))
            .collect();

        assert_eq!(
            summary,
            vec![
                ("hkcu/32/software/b", &RegistryChangeKind::Missing),
                ("hklm/64/software/added", &RegistryChangeKind::Added),
                ("hklm/64/software/keep", &RegistryChangeKind::Changed),
            ],
            "changes must be sorted by canonical key"
        );
        assert_eq!(changes[0].after, None);
        assert_eq!(changes[1].before, None);
        assert_eq!(changes[2].before.as_ref().unwrap().version, "1.2.3");
        assert_eq!(changes[2].after.as_ref().unwrap().version, "9.9.9");
    }

    #[test]
    fn identical_evidence_has_no_changes() {
        let evidence = RegistryEvidence::from_raw_report(
            &raw_report(vec![app("Stable", "HKLM/64/Software/Stable")]),
            MAX_REGISTRY_ENTRIES,
        )
        .expect("valid evidence");

        assert!(diff_evidence(&evidence, &evidence)
            .expect("same evidence should diff")
            .is_empty());
    }

    #[test]
    fn warnings_are_rejected() {
        let mut report = raw_report(vec![app("App", "HKLM/64/Software/App")]);
        report
            .warnings
            .push("HKLM/64: synthetic access denied".to_string());

        let error = RegistryEvidence::from_raw_report(&report, MAX_REGISTRY_ENTRIES)
            .expect_err("warnings must be rejected");
        assert!(error.contains("warning"), "unexpected error: {error}");
    }

    #[test]
    fn malformed_sources_are_rejected() {
        for source in [
            "HKLM/128/Software/App",
            "HKXX/64/Software/App",
            "HKLM/64/",
            "HKLM/64",
            "HKLM/64/ Software/App",
        ] {
            let error = RegistryEvidence::from_raw_report(
                &raw_report(vec![app("App", source)]),
                MAX_REGISTRY_ENTRIES,
            )
            .expect_err("invalid source must be rejected");
            assert!(
                error.contains("registry source") || error.contains("registry key"),
                "unexpected error for {source:?}: {error}"
            );
        }
    }

    #[test]
    fn duplicate_canonical_keys_are_rejected_case_insensitively() {
        let report = raw_report(vec![
            app("First", "HKLM/64/Software/Shared"),
            app("Second", "hklm/64/software/shared"),
        ]);

        let error = RegistryEvidence::from_raw_report(&report, MAX_REGISTRY_ENTRIES)
            .expect_err("duplicate keys must be rejected");
        assert!(error.contains("duplicate"), "unexpected error: {error}");
    }

    #[test]
    fn sources_must_be_exactly_one_per_app() {
        let mut missing = app("Missing", "HKLM/64/Software/Missing");
        missing.sources.clear();
        let error = RegistryEvidence::from_raw_report(&raw_report(vec![missing]), MAX_REGISTRY_ENTRIES)
            .expect_err("a missing source must be rejected");
        assert!(error.contains("exactly one"), "unexpected error: {error}");

        let mut multiple = app("Multiple", "HKLM/64/Software/Multiple");
        multiple
            .sources
            .push("HKCU/32/Software/Multiple".to_string());
        let error =
            RegistryEvidence::from_raw_report(&raw_report(vec![multiple]), MAX_REGISTRY_ENTRIES)
                .expect_err("multiple sources must be rejected");
        assert!(error.contains("exactly one"), "unexpected error: {error}");
    }

    #[test]
    fn entry_cap_and_field_lengths_are_enforced() {
        let error = RegistryEvidence::from_raw_report(
            &raw_report(vec![app("App", "HKLM/64/Software/App")]),
            0,
        )
        .expect_err("zero cap must be rejected");
        assert!(error.contains("cap"), "unexpected error: {error}");

        let error = RegistryEvidence::from_raw_report(
            &raw_report(vec![]),
            MAX_REGISTRY_ENTRIES + 1,
        )
        .expect_err("cap above the hard limit must be rejected");
        assert!(error.contains("cap"), "unexpected error: {error}");

        let error = RegistryEvidence::from_raw_report(
            &raw_report(vec![
                app("One", "HKLM/64/Software/One"),
                app("Two", "HKLM/64/Software/Two"),
            ]),
            1,
        )
        .expect_err("exceeding the cap must be rejected");
        assert!(error.contains("cap"), "unexpected error: {error}");

        let mut long_name = app("Long", "HKLM/64/Software/Long");
        long_name.name = "a".repeat(MAX_NAME_LEN + 1);
        let error =
            RegistryEvidence::from_raw_report(&raw_report(vec![long_name]), MAX_REGISTRY_ENTRIES)
                .expect_err("an overlong name must be rejected");
        assert!(error.contains("name"), "unexpected error: {error}");

        let long_source = format!("HKLM/64/{}", "k".repeat(MAX_REGISTRY_KEY_LEN));
        let error = RegistryEvidence::from_raw_report(
            &raw_report(vec![app("Key", &long_source)]),
            MAX_REGISTRY_ENTRIES,
        )
        .expect_err("an overlong key must be rejected");
        assert!(error.contains("registry key"), "unexpected error: {error}");
    }

    #[test]
    fn diff_rejects_noncanonical_keys_and_invalid_metadata() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "hklm/64/Software/App".to_string(),
            RegistrationMetadata {
                name: "App".to_string(),
                publisher: String::new(),
                version: String::new(),
                location: String::new(),
                kib: None,
            },
        );
        let invalid = RegistryEvidence { entries };
        let error = diff_evidence(&invalid, &RegistryEvidence { entries: BTreeMap::new() })
            .expect_err("noncanonical keys must be rejected");
        assert!(error.contains("lowercase"), "unexpected error: {error}");

        let mut entries = BTreeMap::new();
        entries.insert(
            "hklm/64/software/app".to_string(),
            RegistrationMetadata {
                name: String::new(),
                publisher: String::new(),
                version: String::new(),
                location: String::new(),
                kib: None,
            },
        );
        let invalid = RegistryEvidence { entries };
        let error = diff_evidence(&RegistryEvidence { entries: BTreeMap::new() }, &invalid)
            .expect_err("empty metadata names must be rejected");
        assert!(error.contains("name"), "unexpected error: {error}");
    }
}
