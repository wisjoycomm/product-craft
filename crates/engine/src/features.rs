//! A project's features: one spec each, `docs/specs/<slug>.md` in the app's folder. Its front
//! matter keeps the feature's title and where its study stands, so the state travels with the
//! project's own files (git) rather than with this computer's records:
//!
//! ```text
//! ---
//! feature: Web chat
//! status: approved          # draft · needs_approval · approved · building · done
//! review_rounds: 2
//! area: frontend            # what kind of work it is: who builds it (optional)
//! builder: Codex            # the AI that builds it, chosen for this feature (optional)
//! ---
//! # Web chat
//! …the spec…
//! ```
//!
//! A spec written by hand with no front matter is still a feature: titled by its first `# `
//! heading, in draft.
//!
//! `docs/PLAN.md` lists the features still in work and `docs/PLAN_ARCHIVE.md` the done ones, one
//! row each. Both are written from the specs after every change here, so they never drift; a
//! file of that name the person wrote is left alone.

use product_craft_evidence::ToolError;
use product_craft_platform::write_atomic;
use schemars::JsonSchema;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Where specs live, under the app's folder.
pub const SPECS_DIR: &str = "docs/specs";

/// Where a feature stands: its study, then its build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FeatureStatus {
    /// Being studied: the spec is written, reviewed and revised.
    Draft,
    /// Reviewed; waiting for the person to approve it.
    NeedsApproval,
    /// The person approved the spec: the feature can be built.
    Approved,
    /// Its build started and hasn't ended ready yet (a failed build stays here to try again).
    Building,
    /// Its build ended ready: every check passed.
    Done,
}

impl FeatureStatus {
    fn word(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::NeedsApproval => "needs_approval",
            Self::Approved => "approved",
            Self::Building => "building",
            Self::Done => "done",
        }
    }

    /// The person agreed to the spec: approved, being built or built.
    pub fn agreed(self) -> bool {
        matches!(self, Self::Approved | Self::Building | Self::Done)
    }

    fn parse(s: &str) -> Self {
        match s.trim() {
            "approved" => Self::Approved,
            "building" => Self::Building,
            "done" => Self::Done,
            "needs_approval" => Self::NeedsApproval,
            _ => Self::Draft,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Feature {
    /// The spec's file name without `.md`: how tools name the feature.
    pub slug: String,
    pub title: String,
    pub status: FeatureStatus,
    pub review_rounds: u32,
    /// What kind of work it is (`frontend`, `backend`…), as its study wrote: which worker builds it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// The AI chosen to build this feature, over the one its area or the project would get.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub builder: Option<String>,
    pub path: PathBuf,
}

/// The spec's front matter and the body after it.
struct Spec {
    title: Option<String>,
    status: FeatureStatus,
    review_rounds: u32,
    area: Option<String>,
    builder: Option<String>,
    body: String,
}

fn parse(text: &str) -> Spec {
    let text = text.replace("\r\n", "\n");
    let mut spec = Spec { title: None, status: FeatureStatus::Draft, review_rounds: 0, area: None, builder: None, body: text.clone() };
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some((head, body)) = rest.split_once("\n---\n")
    {
        for (key, value) in head.lines().filter_map(|l| l.split_once(':')) {
            let value = value.split(" #").next().unwrap_or_default().trim();
            match key.trim() {
                "feature" if !value.is_empty() => spec.title = Some(value.to_string()),
                "status" => spec.status = FeatureStatus::parse(value),
                "review_rounds" => spec.review_rounds = value.parse().unwrap_or(0),
                "area" if !value.is_empty() => spec.area = Some(value.to_lowercase()),
                "builder" if !value.is_empty() => spec.builder = Some(value.to_string()),
                _ => {}
            }
        }
        spec.body = body.to_string();
    }
    spec
}

fn render(title: &str, spec: &Spec) -> String {
    let optional = |key: &str, v: &Option<String>| v.as_ref().map(|v| format!("{key}: {v}\n")).unwrap_or_default();
    format!(
        "---\nfeature: {title}\nstatus: {}\nreview_rounds: {}\n{}{}---\n{}",
        spec.status.word(),
        spec.review_rounds,
        optional("area", &spec.area),
        optional("builder", &spec.builder),
        spec.body
    )
}

/// A file name for `title`: lower-case letters and digits (any script), `-` between words.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(60).collect()
}

/// Read one spec file as a feature.
pub fn read(path: &Path) -> Result<Feature, ToolError> {
    let text = std::fs::read_to_string(path).map_err(|e| ToolError::io(path.display(), e))?;
    let spec = parse(&text);
    let slug = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let heading = || spec.body.lines().find_map(|l| l.strip_prefix("# ")).map(|t| t.trim().to_string());
    let title = spec.title.clone().or_else(heading).unwrap_or_else(|| slug.clone());
    Ok(Feature { slug, title, status: spec.status, review_rounds: spec.review_rounds, area: spec.area, builder: spec.builder, path: path.to_path_buf() })
}

/// `docs/specs` in `app`, with this system's separators.
fn specs_dir(app: &Path) -> PathBuf {
    SPECS_DIR.split('/').fold(app.to_path_buf(), |p, part| p.join(part))
}

/// The features of the app in `app`, by file name. A spec that can't be read is left out and logged.
pub fn list(app: &Path) -> Vec<Feature> {
    let Ok(entries) = std::fs::read_dir(specs_dir(app)) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md") && p.is_file()).collect();
    paths.sort();
    paths.iter().filter_map(|p| read(p).map_err(|e| log::warn!("feature spec skipped: {}", e.message)).ok()).collect()
}

/// The feature named `slug` (or its title).
pub fn find(app: &Path, name: &str) -> Result<Feature, ToolError> {
    let wanted = slug(name);
    list(app).into_iter().find(|f| f.slug == name || f.slug == wanted).ok_or_else(|| {
        ToolError::new(product_craft_evidence::ErrorCode::NotFound, format!("No feature named {name:?}."))
            .with_remediation("List them with project_features_list, or add one with project_feature_add.")
    })
}

/// Start a feature: a draft spec holding its title and, when given, what the person asked for.
/// A feature with the same file name is refused, so nothing is written over.
pub fn add(app: &Path, title: &str, request: Option<&str>) -> Result<Feature, ToolError> {
    let title = title.trim();
    let name = slug(title);
    if name.is_empty() {
        return Err(ToolError::invalid("A feature needs a title with a letter or digit in it."));
    }
    let path = specs_dir(app).join(format!("{name}.md"));
    if path.exists() {
        return Err(
            ToolError::invalid(format!("{} already has a spec.", path.display())).with_remediation("Study it again with project_feature_study instead.")
        );
    }
    let asked = request.map(str::trim).filter(|r| !r.is_empty()).map(|r| format!("\n> {r}\n")).unwrap_or_default();
    let spec = Spec { title: None, status: FeatureStatus::Draft, review_rounds: 0, area: None, builder: None, body: format!("# {title}\n{asked}") };
    write_atomic(&path, render(title, &spec).as_bytes())?;
    write_plan(app);
    read(&path)
}

/// Change a feature's status, keeping its spec. `reviewed` counts one more review round.
pub fn set_status(feature: &Feature, status: FeatureStatus, reviewed: bool) -> Result<Feature, ToolError> {
    let text = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    let mut spec = parse(&text);
    spec.status = status;
    spec.review_rounds += u32::from(reviewed);
    write_atomic(&feature.path, render(&feature.title, &spec).as_bytes())?;
    plan_beside(&feature.path);
    read(&feature.path)
}

/// Choose the AI that builds a feature (`None`: the one its area or the project gets), keeping its spec.
pub fn set_builder(feature: &Feature, builder: Option<&str>) -> Result<Feature, ToolError> {
    let text = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    let mut spec = parse(&text);
    spec.builder = builder.map(str::trim).filter(|b| !b.is_empty()).map(String::from);
    write_atomic(&feature.path, render(&feature.title, &spec).as_bytes())?;
    plan_beside(&feature.path);
    read(&feature.path)
}

/// The first line of a plan this writes: a file without it is the person's and stays.
const PLAN_MARK: &str = "<!-- Written by Product Craft from docs/specs; edit the specs, not this file. -->";

/// The plan files for the app that `spec` (`<app>/docs/specs/x.md`) belongs to.
fn plan_beside(spec: &Path) {
    if let Some(app) = spec.parent().and_then(Path::parent).and_then(Path::parent) {
        write_plan(app);
    }
}

/// Write `docs/PLAN.md` (features in work, the ones being built first) and `docs/PLAN_ARCHIVE.md`
/// (done ones) from the specs. A plan that can't be written is logged: the spec change stands.
pub fn write_plan(app: &Path) {
    let all = list(app);
    let rank = |s: FeatureStatus| match s {
        FeatureStatus::Building => 0,
        FeatureStatus::NeedsApproval => 1,
        FeatureStatus::Approved => 2,
        FeatureStatus::Draft => 3,
        FeatureStatus::Done => 4,
    };
    let mut open: Vec<&Feature> = all.iter().filter(|f| f.status != FeatureStatus::Done).collect();
    open.sort_by_key(|f| rank(f.status));
    let done: Vec<&Feature> = all.iter().filter(|f| f.status == FeatureStatus::Done).collect();
    let cell = |v: &Option<String>| v.as_deref().unwrap_or("-").replace('|', "/");
    let row = |f: &Feature| {
        format!("| {} | {} | {} | {} | [spec](specs/{}.md) |\n", f.title.replace('|', "/"), f.status.word(), cell(&f.area), cell(&f.builder), f.slug)
    };
    let table = |title: &str, rows: &[&Feature]| {
        let mut s = format!("{PLAN_MARK}\n# {title}\n\n| Feature | Status | Area | Built by | Spec |\n|---|---|---|---|---|\n");
        s.extend(rows.iter().map(|f| row(f)));
        s
    };
    let docs = app.join("docs");
    for (name, text) in [("PLAN.md", table("Plan", &open)), ("PLAN_ARCHIVE.md", table("Done", &done))] {
        let path = docs.join(name);
        let ours = std::fs::read_to_string(&path).map(|t| t.starts_with(PLAN_MARK)).unwrap_or(true);
        if !ours {
            log::warn!("{} was written by hand: left as it is", path.display());
        } else if let Err(e) = write_atomic(&path, text.as_bytes()) {
            log::warn!("{} not written: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feature_goes_from_draft_to_approved_and_back_keeping_its_spec() {
        let d = tempfile::tempdir().unwrap();
        let f = add(d.path(), "Web chat: guard", Some("Block subagent tools")).unwrap();
        assert_eq!((f.slug.as_str(), f.status), ("web-chat-guard", FeatureStatus::Draft));
        assert!(add(d.path(), "web chat guard", None).is_err(), "the same file name is never written over");
        let body = "\n## Acceptance cases\nA1: it holds\n";
        let text = std::fs::read_to_string(&f.path).unwrap() + body;
        std::fs::write(&f.path, text).unwrap();
        let reviewed = set_status(&f, FeatureStatus::NeedsApproval, true).unwrap();
        let approved = set_status(&find(d.path(), "Web chat: guard").unwrap(), FeatureStatus::Approved, false).unwrap();
        assert_eq!((reviewed.review_rounds, approved.status, approved.review_rounds), (1, FeatureStatus::Approved, 1));
        let again = set_status(&approved, FeatureStatus::Draft, false).unwrap();
        assert_eq!(again.status, FeatureStatus::Draft);
        let chosen = set_builder(&again, Some("Codex")).unwrap();
        let kept_area = std::fs::read_to_string(&chosen.path).unwrap().replace("review_rounds: 1\n", "review_rounds: 1\narea: Frontend\n");
        std::fs::write(&chosen.path, kept_area).unwrap();
        let after = set_status(&read(&chosen.path).unwrap(), FeatureStatus::Draft, false).unwrap();
        assert_eq!((after.builder.as_deref(), after.area.as_deref()), (Some("Codex"), Some("frontend")), "a status change keeps who builds it");
        let kept = std::fs::read_to_string(&again.path).unwrap();
        assert!(kept.contains("> Block subagent tools") && kept.ends_with(body), "{kept}");
    }

    #[test]
    fn a_spec_written_by_hand_is_a_draft_feature_titled_by_its_heading() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(SPECS_DIR)).unwrap();
        std::fs::write(d.path().join(SPECS_DIR).join("t-13.md"), "# T-13: The guard\r\n\r\nText\r\n").unwrap();
        std::fs::write(d.path().join(SPECS_DIR).join("notes.txt"), "not a spec").unwrap();
        let all = list(d.path());
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].title.as_str(), all[0].status), ("T-13: The guard", FeatureStatus::Draft));
        assert_eq!(slug("  Phòng ban / Skills! "), "phòng-ban-skills");
    }

    #[test]
    fn the_plan_follows_the_specs_and_done_features_move_to_the_archive() {
        let d = tempfile::tempdir().unwrap();
        let chat = add(d.path(), "Web chat", None).unwrap();
        add(d.path(), "Deploy", None).unwrap();
        let plan = || std::fs::read_to_string(d.path().join("docs/PLAN.md")).unwrap();
        let archive = || std::fs::read_to_string(d.path().join("docs/PLAN_ARCHIVE.md")).unwrap();
        assert!(plan().contains("| Web chat | draft") && plan().contains("| Deploy | draft"), "{}", plan());
        let building = set_status(&chat, FeatureStatus::Building, false).unwrap();
        assert!(plan().find("Web chat").unwrap() < plan().find("Deploy").unwrap(), "what is being built comes first: {}", plan());
        set_status(&building, FeatureStatus::Done, false).unwrap();
        assert!(!plan().contains("Web chat") && archive().contains("| Web chat | done"), "{}\n{}", plan(), archive());
        std::fs::write(d.path().join("docs/PLAN.md"), "# My own plan\n").unwrap();
        add(d.path(), "Export", None).unwrap();
        assert_eq!(plan(), "# My own plan\n", "a plan the person wrote is never written over");
    }
}
