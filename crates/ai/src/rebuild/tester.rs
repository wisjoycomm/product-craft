//! A feature's test: what the tester checks after a build, and the report and evidence it leaves
//! in `docs/tests/runs/<when>-<feature>/` (`report.md`, `logs/`, `shots/`).
//!
//! It checks, case by case:
//! - the project's own tests (each part's, as the build check runs them);
//! - each reference picture against our picture of the same screen, saved by the build at
//!   `docs/tests/shots/<feature>/<the picture's name>`: an original's screen must look the same,
//!   our art nearly so, our layout in where things are;
//! - each acceptance case. Running them needs a tester that drives the app, which isn't built yet,
//!   so they're reported as not checked, never as passed.
//!
//! Passed only when every case was checked and passed (the feature is done); failed when one
//! failed (it's failing, to build again); otherwise unmeasured, saying what couldn't be checked.

use super::check::{OwnTestsOutcome, own_tests_check};
use super::kinds::CheckStop;
use super::*;
use product_craft_engine::features::{self, Feature, RefImage, RefKind, TestVerdict};
use product_craft_engine::tools::web_common::{block_similarity, decode_picture, perceptual_similarity, resize};
use serde::Serialize;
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
    /// The files that show it, from the app's folder.
    pub evidence: Vec<String>,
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
pub fn test_feature(ws: &Workspace, feature: &Feature, stop: &CancelToken) -> Result<TestRun, ToolError> {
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
        });
    }

    // The acceptance cases: not run yet (see the module's note).
    for (i, case) in features::acceptance_cases(feature).into_iter().enumerate() {
        cases.push(Case {
            id: format!("A{}", i + 1),
            what: case,
            expected: "as the spec says".into(),
            actual: "not checked: a tester that runs acceptance cases isn't built yet".into(),
            status: CaseStatus::Unmeasured,
            evidence: Vec::new(),
        });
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
    s.push_str("\n## Evidence\n\n");
    let mut files: Vec<String> = cases.iter().flat_map(|c| c.evidence.iter().cloned()).collect();
    files.sort();
    files.dedup();
    for f in files {
        let path = f.split('/').fold(app.to_path_buf(), |p, part| p.join(part));
        let hash = std::fs::read(&path).map(|b| product_craft_evidence::sha256_hex(&b)).unwrap_or_else(|_| "missing".into());
        let _ = writeln!(s, "- {f} · sha256 {hash}");
    }
    s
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
}
