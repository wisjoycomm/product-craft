//! Another AI reads what a feature's build changed ([`changes`]), against the feature's spec and the
//! architecture the person approved, before the feature counts as done. It only reads. Its report
//! goes to `docs/reviews/`; what has to be fixed goes back to the builder. The person doesn't read
//! code, and an AI misses its own mistakes, so the one that built it reads it only when no other can.

use super::question::{Opens, Reader, only_reads, way};
use super::*;
use crate::{AiConfig, BackendEntry, Billing, KeyStore};
use product_craft_engine::features::{Feature, Review as Ending};
use product_craft_engine::{Settings, architecture};

/// Longest one reading may take.
const READING: Duration = Duration::from_secs(20 * 60);
/// How often one run sends the builder back with what a review found.
pub(super) const FIX_ROUNDS: u32 = 2;

const REVIEWER: &str = "You're reviewing what another AI changed to build one feature of a person's product, before the feature counts as built. The person doesn't read code, so nobody checks it after you: what you miss reaches them as a broken product, and what you make up costs them a round of work. Only read: don't create or change any file and don't run anything.

Below are the feature's approved spec, how the project is put together as the person approved it, what the builder says it did, and what changed: each file with its line numbers, + before a new line and - before one that is gone.

Blocking is only this:
1. It doesn't do what the spec says, or one of the spec's acceptance cases can't pass with this code.
2. A bug the person would meet: say what they do and what goes wrong.
3. A security hole: a secret in the code, input used without a check, someone seeing or changing what isn't theirs.
4. It goes around the architecture: a part doing another part's work, a second way to do what the project already has one for, or the same thing built twice.
5. Pretend work: a stub, made-up data or something left to do that is shown as finished, an error hidden so that it looks like success, a test that can't fail.

Look each point up in the code before you write it down: give the file and line, when it goes wrong, and how to fix it. If you aren't sure that it goes wrong, it isn't blocking. Style, names and what you'd have done differently aren't blocking. What the builder says is a claim: check it.

Answer in the language the spec is written in. Start with a title line (# and the title), what stands before it is dropped, and then three headings:
## Blocking
Each point numbered, or \"none\".
## Worth doing later
At most three points, or \"none\".
## Couldn't check
What you'd have to see or run to tell, or \"none\".

End with one line, exactly: BLOCKING: <number of blocking points>";

/// One AI's reading.
#[derive(Debug, Clone)]
pub(super) struct Answer {
    /// Who read it, by its name in Settings.
    pub by: String,
    /// It built the feature itself: no other AI could read it.
    pub own_work: bool,
    pub text: String,
    /// What it used, as its turn reports it.
    pub used: Option<AgentEvent>,
}

/// Who is asked to read what `builders` changed: the AIs set up in Settings ([`Readers`]), or a stand-in.
pub(super) trait Reads: Send {
    fn read(&self, ws: &Workspace, builders: &[String], prompt: &str, stop: &CancelToken, say: &dyn Fn(&str)) -> Result<Answer, ToolError>;
}

/// The AIs set up in Settings.
pub(super) struct Readers {
    /// The person's settings, in the mode the project is worked on in: in Deep mode its original may
    /// be opened.
    pub settings: Settings,
    pub keys: KeyStore,
    pub logs: Option<PathBuf>,
}

impl Readers {
    fn one(&self, entry: &BackendEntry, ws: &Workspace, prompt: &str, stop: &CancelToken) -> Result<(String, Option<AgentEvent>), ToolError> {
        let adapter = crate::cli_agents::AgentAdapters::default().for_backend(&entry.config.model, &entry.options);
        let agent_here = entry.config.kind == BackendKind::AgentCli && entry.config.ssh_host.as_deref().is_none_or(|h| h.trim().is_empty());
        let sign_in = if agent_here { adapter.sign_in(&crate::cli_agents::program_of(&entry.config, &entry.options)?) } else { None };
        if sign_in.as_ref().is_some_and(|s| !s.signed_in) {
            return Err(ToolError::new(ErrorCode::BadSettings, not_signed_in(&entry.config.model, adapter.signed_in_before())));
        }
        let way = way(ws, entry, self.settings.deep_mode);
        let more = match way.opens {
            Opens::Anything => format!("You may open the project's other files to check a point ({}).", way.tools),
            Opens::Project(_) => format!(
                "You may open the project's other files to check a point ({}), and nothing outside this folder: this is a clean room, so what the product takes after stays closed.",
                way.tools
            ),
            Opens::Nothing => "You can't open any file: what you'd need and don't have here goes under Couldn't check.".to_string(),
        };
        let reader = Reader {
            ws,
            entry,
            keys: &self.keys,
            settings: &self.settings,
            logs: self.logs.clone(),
            dir: ws.app_dir(),
            way: super::question::Way { research: false, ..way },
        };
        let (text, used) = reader.ask(&format!("{REVIEWER}\n\n{more}\n\n{prompt}"), None, stop, READING).map_err(|(e, _)| e)?;
        // What an agent on an API key reports is what the key was billed.
        let on_key = sign_in.and_then(|s| s.billing) == Some(Billing::ApiKey);
        let watch = spending::SpendWatch { agent_on_key: on_key, ..Default::default() };
        Ok((text, used.map(|u| watch.as_billed(&u))))
    }
}

/// The AIs that can be held to reading: the review worker first, then the other coding agents, and
/// whoever built it last. One billed to a key reads only when the person chose it for that, or for
/// building this.
fn in_order(cfg: &AiConfig, builders: &[String]) -> Vec<BackendEntry> {
    let mut out: Vec<BackendEntry> = Vec::new();
    let built = builders.iter().filter_map(|name| cfg.get(name)).filter(|e| e.config.enabled).cloned();
    for e in workers::worker(cfg, "reviewer").map(|(e, _)| e).into_iter().chain(workers::standby(cfg)).chain(built) {
        if only_reads(&e.config) && !out.iter().any(|o| o.config.name == e.config.name) {
            out.push(e);
        }
    }
    out.sort_by_key(|e| builders.contains(&e.config.name));
    out
}

impl Reads for Readers {
    /// The first that can: one that isn't signed in, or can't go on, hands over to the next.
    fn read(&self, ws: &Workspace, builders: &[String], prompt: &str, stop: &CancelToken, say: &dyn Fn(&str)) -> Result<Answer, ToolError> {
        let mut last = None;
        for e in in_order(&AiConfig::from_settings(&self.settings), builders) {
            let by = e.config.name.clone();
            say(&format!("{by} is reading what changed…"));
            match self.one(&e, ws, prompt, stop) {
                Ok((text, used)) => return Ok(Answer { own_work: builders.contains(&by), by, text, used }),
                Err(error) if stop.is_cancelled() || error.code == ErrorCode::Cancelled => return Err(error),
                Err(error) => {
                    say(&format!("{by} couldn't read it: {}", error.message));
                    last = Some(error);
                }
            }
        }
        Err(last.unwrap_or_else(|| {
            ToolError::new(ErrorCode::FeatureMissing, "No AI set up here can be held to reading only.")
                .with_remediation("In Settings → AI, add Claude Code or choose an AI with an API key for the reviews, then review the feature.")
        }))
    }
}

/// How one review of a feature ended.
#[derive(Debug, Clone)]
pub(super) struct Review {
    pub feature: Feature,
    /// Points that have to be fixed.
    pub blocking: u32,
    /// The report, from the app's folder.
    pub report: String,
    pub text: String,
    /// Who read it, as the person is told.
    pub by: String,
}

/// An earlier review in the same run, and what the builder said about it.
pub(super) struct Earlier<'a> {
    pub text: &'a str,
    pub reply: &'a str,
}

/// What a review needs besides the project and the feature.
pub(super) struct Asking<'a> {
    pub readers: &'a dyn Reads,
    pub earlier: Option<Earlier<'a>>,
    pub stop: &'a CancelToken,
    /// Told who is reading, and who couldn't.
    pub say: &'a dyn Fn(&str),
}

/// Have what `feature`'s build changed read; the report and how it ended are kept, the latter in
/// the spec. What the reading used comes with it, also when it gave no verdict. The error says why
/// nobody read it: that is kept too, and the feature isn't done until somebody has.
pub(super) fn review(ws: &Workspace, feature: &Feature, asking: &Asking<'_>) -> (Result<Review, ToolError>, Option<AgentEvent>) {
    let mut used = None;
    let done = read(ws, feature, asking, &mut used).or_else(|e| {
        if e.code != ErrorCode::Cancelled {
            features::record_review(feature, Ending::NotRead, &e.message)?;
        }
        Err(e)
    });
    (done, used)
}

fn nothing_kept() -> ToolError {
    ToolError::new(ErrorCode::NotFound, "What the project was before this build wasn't kept, so nobody can tell what it changed.")
        .with_remediation("Build the feature again, or read it yourself and say so.")
}

fn read(ws: &Workspace, feature: &Feature, asking: &Asking<'_>, used: &mut Option<AgentEvent>) -> Result<Review, ToolError> {
    let changes = changes::since_start(ws, &feature.slug).ok_or_else(nothing_kept)?;
    if !changes.no_room.is_empty() {
        return Err(ToolError::new(
            ErrorCode::OverLimit,
            format!("The change is too large for one reading: {} file(s) don't fit ({}).", changes.no_room.len(), changes.no_room.join(", ")),
        )
        .with_remediation("Split the feature into smaller ones, or read it yourself and say so."));
    }
    if changes.files.is_empty() {
        let feature = features::record_review(feature, Ending::Passed, "the build changed no file")?;
        return Ok(Review { feature, blocking: 0, report: String::new(), text: String::new(), by: String::new() });
    }
    let prompt = material(ws, feature, &changes, asking.earlier.as_ref())?;
    let answer = asking.readers.read(ws, &changes.builders, &prompt, asking.stop, asking.say)?;
    used.clone_from(&answer.used);
    let blocking = docs_study::blocking(&answer.text).ok_or_else(|| {
        ToolError::new(ErrorCode::ProgramFailed, format!("{} didn't say whether anything has to be fixed.", answer.by)).with_remediation("Review it again.")
    })?;
    let by = if answer.own_work { format!("{}, its own work (no other AI could)", answer.by) } else { answer.by.clone() };
    let text = docs_study::from_its_title(&answer.text).to_string();
    let report = keep(ws, feature, &by, &changes.files, &text)?;
    let (ending, note) = match blocking {
        0 => (Ending::Passed, format!("read by {by} · {report}")),
        n => (Ending::ToFix, format!("{n}, found by {by} · {report}")),
    };
    let feature = features::record_review(feature, ending, &note)?;
    Ok(Review { feature, blocking, report, text, by })
}

/// What a reviewer is given to read.
fn material(ws: &Workspace, feature: &Feature, changes: &changes::Changes, earlier: Option<&Earlier<'_>>) -> Result<String, ToolError> {
    let mut spec = std::fs::read_to_string(&feature.path).map_err(|e| ToolError::io(feature.path.display(), e))?;
    for file in features::case_files(feature) {
        let cases = std::fs::read_to_string(&file).map_err(|e| ToolError::io(file.display(), e))?;
        spec.push_str(&format!("\n\n## docs/specs/{}/{}\n\n{}", feature.slug, file.file_name().unwrap_or_default().to_string_lossy(), cases.trim()));
    }
    let mut s = format!("# The spec, docs/specs/{}.md\n\n{}\n\n# How the project is put together\n\n", feature.slug, spec.trim());
    match architecture::approved_text(ws) {
        Some(text) => s.push_str(text.trim()),
        None => s.push_str("The person approved none: hold the change to how the project already does things."),
    }
    // The programs read what they can; the rest is for whoever reads the change.
    let not_read = architecture::held(ws).map(|h| h.not_read()).unwrap_or_default();
    if !not_read.is_empty() {
        s.push_str(&format!(
            "\n\nNo program checks {} against it: check there yourself which part uses which, and that it adds no library that isn't listed.",
            not_read.join(", ")
        ));
    }
    let reply = ws.manifest.last_reply.trim();
    if !reply.is_empty() && earlier.is_none() {
        s.push_str(&format!("\n\n# What the builder says it did\n\n{reply}"));
    }
    if let Some(e) = earlier {
        s.push_str(&format!(
            "\n\n# The review before this one\n\n{}\n\n# What the builder says about it\n\n{}\n\nCheck each blocking point of that review in the code as it is now: is it fixed, or was the builder right that it isn't a problem? Then it's settled, so don't bring it up again. Otherwise it stays blocking. Look too for what the fixes may have broken.",
            e.text.trim(),
            e.reply.trim()
        ));
    }
    s.push_str(&format!("\n\n# What changed ({} files)\n\n{}", changes.files.len(), changes.text));
    Ok(s)
}

/// How many times a feature's build has been read, by its newest report's number.
pub(super) fn readings(report: &str) -> u32 {
    report.strip_suffix(".md").and_then(|r| r.rsplit('-').next()).and_then(|n| n.parse().ok()).unwrap_or(1)
}

/// Keep the report under `docs/reviews/`, numbered on from the feature's earlier ones.
fn keep(ws: &Workspace, feature: &Feature, by: &str, files: &[String], text: &str) -> Result<String, ToolError> {
    let app = ws.app_dir();
    let dir = docs_study::REVIEWS_DIR;
    let folder = dir.split('/').fold(app, |p, part| p.join(part));
    let name = |n: u32| format!("{}-build-{n}.md", feature.slug);
    let n = (1..).find(|n| !folder.join(name(*n)).exists()).unwrap_or(1);
    let (_, date, time) = product_craft_engine::journal::now_utc();
    let list: String = files.iter().map(|f| format!("\n- {f}")).collect();
    let report = format!(
        "# {}: what its build changed\n\nRead by {by}, {date} {time} UTC, against docs/specs/{}.md.\n\n{}\n\n## Files that changed\n{list}\n",
        feature.title,
        feature.slug,
        text.trim()
    );
    product_craft_platform::write_atomic(&folder.join(name(n)), report.as_bytes())?;
    Ok(format!("{dir}/{}", name(n)))
}

/// Have a feature's last build read now, outside a run: when nobody could at its end, or after
/// someone fixed what the review found.
pub(super) fn now(ws: &Workspace, feature: &Feature, readers: &dyn Reads, stop: &CancelToken, say: &dyn Fn(&str)) -> Result<Review, ToolError> {
    if changes::since_start(ws, &feature.slug).is_none() {
        return Err(nothing_kept());
    }
    let (done, used) = review(ws, feature, &Asking { readers, earlier: None, stop, say });
    if let Some(AgentEvent::TurnDone { input_tokens, output_tokens, cost_usd, cost_is_estimate, .. }) = used {
        ProjectUsage::update(&ws.root, |u| u.add_turn(input_tokens, output_tokens, cost_usd, cost_is_estimate))?;
    }
    let mut done = done?;
    done.feature = match done.blocking {
        0 => settled(ws, done.feature)?,
        _ => features::set_status(&done.feature, FeatureStatus::Failing, false)?,
    };
    Ok(done)
}

/// The person read the change themselves, or knows better than the review: it counts as passed.
pub(super) fn accept(ws: &Workspace, feature: &Feature) -> Result<Feature, ToolError> {
    if !feature.review_open() {
        return Err(ToolError::invalid(format!("Nothing about {} waits for a review.", feature.title)));
    }
    settled(ws, features::record_review(feature, Ending::Passed, "the person read it")?)
}

/// A feature whose review passed after its run ended. One that only the review held back works, so
/// it is built; one whose app doesn't work still has to be fixed.
fn settled(ws: &Workspace, feature: Feature) -> Result<Feature, ToolError> {
    changes::finish(ws, &feature.slug);
    if feature.status == FeatureStatus::Failing && self_check::works(ws) { features::set_status(&feature, FeatureStatus::Built, false) } else { Ok(feature) }
}

/// Most characters of a review a builder is sent; the report has all of it.
const SENT: usize = 12_000;

fn sent(text: &str, report: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(SENT).and_then(|(at, _)| text.get(..at)) {
        Some(start) => format!("{start}\n… (the rest is in {report})"),
        None => text.to_string(),
    }
}

/// What the builder is asked after a review that found something to fix.
pub(super) fn fix(r: &Review) -> String {
    format!(
        "{} read what you changed for \"{}\" and found this ({}):\n\n{}\n\nCheck each blocking point in the code first. Where it's right, fix it at its cause. Where it isn't, leave the code as it is. Then build again until it succeeds, and reply point by point: what you changed, or why it isn't a problem, with the file and line. What is worth doing later can wait: don't do it now.",
        r.by,
        r.feature.title,
        r.report,
        sent(&r.text, &r.report)
    )
}

/// The last review of the features being built that found something to fix, for a builder that
/// goes on after the run that found it ended.
pub(super) fn still_to_fix(ws: &Workspace, building: &[String]) -> String {
    let app = ws.app_dir();
    let mut out = String::new();
    for f in features::list(&app).into_iter().filter(|f| building.contains(&f.slug)) {
        // The report's path ends the line a review leaves in the spec.
        let Some((_, report)) = f.last_review.as_deref().filter(|r| r.contains("· to fix:")).and_then(|r| r.rsplit_once(" · ")) else { continue };
        let path = report.trim().split('/').fold(app.clone(), |p, part| p.join(part));
        if let Ok(text) = std::fs::read_to_string(&path) {
            out.push_str(&format!(
                "\n\nThe last review of \"{}\" found this. Check each blocking point in the code: fix it where it's right, and where it isn't, say why in your reply, with the file and line.\n\n{}",
                f.title,
                sent(&text, report.trim())
            ));
        }
    }
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{BackendConfig, BackendOptions};
    use product_craft_engine::features::FeatureStatus;
    use product_craft_platform::sync::Mutex;

    fn agent(name: &str, model: &str, cli_model: Option<&str>) -> BackendEntry {
        BackendEntry {
            config: BackendConfig { name: name.into(), kind: BackendKind::AgentCli, model: model.into(), base_url: None, ssh_host: None, enabled: true },
            options: BackendOptions { cli_model: cli_model.map(String::from), ..Default::default() },
        }
    }

    #[test]
    fn whoever_built_it_reads_it_only_when_nobody_else_can() {
        let mut cfg = AiConfig::default();
        cfg.upsert(agent("Claude Opus", "claude-code", Some("opus")));
        cfg.upsert(agent("Codex", "codex", None));
        let names = |cfg: &AiConfig, builder: &str| in_order(cfg, &[builder.to_string()]).into_iter().map(|e| e.config.name).collect::<Vec<_>>();
        assert_eq!(names(&cfg, "Codex"), ["Claude Opus"], "Codex can't be held to reading");
        assert_eq!(names(&cfg, "Claude Opus"), ["Claude Opus"], "its own work, as there's nobody else");
        cfg.upsert(agent("Claude Sonnet", "claude-code", Some("sonnet")));
        assert_eq!(names(&cfg, "Claude Opus"), ["Claude Sonnet", "Claude Opus"]);
        assert_eq!(names(&cfg, "Claude Sonnet"), ["Claude Opus", "Claude Sonnet"], "the reviewer first");
    }

    /// No AI is set up that can read.
    pub(crate) struct Nobody;

    impl Reads for Nobody {
        fn read(&self, _: &Workspace, _: &[String], _: &str, _: &CancelToken, _: &dyn Fn(&str)) -> Result<Answer, ToolError> {
            Err(ToolError::new(ErrorCode::FeatureMissing, "Nobody can read here."))
        }
    }

    /// Says what it's told to, and keeps what it was asked.
    pub(crate) struct Says(pub Mutex<Vec<&'static str>>, pub Mutex<Vec<String>>);

    impl Reads for Says {
        fn read(&self, _ws: &Workspace, _builders: &[String], prompt: &str, _stop: &CancelToken, _say: &dyn Fn(&str)) -> Result<Answer, ToolError> {
            self.1.lock().unwrap().push(prompt.to_string());
            let text = self.0.lock().unwrap().remove(0).to_string();
            Ok(Answer { by: "Reader".into(), own_work: false, text, used: None })
        }
    }

    #[test]
    fn a_review_reads_the_spec_and_the_change_and_its_verdict_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        ws.manifest.last_reply = "I built the cart.".into();
        std::fs::create_dir_all(ws.app_dir()).unwrap();
        let cart = features::add(&ws.app_dir(), "Cart", Some("Adds up what was picked")).unwrap();
        let cart = features::set_status(&cart, FeatureStatus::Building, false).unwrap();
        let says =
            Says(Mutex::new(vec!["## Blocking\n1. cart.ts:1 adds nothing up.\nBLOCKING: 1", "Looks fine to me.", "None.\n\nBLOCKING: 0"]), Mutex::default());
        let stop = CancelToken::default();
        let read = |earlier| review(&ws, &cart, &Asking { readers: &says, earlier, stop: &stop, say: &|_| {} }).0;
        assert!(read(None).is_err(), "what the project was before isn't kept, so nothing can be said of the change");
        assert!(features::find(&ws.app_dir(), "Cart").unwrap().review_open());
        changes::start(&ws, "cart", "Builder").unwrap();
        std::fs::write(ws.app_dir().join("cart.ts"), "export const total = 0;\n").unwrap();
        let first = read(None).unwrap();
        assert_eq!((first.blocking, first.report.as_str()), (1, "docs/reviews/cart-build-1.md"));
        assert_eq!(readings(&first.report), 1);
        assert!(first.feature.review_open() && fix(&first).contains("adds nothing up"));
        let asked = says.1.lock().unwrap()[0].clone();
        assert!(["Adds up what was picked", "I built the cart.", "+     1 | export const total = 0;"].iter().all(|s| asked.contains(s)), "{asked}");
        assert!(still_to_fix(&ws, &["cart".into()]).contains("adds nothing up"), "the next run's builder is told");
        assert!(read(None).is_err(), "a review without a verdict isn't a pass");
        let second = read(Some(Earlier { text: &first.text, reply: "Fixed in cart.ts:1." })).unwrap();
        assert_eq!((second.blocking, second.feature.review_open()), (0, false));
        assert!(says.1.lock().unwrap()[2].contains("Fixed in cart.ts:1."));
        assert!(still_to_fix(&ws, &["cart".into()]).is_empty());
    }

    /// Reviews outside a run: what they find holds the feature back, and only an app that works
    /// makes it built.
    #[test]
    fn a_review_on_demand_or_the_persons_word_settles_a_feature() {
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        std::fs::create_dir_all(ws.app_dir()).unwrap();
        let cart = features::set_status(&features::add(&ws.app_dir(), "Cart", None).unwrap(), FeatureStatus::Built, false).unwrap();
        let says = Says(Mutex::new(vec!["1. cart.ts:1 is wrong.\nBLOCKING: 1", "BLOCKING: 0"]), Mutex::default());
        let stop = CancelToken::default();
        let read = |ws: &Workspace, f: &Feature| now(ws, f, &says, &stop, &|_| {});
        assert!(read(&ws, &cart).is_err() && accept(&ws, &cart).is_err(), "there is nothing to read");
        assert!(!features::find(&ws.app_dir(), "cart").unwrap().review_open(), "and that says nothing against the feature");
        changes::start(&ws, "cart", "Builder").unwrap();
        std::fs::write(ws.app_dir().join("cart.ts"), "0\n").unwrap();
        let found = read(&ws, &cart).unwrap().feature;
        assert_eq!(found.status, FeatureStatus::Failing);
        // Someone fixed it, but the app hasn't been checked since.
        ws.manifest.checks = vec![CheckResult::new("web", 1, false, "It doesn't start.")];
        let passed = read(&ws, &found).unwrap().feature;
        assert!(passed.status == FeatureStatus::Failing && !passed.review_open(), "{passed:?}");
        // What only a review holds back is built once the person says so.
        let held = features::record_review(&passed, Ending::ToFix, "1, found by Reader · docs/reviews/cart-build-1.md").unwrap();
        ws.manifest.checks = vec![CheckResult::new("web", 2, true, "It runs.")];
        let settled = accept(&ws, &held).unwrap();
        assert!(settled.status == FeatureStatus::Built && !settled.review_open(), "{settled:?}");
    }
}
