//! Holds a build to the architecture the person approved ([`product_craft_engine::architecture`]):
//! every source file is in one of its parts, each part uses only the parts it may, and the product
//! ships only with the libraries it lists. It only reads, so it runs first and never keeps the
//! other checks from running: one round tells the builder everything there is to fix.

use super::works::some_of;
use super::*;
use product_craft_engine::architecture::{self, ArchitectureStatus, DepartureKind, Held};
use product_craft_engine::workspace::Claim;

pub struct ArchitectureCheck;

impl ArchitectureCheck {
    pub const ID: &'static str = "architecture";
}

/// Whether the text is still theirs is the person's to settle, so it never goes back to a builder.
pub(crate) const AS_APPROVED: &str = "The architecture is the one you approved";
/// Most departures a builder is asked to put right at once.
const ASKED: usize = 60;

impl Check for ArchitectureCheck {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn applies(&self, cx: &CheckCx) -> bool {
        cx.ws.manifest.architecture.is_some()
    }

    fn can_refine(&self, result: &CheckResult) -> bool {
        result.failed_claims().any(|c| c.title != AS_APPROVED)
    }

    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        let (claims, note) = judge(architecture::status(cx.ws), architecture::held(cx.ws).as_ref());
        Ok(CheckResult { claims, ..CheckResult::new(Self::ID, cx.round, true, note) })
    }
}

/// What holds of the code, and what couldn't be looked at. A claim is made only where all of it
/// was read: what no program reads isn't said to be right.
fn judge(status: ArchitectureStatus, held: Option<&Held>) -> (Vec<Claim>, String) {
    let Some(held) = held else {
        let gone = "The text you approved isn't kept with the project any more, so the code wasn't held to it. Approve .docs/architecture.md again.";
        return (vec![Claim::new(AS_APPROVED, false, gone)], gone.to_string());
    };
    let changed = ".docs/architecture.md changed after you approved it. Approve it as it is now, or put the approved one back.";
    let mut claims = vec![Claim::new(AS_APPROVED, status == ArchitectureStatus::Approved, changed)];
    let mut claim = |kind: DepartureKind, title: &str, all_read: bool| {
        let outside: Vec<String> = held.departures.iter().filter(|d| d.kind == kind).map(|d| d.text.clone()).collect();
        if !outside.is_empty() || (all_read && held.files > 0) {
            claims.push(Claim::new(title, outside.is_empty(), some_of(&outside)));
        }
    };
    claim(DepartureKind::NoPart, "Every source file is in a part of the architecture", true);
    claim(DepartureKind::Library, "It ships only with the libraries the architecture lists", held.libraries_not_read.is_empty());
    claim(DepartureKind::Uses, "Each part uses only the parts it may", held.uses_not_read.is_empty());
    let mut note = format!("{} source file(s) held to the approved .docs/architecture.md.", held.files);
    if !held.accepted.is_empty() {
        note.push_str(&format!(" {} thing(s) outside it that you accepted with it are still there.", held.accepted.len()));
    }
    let not_read = held.not_read();
    if !not_read.is_empty() {
        note.push_str(&format!(" No program reads {}: the review looks at that instead.", not_read.join(", ")));
    }
    (claims, note)
}

/// What a builder is asked when its code is outside the approved architecture; `None` when it isn't.
pub(crate) fn refine(ws: &Workspace) -> Option<String> {
    let outside = architecture::held(ws)?.departures;
    let more = outside.len().saturating_sub(ASKED);
    let mut list: String = outside.iter().take(ASKED).map(|d| format!("\n- {}", d.text)).collect();
    if more > 0 {
        list.push_str(&format!("\n- and {more} more"));
    }
    (!outside.is_empty()).then(|| {
        format!(
            "The person approved how this project is put together (.docs/architecture.md), and this is outside it:{list}\n\nMake it fit without losing what works, build again until it succeeds, and reply with 1-2 plain sentences on what you changed. {}",
            architecture::how_to_ask(None)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use product_craft_engine::architecture::Departure;

    fn titles(claims: &[Claim], passed: bool) -> Vec<&str> {
        claims.iter().filter(|c| c.passed == passed).map(|c| c.title.as_str()).collect()
    }

    #[test]
    fn a_claim_is_made_only_of_what_was_read() {
        let clean = Held { files: 12, ..Held::default() };
        let (claims, _) = judge(ArchitectureStatus::Approved, Some(&clean));
        assert_eq!((claims.len(), titles(&claims, false).len()), (4, 0));
        let part = Held { uses_not_read: vec!["C# (9 files)".into()], libraries_not_read: vec!["go.mod".into()], ..clean };
        let (claims, note) = judge(ArchitectureStatus::Approved, Some(&part));
        assert_eq!(titles(&claims, true), [AS_APPROVED, "Every source file is in a part of the architecture"]);
        assert!(note.contains("C# (9 files), the libraries in go.mod"), "{note}");
        // What is wrong is said, however little of the rest was read.
        let lodash = Departure { kind: DepartureKind::Library, key: "lodash".into(), text: "package.json asks for lodash".into() };
        let (claims, _) = judge(ArchitectureStatus::Approved, Some(&Held { departures: vec![lodash], ..part }));
        assert_eq!(titles(&claims, false), ["It ships only with the libraries the architecture lists"]);
    }

    #[test]
    fn only_what_a_builder_can_put_right_goes_back_to_it() {
        let result = |claims| CheckResult { claims, ..CheckResult::new(ArchitectureCheck::ID, 1, true, "") };
        let (claims, _) = judge(ArchitectureStatus::Changed, Some(&Held { files: 1, ..Held::default() }));
        let changed = result(claims);
        assert!(!changed.good(90.0) && !ArchitectureCheck.can_refine(&changed), "the person settles that");
        let homeless = Departure { kind: DepartureKind::NoPart, key: "a".into(), text: "src/x.ts is in no part".into() };
        let (claims, _) = judge(ArchitectureStatus::Changed, Some(&Held { files: 1, departures: vec![homeless], ..Held::default() }));
        assert!(ArchitectureCheck.can_refine(&result(claims)));
        let (claims, _) = judge(ArchitectureStatus::Approved, None);
        assert!(!ArchitectureCheck.can_refine(&result(claims)));
    }
}
