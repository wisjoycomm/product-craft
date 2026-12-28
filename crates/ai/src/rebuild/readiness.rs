//! What a project needs before a build is worth starting: each thing a feature's way to done
//! depends on, most needed first, with what was found and what to do about one that's missing.
//!
//! ponytail: it says what is missing and a build starts all the same. Refuse the start on a
//! missing item once people find the list right.

use super::{extras, open_editor, output, stacks, tester};
use product_craft_engine::features::{self, FeatureStatus, RefKind};
use product_craft_engine::workspace::{Likeness, Workspace};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ready,
    /// No feature's test passes without it, unless the person tries the feature themselves.
    Missing,
    /// Worth knowing before building; nothing waits for it.
    Note,
}

/// One thing a build depends on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    /// `compiles`, `tester`, `plays`, `cases`, `approved`, `own_tests` or `pictures`.
    pub id: &'static str,
    pub state: State,
    pub found: String,
    /// What to do about it; empty when there's nothing to do.
    pub fix: String,
}

/// The list for the project in `ws`, most needed first. `tester`: an AI that can test is set up.
pub fn list(ws: &Workspace, tester: bool) -> Vec<Item> {
    let app = ws.app_dir();
    let m = &ws.manifest;
    let unity = extras::is_unity(&app);
    let editor = unity.then(|| open_editor::find(&app)).flatten();
    let tool = stacks::toolchain_for(&m.stack, m.toolchain.as_deref(), &app);
    let parts = stacks::parts_in(&app);
    let specs = features::list(&app);
    let mut items = Vec::new();
    let mut add = |id, state, found: String, fix: &str| items.push(Item { id, state, found, fix: fix.to_string() });
    use State::{Missing, Note, Ready};

    match (unity, &editor, extras::unity_server(&app)) {
        (true, Some(e), _) => add("compiles", Ready, format!("Its scripts compile in the Unity editor you have open, through {}.", e.name), ""),
        (true, None, Some(name)) => add(
            "compiles",
            Missing,
            format!("Its .mcp.json names the server {name} for its Unity editor, and it didn't answer for this project just now."),
            "If Unity is compiling or loading, check again in a moment. Else open the project in Unity and start that server: without it a second Unity is started, which Unity refuses while you have the project open.",
        ),
        (true, None, None) => add(
            "compiles",
            Note,
            "Its scripts are compiled by a second Unity, which Unity refuses while you have the project open.".into(),
            "To keep it open while it's built, run a Unity MCP server (KitWright) in it and name it in the project's .mcp.json.",
        ),
        (false, ..) => {
            if let Some(t) = tool {
                add("compiles", Ready, format!("It's built with `{}`.", t.build.join(" ")), "");
            }
        }
    }

    if tester {
        add("tester", Ready, "An AI tester runs each feature's acceptance cases.".into(), "");
    } else {
        add(
            "tester",
            Missing,
            "No AI here can run acceptance cases: that takes Claude Code.".into(),
            "Add Claude Code under AI. Until then, try each feature yourself and say how it went.",
        );
    }

    let starts = output::launch(&app, None).is_some() || output::site_dir(&app).is_some() || !parts.is_empty();
    match (unity, &editor) {
        (true, Some(_)) => add("plays", Ready, "The tester plays it in the Unity editor you have open.".into(), ""),
        (true, None) if output::packaged_program(&app.join("Build")).is_some() => add("plays", Ready, "The tester starts the built game in Build/.".into(), ""),
        (true, None) => add(
            "plays",
            Missing,
            "There is nothing a tester can open: no Unity editor answered with the project open just now, and there is no built game in Build/.".into(),
            "If Unity is compiling or loading, check again in a moment. Else open the project in Unity with the MCP server its .mcp.json names (KitWright) running.",
        ),
        (false, _) if starts => add("plays", Ready, "The tester starts what the build leaves.".into(), ""),
        (false, _) => add("plays", Note, "Nothing is built to start yet: the first build leaves it.".into(), ""),
    }

    let without: Vec<&str> = specs.iter().filter(|f| features::acceptance_cases(f).is_empty()).map(|f| f.title.as_str()).collect();
    let cases: usize = specs.iter().map(|f| features::acceptance_cases(f).len()).sum();
    if specs.is_empty() {
        add("cases", Missing, "The project has no specs yet.".into(), "Study it first: a feature is built and tested from its spec.");
    } else if without.is_empty() {
        add("cases", Ready, format!("{} spec(s) with {cases} acceptance case(s).", specs.len()), "");
    } else {
        let shown = without.iter().take(3).copied().collect::<Vec<_>>().join(", ");
        add(
            "cases",
            Missing,
            format!(
                "{} of {} spec(s) have no acceptance cases a tester can find: {shown}{}.",
                without.len(),
                specs.len(),
                if without.len() > 3 { "…" } else { "" }
            ),
            "List them as numbered lines in .docs/specs/<feature>/*.md (or under a spec's \"## Acceptance cases\" heading), or study those features again.",
        );
    }

    let waiting = specs.iter().filter(|f| matches!(f.status, FeatureStatus::Draft | FeatureStatus::NeedsApproval)).count();
    if waiting > 0 {
        add(
            "approved",
            Note,
            format!("{waiting} of {} spec(s) aren't approved yet.", specs.len()),
            "Read and approve a spec before its feature is built: Build all takes approved ones only.",
        );
    }

    if tool.is_some() || !parts.is_empty() {
        let how = tool.map_or_else(|| "each part's own".to_string(), |t| format!("`{}`", t.test.join(" ")));
        add("own_tests", Ready, format!("Its own tests run with {how}."), "");
    } else {
        add(
            "own_tests",
            Note,
            "Product Craft can't run this project's own tests here, so a feature's test doesn't count them.".into(),
            if unity { "Run them yourself in Unity's Test Runner." } else { "" },
        );
    }

    let originals: usize = specs.iter().flat_map(|f| &f.images).filter(|i| i.kind == RefKind::Original).map(|i| i.files).sum();
    if m.likeness == Some(Likeness::Same) && originals > 0 {
        add(
            "pictures",
            Note,
            format!(
                "The project is set to look the same as what it takes after: each of its {originals} picture(s) of the original has to be {:.0}% alike with ours, or its feature fails.",
                tester::bar(RefKind::Original)
            ),
            "A look of your own can't reach that. A project with art of its own is made with `likeness` own_art, and its specs name layouts, not the original's screens.",
        );
    }
    items
}

/// [`list`] with the AIs set up in `cfg`: whether one of them can test.
pub fn of(ws: &Workspace, cfg: &crate::AiConfig) -> Vec<Item> {
    list(ws, tester::Driver::pick(cfg, &crate::KeyStore::system(), ws, None).is_some())
}

/// What a build is told as it starts: what's missing, most needed first. Empty when nothing is.
pub fn missing(items: &[Item]) -> Vec<String> {
    items.iter().filter(|i| i.state == State::Missing).map(|i| format!("Not ready: {} {}", i.found, i.fix)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use product_craft_engine::workspace::TargetRef;

    #[test]
    fn a_unity_project_nobody_can_open_and_a_spec_without_cases_are_missing() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "town", "A game", TargetRef::None).unwrap();
        let app = ws.app_dir();
        std::fs::create_dir_all(app.join("ProjectSettings")).unwrap();
        std::fs::write(app.join("ProjectSettings/ProjectVersion.txt"), "").unwrap();
        let state = |tester| -> Vec<(&str, State)> { list(&ws, tester).into_iter().map(|i| (i.id, i.state)).collect() };
        let of = |all: &[(&str, State)], id: &str| all.iter().find(|(i, _)| *i == id).map(|(_, s)| *s);

        let none = state(false);
        assert_eq!((of(&none, "tester"), of(&none, "plays"), of(&none, "cases")), (Some(State::Missing), Some(State::Missing), Some(State::Missing)));
        assert_eq!(of(&none, "own_tests"), Some(State::Note), "tests that can't run here keep nothing waiting");

        let f = features::add(&app, "Town", None).unwrap();
        assert_eq!(of(&state(true), "cases"), Some(State::Missing), "a spec with no cases can't be tested");
        std::fs::write(&f.path, std::fs::read_to_string(&f.path).unwrap() + "\n## Acceptance cases\n1. it opens\n").unwrap();
        let some = state(true);
        assert_eq!((of(&some, "tester"), of(&some, "cases")), (Some(State::Ready), Some(State::Ready)));
        assert_eq!(missing(&list(&ws, true)).len(), 1, "only that nobody can open it is left");
    }
}
