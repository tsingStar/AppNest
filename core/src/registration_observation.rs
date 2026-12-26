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

/// Hard upper bound on the number of wholly-new registration candidates
/// returned by one observation.
pub const MAX_INSTALL_CANDIDATES: usize = 100;

/// One registration observed as wholly new between two registry evidence maps.
///
/// This is an observation only. It does not assert installer causality, current
/// installation, exclusive registry ownership, or that any source belongs to a
/// particular application. `sources` are canonical lowercase `hive/view/key`
/// strings sorted deterministically, and `registration_id` is the smallest of
/// them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallRegistrationCandidate {
    pub registration_id: String,
    pub sources: Vec<String>,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub location: String,
}

fn validate_candidate_text(label: &str, value: &str, max: usize) -> Result<(), String> {
    check_len(label, value, max)?;
    if value.chars().any(char::is_control) {
        return Err(format!("{label} must not contain control characters"));
    }
    Ok(())
}

/// Finds registrations that are wholly new between `before` and `after`, using
/// a freshly collected *raw* current report as the normalized association
/// target.
///
/// Both evidence maps and the raw current report are validated before the
/// current report is normalized, so warnings, ambiguous raw groups, duplicate
/// canonical keys, invalid metadata, and oversized inputs fail closed rather
/// than producing partial results. After normalization every app is inspected
/// as a whole: the app is skipped if any of its canonical sources existed
/// before, if any source is absent from `after`, or if any per-source current
/// metadata differs from the corresponding `after` metadata. Only registrations
/// that are new in every source, unchanged, and still present become
/// candidates.
///
/// Candidate display fields and sources must be bounded and free of control
/// characters. Candidates are sorted by registration id, capped at
/// [`MAX_INSTALL_CANDIDATES`], and ambiguous duplicate ids are rejected. The
/// normalized current report is returned alongside the candidates for later
/// safe association. This function performs no registry or filesystem access
/// and infers no causality or ownership.
pub fn newly_registered_candidates(
    before: &RegistryEvidence,
    after: &RegistryEvidence,
    mut raw_current: Report,
) -> Result<(Report, Vec<InstallRegistrationCandidate>), String> {
    before.validate()?;
    after.validate()?;
    let current = RegistryEvidence::from_raw_report(&raw_current, MAX_REGISTRY_ENTRIES)?;

    // Normalize the complete post-observation evidence too. Refuse a group
    // whose views have changed since that observation, even if one of its
    // remaining sources still matches exactly.
    let mut after_report=Report{apps:after.entries.iter().map(|(key,m)|crate::inventory::App{
        name:m.name.clone(),publisher:m.publisher.clone(),version:m.version.clone(),location:m.location.clone(),kib:m.kib,sources:vec![key.clone()]
    }).collect(),warnings:Vec::new()};
    after_report.normalize();
    let mut after_groups=BTreeMap::new();
    for app in after_report.apps{
        let mut sources=app.sources;
        sources.sort();
        let id=sources.first().ok_or("missing post-observation registration identity")?.clone();
        if after_groups.insert(id,sources).is_some(){return Err("ambiguous post-observation registration identity".into());}
    }
    raw_current.normalize();

    let mut candidates: Vec<InstallRegistrationCandidate> = Vec::new();

    for app in &raw_current.apps {
        let mut sources = Vec::with_capacity(app.sources.len());
        for source in &app.sources {
            sources.push(canonical_key(source)?);
        }
        sources.sort();
        sources.dedup();

        if sources.is_empty() {
            continue;
        }

        if after_groups.get(&sources[0])!=Some(&sources){continue;}

        // Any preexisting source disqualifies the whole group: a partially
        // preexisting registration is not wholly new.
        if sources.iter().any(|key| before.entries.contains_key(key)) {
            continue;
        }

        let unchanged = sources.iter().all(|key| {
            match (current.entries.get(key), after.entries.get(key)) {
                (Some(observed), Some(expected)) => observed == expected,
                _ => false,
            }
        });
        if !unchanged {
            // Changed metadata or a source missing from the later observation
            // is never a new registration.
            continue;
        }

        validate_candidate_text("registration name", &app.name, MAX_NAME_LEN)?;
        validate_candidate_text("registration publisher", &app.publisher, MAX_PUBLISHER_LEN)?;
        validate_candidate_text("registration version", &app.version, MAX_VERSION_LEN)?;
        validate_candidate_text("registration location", &app.location, MAX_LOCATION_LEN)?;
        for key in &sources {
            validate_candidate_text("canonical registry key", key, MAX_REGISTRY_KEY_LEN)?;
        }

        candidates.push(InstallRegistrationCandidate {
            registration_id: sources[0].clone(),
            sources,
            name: app.name.clone(),
            publisher: app.publisher.clone(),
            version: app.version.clone(),
            location: app.location.clone(),
        });
    }

    candidates.sort_by(|left, right| {
        left.registration_id
            .cmp(&right.registration_id)
            .then_with(|| left.sources.cmp(&right.sources))
    });

    if candidates
        .windows(2)
        .any(|pair| pair[0].registration_id == pair[1].registration_id)
    {
        return Err("ambiguous new registrations share a registration id".to_string());
    }

    if candidates.len() > MAX_INSTALL_CANDIDATES {
        return Err(format!(
            "new registration candidates exceed the limit of {MAX_INSTALL_CANDIDATES}: {} found",
            candidates.len()
        ));
    }

    Ok((raw_current, candidates))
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

    fn evidence(apps: Vec<App>) -> RegistryEvidence {
        RegistryEvidence::from_raw_report(&raw_report(apps), MAX_REGISTRY_ENTRIES)
            .expect("valid raw evidence")
    }

    fn empty_evidence() -> RegistryEvidence {
        RegistryEvidence {
            entries: BTreeMap::new(),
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

    #[test]
    fn returns_only_wholly_new_registrations() {
        let before = evidence(vec![app("Preexisting", "HKLM/64/Software/Preexisting")]);

        let mut established_after = app("Established", "HKLM/64/Software/Established");
        established_after.version = "2.0.0".to_string();
        let after = evidence(vec![
            app("Preexisting", "HKLM/64/Software/Preexisting"),
            established_after,
            app("Brand", "HKCU/32/Software/Brand"),
        ]);

        let current = raw_report(vec![
            app("Preexisting", "HKLM/64/Software/Preexisting"),
            app("Established", "HKLM/64/Software/Established"),
            app("Brand", "HKCU/32/Software/Brand"),
            app("Vanished", "HKLM/64/Software/Vanished"),
        ]);

        let (normalized, candidates) =
            newly_registered_candidates(&before, &after, current).expect("valid observation");

        assert_eq!(normalized.apps.len(), 4, "the normalized report is returned");
        assert_eq!(candidates.len(), 1, "only the wholly new app is a candidate");
        let candidate = &candidates[0];
        assert_eq!(candidate.registration_id, "hkcu/32/software/brand");
        assert_eq!(
            candidate.sources,
            vec!["hkcu/32/software/brand".to_string()]
        );
        assert_eq!(candidate.name, "Brand");
        assert_eq!(candidate.publisher, "Example Publisher");
        assert_eq!(candidate.version, "1.2.3");
        assert_eq!(candidate.location, r"C:\Synthetic\App");
    }

    #[test]
    fn merges_multiple_views_and_skips_partially_preexisting_groups() {
        let before = evidence(vec![app("Partial", "HKLM/64/Software/Partial")]);
        let after = evidence(vec![
            app("Merged", "HKLM/32/Software/Merged"),
            app("Merged", "HKLM/64/Software/Merged"),
            app("Partial", "HKLM/32/Software/Partial"),
            app("Partial", "HKLM/64/Software/Partial"),
        ]);
        let current = raw_report(vec![
            app("Merged", "HKLM/32/Software/Merged"),
            app("Merged", "HKLM/64/Software/Merged"),
            app("Partial", "HKLM/32/Software/Partial"),
            app("Partial", "HKLM/64/Software/Partial"),
        ]);

        let (normalized, candidates) =
            newly_registered_candidates(&before, &after, current).expect("valid observation");

        assert_eq!(
            normalized.apps.len(),
            2,
            "two views of the same app must normalize into one"
        );
        assert_eq!(
            candidates.len(),
            1,
            "a group with any preexisting source must be skipped"
        );
        assert_eq!(
            candidates[0].sources,
            vec![
                "hklm/32/software/merged".to_string(),
                "hklm/64/software/merged".to_string(),
            ],
            "multi-view sources must be canonical and sorted"
        );
        assert_eq!(candidates[0].registration_id, "hklm/32/software/merged");
        assert_eq!(candidates[0].sources[0], candidates[0].registration_id);
    }

    #[test]
    fn rejects_warning_or_ambiguous_raw_reports_and_skips_stale_metadata() {
        let empty = empty_evidence();
        let after = evidence(vec![app("Fresh", "HKLM/64/Software/Fresh")]);

        let mut warned = raw_report(vec![app("Fresh", "HKLM/64/Software/Fresh")]);
        warned.warnings.push("synthetic warning".to_string());
        let error = newly_registered_candidates(&empty, &after, warned)
            .err().expect("warnings must be rejected");
        assert!(error.contains("warning"), "unexpected error: {error}");

        let mut ambiguous = app("Fresh", "HKLM/64/Software/Fresh");
        ambiguous
            .sources
            .push("HKCU/32/Software/Fresh".to_string());
        let error = newly_registered_candidates(&empty, &after, raw_report(vec![ambiguous]))
            .err().expect("multi-source raw reports must be rejected");
        assert!(error.contains("exactly one"), "unexpected error: {error}");

        let (_normalized, candidates) = newly_registered_candidates(
            &empty,
            &after,
            raw_report(vec![app("Fresh", "HKLM/64/Software/Fresh")]),
        )
        .expect("matching metadata is a candidate");
        assert_eq!(candidates.len(), 1);

        let mut stale_after = app("Fresh", "HKLM/64/Software/Fresh");
        stale_after.version = "3.0.0".to_string();
        let (normalized, candidates) = newly_registered_candidates(
            &empty,
            &evidence(vec![stale_after]),
            raw_report(vec![app("Fresh", "HKLM/64/Software/Fresh")]),
        )
        .expect("stale metadata is skipped, not an error");
        assert!(
            candidates.is_empty(),
            "metadata that no longer matches the later observation must be skipped"
        );
        assert_eq!(normalized.apps[0].version, "1.2.3");
    }

    #[test]
    fn rejects_control_characters_in_candidate_fields_and_sources() {
        let empty = empty_evidence();

        let mut tainted_after = app("Tainted", "HKLM/64/Software/Tainted");
        tainted_after.publisher = "Bad\u{7}Publisher".to_string();
        let after = evidence(vec![tainted_after]);
        let mut tainted_current = app("Tainted", "HKLM/64/Software/Tainted");
        tainted_current.publisher = "Bad\u{7}Publisher".to_string();
        let error = newly_registered_candidates(&empty, &after, raw_report(vec![tainted_current]))
            .err().expect("control characters in display fields must be rejected");
        assert!(error.contains("control"), "unexpected error: {error}");

        let tainted_source = "HKLM/64/Software/Tainted\u{1}Key";
        let after = evidence(vec![app("Tainted", tainted_source)]);
        let error = newly_registered_candidates(
            &empty,
            &after,
            raw_report(vec![app("Tainted", tainted_source)]),
        )
        .err().expect("control characters in sources must be rejected");
        assert!(error.contains("control"), "unexpected error: {error}");
    }

    #[test]
    fn excludes_groups_that_lost_a_view_after_observation(){
        let before=evidence(vec![app("Partial","HKLM/64/Software/Partial")]);
        let after=evidence(vec![app("Partial","HKLM/32/Software/Partial"),app("Partial","HKLM/64/Software/Partial"),app("New","HKLM/32/Software/New"),app("New","HKLM/64/Software/New")]);
        let (_,candidates)=newly_registered_candidates(&before,&after,raw_report(vec![app("Partial","HKLM/32/Software/Partial"),app("New","HKLM/32/Software/New")])).unwrap();
        assert!(candidates.is_empty());
    }

    #[test]
    fn fails_closed_when_wholly_new_candidate_limit_exceeded(){
        let make=|| (0..=MAX_INSTALL_CANDIDATES).map(|i| app(&format!("App{i}"),&format!("HKCU/64/Test/App{i}"))).collect::<Vec<_>>();
        assert!(newly_registered_candidates(&empty_evidence(),&evidence(make()),raw_report(make())).is_err());
    }
}
