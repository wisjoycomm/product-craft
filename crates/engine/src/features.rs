//! A project's features: one spec each, `.docs/specs/<slug>.md` in the app's folder. Its front
//! matter keeps the feature's title and where its study stands, so the state travels with the
//! project's own files (git) rather than with this computer's records:
//!
//! ```text
//! ---
//! feature: Web chat
//! status: approved          # draft · needs_approval · approved · building · blocked · built · failing · done · released
//! review_rounds: 2
//! area: frontend            # what kind of work it is: who builds it (optional)
//! builder: Codex            # the AI that builds it, chosen for this feature (optional)
//! last_build: 2026-12-21 · a1b2c3d · ready: 5 of 5 checks passed   # written by its builds
//! last_review: 2026-12-21 · passed: read by Claude Opus, .docs/reviews/web-chat-build-1.md   # written by its builds
//! last_test: 2026-12-21 · a1b2c3d · passed 7 of 7 · .docs/tests/runs/…   # written by its tests
//! release: 2026-12-22-090000   # the release its last build is in ([`crate::releases`])
//! last_release_test: 2026-12-22 · passed on Pixel 8 · .docs/tests/runs/…   # written by its test on a real device
//! ---
//! # Web chat
//! …the spec…
//! ```
//!
//! A spec written by hand with no front matter is still a feature: titled by its first `# `
//! heading, in draft.
//!
//! A feature with screens lists the pictures they're compared with, under a `Reference images`
//! heading, one per line: the path (from the project folder), what it is in brackets, then the
//! screen. `original`: the original's screen, matched exactly; `layout`: our layout (a FigCraft
//! render), matched in position and size; `art`: our final art, which replaces the layout it covers.
//!
//! ```text
//! ## Reference images
//! - .docs/references/web-chat/home.png (original): home, empty chat
//! - .docs/design/web-chat-home.png (layout): home, empty chat
//! - .docs/references/battle/ (original): every battle screen, one picture each
//! ```
//!
//! A line can name a folder: its pictures are all references of that kind, each screen named by
//! its file name, so a game's hundreds of screens are one line and a picture added to the folder
//! needs no spec change (nor a new approval).
//!
//! `.docs/feature-status.md` lists the features, one row each: the ones in work, then the done ones. It is
//! written from the specs after every change here and when the project is read, so it never
//! drifts and a merge conflict in it mends itself; one the person wrote is left alone.

use product_craft_evidence::{ErrorCode, ToolError};
use product_craft_platform::write_atomic;
use schemars::JsonSchema;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Where specs live, under the app's folder.
pub const SPECS_DIR: &str = ".docs/specs";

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
    /// Approved and waiting its turn in "Build all".
    Queued,
    /// Its build started and hasn't ended yet.
    Building,
    /// Its build stopped to ask for a change to the architecture; it goes on once the person answers.
    Blocked,
    /// Its build ended ready; its test hasn't passed it yet (or couldn't check everything).
    Built,
    /// Its last build or test failed: `last_build` or `last_test` says why. Build it again to retry.
    Failing,
    /// Its test passed in development: every acceptance case and picture checked where it's built.
    Done,
    /// It passed on a real device too, in the project's newest release.
    Released,
}

impl FeatureStatus {
    pub fn word(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::NeedsApproval => "needs_approval",
            Self::Approved => "approved",
            Self::Queued => "queued",
            Self::Building => "building",
            Self::Blocked => "blocked",
            Self::Built => "built",
            Self::Failing => "failing",
            Self::Done => "done",
            Self::Released => "released",
        }
    }

    /// Its test passed, in development at least: it can go in a release.
    pub fn tested(self) -> bool {
        matches!(self, Self::Done | Self::Released)
    }

    /// The person agreed to the spec: approved, being built or built.
    pub fn agreed(self) -> bool {
        !matches!(self, Self::Draft | Self::NeedsApproval)
    }

    fn parse(s: &str) -> Self {
        match s.trim() {
            "approved" => Self::Approved,
            "queued" => Self::Queued,
            "building" => Self::Building,
            "blocked" => Self::Blocked,
            "built" => Self::Built,
            "failing" => Self::Failing,
            "done" => Self::Done,
            "released" => Self::Released,
            "needs_approval" => Self::NeedsApproval,
            _ => Self::Draft,
        }
    }
}

/// What a reference image is: what our screen must match in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    /// The original's screen: ours looks the same.
    Original,
    /// Our layout: the same places and sizes.
    Layout,
    /// Our final art: the same look. It replaces the layout of the same screen.
    Art,
}

/// One picture a feature's screen is compared with.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct RefImage {
    /// From the project folder, with `/`.
    pub path: String,
    pub kind: RefKind,
    /// The screen or state it shows.
    pub screen: String,
    /// The file is there, or the folder has a picture in it.
    pub exists: bool,
    /// How many pictures: one for a file, those inside for a folder.
    pub files: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Feature {
    /// 1 is core (built first), 2 important, 3 later.
    pub priority: u8,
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
    /// When its last build ended, at which commit, and how: written by its builds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_build: Option<String>,
    /// When another AI last read what its build changed, how that ended and the report: written by
    /// its builds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_review: Option<String>,
    /// When its last test ran, at which commit, its result and its report: written by its tests.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_test: Option<String>,
    /// The release its last build is in ([`crate::releases`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
    /// When its last build was tested on a real device, as people get it, and how that ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_release_test: Option<String>,
    /// The pictures its screens are compared with (`Reference images`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<RefImage>,
    pub path: PathBuf,
}

impl Feature {
    /// Its last build hasn't passed its review, so it isn't done whatever its test says. A feature
    /// built before builds were reviewed has nothing recorded, and keeps what it had.
    pub fn review_open(&self) -> bool {
        self.last_review.as_deref().is_some_and(|r| !r.contains(REVIEW_PASSED))
    }

    /// What was found wrong with its last build, each saying where the report is: by its test, by
    /// its test on a real device, by its review.
    pub fn found_wrong(&self) -> Vec<&str> {
        let failed = |t: &&str| t.contains("· failed");
        let tests = [self.last_test.as_deref(), self.last_release_test.as_deref()].into_iter().flatten().filter(failed);
        tests.chain(self.last_review.as_deref().filter(|r| r.contains(REVIEW_TO_FIX))).collect()
    }
}

/// How `last_review` says that nothing has to be fixed.
const REVIEW_PASSED: &str = "· passed:";
const REVIEW_TO_FIX: &str = "· to fix:";

/// The priority of a spec that names none.
const DEFAULT_PRIORITY: u8 = 2;

/// The spec's front matter and the body after it.
struct Spec {
    priority: Option<u8>,
    title: Option<String>,
    status: FeatureStatus,
    review_rounds: u32,
    area: Option<String>,
    builder: Option<String>,
    last_build: Option<String>,
    last_review: Option<String>,
    last_test: Option<String>,
    release: Option<String>,
    last_release_test: Option<String>,
    body: String,
}

fn parse(text: &str) -> Spec {
    let text = text.replace("\r\n", "\n");
    let mut spec = Spec {
        priority: None,
        title: None,
        status: FeatureStatus::Draft,
        review_rounds: 0,
        area: None,
        builder: None,
        last_build: None,
        last_review: None,
        last_test: None,
        release: None,
        last_release_test: None,
        body: text.clone(),
    };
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
                "priority" => spec.priority = value.parse().ok().filter(|p| (1..=3).contains(p)),
                "builder" if !value.is_empty() => spec.builder = Some(value.to_string()),
                "last_build" if !value.is_empty() => spec.last_build = Some(value.to_string()),
                "last_review" if !value.is_empty() => spec.last_review = Some(value.to_string()),
                "last_test" if !value.is_empty() => spec.last_test = Some(value.to_string()),
                "release" if !value.is_empty() => spec.release = Some(value.to_string()),
                "last_release_test" if !value.is_empty() => spec.last_release_test = Some(value.to_string()),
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
        "---\nfeature: {title}\nstatus: {}\nreview_rounds: {}\n{}{}{}{}{}{}{}{}---\n{}",
        spec.status.word(),
        spec.review_rounds,
        spec.priority.map(|p| format!("priority: {p}\n")).unwrap_or_default(),
        optional("area", &spec.area),
        optional("builder", &spec.builder),
        optional("last_build", &spec.last_build),
        optional("last_review", &spec.last_review),
        optional("last_test", &spec.last_test),
        optional("release", &spec.release),
        optional("last_release_test", &spec.last_release_test),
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
    Ok(Feature {
        priority: spec.priority.unwrap_or(DEFAULT_PRIORITY),
        slug,
        title,
        status: spec.status,
        review_rounds: spec.review_rounds,
        area: spec.area,
        builder: spec.builder,
        images: ref_images(&spec.body, path),
        last_build: spec.last_build,
        last_review: spec.last_review,
        last_test: spec.last_test,
        release: spec.release,
        last_release_test: spec.last_release_test,
        path: path.to_path_buf(),
    })
}

/// The `Reference images` lines of a spec's body. `spec` is its file, in `<app>/.docs/specs`.
fn ref_images(body: &str, spec: &Path) -> Vec<RefImage> {
    let app = spec.parent().and_then(Path::parent).and_then(Path::parent).unwrap_or(Path::new(""));
    let mut inside = false;
    let mut out = Vec::new();
    for line in body.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            inside = line.trim_start_matches('#').trim().eq_ignore_ascii_case("reference images");
            continue;
        }
        let Some(item) = line.strip_prefix("- ").filter(|_| inside) else { continue };
        let Some((path, rest)) = item.split_once('(') else { continue };
        let Some((kind, screen)) = rest.split_once(')') else { continue };
        let kind = match kind.trim().to_lowercase().as_str() {
            "original" => RefKind::Original,
            "layout" => RefKind::Layout,
            "art" => RefKind::Art,
            _ => continue,
        };
        let path = path.trim().trim_matches('`').replace('\\', "/");
        let path = moved_doc(app, &path).unwrap_or(path);
        let full = doc_path(app, &path);
        let files = if path.contains("..") {
            0
        } else if full.is_dir() {
            pictures_in(&full)
        } else {
            usize::from(full.is_file())
        };
        out.push(RefImage { exists: files > 0, files, path, kind, screen: screen.trim_start_matches(':').trim().to_string() });
    }
    out
}

/// The path now of a file a doc names by its place in `docs/`, where the docs were before.
fn moved_doc(app: &Path, path: &str) -> Option<String> {
    let now = format!(".{path}");
    (path.starts_with("docs/") && !app.join(path).exists() && app.join(&now).exists()).then_some(now)
}

/// Where a file a doc names is: in the app's folder, or, when that is the project's `app/`, from
/// the project folder for what's named from there: `app/…`, and `capture/…` and `reference/…`, what
/// was seen of the original and the pictures the person gave of it.
pub fn doc_path(app: &Path, path: &str) -> PathBuf {
    let now = moved_doc(app, path);
    let path = now.as_deref().unwrap_or(path);
    let from = |dir: &Path| path.split('/').filter(|p| !p.is_empty()).fold(dir.to_path_buf(), |p, part| p.join(part));
    let own = from(app);
    let beside = ["app/", "capture/", "reference/"].iter().any(|dir| path.starts_with(dir));
    match app.parent().filter(|_| app.ends_with("app") && beside && !own.exists()) {
        Some(project) => from(project),
        None => own,
    }
}

/// The pictures in `dir` and the folders under it.
fn pictures_in(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| e.path())
        .map(|p| {
            if p.is_dir() {
                pictures_in(&p)
            } else {
                let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                usize::from(matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp"))
            }
        })
        .sum()
}

/// `.docs/specs` in `app`, with this system's separators.
fn specs_dir(app: &Path) -> PathBuf {
    SPECS_DIR.split('/').fold(app.to_path_buf(), |p, part| p.join(part))
}

/// The features of the app in `app`, core first, then by file name. A spec that can't be read is left out and logged.
pub fn list(app: &Path) -> Vec<Feature> {
    let Ok(entries) = std::fs::read_dir(specs_dir(app)) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md") && p.is_file()).collect();
    paths.sort();
    let mut all: Vec<Feature> = paths.iter().filter_map(|p| read(p).map_err(|e| log::warn!("feature spec skipped: {}", e.message)).ok()).collect();
    // Stable: within one priority they stay by file name.
    all.sort_by_key(|f| f.priority);
    all
}

/// The feature named `slug` (or its title).
pub fn find(app: &Path, name: &str) -> Result<Feature, ToolError> {
    let wanted = slug(name);
    list(app).into_iter().find(|f| f.slug == name || f.slug == wanted).ok_or_else(|| {
        ToolError::new(ErrorCode::NotFound, format!("No feature named {name:?}."))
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
    let spec = Spec {
        priority: None,
        title: None,
        status: FeatureStatus::Draft,
        review_rounds: 0,
        area: None,
        builder: None,
        last_build: None,
        last_review: None,
        last_test: None,
        release: None,
        last_release_test: None,
        body: format!("# {title}\n{asked}"),
    };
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

/// Make `path` one of a feature's reference images, of `kind`, for `screen`: its line under
/// `## Reference images` is replaced when there, else added (with the heading when the spec has none).
pub fn set_reference(feature: &Feature, path: &str, kind: RefKind, screen: &str) -> Result<Feature, ToolError> {
    let text = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    let mut spec = parse(&text);
    let word = match kind {
        RefKind::Original => "original",
        RefKind::Layout => "layout",
        RefKind::Art => "art",
    };
    let line = format!("- {path} ({word}): {screen}");
    let mut lines: Vec<String> = spec.body.lines().map(String::from).collect();
    let heading =
        lines.iter().position(|l| l.trim().trim_start_matches('#').trim().eq_ignore_ascii_case("reference images") && l.trim_start().starts_with('#'));
    match heading {
        Some(h) => {
            let end = lines.iter().skip(h + 1).position(|l| l.trim_start().starts_with('#')).map_or(lines.len(), |i| h + 1 + i);
            let same = (h + 1..end)
                .find(|&i| lines[i].trim().strip_prefix("- ").is_some_and(|r| r.trim_start_matches(['`', '.']).starts_with(path.trim_start_matches('.'))));
            match same {
                Some(i) => lines[i] = line,
                None => {
                    let last = (h + 1..end).rev().find(|&i| !lines[i].trim().is_empty()).unwrap_or(h);
                    lines.insert(last + 1, line);
                }
            }
        }
        None => {
            lines.push(String::new());
            lines.push("## Reference images".to_string());
            lines.push(line);
        }
    }
    spec.body = lines.join("\n") + "\n";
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

/// Set how soon a feature is built (1 core, 2 important, 3 later), keeping its spec.
pub fn set_priority(feature: &Feature, priority: u8) -> Result<Feature, ToolError> {
    if !(1..=3).contains(&priority) {
        return Err(ToolError::invalid("A priority is 1 (core), 2 (important) or 3 (later)."));
    }
    let text = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    let mut spec = parse(&text);
    spec.priority = Some(priority);
    write_atomic(&feature.path, render(&feature.title, &spec).as_bytes())?;
    plan_beside(&feature.path);
    read(&feature.path)
}

/// Move every feature whose status `from` accepts to `to`, and return them.
fn move_all(app: &Path, from: impl Fn(FeatureStatus) -> bool, to: FeatureStatus) -> Result<Vec<Feature>, ToolError> {
    list(app).into_iter().filter(|f| from(f.status)).map(|f| set_status(&f, to, false)).collect()
}

/// Approve every spec waiting for the person.
pub fn approve_all(app: &Path) -> Result<Vec<Feature>, ToolError> {
    move_all(app, |s| s == FeatureStatus::NeedsApproval, FeatureStatus::Approved)
}

/// The queue of "Build all", core first. With none queued, every approved or failing feature
/// joins it; while some are, it's left as it is, so a failed one isn't built again and again.
pub fn queue_all(app: &Path) -> Result<Vec<Feature>, ToolError> {
    if next_queued(app).is_none() {
        move_all(app, |s| matches!(s, FeatureStatus::Approved | FeatureStatus::Failing), FeatureStatus::Queued)?;
    }
    Ok(list(app).into_iter().filter(|f| f.status == FeatureStatus::Queued).collect())
}

/// The features not built yet, besides the one being built. A failing one counts: it's built again.
pub fn still_to_build(app: &Path) -> Vec<Feature> {
    list(app).into_iter().filter(|f| !matches!(f.status, FeatureStatus::Building | FeatureStatus::Built) && !f.status.tested()).collect()
}

/// The queued feature to build next.
pub fn next_queued(app: &Path) -> Option<Feature> {
    list(app).into_iter().find(|f| f.status == FeatureStatus::Queued)
}

/// Empty the queue: what waited is approved again.
pub fn unqueue(app: &Path) -> Result<Vec<Feature>, ToolError> {
    move_all(app, |s| s == FeatureStatus::Queued, FeatureStatus::Approved)
}

/// The first line of a plan this writes: a file without it is the person's and stays.
const PLAN_MARK: &str = "<!-- Written by Product Craft from .docs/specs; edit the specs, not this file. -->";
/// How that line starts, whichever version wrote it.
const PLAN_BY: &str = "<!-- Written by Product Craft";
/// Where the features stand, in the app's folder. Not `PLAN.md`: projects keep their tasks under that name.
const STATUS_FILE: &str = ".docs/feature-status.md";

/// What Product Craft writes in a project's docs folder.
const OUR_DOCS: [&str; 11] =
    ["overview.md", "architecture.md", "architecture-changes", "specs", "art", "design", "references", "reviews", "tests", "releases", "differences.json"];

fn is_our_plan(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|t| t.starts_with(PLAN_BY))
}

/// Bring the docs an earlier version kept in `docs/` to `.docs/`. Only when they are surely ours:
/// our plan is among them, or the person `approved` the architecture there. Other files in
/// `docs/` stay, and nothing is written over.
pub(crate) fn move_old_docs(app: &Path, approved: bool) {
    let (old, new) = (app.join("docs"), app.join(".docs"));
    let plan = old.join("PLAN.md");
    let planned = is_our_plan(&plan);
    if !planned && !(approved && old.join("architecture.md").is_file()) {
        return;
    }
    let mut all_moved = true;
    for (from, to) in OUR_DOCS.iter().map(|name| (old.join(name), new.join(name))).filter(|(from, _)| from.exists()) {
        let moved = if to.exists() {
            Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
        } else {
            std::fs::create_dir_all(&new).and_then(|()| std::fs::rename(&from, &to))
        };
        if let Err(e) = moved {
            log::warn!("{} not moved to {}: {e}", from.display(), to.display());
            all_moved = false;
        }
    }
    if all_moved {
        if planned {
            let _ = std::fs::remove_file(&plan);
        }
        // Fails while the person's own files are in it, which stay.
        let _ = std::fs::remove_dir(&old);
        write_plan(app);
    }
}

/// The plan files for the app that `spec` (`<app>/.docs/specs/x.md`) belongs to.
fn plan_beside(spec: &Path) {
    if let Some(app) = spec.parent().and_then(Path::parent).and_then(Path::parent) {
        write_plan(app);
    }
}

/// The features that were building: their build ended, `ready` or not, with `note` saying how.
/// Each keeps when, at which commit and how in `last_build`; a ready one is built (its test makes it
/// done), the others failing.
pub fn record_build(app: &Path, ready: bool, note: &str) -> Result<Vec<Feature>, ToolError> {
    let (status, how) = if ready { (FeatureStatus::Built, "ready") } else { (FeatureStatus::Failing, "failed") };
    end_build(app, status, how, note)
}

/// The features that were building stop until the person answers ([`crate::architecture`]).
pub(crate) fn record_blocked(app: &Path, note: &str) -> Result<Vec<Feature>, ToolError> {
    end_build(app, FeatureStatus::Blocked, "stopped", note)
}

fn end_build(app: &Path, status: FeatureStatus, how: &str, note: &str) -> Result<Vec<Feature>, ToolError> {
    let building: Vec<Feature> = list(app).into_iter().filter(|f| f.status == FeatureStatus::Building).collect();
    if building.is_empty() {
        return Ok(building);
    }
    let (_, date, _) = crate::journal::now_utc();
    let commit = head_commit(app).map(|c| format!(" · {c}")).unwrap_or_default();
    let note = note.lines().next().unwrap_or_default().trim();
    let note: String = note.strip_prefix("Ready: ").unwrap_or(note).chars().take(160).collect();
    let line = format!("{date}{commit} · {how}: {note}");
    building
        .iter()
        .map(|f| {
            let text = std::fs::read_to_string(&f.path).map_err(|e| ToolError::io(f.path.display(), e))?;
            let mut spec = parse(&text);
            spec.status = status;
            spec.last_build = Some(line.clone());
            // No release holds this build.
            spec.release = None;
            spec.last_release_test = None;
            write_atomic(&f.path, render(&f.title, &spec).as_bytes())?;
            read(&f.path)
        })
        .collect::<Result<Vec<_>, _>>()
        .inspect(|_| write_plan(app))
}

/// How the reading of what a feature's build changed ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    /// Nothing has to be fixed.
    Passed,
    /// Something has to be fixed before the feature is done.
    ToFix,
    /// Nobody read it.
    NotRead,
}

/// Keep how the review of a feature's build ended; `note` says who read it and where what they
/// found is written, or why nobody did. Until it passes the feature isn't done ([`Feature::review_open`]).
pub fn record_review(feature: &Feature, review: Review, note: &str) -> Result<Feature, ToolError> {
    let text = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    let mut spec = parse(&text);
    let (_, date, _) = crate::journal::now_utc();
    let how = match review {
        Review::Passed => REVIEW_PASSED,
        Review::ToFix => REVIEW_TO_FIX,
        Review::NotRead => "· not reviewed:",
    };
    let note: String = note.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
    spec.last_review = Some(format!("{date} {how} {note}"));
    write_atomic(&feature.path, render(&feature.title, &spec).as_bytes())?;
    plan_beside(&feature.path);
    read(&feature.path)
}

/// How a feature's test ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TestVerdict {
    /// Every case was checked and passed: the feature is done, once its review passed too.
    Passed,
    /// A case failed: the feature is failing, to build again.
    Failed,
    /// Nothing failed, but not everything could be checked: the feature stays as it was.
    Unmeasured,
}

/// Keep a test's result (`line`: its counts and report) in the spec: passed is done, failed is failing.
pub fn record_test(feature: &Feature, verdict: TestVerdict, line: &str) -> Result<Feature, ToolError> {
    let text = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    let mut spec = parse(&text);
    let app = feature.path.parent().and_then(Path::parent).and_then(Path::parent).unwrap_or(Path::new("."));
    let (_, date, _) = crate::journal::now_utc();
    let commit = head_commit(app).map(|c| format!(" · {c}")).unwrap_or_default();
    spec.last_test = Some(format!("{date}{commit} · {line}"));
    match verdict {
        TestVerdict::Passed if feature.review_open() || feature.status.tested() => {}
        TestVerdict::Passed => spec.status = FeatureStatus::Done,
        TestVerdict::Failed => spec.status = FeatureStatus::Failing,
        TestVerdict::Unmeasured => {}
    }
    write_atomic(&feature.path, render(&feature.title, &spec).as_bytes())?;
    plan_beside(&feature.path);
    read(&feature.path)
}

/// Keep the result of a feature's test on a real device (`line`: the device, counts and report):
/// only for what a release holds. Passed is released, failed is failing.
pub fn record_release_test(feature: &Feature, verdict: TestVerdict, line: &str) -> Result<Feature, ToolError> {
    let text = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    let mut spec = parse(&text);
    if spec.release.is_none() || !spec.status.tested() {
        return Err(ToolError::new(ErrorCode::BadInput, format!("\"{}\" isn't in a release as it is now.", feature.title))
            .with_remediation("Test it in development first, then make a release: a real device is for what people will get."));
    }
    let (_, date, _) = crate::journal::now_utc();
    spec.last_release_test = Some(format!("{date} · {line}"));
    match verdict {
        TestVerdict::Passed => spec.status = FeatureStatus::Released,
        TestVerdict::Failed => spec.status = FeatureStatus::Failing,
        TestVerdict::Unmeasured => {}
    }
    write_atomic(&feature.path, render(&feature.title, &spec).as_bytes())?;
    plan_beside(&feature.path);
    read(&feature.path)
}

/// The features `slugs` are in the release `name` now. What was tested on a device before was
/// another release, so each waits for that test again.
pub(crate) fn released(app: &Path, slugs: &[String], name: &str) -> Result<(), ToolError> {
    for f in list(app).into_iter().filter(|f| f.status.tested() && slugs.contains(&f.slug)) {
        let text = std::fs::read_to_string(&f.path).map_err(|e| ToolError::io(f.path.display(), e))?;
        let mut spec = parse(&text);
        spec.status = FeatureStatus::Done;
        spec.release = Some(name.to_string());
        write_atomic(&f.path, render(&f.title, &spec).as_bytes())?;
    }
    write_plan(app);
    Ok(())
}

/// A feature's acceptance cases: the bullets and numbered lines under its spec's `Acceptance cases`
/// heading (sub-headings included), then every one in its case files.
pub fn acceptance_cases(feature: &Feature) -> Vec<String> {
    case_lines(feature).into_iter().filter_map(|(_, what)| if let Line::Item(item) = what { Some(item) } else { None }).collect()
}

fn cases_heading(heading: &str) -> bool {
    // ponytail: "nghiệm thu" reads the Vietnamese specs written before the writer was told to keep
    // this heading as it is; drop it once those are headed "Acceptance cases".
    heading.starts_with("acceptance") || heading.contains("nghiệm thu")
}

/// A feature's case files, `.docs/specs/<slug>/*.md` in the folder beside its spec, by name.
pub fn case_files(feature: &Feature) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(feature.path.with_extension("")) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md") && p.is_file()).collect();
    files.sort();
    files
}

/// A feature's art and motion list, `.docs/art/<slug>.md`: apart from its spec, so it's read and
/// changed only for work on what is seen or heard.
pub fn art_file(feature: &Feature) -> Option<PathBuf> {
    let docs = feature.path.parent()?.parent()?;
    Some(docs.join("art").join(feature.path.file_name()?)).filter(|p| p.is_file())
}

/// Where a feature's spec, cases and art list are, as an AI that builds it is told.
pub fn spec_paths(feature: &Feature) -> String {
    let slug = &feature.slug;
    let cases = if case_files(feature).is_empty() { String::new() } else { format!(" and its cases in {SPECS_DIR}/{slug}/") };
    let art = if art_file(feature).is_some() {
        format!(" (its art and motion are in .docs/art/{slug}.md: read it for what is seen or heard, and change only the lines of what you make or use)")
    } else {
        String::new()
    };
    format!("{SPECS_DIR}/{slug}.md{cases}{art}")
}

/// The spec's text and its case files with only the acceptance cases in `keep`, counted as
/// [`acceptance_cases`] gives them, so a tester of a few cases isn't handed all of them.
pub fn spec_with_cases(feature: &Feature, keep: std::ops::Range<usize>) -> String {
    let (mut n, mut kept, mut out) = (0, true, String::new());
    for (line, what) in case_lines(feature) {
        match what {
            Line::Item(_) => {
                kept = keep.contains(&n);
                n += 1;
            }
            Line::Detail => {}
            Line::Other => kept = true,
        }
        if kept {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

fn body_of(path: &Path) -> String {
    std::fs::read_to_string(path).map(|t| parse(&t).body).unwrap_or_default()
}

/// The lines of the spec and then of each case file, under a line naming it.
fn case_lines(feature: &Feature) -> Vec<(String, Line)> {
    let mut all = lines_under(&body_of(&feature.path), 0, cases_heading);
    for file in case_files(feature) {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        all.push((format!("\n## {SPECS_DIR}/{}/{name}", feature.slug), Line::Other));
        // A case file is all cases, under a heading or not.
        all.extend(lines_under(&body_of(&file), 1, |_| true));
    }
    all
}

/// The operations under a spec's `API` heading, each with what it says of it: `GET /api/cart: …`.
pub fn api_operations(feature: &Feature) -> Vec<String> {
    let mut items = items_under(feature, |heading| heading == "api");
    items.iter_mut().for_each(|i| *i = i.replace(['`', '*'], ""));
    items.retain(|i| ["GET ", "POST ", "PUT ", "PATCH ", "DELETE "].iter().any(|m| i.strip_prefix(m).is_some_and(|path| path.trim_start().starts_with('/'))));
    items
}

fn items_under(feature: &Feature, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    lines_under(&body_of(&feature.path), 0, wanted).into_iter().filter_map(|(_, what)| if let Line::Item(item) = what { Some(item) } else { None }).collect()
}

/// What a line of a spec is to the list under a wanted heading.
enum Line {
    Item(String),
    /// An indented or empty line under the heading: it goes with the item above it.
    Detail,
    Other,
}

/// Each line of `body` with what it is. `section` is the wanted heading's level while inside its
/// section (0: outside); a deeper heading only groups its items.
fn lines_under(body: &str, mut section: usize, wanted: impl Fn(&str) -> bool) -> Vec<(String, Line)> {
    let what = |line: &str| {
        let t = line.trim();
        if t.starts_with('#') {
            let name = t.trim_start_matches('#');
            let level = t.len() - name.len();
            if section == 0 || level <= section {
                section = if wanted(&name.trim().to_lowercase()) { level } else { 0 };
            }
            return (line.to_string(), Line::Other);
        }
        if section == 0 {
            return (line.to_string(), Line::Other);
        }
        if t.is_empty() || line.starts_with("  ") || line.starts_with('\t') {
            return (line.to_string(), Line::Detail);
        }
        let numbered = t.split_once(['.', ')']).filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map(|(_, r)| r);
        match t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or(numbered) {
            Some(item) => (line.to_string(), Line::Item(item.trim().to_string())),
            None => (line.to_string(), Line::Other),
        }
    };
    body.lines().map(what).collect()
}

/// A feature's pictures for the plan: how many, and how many of them are missing.
pub fn pictures(f: &Feature) -> String {
    let missing = f.images.iter().filter(|i| !i.exists).count();
    match (f.images.iter().map(|i| i.files).sum::<usize>(), missing) {
        (0, 0) => "-".to_string(),
        (n, 0) => n.to_string(),
        (n, m) => format!("{n} ({m} missing)"),
    }
}

/// The short id of the commit `app` is at, when it's a git checkout.
pub(crate) fn head_commit(app: &Path) -> Option<String> {
    let out = product_craft_platform::process::Process::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .cwd(app)
        .timeout(std::time::Duration::from_secs(10))
        .run()
        .ok()
        .filter(|o| o.success)?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|c| !c.is_empty())
}

/// Write [`STATUS_FILE`] from the specs: the features in work (being built and failing first), then
/// the done ones. A project with no features gets none; a plan that can't be written is logged, as
/// the spec change stands. Written only when it changed, so reading a project doesn't touch it.
pub fn write_plan(app: &Path) {
    let all = list(app);
    let docs = app.join(".docs");
    let path = app.join(STATUS_FILE);
    let existing = std::fs::read_to_string(&path).ok();
    if existing.as_deref().is_some_and(|t| !t.starts_with(PLAN_BY)) {
        log::warn!("{} was written by hand: left as it is", path.display());
        return;
    }
    if all.is_empty() && existing.is_none() {
        return;
    }
    let rank = |s: FeatureStatus| match s {
        FeatureStatus::Building => 0,
        FeatureStatus::Blocked => 1,
        FeatureStatus::Queued => 2,
        FeatureStatus::Failing => 3,
        FeatureStatus::Built => 4,
        FeatureStatus::NeedsApproval => 5,
        FeatureStatus::Approved => 6,
        FeatureStatus::Draft => 7,
        FeatureStatus::Done => 8,
        FeatureStatus::Released => 9,
    };
    let mut sorted: Vec<&Feature> = all.iter().collect();
    sorted.sort_by_key(|f| rank(f.status));
    let (done, open): (Vec<&Feature>, Vec<&Feature>) = sorted.into_iter().partition(|f| f.status.tested());
    let cell = |v: &Option<String>| v.as_deref().unwrap_or("-").replace('|', "/");
    let table = |rows: &[&Feature]| {
        let mut s = String::from(
            "| Feature | Status | Priority | Area | Built by | Pictures | Last build | Last review | Last test | On a real device | Spec |\n|---|---|---|---|---|---|---|---|---|---|---|\n",
        );
        for f in rows {
            s.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | [spec](specs/{}.md) |\n",
                f.title.replace('|', "/"),
                f.status.word(),
                f.priority,
                cell(&f.area),
                cell(&f.builder),
                pictures(f),
                cell(&f.last_build),
                cell(&f.last_review),
                cell(&f.last_test),
                cell(&f.last_release_test),
                f.slug
            ));
        }
        s
    };
    let text = format!("{PLAN_MARK}\n# Feature status\n\n## In work\n\n{}\n## Done\n\n{}", table(&open), table(&done));
    if existing.as_deref() != Some(text.as_str())
        && let Err(e) = write_atomic(&path, text.as_bytes())
    {
        log::warn!("{} not written: {e}", path.display());
    }
    // The names earlier versions wrote it under.
    for old in ["PLAN.md", "PLAN_ARCHIVE.md"].map(|name| docs.join(name)).iter().filter(|p| is_our_plan(p)) {
        let _ = std::fs::remove_file(old);
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    #[test]
    fn build_all_takes_approved_features_core_first_and_does_not_requeue_a_failed_one() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path();
        for title in ["Alpha", "Core", "Draft"] {
            add(app, title, None).unwrap();
        }
        for title in ["Alpha", "Core"] {
            set_status(&find(app, title).unwrap(), FeatureStatus::NeedsApproval, false).unwrap();
        }
        set_priority(&find(app, "Core").unwrap(), 1).unwrap();
        assert_eq!(approve_all(app).unwrap().len(), 2, "a draft isn't approved");
        let queued: Vec<String> = queue_all(app).unwrap().into_iter().map(|f| f.slug).collect();
        assert_eq!(queued, ["core", "alpha"]);
        set_status(&find(app, "Core").unwrap(), FeatureStatus::Failing, false).unwrap();
        assert_eq!(queue_all(app).unwrap().len(), 1, "the failed one waits for a new Build all");
        unqueue(app).unwrap();
        assert_eq!(find(app, "Alpha").unwrap().status, FeatureStatus::Approved);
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
    fn the_plan_follows_the_specs_and_a_build_leaves_its_result() {
        let d = tempfile::tempdir().unwrap();
        let chat = add(d.path(), "Web chat", None).unwrap();
        let deploy = add(d.path(), "Deploy", None).unwrap();
        let plan = || std::fs::read_to_string(d.path().join(STATUS_FILE)).unwrap();
        let section = |name: &str| plan().split(name).nth(1).unwrap_or_default().split("## ").next().unwrap_or_default().to_string();
        assert!(section("## In work").contains("| Web chat | draft"), "{}", plan());
        set_status(&chat, FeatureStatus::Building, false).unwrap();
        assert!(plan().find("Web chat").unwrap() < plan().find("Deploy").unwrap(), "what is being built comes first: {}", plan());
        let failed = record_build(d.path(), false, "test A2 failed\nmore").unwrap();
        assert_eq!(failed[0].status, FeatureStatus::Failing);
        assert!(failed[0].last_build.as_deref().is_some_and(|l| l.ends_with("failed: test A2 failed")), "{:?}", failed[0].last_build);
        set_status(&failed[0], FeatureStatus::Building, false).unwrap();
        let built = record_build(d.path(), true, "5 of 5 checks passed").unwrap();
        assert_eq!(built[0].status, FeatureStatus::Built, "a build alone doesn't make it done");
        let unsure = record_test(&built[0], TestVerdict::Unmeasured, "1 case not run").unwrap();
        assert_eq!(unsure.status, FeatureStatus::Built, "what wasn't checked isn't done");
        record_test(&unsure, TestVerdict::Passed, "passed 3 of 3").unwrap();
        assert!(section("## Done").contains("| Web chat | done") && !section("## In work").contains("Web chat"), "{}", plan());
        assert!(set_status(&deploy, FeatureStatus::Draft, false).unwrap().last_build.is_none(), "only the feature being built gets the result");
        std::fs::write(d.path().join(STATUS_FILE), "# My own plan\n").unwrap();
        add(d.path(), "Export", None).unwrap();
        assert_eq!(plan(), "# My own plan\n", "a plan the person wrote is never written over");
    }

    #[test]
    fn docs_an_earlier_version_kept_in_docs_are_brought_along_and_the_persons_stay() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path();
        let put = |rel: &str, text: &str| write_atomic(&app.join(rel), text.as_bytes()).unwrap();
        put("docs/specs/cart.md", "# Cart\n\n## Reference images\n- docs/design/cart/ (layout): cart\n");
        put("docs/design/cart/Cart.png", "png");
        put("docs/guide.md", "the person's");
        move_old_docs(app, false);
        assert!(app.join("docs/specs").exists(), "without our plan the folder may be the person's");

        put("docs/PLAN.md", &format!("{PLAN_BY} from docs/specs -->\n# Plan\n"));
        put(".docs/PLAN.md", "# My own plan\n");
        move_old_docs(app, false);
        let cart = find(app, "Cart").unwrap();
        assert_eq!((cart.images[0].path.as_str(), cart.images[0].exists), (".docs/design/cart/", true), "a picture is found where it is now");
        let cart = set_reference(&cart, ".docs/design/cart/", RefKind::Art, "cart").unwrap();
        assert_eq!(cart.images.len(), 1, "its line from before is replaced");
        assert!(std::fs::read_to_string(app.join(STATUS_FILE)).unwrap().contains("| Cart |"));
        assert!(app.join("docs/guide.md").exists() && !app.join("docs/PLAN.md").exists());
        assert!(app.join(".docs/PLAN.md").exists(), "a plan the person wrote stays");
        put(".docs/PLAN.md", PLAN_BY);
        write_plan(app);
        assert!(!app.join(".docs/PLAN.md").exists(), "ours has one name");
    }

    #[test]
    fn a_feature_is_done_only_when_its_review_passed_too() {
        let d = tempfile::tempdir().unwrap();
        let f = add(d.path(), "Web chat", None).unwrap();
        let f = set_status(&f, FeatureStatus::Built, false).unwrap();
        for open in [Review::NotRead, Review::ToFix] {
            let f = record_review(&f, open, "Claude, .docs/reviews/web-chat-build-1.md").unwrap();
            assert_eq!(record_test(&f, TestVerdict::Passed, "3 of 3").unwrap().status, FeatureStatus::Built, "{open:?}");
        }
        let read = record_review(&f, Review::Passed, "Claude, .docs/reviews/web-chat-build-2.md").unwrap();
        assert_eq!(record_test(&read, TestVerdict::Passed, "3 of 3").unwrap().status, FeatureStatus::Done);
    }

    #[test]
    fn a_spec_lists_its_reference_images_and_says_which_are_missing() {
        let d = tempfile::tempdir().unwrap();
        let f = add(d.path(), "Home", None).unwrap();
        std::fs::create_dir_all(d.path().join(".docs/references")).unwrap();
        std::fs::write(d.path().join(".docs/references/home.png"), b"png").unwrap();
        std::fs::create_dir_all(d.path().join(".docs/references/battle/win")).unwrap();
        for p in ["battle/a.png", "battle/win/b.JPG", "battle/notes.txt"] {
            std::fs::write(d.path().join(".docs/references").join(p), b"x").unwrap();
        }
        let body = "\n## Reference images\n- .docs/references/home.png (original): home, empty\n- `.docs/design/home.png` (Layout) home\n- .docs/references/battle/ (original): battles\n- docs/x.png (sketch): not a kind\n\n## Acceptance cases\n- a (original): not a picture\n";
        std::fs::write(&f.path, std::fs::read_to_string(&f.path).unwrap() + body).unwrap();
        let f = read(&f.path).unwrap();
        let got: Vec<(&str, RefKind, bool)> = f.images.iter().map(|i| (i.path.as_str(), i.kind, i.exists)).collect();
        assert_eq!(
            got,
            [
                (".docs/references/home.png", RefKind::Original, true),
                (".docs/design/home.png", RefKind::Layout, false),
                (".docs/references/battle/", RefKind::Original, true)
            ]
        );
        assert_eq!(pictures(&f), "3 (1 missing)", "a folder counts the pictures in it and under it");
        let f = set_reference(&f, ".docs/design/home.png", RefKind::Art, "home").unwrap();
        let f = set_reference(&f, ".docs/design/new/", RefKind::Layout, "new screens").unwrap();
        let kinds: Vec<(&str, RefKind)> = f.images.iter().map(|i| (i.path.as_str(), i.kind)).collect();
        assert_eq!(kinds[1], (".docs/design/home.png", RefKind::Art), "its line is replaced, not repeated");
        assert_eq!((kinds.len(), kinds[3]), (4, (".docs/design/new/", RefKind::Layout)), "a new one goes at the end of the list");
        let text = std::fs::read_to_string(&f.path).unwrap();
        assert!(text.contains("## Acceptance cases\n- a (original): not a picture"), "the rest is kept: {text}");
    }

    #[test]
    fn a_specs_acceptance_cases_are_its_bullets_and_numbered_lines() {
        let d = tempfile::tempdir().unwrap();
        let f = add(d.path(), "Chat", None).unwrap();
        let body =
            "\n## Acceptance cases\n- A1: send a message, it shows\n  - a detail, not a case\n2. A2: empty input is refused\n\n## Open points\n- not a case\n";
        std::fs::write(&f.path, std::fs::read_to_string(&f.path).unwrap() + body).unwrap();
        assert_eq!(acceptance_cases(&f), ["A1: send a message, it shows", "A2: empty input is refused"]);
        let translated = std::fs::read_to_string(&f.path).unwrap().replace("## Acceptance cases", "## Ca nghiệm thu");
        std::fs::write(&f.path, translated).unwrap();
        assert_eq!(acceptance_cases(&f).len(), 2, "a spec written with the heading in Vietnamese still has its cases");
        let grouped = std::fs::read_to_string(&f.path).unwrap().replace("2. A2:", "### Refused\n2. A2:");
        std::fs::write(&f.path, grouped).unwrap();
        assert_eq!(acceptance_cases(&f).len(), 2, "a sub-heading groups cases, it doesn't end them");
        let second = spec_with_cases(&f, 1..2);
        assert!(second.contains("A2:") && !second.contains("A1:") && !second.contains("a detail") && second.contains("not a case"), "{second}");
        let folder = f.path.with_extension("");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("buttons.md"), "# Buttons\n1. A3: Buy takes the price once\n- A4: Buy twice takes it once\n").unwrap();
        assert_eq!(acceptance_cases(&f)[2..], ["A3: Buy takes the price once", "A4: Buy twice takes it once"]);
        let last = spec_with_cases(&f, 3..4);
        assert!(last.contains("A4:") && !last.contains("A3:") && !last.contains("A2:") && last.contains("buttons.md"), "{last}");
        assert_eq!(list(d.path()).len(), 1, "a case file isn't a feature");
    }

    #[test]
    fn a_specs_api_section_names_its_operations() {
        let d = tempfile::tempdir().unwrap();
        let f = add(d.path(), "Cart", None).unwrap();
        let body = "\n## API\n- `GET /api/cart`: what is in it\n  - 401: not signed in\n- **POST /api/cart**: adds one\n- Errors are JSON.\n\n## Data\n- GET /not/here: x\n";
        std::fs::write(&f.path, std::fs::read_to_string(&f.path).unwrap() + body).unwrap();
        assert_eq!(api_operations(&f), ["GET /api/cart: what is in it", "POST /api/cart: adds one"]);
    }
}
