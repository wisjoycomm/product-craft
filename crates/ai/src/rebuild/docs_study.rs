//! Study of a person's own project, with no original to recreate: map it, then have one AI write
//! its docs and another review them against the code, a few rounds, until the person approves.
//!
//! Both AIs only read: they answer with text, and this module writes what they return, only
//! under `docs/`, so a study never changes the project's code. A spec the person approved is never
//! written over; sending it back to study (`project_feature_study`) opens it again.
//!
//! ```text
//! map ─► write ─► review ─► write ─► review … (until no blocking points, or `rounds`)
//!                                           └─► specs wait for the person's approval
//! ```

use super::*;
use product_craft_engine::features::{self, FeatureStatus};
use product_craft_engine::workspace::Step;
use serde::Serialize;
use std::fmt::Write as _;

/// Longest one writer or reviewer turn may take: it reads the whole project.
const TURN: Duration = Duration::from_secs(20 * 60);
/// Where each review round is kept, under the app folder.
pub const REVIEWS_DIR: &str = "docs/reviews";

const WRITER: &str = "You're writing the documentation of a project the person is already building, in Product Craft's study step. Read its code with your tools (Read, Glob, Grep). Don't create, change or delete any file and don't run anything: return the files you write as text, each exactly like this:\n\n=== FILE: docs/overview.md\n<the whole file>\n=== END\n\nWrite:\n- docs/overview.md: what the product does, for whom, how and where it runs, and its parts.\n- docs/architecture.md: each part (folder), what it holds, how the parts connect, its data, and how each is built and tested.\n- docs/specs/<slug>.md, one per feature the code already has or the person asked for. Start each with this front matter:\n---\nfeature: <title>\nstatus: draft\nreview_rounds: 0\narea: <frontend, backend or infra: the kind of work it mostly is>\npriority: <1 core: the product doesn't work without it; 2 important; 3 can come later>\n---\nthen sections for what it does, its source (the files and lines it lives in), fidelity (ours, unless the person said it copies something), reference images, acceptance cases (steps, expected result, how it's checked), and open points.\n\nA feature with screens has a section headed exactly \"## Reference images\": one line per picture its screens are compared with, as `- <path from the project folder> (<kind>): <screen or state>`. The kind is original (a screen of the original it copies: ours must look the same), layout (our own layout, such as a FigCraft render in docs/design: ours must match its places and sizes) or art (our final art: it replaces the layout of the same screen). Where a feature has many screens (a game's), give the folder that holds their pictures on one line instead, each picture named by its screen. Look for them in docs/references, docs/design and capture. List only files and folders that are there; a screen with no picture goes under open points, asking the person for one (a screenshot of the original, or a layout). Each screen's acceptance cases compare ours with its picture.\n\nWrite in depth: a reader who has never seen the code should understand what each part does, why, and how it fits the whole. Where the product depends on outside rules (laws, platform policies, how a platform ranks content), research them on the web and cite each source by its URL. Rules: back every claim with the file and line it comes from, or the URL. What you can't confirm goes under open points, never guessed. Write in the language the project's own docs, README and user-facing text are written in. Return a file only when you write or change it, and keep what's already right in it. Paths are relative to the project folder and stay under docs/.";

const REVIEWER: &str = "You're reviewing the draft documentation of a project, in Product Craft's study step, as a critic who checks it against the code. Read the docs and the code with your tools (Read, Glob, Grep). Don't create, change or delete any file and don't run anything. For each problem give: where it is (file and section), what's wrong or missing, the evidence (file and line in the code), and a fix you propose. Group them under three headings: Blocking (a wrong claim, a missing feature, an acceptance case that can't be checked, a reference image whose file isn't there or a screen not compared with its picture), Should fix, and Needs the person (a decision only they can make, or a picture only they can give: a screen with no reference image). Write in the language the docs are written in. End with one line, exactly: BLOCKING: <number of blocking points>";

/// Who studies, and what the person asked of it.
pub struct StudyPlan<'a> {
    /// The AI that writes the docs.
    pub writer: &'a crate::BackendEntry,
    /// The AI that reviews them (it may be the same).
    pub reviewer: &'a crate::BackendEntry,
    pub logs: Option<PathBuf>,
    /// Most write-and-review rounds, 1 to 5.
    pub rounds: u32,
    /// The person's notes on the docs, ahead of the reviewer's.
    pub notes: Option<String>,
    /// Study only this feature's spec (its slug or title); the other docs are context. An
    /// approved spec studied again waits for approval again.
    pub feature: Option<String>,
    /// The coding agents that take over when the writer or reviewer can't go on
    /// ([`super::workers::standby`]).
    pub standby: Vec<crate::BackendEntry>,
}

/// What a study did.
#[derive(Debug, Clone, Serialize)]
pub struct StudyOutcome {
    /// Docs written, relative to the app folder.
    pub written: Vec<PathBuf>,
    /// The review of each round.
    pub reviews: Vec<PathBuf>,
    /// Blocking points the last review left; None when it didn't say.
    pub blocking_left: Option<u32>,
    /// The features, now waiting for the person's approval (or approved before).
    pub features: Vec<features::Feature>,
    pub cost_usd: Option<f64>,
}

const ORIGINAL_WRITER: &str = "You're writing the plan of a product that recreates an original, in Product Craft's study step. Everything known about the original is below; don't try to open or read any file, and don't create, change or run anything. Return the files you write as text, each exactly like this:\n\n=== FILE: docs/overview.md\n<the whole file>\n=== END\n\nWrite:\n- docs/overview.md: what the product does, for whom, its screens and how a person moves between them.\n- docs/specs/<slug>.md, one per feature to build, the core ones first. Start each with this front matter:\n---\nfeature: <title>\nstatus: draft\nreview_rounds: 0\narea: <frontend, backend or infra>\npriority: <1 core: the product doesn't work without it; 2 important; 3 can come later>\n---\nthen sections for what it does, how faithful to the original it must be, acceptance cases (steps, expected result, how it's checked) and open points.\n\nSay only what the material below shows or the person asked for; what you can't tell goes under open points as a question for them, never guessed. Write in the language of the person's request. Paths stay under docs/.";

/// The study of a project that recreates an original: one pass by the writer over what was seen of
/// it. The writer reads no files, so what a run's mode kept closed stays closed.
// ponytail: no AI review round, as the reviewer would need the drafts inline; the person reviews.
fn study_original(hub: &AiHub, plan: &StudyPlan<'_>, ws: &mut Workspace, cancel: &CancelToken, report: &dyn Fn(&str)) -> Result<StudyOutcome, ToolError> {
    let app = ws.app_dir();
    std::fs::create_dir_all(&app).map_err(|e| ToolError::io(app.display(), e))?;
    let mut prompt = format!("{ORIGINAL_WRITER}\n\nWhat the person asked for: {}", ws.manifest.request.trim());
    let seen = std::fs::read_to_string(ws.capture_dir().join("README.md")).unwrap_or_default();
    if seen.trim().is_empty() {
        prompt.push_str("\n\nThe original hasn't been looked at yet: work from the request.");
    } else {
        let seen: String = seen.chars().take(60_000).collect();
        let _ = write!(prompt, "\n\nWhat was seen of the original:\n\n{seen}");
    }
    let mut pictures: Vec<String> =
        std::fs::read_dir(ws.root.join("reference")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    pictures.sort();
    if !pictures.is_empty() {
        let _ = write!(prompt, "\n\nPictures of the original the person gave, in reference/: {}.", pictures.join(", "));
    }
    let only = match plan.feature.as_deref() {
        Some(name) => {
            let f = features::find(&app, name)?;
            let old = std::fs::read_to_string(&f.path).map_err(|e| ToolError::io(f.path.display(), e))?;
            let path = format!("docs/specs/{}.md", f.slug);
            let _ = write!(prompt, "\n\nWrite only {path}, the feature \"{}\". Its spec now:\n\n{old}", f.title);
            if f.status.agreed() {
                features::set_status(&f, FeatureStatus::Draft, false)?;
            }
            Some(path)
        }
        None => None,
    };
    let notes_dir = super::notes::notes_dir(&ws.inbox_dir());
    let mut asked: Vec<String> = plan.notes.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    asked.extend(super::notes::claim(&notes_dir));
    if !asked.is_empty() {
        let _ = write!(prompt, "\n\nThe person's notes. Follow them:\n- {}", asked.join("\n- "));
    }
    let approved: Vec<String> = features::list(&app).into_iter().filter(|f| f.status.agreed()).map(|f| format!("docs/specs/{}.md", f.slug)).collect();
    note(ws, Status::Inspecting, "Writing the docs and features…")?;
    report("Writing the docs and features");
    let (answer, cost) = turn(hub, plan.writer, plan, ws, &prompt, cancel, report)?;
    let mut out = StudyOutcome { written: Vec::new(), reviews: Vec::new(), blocking_left: None, features: Vec::new(), cost_usd: cost };
    for (rel, text) in returned_files(&answer) {
        if approved.contains(&rel) || only.as_ref().is_some_and(|p| *p != rel) {
            continue;
        }
        let path = rel_path(&app, &rel);
        let before = features::read(&path).ok();
        product_craft_platform::write_atomic(&path, text.as_bytes())?;
        if rel.starts_with("docs/specs/")
            && let Ok(mut f) = features::read(&path)
        {
            if let Some(old) = before {
                if let Some(b) = &old.builder {
                    f = features::set_builder(&f, Some(b))?;
                }
                f = features::set_priority(&f, old.priority)?;
            }
            features::set_status(&f, FeatureStatus::NeedsApproval, false)?;
        }
        out.written.push(PathBuf::from(rel));
    }
    out.features = features::list(&app);
    if out.written.is_empty() {
        return Err(
            ToolError::new(ErrorCode::ProgramFailed, "The AI answered without writing any doc.").with_remediation("Press Create docs and features again.")
        );
    }
    note(ws, Status::Stopped, "The docs and features are written. Read them and approve the ones that are right.")?;
    Ok(out)
}

/// The project's parts and what's in its docs, in Markdown: what both AIs start from.
pub fn project_map(app: &Path) -> String {
    let mut s = String::from("# Project map\n\n## Parts\n\n");
    let root = stacks::toolchain_in(app);
    let parts: Vec<(PathBuf, &stacks::Toolchain)> = match root {
        Some(t) => vec![(app.to_path_buf(), t)],
        None => stacks::parts_in(app),
    };
    if parts.is_empty() {
        s.push_str("- No part Product Craft knows how to build or test.\n");
    }
    for (dir, t) in &parts {
        let name = if dir == app { "./".to_string() } else { format!("{}/", dir.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()) };
        let _ = writeln!(s, "- `{name}`: {} (build `{}`, test `{}`)", t.name, t.build.join(" "), t.test.join(" "));
    }
    s.push_str("\n## Docs\n\n");
    let docs = docs_in(app);
    if docs.is_empty() {
        s.push_str("- None yet.\n");
    }
    for d in &docs {
        let _ = writeln!(s, "- `{}`", d.display().to_string().replace('\\', "/"));
    }
    s.push_str("\n## Features\n\n");
    let all = features::list(app);
    if all.is_empty() {
        s.push_str("- None yet.\n");
    }
    for f in &all {
        let _ = writeln!(s, "- {} (`{}`): {:?}", f.title, f.slug, f.status);
    }
    let designs = std::fs::read_dir(app.join("docs").join("design"))
        .map(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "figcraft")).count())
        .unwrap_or(0);
    let _ = writeln!(s, "\n## Design\n\n- {designs} FigCraft file(s) in docs/design/.");
    s
}

/// Markdown files under `docs/` (two levels), relative to `app`, sorted.
fn docs_in(app: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![app.join("docs")];
    for _ in 0..3 {
        let mut next = Vec::new();
        for dir in std::mem::take(&mut dirs) {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten().take(500) {
                let p = e.path();
                if p.is_dir() {
                    next.push(p);
                } else if p.extension().is_some_and(|x| x == "md")
                    && let Ok(rel) = p.strip_prefix(app)
                {
                    out.push(rel.to_path_buf());
                }
            }
        }
        dirs = next;
    }
    out.sort();
    out
}

/// The files a writer returned, as (path under the app folder, text). Anything outside `docs/`,
/// not Markdown, climbing out with `..`, or under the reviews folder is dropped.
pub fn returned_files(answer: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = answer.replace("\r\n", "\n");
    while let Some(start) = rest.find("=== FILE: ") {
        let after = &rest[start + "=== FILE: ".len()..];
        let Some((path, body)) = after.split_once('\n') else { break };
        let (text, tail) = body.split_once("\n=== END").unwrap_or((body, ""));
        let path = path.trim().trim_matches('`').replace('\\', "/");
        let safe = path.starts_with("docs/")
            && path.ends_with(".md")
            && !path.split('/').any(|p| p == ".." || p.is_empty())
            && !path.starts_with(&format!("{REVIEWS_DIR}/"));
        if safe {
            out.push((path, format!("{}\n", text.trim_end())));
        }
        rest = tail.to_string();
    }
    out
}

/// The number on the review's last `BLOCKING: n` line.
pub fn blocking(review: &str) -> Option<u32> {
    review.lines().rev().find_map(|l| l.trim().trim_matches('*').strip_prefix("BLOCKING:").and_then(|n| n.trim().trim_matches('*').parse().ok()))
}

fn rel_path(app: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(app.to_path_buf(), |p, part| p.join(part))
}

/// One read-only turn by `entry`, or by the first of the plan's standby that can take it: an AI that can't
/// study (an API backend) is passed over, and one that can't go on (signed out, out of credit, its
/// allowance used up) hands the turn to the next, saying so through `report`.
fn turn(
    hub: &AiHub,
    entry: &crate::BackendEntry,
    plan: &StudyPlan<'_>,
    ws: &Workspace,
    prompt: &str,
    cancel: &CancelToken,
    report: &dyn Fn(&str),
) -> Result<(String, Option<f64>), ToolError> {
    // ponytail: coding agents that can be held to reading only; an API backend gets the
    // ReadOnlyHost loop question.rs uses when someone asks for it.
    let can = |e: &crate::BackendEntry| e.config.kind == BackendKind::AgentCli && crate::cli_agents::adapter_for(&e.config.model).answers_questions();
    let mut tried: Vec<&str> = Vec::new();
    let mut last = None;
    for e in std::iter::once(entry).chain(&plan.standby) {
        if tried.contains(&e.config.name.as_str()) {
            continue;
        }
        tried.push(&e.config.name);
        if !can(e) {
            continue;
        }
        if e.config.name != entry.config.name {
            report(&format!("{} studies instead of {}.", e.config.name, entry.config.name));
        }
        match one_turn(hub, e, plan.logs.clone(), ws, prompt, cancel) {
            Ok(r) => return Ok(r),
            Err((error, true)) if !cancel.is_cancelled() => {
                report(&format!("{} couldn't go on: {}", e.config.name, error.message));
                last = Some(error);
            }
            Err((error, _)) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| {
        ToolError::new(ErrorCode::FeatureMissing, format!("{} can't study a project here, and no coding agent is set up to study instead.", entry.config.name))
            .with_remediation("Add Claude Code or Codex in Settings → AI (Detect finds them on this computer), then study again.")
    }))
}

/// One read-only turn of the AI in `entry`, started fresh (no builder session), in the project's
/// folder. A person's own project has no original, so reading its files is what Deep mode's
/// question access allows: Read, Glob and Grep, nothing that writes or runs. The error says
/// whether another AI may manage what this one couldn't.
fn one_turn(
    hub: &AiHub,
    entry: &crate::BackendEntry,
    logs: Option<PathBuf>,
    ws: &Workspace,
    prompt: &str,
    cancel: &CancelToken,
) -> Result<(String, Option<f64>), (ToolError, bool)> {
    let spec = CliSpec {
        question: true,
        deep: ws.manifest.target == TargetRef::None,
        logs,
        key: crate::cli_agents::acp::key_for(&hub.keys, &entry.config.model, &entry.config.name, entry.config.kind),
        ..CliSpec::new(entry.config.clone(), crate::BackendOptions { research: true, ..entry.options.clone() }, false, Some(ws.app_dir()))
    };
    let mut conv = crate::cli_agents::conversation(spec);
    conv.send(prompt);
    match super::question::collect(conv.as_mut(), cancel, TURN) {
        Ok((text, cost, _)) => Ok((text, cost)),
        Err(e) => {
            let switch = conv.last_failure().is_some_and(crate::failure::TurnFailure::another_ai_may_work);
            Err((e, switch))
        }
    }
}

fn note(ws: &mut Workspace, status: Status, text: &str) -> Result<(), ToolError> {
    ws.set_status(status, text)?;
    product_craft_engine::feed::append(ws, product_craft_engine::feed::FeedItem::Step { step: Step::Study, text: text.to_string() })
}

/// Study `ws` (see [`study_once`]); a failure leaves the project waiting for the person, not
/// looking busy.
pub fn study(hub: &AiHub, plan: &StudyPlan<'_>, ws: &mut Workspace, cancel: &CancelToken, report: &dyn Fn(&str)) -> Result<StudyOutcome, ToolError> {
    let r = study_once(hub, plan, ws, cancel, report);
    if let Err(e) = &r {
        let _ = note(ws, Status::NeedsYou, &format!("The study stopped: {}", e.message));
    }
    r
}

/// Study `ws`: map it, write and review its docs for up to `rounds` rounds, and leave its specs
/// waiting for the person. `writer` and `reviewer` are the AIs that write and review.
fn study_once(hub: &AiHub, plan: &StudyPlan<'_>, ws: &mut Workspace, cancel: &CancelToken, report: &dyn Fn(&str)) -> Result<StudyOutcome, ToolError> {
    if ws.manifest.target != TargetRef::None {
        return study_original(hub, plan, ws, cancel, report);
    }
    let StudyPlan { writer, reviewer, rounds, notes, feature, .. } = plan;
    let app = ws.app_dir();
    let only = match feature.as_deref() {
        Some(name) => {
            let f = features::find(&app, name)?;
            Some(if f.status.agreed() { features::set_status(&f, FeatureStatus::Draft, false)? } else { f })
        }
        None => None,
    };
    let only_path = only.as_ref().map(|f| format!("docs/specs/{}.md", f.slug));
    let scope = match &only {
        Some(f) => format!(
            "\n\nStudy only the feature \"{}\": return {} alone; the other docs are context, leave them.",
            f.title,
            only_path.as_deref().unwrap_or_default()
        ),
        None => String::new(),
    };
    let review_scope = match &only_path {
        Some(p) => format!("\n\nReview only {p}; read the other docs only for context."),
        None => String::new(),
    };
    // A feature's reviews are kept apart from the whole project's.
    let prefix = only.as_ref().map_or_else(|| "round-".to_string(), |f| format!("{}-round-", f.slug));
    note(ws, Status::Inspecting, "Mapping the project…")?;
    let map = project_map(&app);
    let capture = ws.capture_dir();
    std::fs::create_dir_all(&capture).map_err(|e| ToolError::io(capture.display(), e))?;
    product_craft_platform::write_atomic(&capture.join("README.md"), map.as_bytes())?;
    let mut out = StudyOutcome { written: Vec::new(), reviews: Vec::new(), blocking_left: None, features: Vec::new(), cost_usd: None };
    let mut add_cost = |c: Option<f64>| {
        if let Some(c) = c {
            out.cost_usd = Some(out.cost_usd.unwrap_or(0.0) + c);
        }
    };
    let mut review = String::new();
    let rounds = (*rounds).clamp(1, 5);
    // Reviews are numbered on from an earlier study's, so none is written over.
    let first = std::fs::read_dir(rel_path(&app, REVIEWS_DIR))
        .map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&prefix)).count() as u32)
        .unwrap_or(0);
    let inbox_notes = super::notes::notes_dir(&ws.inbox_dir());
    let mut asked: Vec<String> = notes.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(String::from).into_iter().collect();
    let mut done = 0;
    for round in 1..=rounds {
        note(ws, Status::Inspecting, &format!("Writing the docs (round {round} of up to {rounds})…"))?;
        report(&format!("Writing the docs, round {round}"));
        let approved: Vec<String> = features::list(&app).into_iter().filter(|f| f.status.agreed()).map(|f| format!("docs/specs/{}.md", f.slug)).collect();
        let mut prompt = format!("{WRITER}{scope}\n\n{map}");
        if !approved.is_empty() {
            let _ = write!(prompt, "\n\nApproved specs, leave them as they are: {}.", approved.join(", "));
        }
        if !ws.manifest.request.trim().is_empty() {
            let _ = write!(prompt, "\n\nWhat the person asked for: {}", ws.manifest.request.trim());
        }
        // What the person wrote, in the call or in the box while it worked: read at this step.
        asked.extend(super::notes::claim(&inbox_notes));
        if !asked.is_empty() {
            let _ = write!(prompt, "\n\nThe person's notes on the docs. Follow them; they come before the reviewer's:\n- {}", asked.join("\n- "));
        }
        if !review.is_empty() {
            let _ = write!(
                prompt,
                "\n\nThe reviewer's notes on your last draft. Fix every blocking point and what you agree should be fixed; list what needs the person under open points:\n\n{review}"
            );
        }
        let (answer, cost) = turn(hub, writer, plan, ws, &prompt, cancel, report)?;
        add_cost(cost);
        for (rel, text) in returned_files(&answer) {
            if approved.contains(&rel) || only_path.as_ref().is_some_and(|p| *p != rel) {
                continue;
            }
            let path = rel_path(&app, &rel);
            // The person's choice of who builds a feature, and how soon, outlives its spec being
            // written again.
            let before = features::read(&path).ok();
            product_craft_platform::write_atomic(&path, text.as_bytes())?;
            if let (Some(old), Ok(mut f)) = (before, features::read(&path))
                && rel.starts_with("docs/specs/")
            {
                if let Some(b) = old.builder {
                    f = features::set_builder(&f, Some(&b))?;
                }
                features::set_priority(&f, old.priority)?;
            }
            if !out.written.iter().any(|w| w == Path::new(&rel)) {
                out.written.push(PathBuf::from(rel));
            }
        }
        note(ws, Status::Inspecting, &format!("Reviewing the docs against the code (round {round})…"))?;
        report(&format!("Reviewing, round {round}"));
        // What can be checked without a model is checked here, every round: each cited file and
        // line is there, each listed picture is there. The reviewer gets the result to judge.
        let broken = checked(&app, &out.written);
        let facts = if broken.is_empty() {
            "Product Craft checked every file:line citation and listed picture in the docs: all are there.".to_string()
        } else {
            format!(
                "Product Craft checked the docs mechanically and found these broken; each is a blocking point unless you show it isn't:\n- {}",
                broken.join("\n- ")
            )
        };
        let (text, cost) = turn(hub, reviewer, plan, ws, &format!("{REVIEWER}{review_scope}\n\n{facts}\n\n{}", project_map(&app)), cancel, report)?;
        add_cost(cost);
        let rel = format!("{REVIEWS_DIR}/{prefix}{}.md", first + round);
        let text = if broken.is_empty() { text } else { format!("{}\n\n## Checked by Product Craft\n\n- {}\n", text.trim_end(), broken.join("\n- ")) };
        product_craft_platform::write_atomic(&rel_path(&app, &rel), format!("{}\n", text.trim_end()).as_bytes())?;
        out.reviews.push(PathBuf::from(rel));
        // A broken citation keeps the round from passing, whatever the reviewer counted.
        out.blocking_left = blocking(&text).map(|n| n.max(broken.len() as u32)).or((!broken.is_empty()).then_some(broken.len() as u32));
        review = text;
        done = first + round;
        if out.blocking_left == Some(0) {
            break;
        }
    }
    // ponytail: counts one review per study, however many rounds ran; count each round when the
    // feature page shows them.
    let studied = |f: &&features::Feature| only.as_ref().is_none_or(|o| o.slug == f.slug);
    for f in features::list(&app).iter().filter(|f| !f.status.agreed()).filter(studied) {
        features::set_status(f, FeatureStatus::NeedsApproval, done > 0)?;
    }
    out.features = features::list(&app);
    let waiting = out.features.iter().filter(|f| f.status == FeatureStatus::NeedsApproval).count();
    let left = match out.blocking_left {
        Some(0) => "no blocking points left".to_string(),
        Some(n) => format!("{n} blocking point(s) left, see {REVIEWS_DIR}/{prefix}{done}.md"),
        None => format!("the last review didn't count its blocking points, see {REVIEWS_DIR}/{prefix}{done}.md"),
    };
    let cost = out.cost_usd.map(|c| format!(" The study cost ${c:.2}.")).unwrap_or_default();
    note(ws, Status::NeedsYou, &format!("The docs are ready for you: {waiting} feature spec(s) wait for your approval; {left}.{cost}"))?;
    Ok(out)
}

/// What's broken in the docs `written` (paths from `app`): a cited `file:line` (or `file:a-b`)
/// whose file or line isn't there, and a spec's listed picture that isn't there.
fn checked(app: &Path, written: &[PathBuf]) -> Vec<String> {
    let mut broken = Vec::new();
    for doc in written {
        let rel = doc.display().to_string().replace('\\', "/");
        let Ok(text) = std::fs::read_to_string(rel_path(app, &rel)) else { continue };
        for (file, line) in citations(&text) {
            let lines = if file.contains("..") { None } else { std::fs::read_to_string(rel_path(app, &file)).ok().map(|t| t.lines().count()) };
            match lines {
                None => broken.push(format!("{rel} cites {file}:{line}, a file that isn't there")),
                Some(n) if line > n => broken.push(format!("{rel} cites {file}:{line}, past its last line ({n})")),
                _ => {}
            }
        }
        if rel.starts_with("docs/specs/")
            && let Ok(f) = features::read(&rel_path(app, &rel))
        {
            broken.extend(f.images.iter().filter(|i| !i.exists).map(|i| format!("{rel} lists the picture {}, which isn't there", i.path)));
        }
    }
    broken.dedup();
    broken
}

/// The `path:line` and `path:first-last` citations in `text` (the last line for a range). A path
/// has a `.` in its file name; web addresses aren't citations.
fn citations(text: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || "`()[]<>,;\"'".contains(c)) {
        let word = word.trim_end_matches(['.', ':']);
        let Some((path, lines)) = word.rsplit_once(':') else { continue };
        let last = lines.rsplit('-').next().unwrap_or_default();
        let Ok(line) = last.parse::<usize>() else { continue };
        let name = path.rsplit('/').next().unwrap_or_default();
        if path.contains("://") || !name.contains('.') || line == 0 {
            continue;
        }
        out.push((path.trim_start_matches("./").to_string(), line));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cited_lines_and_pictures_that_are_not_there_are_found() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("web/server")).unwrap();
        std::fs::write(d.path().join("web/server/chat.ts"), "a\nb\nc\n").unwrap();
        let f = features::add(d.path(), "Chat", None).unwrap();
        let body = "\nSee `web/server/chat.ts:2`, (web/server/chat.ts:1-3), web/server/chat.ts:9 and gone.ts:1.\nhttps://example.com:443 and 10:30 aren't citations.\n\n## Reference images\n- docs/design/chat/ (layout): chat\n";
        std::fs::write(&f.path, std::fs::read_to_string(&f.path).unwrap() + body).unwrap();
        let broken = checked(d.path(), &[PathBuf::from("docs/specs/chat.md")]);
        assert_eq!(broken.len(), 3, "{broken:?}");
        assert!(broken[0].contains("chat.ts:9, past its last line (3)") && broken[1].contains("gone.ts:1, a file that isn't there"), "{broken:?}");
        assert!(broken[2].contains("docs/design/chat/"), "{broken:?}");
    }

    #[test]
    fn only_markdown_under_docs_is_taken_from_a_writers_answer() {
        let answer = "Here they are.\n=== FILE: docs/overview.md\n# Tổng quan\nText\n=== END\n=== FILE: web/server/app.ts\nhack\n=== END\n=== FILE: docs/../AGENTS.md\nx\n=== END\n=== FILE: docs/reviews/round-1.md\nfake\n=== END\r\n=== FILE: `docs/specs/chat.md`\r\n---\r\nfeature: Chat\r\n---\r\n=== END\n";
        let files = returned_files(answer);
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["docs/overview.md", "docs/specs/chat.md"]);
        assert_eq!(files[0].1, "# Tổng quan\nText\n");
    }

    #[test]
    fn the_last_blocking_line_counts() {
        assert_eq!(blocking("## Blocking\n- BLOCKING: 9 is mentioned\n\nBLOCKING: 2\n"), Some(2));
        assert_eq!(blocking("**BLOCKING: 0**"), Some(0));
        assert_eq!(blocking("no count"), None);
    }

    #[test]
    fn the_map_names_the_parts_and_what_the_docs_hold() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("web")).unwrap();
        std::fs::write(d.path().join("web").join("package.json"), "{}").unwrap();
        features::add(d.path(), "Chat", None).unwrap();
        let map = project_map(d.path());
        assert!(map.contains("`web/`: Node.js") && map.contains("docs/specs/chat.md") && map.contains("Chat (`chat`)"), "{map}");
    }
}
