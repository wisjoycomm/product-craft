//! A person's own project, edited in place with nothing to recreate. There's no original to
//! compare it with and nothing may be added to it for our sake (no `--screenshot` option, no
//! mechanics sheet), so it's judged by what it does for itself: its build, then its tests. A
//! repository with no project at its root is judged by the projects in the folders below it
//! (`web/`, `server/`). A check that found nothing to run says so and is marked not run.

use super::super::check::{NOTHING_BUILT, OwnTestsOutcome, own_build, own_build_check, own_tests_check};
use super::*;

/// "web/" for a part of the project folder.
fn part_name(dir: &std::path::Path) -> String {
    format!("{}/", dir.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())
}

pub struct OwnBuildCheck;

impl Check for OwnBuildCheck {
    fn id(&self) -> &'static str {
        CheckResult::BUILD
    }

    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        let (app, stop) = (cx.ws.app_dir(), cx.stop());
        if let Some((passed, note)) =
            own_build_check(&app, cx.ws.app_place(), &cx.ws.manifest.stack, cx.ws.manifest.toolchain.as_deref(), cx.editor(), &stop, &[])?
        {
            return Ok(CheckResult::new(self.id(), cx.round, passed, note));
        }
        let parts = stacks::parts_in(&app);
        if parts.is_empty() {
            return Ok(CheckResult { skipped: true, ..CheckResult::new(self.id(), cx.round, true, NOTHING_BUILT) });
        }
        let (mut passed, mut notes) = (true, Vec::new());
        for (dir, tool) in &parts {
            let (ok, note) = own_build(dir, tool, &stop, &[])?;
            passed &= ok;
            notes.push(format!("{}: {note}", part_name(dir)));
        }
        Ok(CheckResult::new(self.id(), cx.round, passed, notes.join("\n")))
    }
}

pub struct OwnTestsCheck;

impl OwnTestsCheck {
    pub const ID: &'static str = "own-tests";
}

impl Check for OwnTestsCheck {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        let (app, stop) = (cx.ws.app_dir(), cx.stop());
        let root = stacks::toolchain_for(&cx.ws.manifest.stack, cx.ws.manifest.toolchain.as_deref(), &app);
        let parts = if root.is_some() { Vec::new() } else { stacks::parts_in(&app) };
        let (outcome, note) = if parts.is_empty() {
            own_tests_check(&app, root, &stop, &[])?
        } else {
            let mut results = Vec::new();
            for (dir, tool) in &parts {
                let (outcome, note) = own_tests_check(dir, Some(tool), &stop, &[])?;
                results.push((outcome, format!("{}: {note}", part_name(dir))));
            }
            (combined(results.iter().map(|(o, _)| *o)), results.into_iter().map(|(_, n)| n).collect::<Vec<_>>().join("\n"))
        };
        Ok(CheckResult { skipped: outcome == OwnTestsOutcome::Skipped, ..CheckResult::new(self.id(), cx.round, outcome != OwnTestsOutcome::Failed, note) })
    }
}

/// The parts' tests together: any failure fails them, any pass without one passes, else none ran.
fn combined(outcomes: impl Iterator<Item = OwnTestsOutcome>) -> OwnTestsOutcome {
    outcomes.fold(OwnTestsOutcome::Skipped, |all, o| match (all, o) {
        (OwnTestsOutcome::Failed, _) | (_, OwnTestsOutcome::Failed) => OwnTestsOutcome::Failed,
        (OwnTestsOutcome::Passed, _) | (_, OwnTestsOutcome::Passed) => OwnTestsOutcome::Passed,
        _ => OwnTestsOutcome::Skipped,
    })
}

/// What judges a person's own project, whatever kind it is.
pub(super) fn checks() -> Vec<Box<dyn Check>> {
    vec![Box::new(OwnBuildCheck), Box::new(OwnTestsCheck)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_tests_fail_on_any_failure_and_pass_only_when_one_ran() {
        use OwnTestsOutcome::*;
        assert_eq!(combined([Passed, Skipped].into_iter()), Passed);
        assert_eq!(combined([Passed, Failed, Skipped].into_iter()), Failed);
        assert_eq!(combined([Skipped, Skipped].into_iter()), Skipped);
    }

    #[test]
    fn a_repository_is_judged_by_the_projects_below_its_root() {
        let d = tempfile::tempdir().unwrap();
        for (dir, file) in [("web", "package.json"), (".hidden", "package.json"), ("node_modules", "package.json"), ("docs", "notes.md")] {
            std::fs::create_dir_all(d.path().join(dir)).unwrap();
            std::fs::write(d.path().join(dir).join(file), "{}").unwrap();
        }
        let parts: Vec<String> = stacks::parts_in(d.path()).iter().map(|(p, t)| format!("{}{}", part_name(p), t.name)).collect();
        assert_eq!(parts, ["web/Node.js"]);
    }
}
