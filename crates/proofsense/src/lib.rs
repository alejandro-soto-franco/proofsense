//! proofsense: proof-linting against reviewable literature.
//!
//! This library exposes the orchestrator's building blocks so both the
//! `proofsense` binary and the integration tests can use them.

pub mod entail;
pub mod hash;
pub mod ingest;
pub mod lean;
pub mod locator;
pub mod manifest;
pub mod report;
pub mod structure;
pub mod verdict;

use anyhow::Context;
use entail::{Entailment, LlmEntailment, StubEntailment};
use manifest::Manifest;
use report::{Report, RunInfo, SourceInfo};
use std::path::Path;
use verdict::{classify, Defect, Relation, TrustRung, Verdict};

/// What a warrant's locator resolved to, with no Lean and no judge involved.
#[derive(Debug, Clone)]
pub struct Resolution {
    pub decl: String,
    pub source_id: String,
    pub locator: String,
    /// The resolved passage's own locator, absent when nothing matched.
    pub resolved: Option<String>,
    /// Size of the resolved passage in characters, which is the operand the
    /// judge would be handed.
    pub chars: usize,
    /// First line of the resolved passage, for eyeballing that a locator
    /// points where its author meant.
    pub head: String,
}

/// Resolve every warrant's locator against its source and report what was
/// hit, without spawning Lean, calling a judge, or touching the network.
///
/// A warrant pointing at the wrong passage produces a verdict about the wrong
/// theorem, and no amount of judging recovers from that. Checking resolution
/// on its own needs neither a Lean toolchain nor an API key, so it can gate a
/// manifest before any expensive step runs.
pub fn resolve_manifest(manifest_path: &Path) -> anyhow::Result<Vec<Resolution>> {
    let raw = std::fs::read_to_string(manifest_path)
        .with_context(|| format!("reading manifest {}", manifest_path.display()))?;
    let manifest: Manifest = serde_json::from_str(&raw)
        .with_context(|| format!("parsing manifest JSON {}", manifest_path.display()))?;
    let manifest_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));

    let mut loaded: std::collections::HashMap<String, Vec<ingest::Passage>> =
        std::collections::HashMap::new();
    for source in &manifest.sources {
        let path = if source.content_list.is_absolute() {
            source.content_list.clone()
        } else {
            manifest_dir.join(&source.content_list)
        };
        let (passages, _) = ingest::load_source(&path)?;
        anyhow::ensure!(
            loaded.insert(source.id.clone(), passages).is_none(),
            "duplicate source_id {:?}",
            source.id
        );
    }

    manifest
        .warrants
        .iter()
        .map(|warrant| {
            let passages = loaded.get(&warrant.source_id).with_context(|| {
                format!(
                    "warrant for {:?} cites unknown source_id {:?}",
                    warrant.decl, warrant.source_id
                )
            })?;
            let hit = locator::resolve_checked(passages, &warrant.locator)?;
            Ok(Resolution {
                decl: warrant.decl.clone(),
                source_id: warrant.source_id.clone(),
                locator: warrant.locator.clone(),
                resolved: hit.map(|p| p.locator.clone()),
                chars: hit.map_or(0, |p| p.text.chars().count()),
                head: hit.map_or_else(String::new, |p| {
                    p.text.lines().next().unwrap_or_default().to_string()
                }),
            })
        })
        .collect()
}

/// Run the full pipeline (ingest -> resolve -> Lean bridge -> entailment ->
/// verdict) for every warrant in `manifest_path`, returning a [`Report`]
/// carrying one [`Verdict`] per warrant plus what was read and what judged
/// it.
///
/// - `lean_info_override`: when `Some(path)`, a matching warrant's
///   [`lean::LeanDeclInfo`] is parsed from that single captured JSON file
///   (via [`lean::parse_decl_info`]) instead of spawning the Lean exe. When
///   `None`, [`lean::extract_decl`] is invoked in `lean_dir`, per warrant,
///   using the manifest's `subject_imports`.
/// - `stub`: when `true`, entailment uses the deterministic
///   [`StubEntailment`] test double; when `false`, it uses
///   [`LlmEntailment::from_env`] (a real network call, itself gated behind
///   `PROOFSENSE_ENABLE_LLM` so it never fires unless explicitly enabled).
///
/// Trust rung per warrant: a locator that fails to resolve to any passage
/// yields [`TrustRung::Bare`] (a citation only, see the labelling rule in
/// `verdict.rs`); otherwise the two directional entailment answers are
/// combined into a [`Relation`], and the rung comes from
/// [`classify`]`(warrant.claim, relation)`.
pub fn run_check(
    manifest_path: &Path,
    lean_info_override: Option<&Path>,
    lean_dir: &Path,
    stub: bool,
) -> anyhow::Result<Report> {
    anyhow::ensure!(
        stub || lean_info_override.is_none(),
        "captured --lean-info is permitted only with --stub (offline diagnostic mode)"
    );
    let entailment: Box<dyn Entailment> = if stub {
        Box::new(StubEntailment::default())
    } else {
        Box::new(LlmEntailment::from_env()?)
    };
    run_check_with(
        manifest_path,
        lean_info_override,
        lean_dir,
        entailment.as_ref(),
    )
}

/// Core of [`run_check`], with the entailment backend supplied by the caller.
///
/// Exposed so tests can drive the pipeline with a backend the stub cannot
/// impersonate. [`entail::StubEntailment`] is symmetric by construction, so
/// without this seam nothing can tell a correct direction order from a
/// transposed one. Not part of the supported API.
#[doc(hidden)]
pub fn run_check_with(
    manifest_path: &Path,
    lean_info_override: Option<&Path>,
    lean_dir: &Path,
    entailment: &dyn Entailment,
) -> anyhow::Result<Report> {
    let raw = std::fs::read_to_string(manifest_path)
        .with_context(|| format!("reading manifest {}", manifest_path.display()))?;
    let manifest: Manifest = serde_json::from_str(&raw)
        .with_context(|| format!("parsing manifest JSON {}", manifest_path.display()))?;
    let manifest_sha256 = hash::sha256_hex(raw.as_bytes());

    // Paths inside the manifest (e.g. each source's `content_list`) are
    // resolved relative to the manifest file's own directory, not the
    // process's current directory. This keeps a manifest portable: it works
    // identically whether invoked from the crate root (as `cargo test`
    // does) or from the workspace root (as `cargo run` does).
    let manifest_dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));

    // The backend supplies its self-reported identity, not an authenticated attestation.
    let judge = entailment.describe();
    // Fixture data and lexical/test backends never award semantic evidence.
    anyhow::ensure!(
        lean_info_override.is_none() || judge.kind != "llm",
        "captured declaration cannot run a live LLM judge"
    );
    let evidence_eligible = lean_info_override.is_none() && judge.kind == "llm";

    // Load each source's passages once, keyed by id, rather than per
    // warrant, and record what was actually read.
    let mut sources: Vec<SourceInfo> = Vec::new();
    let mut loaded: std::collections::HashMap<String, Vec<ingest::Passage>> =
        std::collections::HashMap::new();
    for source in &manifest.sources {
        let content_list_path = if source.content_list.is_absolute() {
            source.content_list.clone()
        } else {
            manifest_dir.join(&source.content_list)
        };
        let bytes = std::fs::read(&content_list_path)
            .with_context(|| format!("reading content_list {}", content_list_path.display()))?;
        let (passages, format) = ingest::parse_source_bytes(&content_list_path, &bytes)?;
        sources.push(SourceInfo {
            id: source.id.clone(),
            content_list_sha256: hash::sha256_hex(&bytes),
            passage_count: passages.len(),
            format: format.as_str(),
        });
        anyhow::ensure!(
            loaded.insert(source.id.clone(), passages).is_none(),
            "duplicate source_id {:?}",
            source.id
        );
    }

    // Validate every citation target before the first potential live model call.
    for warrant in &manifest.warrants {
        let passages = loaded.get(&warrant.source_id).with_context(|| {
            format!(
                "warrant for {:?} cites unknown source_id {:?}",
                warrant.decl, warrant.source_id
            )
        })?;
        locator::resolve_checked(passages, &warrant.locator)?;
    }
    // The fixture is a snapshot, not a different file read for each warrant.
    let captured = if let Some(path) = lean_info_override {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("reading lean-info override {}", path.display()))?;
        let info = lean::parse_decl_info(raw.trim())?;
        for warrant in &manifest.warrants {
            anyhow::ensure!(
                info.decl == warrant.decl,
                "declaration identity mismatch: warrant {:?}, declaration info {:?}",
                warrant.decl,
                info.decl
            );
        }
        Some(info)
    } else {
        None
    };

    let mut verdicts = Vec::with_capacity(manifest.warrants.len());
    let mut judge_checks = 0usize;
    for warrant in &manifest.warrants {
        let passages = loaded.get(&warrant.source_id).with_context(|| {
            format!(
                "warrant for {:?} cites unknown source_id {:?}",
                warrant.decl, warrant.source_id
            )
        })?;
        let resolved = locator::resolve_checked(passages, &warrant.locator)?;

        let lean_info = match &captured {
            Some(info) => info.clone(),
            None => lean::extract_decl(lean_dir, &warrant.decl, &manifest.subject_imports)?,
        };
        anyhow::ensure!(
            lean_info.decl == warrant.decl,
            "declaration identity mismatch: warrant {:?}, declaration info {:?}",
            warrant.decl,
            lean_info.decl
        );
        let decl_info_sha256 = hash::sha256_hex(&serde_json::to_vec(&lean_info)?);
        let spaces = resolved.map(|passage| {
            structure::compare(&passage.text, &lean_info.type_pp, &manifest.space_map)
        });

        let (
            raw_relation,
            source_entails_decl,
            decl_entails_source,
            target_passage,
            passage_sha256,
        ) = match resolved {
            Some(passage) => {
                let check = entailment.check(&passage.text, &lean_info.type_english)?;
                judge_checks += 1;
                let relation = Relation::derive(
                    &check.source_entails_decl,
                    &check.decl_entails_source,
                    entailment.confidence_floor(),
                );
                (
                    relation,
                    Some(check.source_entails_decl),
                    Some(check.decl_entails_source),
                    passage.text.clone(),
                    Some(hash::sha256_hex(passage.text.as_bytes())),
                )
            }
            // No passage resolved, so there is nothing to derive a
            // relation from and the warrant stays a bare citation.
            None => (Relation::Undetermined, None, None, String::new(), None),
        };

        let diagnostic_relation =
            (!evidence_eligible && source_entails_decl.is_some()).then_some(raw_relation);
        let relation = if evidence_eligible {
            raw_relation
        } else {
            Relation::Undetermined
        };
        let (trust_rung, defect): (TrustRung, Option<Defect>) = if source_entails_decl.is_some() {
            classify(warrant.claim, relation)
        } else {
            (TrustRung::Bare, None)
        };

        verdicts.push(Verdict {
            decl: warrant.decl.clone(),
            source_id: warrant.source_id.clone(),
            locator: warrant.locator.clone(),
            claim: warrant.claim,
            relation,
            diagnostic_relation,
            trust_rung,
            defect,
            source_entails_decl,
            decl_entails_source,
            decl_axioms: lean_info.axioms.clone(),
            sorry_free: lean_info.sorry_free,
            passage_sha256,
            machine_english: lean_info.type_english,
            lean_type_pp: lean_info.type_pp,
            decl_info_sha256,
            target_passage,
            spaces,
        });
    }

    let (lean_toolchain, subject, lean_packages) = if lean_info_override.is_some() {
        (None, None, Vec::new())
    } else {
        report::read_lean_provenance(lean_dir, &manifest.subject_imports)
    };

    Ok(Report {
        schema: report::SCHEMA,
        proofsense_version: env!("CARGO_PKG_VERSION"),
        run: RunInfo {
            manifest_sha256,
            judge_checks,
            decl_info_origin: if lean_info_override.is_some() {
                "captured_fixture"
            } else {
                "live_lean"
            },
            lean_toolchain,
            subject,
            lean_packages,
        },
        judge,
        sources,
        verdicts,
    })
}

/// Test-mode entry point: always bypasses the Lean-exe spawn by parsing
/// `lean_info_override` (a captured [`lean::LeanDeclInfo`] JSON fixture),
/// so it never spawns `lake` or touches the network; `stub=false` is rejected.
/// This is what `end_to_end_stub_produces_a_symmetric_relation` calls.
pub fn run_check_for_test(
    manifest: &Path,
    lean_info_override: &Path,
    stub: bool,
) -> anyhow::Result<Report> {
    run_check(manifest, Some(lean_info_override), Path::new("lean"), stub)
}
