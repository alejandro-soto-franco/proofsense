use proofsense::entail::{Entailment, RelationCheck};
use proofsense::verdict::{Directional, Relation};

#[test]
fn ingest_groups_section_passages() {
    let p = proofsense::ingest::load_passages(std::path::Path::new(
        "tests/fixtures/elliptic-synthetic.content_list.json",
    ))
    .unwrap();
    assert!(p.iter().any(|x| x.locator.contains("6.3.1")));
    let s = p.iter().find(|x| x.locator.contains("6.3.1")).unwrap();
    assert!(!s.text.is_empty());
}

#[test]
fn resolve_section_locator() {
    let p = proofsense::ingest::load_passages(std::path::Path::new(
        "tests/fixtures/elliptic-synthetic.content_list.json",
    ))
    .unwrap();
    let hit = proofsense::locator::resolve(&p, "§6.3.1").expect("resolved");
    assert!(hit.locator.contains("6.3.1"));
}

#[test]
fn parse_lean_decl_info() {
    let s = std::fs::read_to_string("tests/fixtures/interior_h2.leaninfo.json").unwrap();
    let info = proofsense::lean::parse_decl_info(s.trim()).unwrap();
    assert_eq!(info.decl, "EllipticPdes.Regularity.interior_H2_estimate");
    assert!(info.sorry_free);
    assert!(!info.type_english.is_empty());
}

#[test]
fn stub_answers_both_directions_identically() {
    use proofsense::entail::StubEntailment;
    let check = StubEntailment::default()
        .check(
            "the second weak derivatives exist in L^2 with the bound",
            "for every compact set the second weak derivative exists in L^2 ...",
        )
        .unwrap();
    assert!(check.source_entails_decl.holds);
    assert_eq!(
        check.source_entails_decl.holds,
        check.decl_entails_source.holds
    );
    assert!(check.source_entails_decl.rationale.starts_with("stub:"));
}

/// The stub computes symmetric lexical overlap, so it cannot see a one-sided
/// relation. Its floor is zero because its confidence is an overlap ratio
/// rather than a calibrated probability.
#[test]
fn stub_can_only_produce_equivalent_or_divergent() {
    use proofsense::entail::StubEntailment;

    let stub = StubEntailment::default();
    assert_eq!(stub.confidence_floor(), 0.0);

    for (passage, english) in [
        (
            "the second weak derivatives exist in L^2 with the bound",
            "for every compact set the second weak derivative exists in L^2 ...",
        ),
        ("completely unrelated text about cats", "elliptic operators"),
    ] {
        let check = stub.check(passage, english).unwrap();
        let relation = Relation::derive(
            &check.source_entails_decl,
            &check.decl_entails_source,
            stub.confidence_floor(),
        );
        assert!(
            matches!(relation, Relation::Equivalent | Relation::Divergent),
            "stub produced {relation}"
        );
    }
}

#[test]
fn end_to_end_stub_produces_a_symmetric_relation() {
    let report = proofsense::run_check_for_test(
        std::path::Path::new("tests/fixtures/manifest.json"),
        std::path::Path::new("tests/fixtures/interior_h2.leaninfo.json"),
        /*stub=*/ true,
    )
    .unwrap();
    assert_eq!(report.verdicts.len(), 1);
    assert_eq!(
        report.verdicts[0].decl,
        "EllipticPdes.Regularity.interior_H2_estimate"
    );
    assert!(
        matches!(
            report.verdicts[0].diagnostic_relation.unwrap(),
            Relation::Equivalent | Relation::Divergent
        ),
        "the stub cannot see a one-sided relation, got {}",
        report.verdicts[0].diagnostic_relation.unwrap()
    );
    assert_eq!(report.verdicts[0].relation, Relation::Undetermined);
}

#[test]
fn the_report_pins_what_was_read_and_what_judged() {
    let report = proofsense::run_check_for_test(
        std::path::Path::new("tests/fixtures/manifest.json"),
        std::path::Path::new("tests/fixtures/interior_h2.leaninfo.json"),
        /*stub=*/ true,
    )
    .unwrap();

    assert_eq!(report.schema, "proofsense.report/2");
    assert_eq!(report.run.decl_info_origin, "captured_fixture");
    assert!(report.run.subject.is_none());
    assert!(report.run.lean_packages.is_empty());
    assert_eq!(report.judge.kind, "stub");
    assert_eq!(report.run.manifest_sha256.len(), 64);
    assert_eq!(report.sources.len(), 1);
    assert_eq!(report.sources[0].id, "synthetic-elliptic-fixture");
    assert_eq!(report.sources[0].content_list_sha256.len(), 64);
    assert!(report.sources[0].passage_count >= 1);
    assert_eq!(
        report.verdicts[0].passage_sha256.as_ref().map(|h| h.len()),
        Some(64)
    );
    assert!(!report.verdicts[0].decl_axioms.is_empty());
    assert!(report.verdicts[0].sorry_free);
}

fn answer(holds: bool) -> Directional {
    Directional {
        holds,
        confidence: 1.0,
        rationale: "fake".to_string(),
    }
}

/// A deliberately asymmetric backend. The stub cannot be one, so this is the
/// only thing in the suite that can catch a transposed direction order.
///
/// It pins both halves of that order. The assertions inside `check` pin the
/// *operands*, so swapping the orchestrator's call to
/// `check(machine_english, passage)` fails here rather than silently
/// recording direction B's answer under `source_entails_decl`. The
/// asymmetric answers pin the *results*, so swapping the arguments to
/// `Relation::derive` flips the two tests below.
struct OneWay {
    source_entails_decl: bool,
    decl_entails_source: bool,
}

impl Entailment for OneWay {
    fn check(&self, passage: &str, machine_english: &str) -> anyhow::Result<RelationCheck> {
        assert!(
            passage.contains("THEOREM 1"),
            "operands transposed: the passage slot received {passage:?}"
        );
        assert!(
            machine_english.starts_with("for all"),
            "operands transposed: the machine-English slot received {machine_english:?}"
        );
        Ok(RelationCheck {
            source_entails_decl: answer(self.source_entails_decl),
            decl_entails_source: answer(self.decl_entails_source),
        })
    }
    fn confidence_floor(&self) -> f32 {
        0.0
    }

    /// A test double, and never allowed to masquerade as an LLM judge in a
    /// report.
    fn describe(&self) -> proofsense::report::JudgeInfo {
        proofsense::report::JudgeInfo {
            kind: "stub",
            model: None,
            effort: None,
            confidence_floor: 0.0,
            prompt_sha256: None,
        }
    }
}

fn run_one_way(
    source_entails_decl: bool,
    decl_entails_source: bool,
) -> proofsense::verdict::Verdict {
    let backend = OneWay {
        source_entails_decl,
        decl_entails_source,
    };
    let mut report = proofsense::run_check_with(
        std::path::Path::new("tests/fixtures/manifest.json"),
        Some(std::path::Path::new(
            "tests/fixtures/interior_h2.leaninfo.json",
        )),
        std::path::Path::new("lean"),
        &backend,
    )
    .unwrap();
    report.verdicts.remove(0)
}

/// Source entails the declaration but not the reverse: the declaration is a
/// special case of the cited theorem. Transposing the two directions at the
/// call site would report Overclaimed here instead.
#[test]
fn a_declaration_weaker_than_its_source_reports_understated() {
    let v = run_one_way(true, false);
    assert_eq!(v.diagnostic_relation, Some(Relation::DeclSpecialises));
    assert_eq!(v.relation, Relation::Undetermined);
    assert_eq!(v.defect, None);
}

/// The mirror case. Together these two pin the direction wiring in lib.rs,
/// not merely `Relation::derive`, which Task 2 already covers.
#[test]
fn a_declaration_stronger_than_its_source_reports_overclaimed() {
    let v = run_one_way(false, true);
    assert_eq!(v.diagnostic_relation, Some(Relation::DeclExceeds));
    assert_eq!(v.relation, Relation::Undetermined);
    assert_eq!(v.defect, None);
}

/// A `Prop` hypothesis the statement actually uses must be *bound* in the
/// rendering. Dropping its name, as the implication reading does, would leave
/// that name free in the English and the rendering would no longer be a
/// faithful reading of the term. A hypothesis the statement does not use still
/// reads as a plain implication.
#[test]
fn dependent_prop_hypotheses_are_bound_not_elided() {
    let s = std::fs::read_to_string("tests/fixtures/interior_h2.leaninfo.json").unwrap();
    let info = proofsense::lean::parse_decl_info(s.trim()).unwrap();
    let english = &info.type_english;

    // `hOm` is projected later in the statement, so it must be named.
    assert!(
        english.contains("for all h\u{3a9}m :"),
        "a used Prop hypothesis was elided, leaving its name free: {english}"
    );
    // Openness of the domain is never referred to again, so it stays an implication.
    assert!(
        english.contains("if \u{3a9} is open, then"),
        "an unused Prop hypothesis should still read as an implication: {english}"
    );
    // No bare projection off a name that was never introduced.
    assert!(
        !english.contains(", \u{2016}h\u{3a9}m"),
        "found a projection off an unbound hypothesis: {english}"
    );
}

/// Resolution is checkable on its own, with no Lean toolchain and no judge.
/// A warrant pointing at the wrong passage yields a verdict about the wrong
/// theorem, so this is the cheapest gate a manifest can carry.
#[test]
fn resolve_manifest_reports_what_each_warrant_hit() {
    let resolutions =
        proofsense::resolve_manifest(std::path::Path::new("tests/fixtures/manifest.json")).unwrap();

    assert_eq!(resolutions.len(), 1);
    let r = &resolutions[0];
    assert_eq!(r.decl, "EllipticPdes.Regularity.interior_H2_estimate");
    assert_eq!(r.resolved.as_deref(), Some("6.3.1"));
    assert!(r.chars > 0);
    assert!(!r.head.is_empty());
}

#[test]
fn resolve_manifest_reports_a_miss_rather_than_failing() {
    let resolutions = proofsense::resolve_manifest(std::path::Path::new(
        "tests/fixtures/synthetic-manifest-unresolved.json",
    ))
    .unwrap();

    assert!(resolutions.iter().any(|r| r.resolved.is_none()));
    // A miss carries no operand, so nothing downstream can mistake it for a
    // resolved passage.
    for r in resolutions.iter().filter(|r| r.resolved.is_none()) {
        assert_eq!(r.chars, 0);
        assert!(r.head.is_empty());
    }
}
