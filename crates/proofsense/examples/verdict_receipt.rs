//! Exhaustive bounded confidence/boolean relation and rung receipt.
use proofsense::manifest::Claim;
use proofsense::verdict::{classify, Directional, Relation};
fn main() {
    let conf = [
        f32::NAN,
        f32::NEG_INFINITY,
        -0.1,
        0.0,
        0.25,
        0.5,
        0.75,
        1.0,
        1.1,
        f32::INFINITY,
    ];
    for (i, &a) in conf.iter().enumerate() {
        for (j, &b) in conf.iter().enumerate() {
            for (k, &floor) in conf.iter().enumerate() {
                for s in [false, true] {
                    for d in [false, true] {
                        let dir = |holds, confidence| Directional {
                            holds,
                            confidence,
                            rationale: "finite fixture".into(),
                        };
                        let r = Relation::derive(&dir(s, a), &dir(d, b), floor);
                        for (claim_code, claim) in [(0, Claim::Formalises), (1, Claim::FollowsFrom)]
                        {
                            let (rung, defect) = classify(claim, r);
                            let code = 2 * (s as u8) + (d as u8);
                            println!(
                                "{i},{j},{k},{},{},{claim_code},{code},{r},{rung},{}",
                                s as u8,
                                d as u8,
                                defect.map(|v| v.to_string()).unwrap_or_default()
                            );
                        }
                    }
                }
            }
        }
    }
}
