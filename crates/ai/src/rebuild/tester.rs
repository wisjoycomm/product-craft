//! A feature's test: what the tester checks after a build, and the report and evidence it leaves
//! in `.docs/tests/runs/<when>-<feature>/` (`report.md`, `logs/`, `shots/`).
//!
//! It checks, case by case:
//! - the project's own tests (each part's, as the build check runs them);
//! - each reference picture against our picture of the same screen, saved by the build at
//!   `.docs/tests/shots/<feature>/<the picture's name>`: an original's screen must look the same,
//!   our art nearly so, our layout in where things are;
//! - each acceptance case, run by an AI tester from outside, as a person would: it starts and
//!   opens what was built, clicks through it and takes pictures, with only the tools that do that
//!   (it can't read the code or change a file). A Unity project the person has open is played in
//!   that editor, as it has no built program. A case it passes without evidence that's there
//!   isn't counted as passed. With no such AI, the cases are reported as not checked.
//!
//! Passed only when every case was checked and passed (the feature is done); failed when one
//! failed (it's failing, to build again); otherwise unmeasured, saying what couldn't be checked.
//! A project whose own tests can't run here (it has none, or we know no way to run them) has that
//! case skipped: said in the report, and counted neither way.
//!
//! That is the test in development ([`Place`]). What passed it goes in a release, which is tested
//! again as people get it: its acceptance cases, on this computer. For a phone, or whatever no AI
//! can try, the person says how it went ([`tried`]).

use super::check::{OwnTestsOutcome, own_tests_check};
use super::kinds::CheckStop;
use super::*;
use product_craft_engine::features::{self, Feature, RefImage, RefKind, TestVerdict};
use product_craft_engine::releases::Release;
use product_craft_engine::tools::web_common::{Image, block_similarity, decode_picture, perceptual_similarity, resize};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Where a feature is tested.
#[derive(Debug, Clone, Copy)]
pub enum Place<'a> {
    /// The project's own build, where it's made.
    Development,
    /// A release, as people get it.
    Release(&'a Release),
}

/// What the person says after trying a feature themselves.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tried {
    /// It does what its spec says.
    pub passed: bool,
    /// What it was tried on ("Pixel 8, Android 16"). Left out: this computer.
    #[serde(default)]
    pub on: Option<String>,
    /// What they saw, above all what went wrong: its next build is told.
    #[serde(default)]
    pub notes: Option<String>,
}

/// Where the build saves our pictures of a feature's screens, under the app's folder.
pub const SHOTS_DIR: &str = ".docs/tests/shots";
const RUNS_DIR: &str = ".docs/tests/runs";
/// Both pictures are brought to this size before they're compared.
const COMPARE: (u32, u32) = (640, 360);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseStatus {
    Passed,
    Failed,
    /// It couldn't be checked: `actual` says why.
    Unmeasured,
    /// There was nothing to check (a project with no tests of its own that can run here): `actual`
    /// says so. It counts neither for nor against the feature.
    Skipped,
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
pub(super) fn bar(kind: RefKind) -> f64 {
    match kind {
        RefKind::Original => 90.0,
        RefKind::Art => 85.0,
        RefKind::Layout => 70.0,
    }
}

/// How alike two pictures look, out of 100: a layout by where things are, in any colours and words;
/// an original's screen or our art by detail and coarse colours together.
fn likeness(ours: &std::path::Path, theirs: &std::path::Path, kind: RefKind) -> Result<f64, String> {
    let load = |p: &std::path::Path| {
        let bytes = std::fs::read(p).map_err(|e| format!("{} can't be read: {e}", p.display()))?;
        decode_picture(&bytes).map(|i| resize(&i, COMPARE.0, COMPARE.1)).map_err(|e| format!("{} isn't a picture: {}", p.display(), e.message))
    };
    let (a, b) = (load(ours)?, load(theirs)?);
    Ok(match kind {
        RefKind::Layout => arrangement(&a, &b) * 100.0,
        RefKind::Original | RefKind::Art => (perceptual_similarity(&a, &b) + block_similarity(&a, &b, 16, 24)) * 50.0,
    })
}

/// How alike two pictures of one size are in where things are (0 to 1): how the same tiles hold more
/// or less detail than the rest of their picture, whatever its colours, words and drawings are.
/// Measured on 47 screens in 2 themes and 4 languages: the same screen is 81% or more alike, 98 of
/// 100 pairs of different screens are under 70% (comparing the tiles' colours gave 0% and 54).
fn arrangement(a: &Image, b: &Image) -> f64 {
    let (a, b) = (detail(a), detail(b));
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let (of_a, of_b) = (dot(&a, &a).sqrt(), dot(&b, &b).sqrt());
    let blank = |v: f64| v < 1e-9;
    if blank(of_a) || blank(of_b) {
        // Nothing is anywhere: only another such picture is like it.
        return f64::from(u8::from(blank(of_a) && blank(of_b)));
    }
    (dot(&a, &b) / (of_a * of_b)).max(0.0)
}

/// How much detail each tile of `img` holds, compared with the picture's mean.
fn detail(img: &Image) -> Vec<f64> {
    const TILE: usize = 16;
    /// The smallest step in a colour, from a pixel to the next, that counts as an edge.
    const STEP: u8 = 10;
    let (w, h) = (img.width as usize, img.height as usize);
    let (pixels, _) = img.rgba.as_chunks::<4>();
    let edge = |x: usize, y: usize| {
        let differs = |other: Option<&[u8; 4]>| other.is_some_and(|o| pixels[y * w + x].iter().zip(o).any(|(p, q)| p.abs_diff(*q) > STEP));
        (x + 1 < w && differs(pixels.get(y * w + x + 1))) || differs(pixels.get((y + 1) * w + x))
    };
    let (cols, rows) = (w.div_ceil(TILE), h.div_ceil(TILE));
    let mut tiles = vec![(0u32, 0u32); cols * rows];
    for y in 0..h {
        for x in 0..w {
            let (edges, of) = &mut tiles[y / TILE * cols + x / TILE];
            *edges += u32::from(edge(x, y));
            *of += 1;
        }
    }
    // Each with the tiles around it: a few pixels further isn't another place. The square root
    // keeps a busy picture from hiding a line of text.
    let around = |at: usize, last: usize| [at.saturating_sub(1), at, (at + 1).min(last)];
    let mut out = Vec::with_capacity(tiles.len());
    for row in 0..rows {
        for col in 0..cols {
            let near = around(row, rows - 1).into_iter().flat_map(|r| around(col, cols - 1).map(|c| tiles[r * cols + c]));
            out.push((near.map(|(edges, of)| f64::from(edges) / f64::from(of)).sum::<f64>() / 9.0).sqrt());
        }
    }
    let mean = out.iter().sum::<f64>() / out.len().max(1) as f64;
    out.iter_mut().for_each(|v| *v -= mean);
    out
}

/// The pictures a reference names, each with the name ours is saved under: a file's own name, or
/// a folder's pictures by their path inside it.
fn pictures_of(app: &std::path::Path, image: &RefImage) -> Vec<(PathBuf, String)> {
    let full = features::doc_path(app, &image.path);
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

/// `p` as the reports name it: from the app's folder, or from the project's beside it (`capture/…`).
fn rel(app: &std::path::Path, p: &std::path::Path) -> String {
    let inside = p.strip_prefix(app).or_else(|_| p.strip_prefix(app.parent().unwrap_or(app)));
    inside.map(|r| r.display().to_string().replace('\\', "/")).unwrap_or_else(|_| p.display().to_string())
}

/// Test `feature` of the project in `ws`: run its cases, write the report and keep the result in
/// its spec.
pub fn test_feature(ws: &Workspace, feature: &Feature, place: Place<'_>, driver: Option<&Driver>, stop: &CancelToken) -> Result<TestRun, ToolError> {
    let dir_rel = new_run(feature);
    let dir = in_app(&ws.app_dir(), &dir_rel);
    for sub in ["logs", "shots"] {
        std::fs::create_dir_all(dir.join(sub)).map_err(|e| ToolError::io(dir.display(), e))?;
    }
    let mut cases = Vec::new();
    // The code and its pictures were tested where it's made: a release is tried from outside.
    if let Place::Development = place {
        cases = own_tests(ws, &dir, stop)?;
        cases.extend(looks(&ws.app_dir(), feature, &dir)?);
    }
    cases.extend(acceptance(ws, feature, place, driver, &dir, stop));
    keep(ws, feature, place, &this_computer(), cases, dir_rel)
}

/// The person tried `feature` themselves: what they say is its test's result, with a report of its own.
pub fn tried(ws: &Workspace, feature: &Feature, place: Place<'_>, said: &Tried) -> Result<TestRun, ToolError> {
    let given = |text: &Option<String>| text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let case = Case {
        id: "P1".into(),
        what: "The person tried it".into(),
        expected: "as the spec says".into(),
        actual: given(&said.notes).unwrap_or_else(|| if said.passed { "it works" } else { "it doesn't" }.into()),
        status: if said.passed { CaseStatus::Passed } else { CaseStatus::Failed },
        evidence: Vec::new(),
        steps: Vec::new(),
    };
    keep(ws, feature, place, &given(&said.on).unwrap_or_else(this_computer), vec![case], new_run(feature))
}

fn this_computer() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The folder of a run that starts now, from the app's folder.
fn new_run(feature: &Feature) -> String {
    let (_, date, time) = product_craft_engine::journal::now_utc();
    format!("{RUNS_DIR}/{date}-{}-{}", time.replace(':', ""), feature.slug)
}

fn in_app(app: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(app.to_path_buf(), |p, part| p.join(part))
}

/// The project's own tests, each part's as the build check runs them.
fn own_tests(ws: &Workspace, dir: &Path, stop: &CancelToken) -> Result<Vec<Case>, ToolError> {
    let app = ws.app_dir();
    let mut cases = Vec::new();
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
            OwnTestsOutcome::Skipped => CaseStatus::Skipped,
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
    Ok(cases)
}

/// Each reference picture against ours of the same screen.
fn looks(app: &Path, feature: &Feature, dir: &Path) -> Result<Vec<Case>, ToolError> {
    let mut cases = Vec::new();
    let shots = in_app(app, SHOTS_DIR).join(&feature.slug);
    let mut n = 0;
    for image in &feature.images {
        for (theirs, name) in pictures_of(app, image) {
            n += 1;
            let ours = name.split('/').fold(shots.clone(), |p, part| p.join(part));
            let need = bar(image.kind);
            let what = format!("{name} looks like {} ({:?})", rel(app, &theirs), image.kind).to_lowercase();
            let mut case = Case {
                id: format!("S{n}"),
                what,
                expected: format!("at least {need:.0}% alike"),
                actual: String::new(),
                status: CaseStatus::Unmeasured,
                evidence: vec![rel(app, &theirs)],
                steps: Vec::new(),
            };
            if !ours.is_file() {
                case.actual = format!("no picture of ours: the build saves it to {}", rel(app, &ours));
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
                        case.evidence.push(rel(app, &kept));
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
    Ok(cases)
}

/// The acceptance cases, run by the AI tester.
fn acceptance(ws: &Workspace, feature: &Feature, place: Place<'_>, driver: Option<&Driver>, dir: &Path, stop: &CancelToken) -> Vec<Case> {
    let mut wanted = features::acceptance_cases(feature);
    if let Place::Development = place {
        wanted.extend(features::api_operations(feature).into_iter().map(|o| format!("The server answers as the spec's API section says: {o}")));
    }
    if wanted.is_empty() {
        return vec![Case {
            id: "A0".into(),
            what: "Its acceptance cases".into(),
            expected: "its spec has some".into(),
            actual: "not checked: it has none. Add them to the spec, or try it yourself and say how it went".into(),
            status: CaseStatus::Unmeasured,
            evidence: Vec::new(),
            steps: Vec::new(),
        }];
    }
    let found: Vec<Result<Vec<Found>, String>> = wanted
        .chunks(BATCH)
        .enumerate()
        .map(|(n, batch)| match (place, driver) {
            (Place::Release(r), _) if r.site().is_none() && r.program().is_none() => {
                Err("not checked: nothing in the release opens on this computer: try it where it's for, then say how it went".to_string())
            }
            (_, None) => Err("not checked: no AI can test here (a Claude Code tester, set under Who does what)".to_string()),
            (_, Some(_)) if stop.is_cancelled() => Err("not checked: the test was stopped".to_string()),
            (_, Some(d)) => d.run(ws, feature, (n * BATCH, batch), place, dir, stop).map_err(|e| format!("not checked: the tester stopped: {}", e.message)),
        })
        .collect();
    let inv = Project::open(&ws.investigation_dir()).ok();
    let mut cases = Vec::new();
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
        match &found[i / BATCH] {
            Err(why) => case.actual.clone_from(why),
            Ok(found) => match found.iter().find(|f| f.id.eq_ignore_ascii_case(&case.id)) {
                None => case.actual = "not checked: the tester gave no result for it".into(),
                Some(f) => judged(&mut case, f, &ws.app_dir(), inv.as_ref()),
            },
        }
        cases.push(case);
    }
    cases
}

/// Write the report of a run that ended and keep its result in the feature's spec.
/// Failed when a case failed; passed when every other case was checked and passed. A skipped case
/// counts neither way, and nothing passes on skipped cases alone: something has to be checked.
fn verdict(cases: &[Case]) -> TestVerdict {
    let count = |s: CaseStatus| cases.iter().filter(|c| c.status == s).count();
    if count(CaseStatus::Failed) > 0 {
        TestVerdict::Failed
    } else if count(CaseStatus::Unmeasured) > 0 || count(CaseStatus::Passed) == 0 {
        TestVerdict::Unmeasured
    } else {
        TestVerdict::Passed
    }
}

fn keep(ws: &Workspace, feature: &Feature, place: Place<'_>, on: &str, cases: Vec<Case>, dir_rel: String) -> Result<TestRun, ToolError> {
    let app = ws.app_dir();
    let count = |s: CaseStatus| cases.iter().filter(|c| c.status == s).count();
    let (passed, failed, unmeasured) = (count(CaseStatus::Passed), count(CaseStatus::Failed), count(CaseStatus::Unmeasured));
    let verdict = verdict(&cases);
    let summary = format!("{passed} passed, {failed} failed, {unmeasured} not checked of {}", passed + failed + unmeasured);
    let report = report(&app, feature, place, on, &cases, verdict, &summary);
    product_craft_platform::write_atomic(&in_app(&app, &dir_rel).join("report.md"), report.as_bytes())?;
    let result = format!("{verdict:?}").to_lowercase();
    let feature = match place {
        Place::Development => features::record_test(feature, verdict, &format!("{result}: {summary} · {dir_rel}/report.md"))?,
        Place::Release(_) => features::record_release_test(feature, verdict, &format!("{result} on {on}: {summary} · {dir_rel}/report.md"))?,
    };
    Ok(TestRun { dir: dir_rel, verdict, cases, feature })
}

/// The run's report: what was tested, each case with what was expected and found, and every file
/// of evidence with its SHA-256.
fn report(app: &Path, feature: &Feature, place: Place<'_>, on: &str, cases: &[Case], verdict: TestVerdict, summary: &str) -> String {
    let (_, date, time) = product_craft_engine::journal::now_utc();
    let what = match place {
        Place::Development => "the project's own build".to_string(),
        Place::Release(r) => format!("release {}", r.name),
    };
    let mut s = format!(
        "# Test: {}\n\n- Spec: .docs/specs/{}.md\n- When: {date} {time} UTC\n- Last build: {}\n- Tested: {what}\n- On: {}\n- Result: **{}**: {summary}\n\n",
        feature.title,
        feature.slug,
        feature.last_build.as_deref().unwrap_or("-"),
        on.replace('\n', " "),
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
    "adb_screen_use",
    "project_api_call",
    "core_evidence_show",
];

/// How long the tester may take over one feature.
const TESTING: Duration = Duration::from_secs(30 * 60);
/// Cases one tester takes on. A detailed spec gets several testers in turn, so a long list doesn't
/// run out of time and one that fails loses only its own cases.
const BATCH: usize = 12;

const TESTER: &str = "You're the tester of one feature of a project, in Product Craft's test step. Test it from outside, as a person would: start or open what was built, look at it, click and type through it, and judge what you see against the spec. Product Craft's tools are all you have for that (load them with ToolSearch): project_play starts a part of the project (`part`: its folder) or its built program, project_preview serves a built website, web_site_open and the web_page and web_walkthrough tools open, look at and click through pages, native_window_capture, runtime_ui_read and runtime_ui_walkthrough_record take pictures of, read and press through an app's window, adb_app_launch and adb_screen_use open, use and show an app on a phone, project_api_call asks the project's own server (start its part first; project_play says where it listens), web_pixels_compare compares two pictures. You can't read the project's code or change its files: don't try to.";

/// Which tools a tester has at `place`. A release is served for it, and its program is the only one
/// it may start ([`only_the_release`]), so that the project's own build can't be taken for it.
fn tools_at(place: Place<'_>) -> Vec<&'static str> {
    TESTER_TOOLS.iter().copied().filter(|t| matches!(place, Place::Development) || *t != "project_preview").collect()
}

/// An approval to start the release, not the project's own build: what is asked for ends with the
/// call's own parameters.
fn only_the_release(detail: &str) -> bool {
    super::play::asked(detail)["release"] == true
}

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

    /// Run `cases` of `feature` at `place` and say what was found, saving pictures to `dir`'s shots.
    /// They're numbered on from the `first` of the feature's cases.
    fn run(
        &self,
        ws: &Workspace,
        feature: &Feature,
        (first, cases): (usize, &[String]),
        place: Place<'_>,
        dir: &Path,
        stop: &CancelToken,
    ) -> Result<Vec<Found>, ToolError> {
        let app = ws.app_dir();
        // Served until the tester is done.
        let mut served = None;
        let tested = match place {
            Place::Development => {
                let parts: Vec<String> = stacks::parts_in(&app).iter().filter_map(|(d, _)| d.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
                format!("Parts: {}", if parts.is_empty() { "the project as a whole".to_string() } else { parts.join(", ") })
            }
            Place::Release(r) => {
                let how = match r.site() {
                    Some(site) => {
                        let server = serve_dir(&site).map_err(|e| ToolError::io(site.display(), e))?;
                        format!("its pages are at {}", served.insert(server).url())
                    }
                    None => "start it with project_play and `release`: true".to_string(),
                };
                format!("What you test: the release {}, as people get it, not the project's own build: {how}", r.name)
            }
        };
        // A Unity project the person has open has no program to start: the tester plays it there.
        let editor = matches!(place, Place::Development).then(|| open_editor::for_tester(&app)).flatten();
        let tested = match &editor {
            Some((open, _)) => format!("{tested}\n{}", open_editor::tester_note(open, &dir.join("shots"))),
            None => tested,
        };
        let spec = features::spec_with_cases(feature, first..first + cases.len());
        let list: String = cases.iter().enumerate().map(|(i, c)| format!("A{}. {c}\n", first + i + 1)).collect();
        let prompt = format!(
            "Project folder: {}\n{tested}\nFeature: {}\nSave each picture you take to {} as <case id>-<n>.png (native_window_capture's `output`); other tools keep theirs as evidence ids (ev_…).\n\nThe acceptance cases:\n{list}\nThe spec:\n{spec}\n\nThe spec here holds only these cases; the feature's others are tested apart. For each case: do its steps, watch what happens, and judge it. Passed only when you saw it work and have evidence of it; failed when what you saw differs; unmeasured, with the reason, when you couldn't run or see it. A case about the server: call that operation once as it should be called, and once with something wrong where the spec says what is refused; compare the status and the fields of the answer with the spec, and see that what was changed is still there when it's asked for again. Close what you opened before you end. Write steps and what you saw in the spec's language.\n\nEnd your answer with the results, one entry per case, exactly like this:\n=== RESULTS\n[{{\"id\":\"A1\",\"status\":\"passed|failed|unmeasured\",\"steps\":[\"…\"],\"actual\":\"what you saw\",\"evidence\":[\"ev_…\",\"<path of a picture you saved>\"]}}]\n=== END",
            app.display(),
            feature.title,
            dir.join("shots").display(),
        );
        // Our own inbox, answered here: the person allowed this test, which may run and look at
        // the app with these tools and no other.
        let held = Held {
            name: "tester",
            preamble: TESTER,
            tools: tools_at(place),
            deep: !ws.manifest.has_originals(),
            limit: TESTING,
            allows: &|tool, detail| may_test(place, tool, detail),
            agent_args: editor.map(|(_, args)| args).unwrap_or_default(),
        };
        let text = self.converse(ws, &prompt, &held, stop)?;
        results(&text).ok_or_else(|| {
            ToolError::new(ErrorCode::Internal, "the tester's answer had no results")
                .with_details(json!({"answer": text.chars().rev().take(2000).collect::<String>().chars().rev().collect::<String>()}))
        })
    }
}

/// What an AI held to some of our tools may do, and for how long.
pub(super) struct Held<'a> {
    /// Its inbox's folder in the project's.
    pub name: &'a str,
    pub preamble: &'a str,
    pub tools: Vec<&'static str>,
    pub deep: bool,
    pub limit: Duration,
    /// Whether a call of one of its tools that waits for an approval gets it, by what is asked.
    pub allows: &'a (dyn Fn(&str, &str) -> bool + Sync),
    /// More arguments for the agent itself: another server it's given, and which of its tools.
    pub agent_args: Vec<String>,
}

impl Driver {
    /// Give the AI `prompt` with only the tools it's held to, and return all it said.
    pub(super) fn converse(&self, ws: &Workspace, prompt: &str, held: &Held<'_>, stop: &CancelToken) -> Result<String, ToolError> {
        let inbox = ws.inbox_dir().join(held.name);
        std::fs::create_dir_all(&inbox).map_err(|e| ToolError::io(inbox.display(), e))?;
        let mut options = self.entry.options.clone();
        options.args.extend(held.agent_args.iter().cloned());
        let spec = CliSpec {
            deep: held.deep,
            logs: self.logs.clone(),
            key: self.key.clone(),
            preamble: Some(held.preamble.into()),
            mcp_args: vec!["--all-tools".into(), "--inbox".into(), inbox.display().to_string(), "--only".into(), held.tools.join(",")],
            ..CliSpec::new(self.entry.config.clone(), options, false, Some(ws.investigation_dir()))
        };
        let done = AtomicBool::new(false);
        let said = std::thread::scope(|s| {
            s.spawn(|| answer_approvals(&Inbox::new(&inbox), held, &done));
            let mut conv = crate::cli_agents::conversation(spec);
            conv.send(prompt);
            let r = super::question::collect(conv.as_mut(), stop, held.limit);
            done.store(true, Ordering::SeqCst);
            r
        });
        let _ = std::fs::remove_dir_all(&inbox);
        Ok(said?.0)
    }
}

/// Whether the tester may make this call.
fn may_test(place: Place<'_>, tool: &str, detail: &str) -> bool {
    match tool {
        // A phone holds a person's own things: only an emulator is tapped on.
        "adb_screen_use" => super::play::is_emulator(super::play::asked(detail)["serial"].as_str().unwrap_or_default()),
        "project_play" => matches!(place, Place::Development) || only_the_release(detail),
        _ => true,
    }
}

/// Answer the approvals of an AI held to some tools until `done`: those are allowed, nothing else.
fn answer_approvals(inbox: &Inbox, held: &Held<'_>, done: &AtomicBool) {
    while !done.load(Ordering::SeqCst) {
        for r in inbox.pending() {
            let ours = r.action.as_deref().and_then(|a| a.strip_prefix("tool:")).is_some_and(|t| held.tools.contains(&t) && (held.allows)(t, &r.detail));
            if let Err(e) = inbox.answer(&r.id, &Answer { allow: Some(ours), ..Default::default() }) {
                log::warn!("couldn't answer the {}'s approval: {}", held.name, e.message);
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
        let refs = d.path().join(".docs/references/chat");
        png(&refs.join("home.png"), [30, 40, 60], Some([240, 240, 240]));
        png(&refs.join("settings.png"), [30, 40, 60], None);
        png(&refs.join("about.png"), [10, 10, 10], None);
        let shots = d.path().join(SHOTS_DIR).join("chat");
        png(&shots.join("home.png"), [30, 40, 60], Some([240, 240, 240]));
        png(&shots.join("settings.png"), [250, 250, 250], None);
        let kinds = |name: &str| {
            let image = RefImage { path: ".docs/references/chat/".into(), kind: RefKind::Original, screen: String::new(), exists: true, files: 3 };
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

    /// A screen of `boxes` (left, top, width, height), each striped as text is.
    fn screen(path: &std::path::Path, back: [u8; 3], ink: [u8; 3], boxes: &[(u32, u32, u32, u32)]) {
        let (w, h) = (640u32, 360u32);
        let inside = |x: u32, y: u32| boxes.iter().any(|(l, t, bw, bh)| (*l..l + bw).contains(&x) && (*t..t + bh).contains(&y));
        let rgba = (0..w * h).flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let [r, g, b] = if inside(x, y) && (x / 3 + y / 5) % 2 == 0 { ink } else { back };
            [r, g, b, 255]
        });
        let img = Image { width: w, height: h, rgba: rgba.collect() };
        std::fs::write(path, product_craft_engine::tools::web_common::encode_png(&img).unwrap()).unwrap();
    }

    #[test]
    fn a_layout_is_compared_by_where_things_are_not_by_colour() {
        let d = tempfile::tempdir().unwrap();
        let at = |name: &str| d.path().join(name);
        let (dark, light, red) = ([20, 22, 28], [250, 250, 245], [200, 30, 60]);
        let side_left = [(0, 0, 120, 360), (160, 30, 440, 40), (160, 110, 200, 180), (400, 110, 200, 180)];
        let side_right = [(520, 0, 120, 360), (40, 30, 440, 40), (40, 110, 440, 30), (40, 180, 440, 30)];
        screen(&at("theirs.png"), dark, light, &side_left);
        // Our colours, and words a little shorter.
        screen(&at("ours.png"), light, red, &side_left.map(|(l, t, w, h)| (l, t, w - w / 10, h)));
        screen(&at("moved.png"), dark, light, &side_right);
        screen(&at("blank.png"), dark, dark, &[]);
        let alike = |ours: &str| likeness(&at(ours), &at("theirs.png"), RefKind::Layout).unwrap();
        let bar = bar(RefKind::Layout);
        assert!(alike("ours.png") >= bar, "{}", alike("ours.png"));
        for other in ["moved.png", "blank.png"] {
            assert!(alike(other) < bar, "{other}: {}", alike(other));
        }
    }

    /// The project's own build can't be taken for the release that is tested.
    #[test]
    fn a_tester_of_a_release_may_start_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        let inbox = Inbox::new(d.path());
        let release = Release {
            name: "2026-12-23-090000".into(),
            status: product_craft_engine::releases::ReleaseStatus::Ready,
            commit: None,
            features: Vec::new(),
            dir: d.path().into(),
            record: d.path().into(),
        };
        let done = AtomicBool::new(false);
        let allowed = |tool: &str, asked: Value| {
            let why = format!("It runs a program.\n\n{}", serde_json::to_string_pretty(&asked).unwrap());
            let kind = product_craft_engine::inbox::RequestKind::Approval;
            let id = inbox.post(kind, "Allow", &why, Vec::new(), false, Some(format!("tool:{tool}"))).unwrap();
            inbox.try_wait(&id, Duration::from_secs(20), &|| false).unwrap().and_then(|a| a.allow)
        };
        let place = Place::Release(&release);
        let allows = |tool: &str, detail: &str| may_test(place, tool, detail);
        let held = Held { name: "tester", preamble: "", tools: tools_at(place), deep: false, limit: TESTING, allows: &allows, agent_args: Vec::new() };
        std::thread::scope(|s| {
            s.spawn(|| answer_approvals(&inbox, &held, &done));
            assert_eq!(allowed("project_play", json!({"project": "shop", "release": true})), Some(true));
            assert_eq!(allowed("project_play", json!({"project": "shop"})), Some(false));
            assert_eq!(allowed("project_preview", json!({"project": "shop"})), Some(false));
            done.store(true, Ordering::SeqCst);
        });
    }

    #[test]
    fn the_testers_pass_counts_only_with_evidence_that_is_there() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        png(&d.path().join(".docs/tests/runs/r/shots/A1-1.png"), [1, 2, 3], None);
        png(&outside.path().join("x.png"), [1, 2, 3], None);
        let shot = d.path().join(".docs/tests/runs/r/shots/A1-1.png").display().to_string().replace('\\', "/");
        let away = outside.path().join("x.png").display().to_string().replace('\\', "/");
        let text = format!(
            "I ran them.\n=== RESULTS\n[{{\"id\":\"A1\",\"status\":\"passed\",\"steps\":[\"open\"],\"actual\":\"it shows\",\"evidence\":[\"{shot}\"]}},\
             {{\"id\":\"A2\",\"status\":\"passed\",\"actual\":\"fine\",\"evidence\":[\".docs/none.png\",\"{away}\",\"ev_0000000000000000\"]}},\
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
        assert_eq!(a1.evidence, [".docs/tests/runs/r/shots/A1-1.png"]);
        assert_eq!(a2.status, CaseStatus::Unmeasured, "a missing file, one outside the project and an unknown record are no evidence");
        assert!(a2.evidence.is_empty());
        assert_eq!(a3.status, CaseStatus::Failed);
        assert!(results("no results here").is_none());
        // A project with no tests that can run here isn't kept from done by that, nor passed by it.
        let with = |statuses: &[CaseStatus]| verdict(&statuses.iter().map(|s| Case { status: *s, ..case("x") }).collect::<Vec<_>>());
        use CaseStatus::{Failed, Passed, Skipped, Unmeasured};
        assert_eq!(with(&[Skipped, Passed]), TestVerdict::Passed);
        assert_eq!(with(&[Skipped]), TestVerdict::Unmeasured);
        assert_eq!(with(&[Skipped, Passed, Unmeasured]), TestVerdict::Unmeasured);
        assert_eq!(with(&[Skipped, Passed, Failed]), TestVerdict::Failed);
    }
}
