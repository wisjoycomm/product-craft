//! A feature's test: what the tester checks after a build, and the report and evidence it leaves
//! in `docs/tests/runs/<when>-<feature>/` (`report.md`, `logs/`, `shots/`).
//!
//! It checks, case by case:
//! - the project's own tests (each part's, as the build check runs them);
//! - each reference picture against our picture of the same screen, saved by the build at
//!   `docs/tests/shots/<feature>/<the picture's name>`: an original's screen must look the same,
//!   our art nearly so, our layout in where things are;
//! - each acceptance case, run by an AI tester from outside, as a person would: it starts and
//!   opens what was built, clicks through it and takes pictures, with only the tools that do that
//!   (it can't read the code or change a file). A case it passes without evidence that's there
//!   isn't counted as passed. With no such AI, the cases are reported as not checked.
//!
//! Passed only when every case was checked and passed (the feature is done); failed when one
//! failed (it's failing, to build again); otherwise unmeasured, saying what couldn't be checked.

use super::check::{OwnTestsOutcome, own_tests_check};
use super::kinds::CheckStop;
use super::*;
use product_craft_engine::features::{self, Feature, RefImage, RefKind, TestVerdict};
use product_craft_engine::tools::web_common::{block_similarity, decode_picture, perceptual_similarity, resize};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Where the build saves our pictures of a feature's screens, under the app's folder.
pub const SHOTS_DIR: &str = "docs/tests/shots";
const RUNS_DIR: &str = "docs/tests/runs";
/// Both pictures are brought to this size before they're compared.
const COMPARE: (u32, u32) = (640, 360);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseStatus {
    Passed,
    Failed,
    /// It couldn't be checked: `actual` says why.
    Unmeasured,
}

#[derive(Debug, Clone, Serialize)]
pub struct Case {
    pub id: String,
    pub what: String,
    pub expected: String,
    pub actual: String,
    pub status: CaseStatus,
    /// The files that show it, from the app's folder, and evidence ids (`ev_…`).
    pub evidence: Vec<String>,
    /// What the tester did, step by step (acceptance cases).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TestRun {
    /// The run's folder, from the app's folder.
    pub dir: String,
    pub verdict: TestVerdict,
    pub cases: Vec<Case>,
    pub feature: Feature,
}

/// How alike a picture of ours must look to a reference, out of 100, by what the reference is.
/// ponytail: one fixed bar per kind; let a spec set its own when a screen needs it.
fn bar(kind: RefKind) -> f64 {
    match kind {
        RefKind::Original => 90.0,
        RefKind::Art => 85.0,
        RefKind::Layout => 70.0,
    }
}

/// How alike two pictures look, out of 100: a layout by where things are (coarse tiles alone), an
/// original's screen or our art by detail and layout together.
fn likeness(ours: &std::path::Path, theirs: &std::path::Path, kind: RefKind) -> Result<f64, String> {
    let load = |p: &std::path::Path| {
        let bytes = std::fs::read(p).map_err(|e| format!("{} can't be read: {e}", p.display()))?;
        decode_picture(&bytes).map(|i| resize(&i, COMPARE.0, COMPARE.1)).map_err(|e| format!("{} isn't a picture: {}", p.display(), e.message))
    };
    let (a, b) = (load(ours)?, load(theirs)?);
    let layout = block_similarity(&a, &b, 16, 24);
    Ok(match kind {
        RefKind::Layout => layout * 100.0,
        RefKind::Original | RefKind::Art => (perceptual_similarity(&a, &b) + layout) * 50.0,
    })
}

/// The pictures a reference names, each with the name ours is saved under: a file's own name, or
/// a folder's pictures by their path inside it.
fn pictures_of(app: &std::path::Path, image: &RefImage) -> Vec<(PathBuf, String)> {
    let full = image.path.split('/').filter(|p| !p.is_empty()).fold(app.to_path_buf(), |p, part| p.join(part));
    if full.is_file() {
        let name = full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return vec![(full, name)];
    }
    let mut out = Vec::new();
    let mut stack = vec![full.clone()];
    while let Some(dir) = stack.pop() {
        for p in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| ["png", "jpg", "jpeg", "webp", "gif", "bmp"].contains(&x.to_string_lossy().to_lowercase().as_str())) {
                let name = p.strip_prefix(&full).map(|r| r.display().to_string().replace('\\', "/")).unwrap_or_default();
                out.push((p, name));
            }
        }
    }
    out.sort();
    out
}

fn rel(app: &std::path::Path, p: &std::path::Path) -> String {
    p.strip_prefix(app).map(|r| r.display().to_string().replace('\\', "/")).unwrap_or_else(|_| p.display().to_string())
}

/// Test `feature` of the project in `ws`: run its cases, write the report and keep the result in
/// its spec.
pub fn test_feature(ws: &Workspace, feature: &Feature, driver: Option<&Driver>, stop: &CancelToken) -> Result<TestRun, ToolError> {
    let app = ws.app_dir();
    let (_, date, time) = product_craft_engine::journal::now_utc();
    let dir_rel = format!("{RUNS_DIR}/{date}-{}-{}", time.replace(':', ""), feature.slug);
    let dir = dir_rel.split('/').fold(app.clone(), |p, part| p.join(part));
    for sub in ["logs", "shots"] {
        std::fs::create_dir_all(dir.join(sub)).map_err(|e| ToolError::io(dir.display(), e))?;
    }
    let mut cases = Vec::new();

    // The project's own tests.
    let check_stop = CheckStop::new(stop.clone());
    let root = stacks::toolchain_for(&ws.manifest.stack, ws.manifest.toolchain.as_deref(), &app);
    let parts = if root.is_some() { Vec::new() } else { stacks::parts_in(&app) };
    let mut runs = Vec::new();
    if parts.is_empty() {
        runs.push((String::new(), own_tests_check(&app, root, &check_stop, &[])?));
    } else {
        for (d, tool) in &parts {
            let name = format!("{}/", d.file_name().map(|n| n.to_string_lossy()).unwrap_or_default());
            runs.push((name, own_tests_check(d, Some(tool), &check_stop, &[])?));
        }
    }
    let log = dir.join("logs").join("tests.txt");
    let log_text: String = runs.iter().map(|(part, (_, note))| format!("== {}\n{note}\n\n", if part.is_empty() { "project" } else { part })).collect();
    product_craft_platform::write_atomic(&log, log_text.as_bytes())?;
    for (i, (part, (outcome, note))) in runs.iter().enumerate() {
        let status = match outcome {
            OwnTestsOutcome::Passed => CaseStatus::Passed,
            OwnTestsOutcome::Failed => CaseStatus::Failed,
            OwnTestsOutcome::Skipped => CaseStatus::Unmeasured,
        };
        cases.push(Case {
            id: format!("T{}", i + 1),
            what: format!("The project's own tests{}", if part.is_empty() { String::new() } else { format!(" in {part}") }),
            expected: "they run and pass".into(),
            actual: note.lines().last().unwrap_or_default().trim().to_string(),
            status,
            evidence: vec![rel(&app, &log)],
            steps: Vec::new(),
        });
    }

    // Each reference picture against ours of the same screen.
    let shots = SHOTS_DIR.split('/').fold(app.clone(), |p, part| p.join(part)).join(&feature.slug);
    let mut n = 0;
    for image in &feature.images {
        for (theirs, name) in pictures_of(&app, image) {
            n += 1;
            let ours = name.split('/').fold(shots.clone(), |p, part| p.join(part));
            let need = bar(image.kind);
            let what = format!("{name} looks like {} ({:?})", rel(&app, &theirs), image.kind).to_lowercase();
            let mut case = Case {
                id: format!("S{n}"),
                what,
                expected: format!("at least {need:.0}% alike"),
                actual: String::new(),
                status: CaseStatus::Unmeasured,
                evidence: vec![rel(&app, &theirs)],
                steps: Vec::new(),
            };
            if !ours.is_file() {
                case.actual = format!("no picture of ours: the build saves it to {}", rel(&app, &ours));
            } else {
                match likeness(&ours, &theirs, image.kind) {
                    Ok(score) => {
                        case.actual = format!("{score:.0}% alike");
                        case.status = if score >= need { CaseStatus::Passed } else { CaseStatus::Failed };
                        // The picture tested is kept with the run: the next build replaces the shot.
                        let kept = name.split('/').fold(dir.join("shots"), |p, part| p.join(part));
                        if let Some(parent) = kept.parent() {
                            std::fs::create_dir_all(parent).map_err(|e| ToolError::io(parent.display(), e))?;
                        }
                        std::fs::copy(&ours, &kept).map_err(|e| ToolError::io(kept.display(), e))?;
                        case.evidence.push(rel(&app, &kept));
                    }
                    Err(why) => case.actual = why,
                }
            }
            cases.push(case);
        }
    }
    for image in feature.images.iter().filter(|i| !i.exists) {
        n += 1;
        cases.push(Case {
            id: format!("S{n}"),
            what: format!("{} ({:?})", image.path, image.kind).to_lowercase(),
            expected: "the reference picture is there".into(),
            actual: "it isn't: add it or fix the spec's line".into(),
            status: CaseStatus::Unmeasured,
            evidence: Vec::new(),
            steps: Vec::new(),
        });
    }

    // The acceptance cases, run by the AI tester.
    let wanted = features::acceptance_cases(feature);
    let found = match (driver, wanted.is_empty()) {
        (_, true) => Ok(Vec::new()),
        (None, false) => Err("not checked: no AI can test here (a Claude Code tester, set under Who does what)".to_string()),
        (Some(d), false) => d.run(ws, feature, &wanted, &dir, stop).map_err(|e| format!("not checked: the tester stopped: {}", e.message)),
    };
    let inv = Project::open(&ws.investigation_dir()).ok();
    for (i, what) in wanted.into_iter().enumerate() {
        let id = format!("A{}", i + 1);
        let mut case = Case {
            id,
            what,
            expected: "as the spec says".into(),
            actual: String::new(),
            status: CaseStatus::Unmeasured,
            evidence: Vec::new(),
            steps: Vec::new(),
        };
        match &found {
            Err(why) => case.actual.clone_from(why),
            Ok(found) => match found.iter().find(|f| f.id.eq_ignore_ascii_case(&case.id)) {
                None => case.actual = "not checked: the tester gave no result for it".into(),
                Some(f) => judged(&mut case, f, &app, inv.as_ref()),
            },
        }
        cases.push(case);
    }

    let count = |s: CaseStatus| cases.iter().filter(|c| c.status == s).count();
    let (passed, failed, unmeasured) = (count(CaseStatus::Passed), count(CaseStatus::Failed), count(CaseStatus::Unmeasured));
    let verdict = if failed > 0 {
        TestVerdict::Failed
    } else if unmeasured > 0 || cases.is_empty() {
        TestVerdict::Unmeasured
    } else {
        TestVerdict::Passed
    };
    let summary = format!("{passed} passed, {failed} failed, {unmeasured} not checked of {}", cases.len());
    let report = report(&app, feature, &cases, verdict, &summary);
    let line = format!("{}: {summary} · {dir_rel}/report.md", format!("{verdict:?}").to_lowercase());
    product_craft_platform::write_atomic(&dir.join("report.md"), report.as_bytes())?;
    let feature = features::record_test(feature, verdict, &line)?;
    Ok(TestRun { dir: dir_rel, verdict, cases, feature })
}

/// The run's report: what was tested, each case with what was expected and found, and every file
/// of evidence with its SHA-256.
fn report(app: &std::path::Path, feature: &Feature, cases: &[Case], verdict: TestVerdict, summary: &str) -> String {
    let (_, date, time) = product_craft_engine::journal::now_utc();
    let mut s = format!(
        "# Test: {}\n\n- Spec: docs/specs/{}.md\n- When: {date} {time} UTC\n- Last build: {}\n- System: {} {}\n- Result: **{}**: {summary}\n\n",
        feature.title,
        feature.slug,
        feature.last_build.as_deref().unwrap_or("-"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        format!("{verdict:?}").to_lowercase()
    );
    s.push_str("| Case | What | Expected | Found | Status | Evidence |\n|---|---|---|---|---|---|\n");
    for c in cases {
        let cell = |t: &str| t.replace('|', "/").replace('\n', " ");
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} |",
            c.id,
            cell(&c.what),
            cell(&c.expected),
            cell(&c.actual),
            format!("{:?}", c.status).to_lowercase(),
            cell(&c.evidence.join(", "))
        );
    }
    for c in cases.iter().filter(|c| !c.steps.is_empty()) {
        let _ = writeln!(s, "\n## {}: what the tester did\n", c.id);
        for (i, step) in c.steps.iter().enumerate() {
            let _ = writeln!(s, "{}. {step}", i + 1);
        }
    }
    s.push_str("\n## Evidence\n\n");
    let mut files: Vec<String> = cases.iter().flat_map(|c| c.evidence.iter().cloned()).collect();
    files.sort();
    files.dedup();
    for f in files {
        if product_craft_evidence::is_evidence_id(&f) {
            let _ = writeln!(s, "- {f} · evidence record in investigation.cany");
            continue;
        }
        let path = f.split('/').fold(app.to_path_buf(), |p, part| p.join(part));
        let hash = std::fs::read(&path).map(|b| product_craft_evidence::sha256_hex(&b)).unwrap_or_else(|_| "missing".into());
        let _ = writeln!(s, "- {f} · sha256 {hash}");
    }
    s
}

/// The tools a tester drives the app with: it starts, opens, looks at and clicks through what was
/// built and compares pictures. Nothing that reads the code or changes a file.
pub const TESTER_TOOLS: &[&str] = &[
    "project_play",
    "project_preview",
    "web_site_open",
    "web_site_close",
    "web_pages_list",
    "web_page_show",
    "web_page_screenshot_take",
    "web_page_states_capture",
    "web_walkthrough_record",
    "web_walkthrough_check",
    "web_pixels_compare",
    "native_window_capture",
    "runtime_ui_read",
    "runtime_ui_walkthrough_record",
    "adb_app_launch",
    "adb_screenshot_take",
    "core_evidence_show",
];

/// How long the tester may take over one feature.
const TESTING: Duration = Duration::from_secs(30 * 60);

const TESTER: &str = "You're the tester of one feature of a project, in Product Craft's test step. Test it from outside, as a person would: start or open what was built, look at it, click and type through it, and judge what you see against the spec. Product Craft's tools are all you have for that (load them with ToolSearch): project_play starts a part of the project (`part`: its folder) or its built program, project_preview serves a built website, web_site_open and the web_page and web_walkthrough tools open, look at and click through pages, native_window_capture, runtime_ui_read and runtime_ui_walkthrough_record take pictures of, read and press through an app's window, adb tools do so on a phone, web_pixels_compare compares two pictures. You can't read the project's code or change its files: don't try to.";

/// What the tester found for one case.
#[derive(Debug, Clone, Deserialize)]
pub struct Found {
    pub id: String,
    pub status: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub actual: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// The AI that runs a feature's acceptance cases.
pub struct Driver {
    pub entry: crate::BackendEntry,
    pub key: Option<String>,
    pub logs: Option<PathBuf>,
}

impl Driver {
    /// The tester for `ws`: the AI chosen for testing, the project's builder or any other coding
    /// agent, the first that is Claude Code, which can be held to our tools alone.
    // ponytail: Claude Code only (`--tools ToolSearch` keeps its own file and shell tools away);
    // add another agent once it can be held the same way.
    pub fn pick(cfg: &crate::AiConfig, keys: &crate::keys::KeyStore, ws: &Workspace, logs: Option<PathBuf>) -> Option<Driver> {
        let claude =
            |e: &crate::BackendEntry| e.config.kind == BackendKind::AgentCli && crate::cli_agents::adapter_for(&e.config.model).ids().contains(&"claude-code");
        // The chosen tester, the project's builder, then any other coding agent: the first that is Claude Code.
        let chosen = super::workers::worker(cfg, "tester").map(|(b, _)| b).into_iter().chain(builder_backend(cfg, project_builder(cfg, ws)).ok());
        let entry = chosen.chain(super::workers::standby(cfg)).find(|e| claude(e))?;
        Some(Driver { key: crate::cli_agents::acp::key_for(keys, &entry.config.model, &entry.config.name, entry.config.kind), entry, logs })
    }

    /// Run `cases` of `feature` and say what was found, saving pictures to `dir`'s shots.
    fn run(&self, ws: &Workspace, feature: &Feature, cases: &[String], dir: &Path, stop: &CancelToken) -> Result<Vec<Found>, ToolError> {
        let app = ws.app_dir();
        let parts: Vec<String> = stacks::parts_in(&app).iter().filter_map(|(d, _)| d.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
        let spec = std::fs::read_to_string(&feature.path).unwrap_or_default();
        let list: String = cases.iter().enumerate().map(|(i, c)| format!("A{}. {c}\n", i + 1)).collect();
        let prompt = format!(
            "Project folder: {}\nParts: {}\nFeature: {}\nSave each picture you take to {} as <case id>-<n>.png (native_window_capture's `output`); other tools keep theirs as evidence ids (ev_…).\n\nThe acceptance cases:\n{list}\nThe spec:\n{spec}\n\nFor each case: do its steps, watch what happens, and judge it. Passed only when you saw it work and have evidence of it; failed when what you saw differs; unmeasured, with the reason, when you couldn't run or see it. Close what you opened before you end. Write steps and what you saw in the spec's language.\n\nEnd your answer with the results, one entry per case, exactly like this:\n=== RESULTS\n[{{\"id\":\"A1\",\"status\":\"passed|failed|unmeasured\",\"steps\":[\"…\"],\"actual\":\"what you saw\",\"evidence\":[\"ev_…\",\"<path of a picture you saved>\"]}}]\n=== END",
            app.display(),
            if parts.is_empty() { "the project as a whole".to_string() } else { parts.join(", ") },
            feature.title,
            dir.join("shots").display(),
        );
        // Our own inbox, answered here: the person allowed this test, which may run and look at
        // the app with these tools and no other.
        let inbox = ws.inbox_dir().join("tester");
        std::fs::create_dir_all(&inbox).map_err(|e| ToolError::io(inbox.display(), e))?;
        let spec = CliSpec {
            deep: ws.manifest.target == TargetRef::None,
            logs: self.logs.clone(),
            key: self.key.clone(),
            preamble: Some(TESTER.into()),
            mcp_args: vec!["--all-tools".into(), "--inbox".into(), inbox.display().to_string(), "--only".into(), TESTER_TOOLS.join(",")],
            ..CliSpec::new(self.entry.config.clone(), self.entry.options.clone(), false, Some(ws.investigation_dir()))
        };
        let done = AtomicBool::new(false);
        let text = std::thread::scope(|s| {
            s.spawn(|| allow_testing(&Inbox::new(&inbox), &done));
            let mut conv = crate::cli_agents::conversation(spec);
            conv.send(&prompt);
            let r = super::question::collect(conv.as_mut(), stop, TESTING);
            done.store(true, Ordering::SeqCst);
            r
        })?
        .0;
        let _ = std::fs::remove_dir_all(&inbox);
        results(&text).ok_or_else(|| {
            ToolError::new(ErrorCode::Internal, "the tester's answer had no results")
                .with_details(json!({"answer": text.chars().rev().take(2000).collect::<String>().chars().rev().collect::<String>()}))
        })
    }
}

/// Answer the tester's approvals until `done`: its tools are allowed, nothing else.
fn allow_testing(inbox: &Inbox, done: &AtomicBool) {
    while !done.load(Ordering::SeqCst) {
        for r in inbox.pending() {
            let ours = r.action.as_deref().and_then(|a| a.strip_prefix("tool:")).is_some_and(|t| TESTER_TOOLS.contains(&t));
            if let Err(e) = inbox.answer(&r.id, &Answer { allow: Some(ours), ..Default::default() }) {
                log::warn!("couldn't answer the tester's approval: {}", e.message);
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The results at the end of the tester's answer.
fn results(text: &str) -> Option<Vec<Found>> {
    let body = text.rsplit_once("=== RESULTS")?.1;
    let body = body.split("=== END").next()?;
    let (start, end) = (body.find('[')?, body.rfind(']')?);
    serde_json::from_str(body.get(start..=end)?).ok()
}

/// `case` as the tester found it. A pass needs evidence that's there: a picture in the project or
/// an evidence record; without it the case isn't counted as passed.
fn judged(case: &mut Case, f: &Found, app: &Path, inv: Option<&Project>) {
    case.steps.clone_from(&f.steps);
    case.actual.clone_from(&f.actual);
    for e in &f.evidence {
        let e = e.trim();
        if product_craft_evidence::is_evidence_id(e) {
            if inv.is_some_and(|p| p.load_evidence(e).is_ok()) {
                case.evidence.push(e.to_string());
            }
            continue;
        }
        let path = Path::new(e);
        let path = if path.is_absolute() { path.to_path_buf() } else { e.split('/').fold(app.to_path_buf(), |p, part| p.join(part)) };
        if path.is_file() && path.starts_with(app) {
            case.evidence.push(rel(app, &path));
        }
    }
    case.status = match f.status.trim().to_lowercase().as_str() {
        "passed" if case.evidence.is_empty() => {
            case.actual = format!("{} (not counted: passed without evidence that's there)", case.actual);
            CaseStatus::Unmeasured
        }
        "passed" => CaseStatus::Passed,
        "failed" => CaseStatus::Failed,
        _ => CaseStatus::Unmeasured,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(path: &std::path::Path, rgb: [u8; 3], half: Option<[u8; 3]>) {
        let (w, h) = (64u32, 36u32);
        let mut rgba = Vec::new();
        for y in 0..h {
            for _ in 0..w {
                let c = if y >= h / 2 { half.unwrap_or(rgb) } else { rgb };
                rgba.extend([c[0], c[1], c[2], 255]);
            }
        }
        let img = product_craft_engine::tools::web_common::Image { width: w, height: h, rgba };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, product_craft_engine::tools::web_common::encode_png(&img).unwrap()).unwrap();
    }

    #[test]
    fn a_picture_like_its_reference_passes_one_unlike_fails_and_a_missing_one_is_not_checked() {
        let d = tempfile::tempdir().unwrap();
        let refs = d.path().join("docs/references/chat");
        png(&refs.join("home.png"), [30, 40, 60], Some([240, 240, 240]));
        png(&refs.join("settings.png"), [30, 40, 60], None);
        png(&refs.join("about.png"), [10, 10, 10], None);
        let shots = d.path().join(SHOTS_DIR).join("chat");
        png(&shots.join("home.png"), [30, 40, 60], Some([240, 240, 240]));
        png(&shots.join("settings.png"), [250, 250, 250], None);
        let kinds = |name: &str| {
            let image = RefImage { path: "docs/references/chat/".into(), kind: RefKind::Original, screen: String::new(), exists: true, files: 3 };
            let (theirs, n) = pictures_of(d.path(), &image).into_iter().find(|(_, n)| n == name).unwrap();
            (likeness(&shots.join(&n), &theirs, RefKind::Original), theirs)
        };
        let (same, _) = kinds("home.png");
        let (other, _) = kinds("settings.png");
        assert!(same.as_ref().is_ok_and(|s| *s >= bar(RefKind::Original)), "{same:?}");
        assert!(other.as_ref().is_ok_and(|s| *s < bar(RefKind::Original)), "{other:?}");
        let (gone, _) = kinds("about.png");
        assert!(gone.is_err(), "no picture of ours is said, not scored");
    }

    #[test]
    fn the_testers_pass_counts_only_with_evidence_that_is_there() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        png(&d.path().join("docs/tests/runs/r/shots/A1-1.png"), [1, 2, 3], None);
        png(&outside.path().join("x.png"), [1, 2, 3], None);
        let shot = d.path().join("docs/tests/runs/r/shots/A1-1.png").display().to_string().replace('\\', "/");
        let away = outside.path().join("x.png").display().to_string().replace('\\', "/");
        let text = format!(
            "I ran them.\n=== RESULTS\n[{{\"id\":\"A1\",\"status\":\"passed\",\"steps\":[\"open\"],\"actual\":\"it shows\",\"evidence\":[\"{shot}\"]}},\
             {{\"id\":\"A2\",\"status\":\"passed\",\"actual\":\"fine\",\"evidence\":[\"docs/none.png\",\"{away}\",\"ev_0000000000000000\"]}},\
             {{\"id\":\"a3\",\"status\":\"failed\",\"actual\":\"no button\"}}]\n=== END\nbye"
        );
        let found = results(&text).expect("results are read");
        let case = |id: &str| Case {
            id: id.into(),
            what: String::new(),
            expected: String::new(),
            actual: String::new(),
            status: CaseStatus::Unmeasured,
            evidence: Vec::new(),
            steps: Vec::new(),
        };
        let judge = |id: &str| {
            let mut c = case(id);
            judged(&mut c, found.iter().find(|f| f.id.eq_ignore_ascii_case(id)).unwrap(), d.path(), None);
            c
        };
        let (a1, a2, a3) = (judge("A1"), judge("A2"), judge("A3"));
        assert_eq!(a1.status, CaseStatus::Passed);
        assert_eq!(a1.evidence, ["docs/tests/runs/r/shots/A1-1.png"]);
        assert_eq!(a2.status, CaseStatus::Unmeasured, "a missing file, one outside the project and an unknown record are no evidence");
        assert!(a2.evidence.is_empty());
        assert_eq!(a3.status, CaseStatus::Failed);
        assert!(results("no results here").is_none());
    }
}
