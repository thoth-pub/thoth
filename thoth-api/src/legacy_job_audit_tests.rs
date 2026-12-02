//! THOTH-ASYNC-01-RETIRE-01 (B3) section 7 layer 1: the legacy distribution-job
//! source audit.
//!
//! Walks every `*.rs` file of the workspace (excluding `target/` and `.git/`)
//! and fails if any non-comment line names the retired `BE-04` surface: the
//! token `distribution_job` (any case), `DistributionJob`,
//! `back_catalogue_job` or `BackCatalogueJob`. A match passes only when its
//! whole code token is an explicit (file, token) pair below, or it lies in
//! `thoth-api/src/schema.rs`, whose table and enum declarations stay until B4
//! (section 3, "Kept on purpose"). There are no other whole-file exemptions
//! except this audit file itself, which has to spell the patterns.
//!
//! Comment lines (`//`, `///`, `//!`, and block-comment lines) are exempt, so
//! doc comments may still tell the history. Any change to the lists below
//! needs review.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// This file, which must spell the patterns and the allowed tokens.
const AUDIT_FILE: &str = "thoth-api/src/legacy_job_audit_tests.rs";

/// The one file kept whole: the Diesel declarations of the three tables and
/// their enums, removed with the B4 migration.
const SCHEMA_FILE: &str = "thoth-api/src/schema.rs";

/// The reviewed (file, exact code token) pairs.
const ALLOWED: &[(&str, &str)] = &[
    // Section 4 option A: the released wire code, kept byte for byte.
    (
        "thoth-errors/src/lib.rs",
        "DISTRIBUTION_JOB_CREATION_DISABLED",
    ),
    // Section 3 item 7: the six inert MIG-01 plan and report fields.
    (
        "thoth-api/src/model/publisher_service_configuration/migration_backfill.rs",
        "distribution_jobs",
    ),
    (
        "thoth-api/src/model/publisher_service_configuration/migration_backfill.rs",
        "distribution_job_targets",
    ),
    (
        "thoth-api/src/model/publisher_service_configuration/migration_backfill.rs",
        "distribution_job_attempts",
    ),
    (
        "thoth-api/src/model/publisher_service_configuration/migration_backfill.rs",
        "expected_distribution_jobs",
    ),
    (
        "thoth-api/src/model/publisher_service_configuration/migration_backfill.rs",
        "expected_distribution_job_targets",
    ),
    (
        "thoth-api/src/model/publisher_service_configuration/migration_backfill.rs",
        "expected_distribution_job_attempts",
    ),
    // Section 4: the contract pin in the proof test file.
    (
        "thoth-api/src/legacy_job_proof_tests.rs",
        "DISTRIBUTION_JOB_CREATION_DISABLED",
    ),
    // Section 7 layer 2: the table names of the harness self-heal, which the
    // proof test's rename also uses.
    ("thoth-api/src/model/tests.rs", "distribution_job"),
    ("thoth-api/src/model/tests.rs", "distribution_job_target"),
    ("thoth-api/src/model/tests.rs", "distribution_job_attempt"),
    ("thoth-api/tests/support/mod.rs", "distribution_job"),
    ("thoth-api/tests/support/mod.rs", "distribution_job_target"),
    ("thoth-api/tests/support/mod.rs", "distribution_job_attempt"),
    // Repository guard kept unchanged (implementation handoff): the `%job%`
    // table inventory, because the tables stay until B4.
    (
        "thoth-api/src/model/publisher_service_configuration/tests.rs",
        "distribution_job",
    ),
    (
        "thoth-api/src/model/publisher_service_configuration/tests.rs",
        "distribution_job_attempt",
    ),
    (
        "thoth-api/src/model/publisher_service_configuration/tests.rs",
        "distribution_job_target",
    ),
    // Section 5: the toggle-absence test names the retired variable.
    ("src/bin/thoth.rs", "THOTH_DISTRIBUTION_JOB_CREATION"),
];

/// Files whose lines between the two markers are exempt: section 6's absence
/// list, held as one const array.
const REGION_FILES: &[&str] = &["thoth-api/src/graphql/async_job_tests.rs"];
const REGION_BEGIN: &str = "// legacy-job-audit: allow-begin";
const REGION_END: &str = "// legacy-job-audit: allow-end";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace root")
        .to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {dir:?}: {error}"))
        .map(|entry| entry.expect("a directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if path.is_dir() {
            if name != "target" && name != ".git" {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

fn is_comment(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*')
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every (byte offset, matched pattern length) of a legacy pattern in `line`.
fn matches(line: &str) -> Vec<(usize, usize)> {
    let lower = line.to_ascii_lowercase();
    let mut found = Vec::new();
    for (haystack, pattern) in [
        (lower.as_str(), "distribution_job"),
        (line, "DistributionJob"),
        (line, "back_catalogue_job"),
        (line, "BackCatalogueJob"),
    ] {
        found.extend(
            haystack
                .match_indices(pattern)
                .map(|(at, matched)| (at, matched.len())),
        );
    }
    found
}

/// The whole code token around a match.
fn token_at(line: &str, at: usize, len: usize) -> &str {
    let start = line[..at]
        .rfind(|c: char| !is_token_char(c))
        .map_or(0, |index| index + 1);
    let end = line[at + len..]
        .find(|c: char| !is_token_char(c))
        .map_or(line.len(), |index| at + len + index);
    &line[start..end]
}

/// The findings of one file, as `path:line: token` strings.
fn audit_file(relative: &str, source: &str) -> Vec<String> {
    if relative == SCHEMA_FILE || relative == AUDIT_FILE {
        return Vec::new();
    }
    let allowed: BTreeSet<&str> = ALLOWED
        .iter()
        .filter(|(file, _)| *file == relative)
        .map(|(_, token)| *token)
        .collect();
    let regions = REGION_FILES.contains(&relative);
    let mut in_region = false;
    let mut findings = Vec::new();
    for (index, line) in source.lines().enumerate() {
        if regions && line.trim() == REGION_BEGIN {
            assert!(!in_region, "{relative}: nested audit region");
            in_region = true;
            continue;
        }
        if regions && line.trim() == REGION_END {
            assert!(in_region, "{relative}: unopened audit region");
            in_region = false;
            continue;
        }
        if in_region || is_comment(line) {
            continue;
        }
        for (at, len) in matches(line) {
            let token = token_at(line, at, len);
            if !allowed.contains(token) {
                findings.push(format!("{relative}:{}: {token}", index + 1));
            }
        }
    }
    assert!(!in_region, "{relative}: unclosed audit region");
    findings
}

#[test]
fn no_runtime_or_test_code_names_the_retired_legacy_job_surface() {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    assert!(
        files
            .iter()
            .any(|path| path.ends_with("thoth-api/src/schema.rs")),
        "the walk must reach the workspace sources"
    );
    let mut findings = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(&root)
            .expect("a workspace path")
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
        findings.extend(audit_file(&relative, &source));
    }
    assert!(
        findings.is_empty(),
        "legacy distribution-job references outside the allow-list:\n{}",
        findings.join("\n")
    );
}

#[test]
fn every_allowed_pair_names_an_existing_occurrence() {
    // A stale allow-list entry would silently widen the audit, so each pair
    // must still match a code line of its file.
    let root = workspace_root();
    for (file, token) in ALLOWED {
        let source =
            fs::read_to_string(root.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"));
        let used = source.lines().filter(|line| !is_comment(line)).any(|line| {
            matches(line)
                .into_iter()
                .any(|(at, len)| token_at(line, at, len) == *token)
        });
        assert!(used, "allow-list pair ({file}, {token}) matches nothing");
    }
    for file in REGION_FILES {
        let source =
            fs::read_to_string(root.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"));
        assert_eq!(source.matches(REGION_BEGIN).count(), 1, "{file}");
        assert_eq!(source.matches(REGION_END).count(), 1, "{file}");
    }
}

#[test]
fn the_audit_flags_each_pattern_and_respects_comments_and_tokens() {
    let flagged = audit_file(
        "x.rs",
        "let a = distribution_job::table;\n\
         let b = DistributionJobKind::X;\n\
         fn back_catalogue_job() {}\n\
         type T = LatestBackCatalogueJobLoader;\n\
         const E: &str = \"THOTH_DISTRIBUTION_JOB_CREATION\";\n\
         /// distribution_job in a doc comment\n\
         // DistributionJob in a comment\n",
    );
    assert_eq!(
        flagged,
        [
            "x.rs:1: distribution_job",
            "x.rs:2: DistributionJobKind",
            "x.rs:3: back_catalogue_job",
            "x.rs:4: LatestBackCatalogueJobLoader",
            "x.rs:5: THOTH_DISTRIBUTION_JOB_CREATION",
        ]
    );
    // An allowed token in one file is still flagged in another.
    assert_eq!(
        audit_file(
            "thoth-errors/src/other.rs",
            "\"DISTRIBUTION_JOB_CREATION_DISABLED\""
        ),
        ["thoth-errors/src/other.rs:1: DISTRIBUTION_JOB_CREATION_DISABLED"]
    );
    assert!(audit_file(
        "thoth-errors/src/lib.rs",
        "\"type\": \"DISTRIBUTION_JOB_CREATION_DISABLED\""
    )
    .is_empty());
    // A longer token containing an allowed one is not allowed.
    assert_eq!(
        audit_file("thoth-api/src/model/tests.rs", "distribution_job_kind"),
        ["thoth-api/src/model/tests.rs:1: distribution_job_kind"]
    );
}
