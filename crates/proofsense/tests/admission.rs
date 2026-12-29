use proofsense::{
    entail::{Entailment, RelationCheck},
    ingest::{self, Passage},
    locator,
    report::JudgeInfo,
    verdict::{Directional, Relation, TrustRung},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct FixtureDir(PathBuf);
impl FixtureDir {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "proofsense-admission-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, contents).unwrap();
        p
    }
}
impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn ambiguous_locators_never_pick_a_first_passage() {
    let p = vec![
        Passage {
            locator: "1.1 Thm 1".into(),
            text: "first".into(),
            latex_math: Vec::new(),
        },
        Passage {
            locator: "§1.1 theorem 1".into(),
            text: "second".into(),
            latex_math: Vec::new(),
        },
    ];
    assert!(locator::resolve_checked(&p, "1.1 thm 1")
        .unwrap_err()
        .to_string()
        .contains("ambiguous"));
    assert!(locator::resolve(&p, "1.1 theorem 1").is_none());
    assert!(locator::resolve_checked(&p, "§ ").is_err());
    let blank = [Passage {
        locator: "2.1".into(),
        text: " ".into(),
        latex_math: Vec::new(),
    }];
    assert!(locator::resolve_checked(&blank, "2.1").unwrap().is_none());
}

#[test]
fn duplicate_sources_rejected_before_judging() {
    let d = FixtureDir::new();
    d.write(
        "source.md",
        "1.1 First\nSynthetic body.\n2.1 Second\nSynthetic body.\n",
    );
    let m=d.write("manifest.json",r#"{"subject_imports":["Synthetic"],"sources":[{"id":"a","content_list":"source.md"},{"id":"a","content_list":"source.md"}],"warrants":[{"decl":"Synthetic.decl","source_id":"a","locator":"1.1"}]}"#);
    assert!(proofsense::resolve_manifest(&m)
        .unwrap_err()
        .to_string()
        .contains("duplicate source_id"));
    let e = proofsense::run_check_for_test(
        &m,
        Path::new("tests/fixtures/synthetic/equivalent.leaninfo.json"),
        true,
    )
    .unwrap_err();
    assert!(e.to_string().contains("duplicate source_id"));
}

#[test]
fn exact_snapshot_parser_never_rereads_path() {
    let d = FixtureDir::new();
    let p = d.write("source.md", "1.1 New\nChanged bytes.\n2.1 Other\nOther.\n");
    let snapshot = b"1.1 Old\nOriginal bytes.\n2.1 Other\nOther.\n";
    let (passages, format) = ingest::parse_source_bytes(&p, snapshot).unwrap();
    assert_eq!(format.as_str(), "markdown");
    assert!(locator::resolve_checked(&passages, "1.1")
        .unwrap()
        .unwrap()
        .text
        .contains("Original bytes"));
    assert!(!locator::resolve_checked(&passages, "1.1")
        .unwrap()
        .unwrap()
        .text
        .contains("Changed bytes"));
}

#[test]
fn mismatched_decl_info_is_rejected_before_backend() {
    struct Never;
    impl Entailment for Never {
        fn check(&self, _: &str, _: &str) -> anyhow::Result<RelationCheck> {
            panic!("judge must not be called for mismatched declaration");
        }
        fn confidence_floor(&self) -> f32 {
            0.5
        }
        fn describe(&self) -> JudgeInfo {
            JudgeInfo {
                kind: "stub",
                model: None,
                effort: None,
                confidence_floor: 0.5,
                prompt_sha256: None,
            }
        }
    }
    let e = proofsense::run_check_with(
        Path::new("tests/fixtures/synthetic-manifest.json"),
        Some(Path::new("tests/fixtures/interior_h2.leaninfo.json")),
        Path::new("lean"),
        &Never,
    )
    .unwrap_err();
    assert!(e.to_string().contains("declaration identity mismatch"));
}

#[test]
fn captured_fixture_cannot_trigger_live_judge_or_claim_lean_provenance() {
    let manifest = Path::new("tests/fixtures/synthetic-manifest.json");
    let fixture = Path::new("tests/fixtures/synthetic/equivalent.leaninfo.json");
    let e = proofsense::run_check_for_test(manifest, fixture, false).unwrap_err();
    assert!(e.to_string().contains("captured"));
    let report = proofsense::run_check_for_test(manifest, fixture, true).unwrap();
    let v = &report.verdicts[0];
    assert_eq!(report.run.decl_info_origin, "captured_fixture");
    assert_eq!(report.run.judge_checks, 1);
    assert!(
        report.run.lean_toolchain.is_none()
            && report.run.subject.is_none()
            && report.run.lean_packages.is_empty()
    );
    assert_eq!(v.relation, Relation::Undetermined);
    assert_eq!(v.diagnostic_relation, Some(Relation::Equivalent));
    assert_eq!(v.trust_rung, TrustRung::Targeted);
    assert!(v.defect.is_none());
    let info =
        proofsense::lean::parse_decl_info(&std::fs::read_to_string(fixture).unwrap()).unwrap();
    assert_eq!(
        v.decl_info_sha256,
        proofsense::hash::sha256_hex(&serde_json::to_vec(&info).unwrap())
    );
    assert_eq!(v.lean_type_pp, info.type_pp);
}

#[test]
fn malformed_confidence_cannot_promote_relation() {
    let dir = |confidence: f32| Directional {
        holds: true,
        confidence,
        rationale: "test".into(),
    };
    for c in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 1.1] {
        assert_eq!(
            Relation::derive(&dir(c), &dir(1.0), 0.5),
            Relation::Undetermined
        );
        assert_eq!(
            Relation::derive(&dir(1.0), &dir(c), 0.5),
            Relation::Undetermined
        );
        assert_eq!(
            Relation::derive(&dir(1.0), &dir(1.0), c),
            Relation::Undetermined
        );
    }
}
