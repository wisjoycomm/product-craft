//! A feature's build from its first turn to its result: it stops when it needs another architecture,
//! and another AI reads what it changed before it counts as built.

use super::*;
use crate::agent::tests::turn;
use crate::agent::{ApiConversation, EngineHost, LoopConfig, ModelSlot};
use crate::model::{Block, ChatModel, Delta, Msg, Stop, StopReason, TurnRequest, TurnResult};
use crate::rebuild::review::Reads;
use crate::rebuild::review::tests::{Nobody, Says};
use product_craft_engine::architecture::{self, ArchitectureStatus};
use product_craft_engine::features::{self, Feature, FeatureStatus};

/// Its one check is always good.
struct AlwaysGood;

impl Check for AlwaysGood {
    fn id(&self) -> &'static str {
        "always-good"
    }
    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        Ok(CheckResult::new(Check::id(self), cx.round, true, "It runs."))
    }
}

impl TargetKind for AlwaysGood {
    fn id(&self) -> &'static str {
        "always-good"
    }
    fn words(&self) -> KindWords {
        KindWords { button: "Build it", icon: "code", ready: "It's ready", change_hint: "Ask for a change" }
    }
    fn detect(&self, _cx: &DetectCx) -> Option<u32> {
        Some(1000)
    }
    fn default_stack(&self, _cx: &DetectCx) -> &'static str {
        "Scripted stack"
    }
    fn goal(&self) -> &'static str {
        "a scripted app"
    }
    fn checks(&self, _ws: &Workspace) -> Vec<Box<dyn Check>> {
        vec![Box::new(AlwaysGood)]
    }
}

/// Writes one of its files a turn, and keeps what it was asked.
struct Writes {
    app: PathBuf,
    files: Vec<(&'static str, &'static str)>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl ChatModel for Writes {
    fn turn(&mut self, request: &TurnRequest<'_>, _delta: &mut dyn FnMut(Delta), _stop: &Stop) -> Result<TurnResult, ToolError> {
        self.asked.lock().unwrap().push(request.messages.last().map(Msg::text).unwrap_or_default());
        let (name, text) = if self.files.is_empty() { ("src/more.ts", "export const more = 1;\n") } else { self.files.remove(0) };
        let path = name.split('/').fold(self.app.clone(), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        turn(vec![Block::Text { text: format!("Wrote {name}.") }], StopReason::EndTurn)
    }
    fn model(&self) -> String {
        "writes".into()
    }
}

const ARCHITECTURE: &str = "# Shop\n\n## Parts\n- src/: the shop. Uses: nothing\n\n## Libraries\n- none\n";

struct Shop {
    _dir: tempfile::TempDir,
    ws: Workspace,
}

impl Shop {
    /// A project with an approved architecture and an approved "Cart", which is being built.
    fn new() -> Shop {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(dir.path(), "Shop", "A shop", TargetRef::None).unwrap();
        ws.manifest.stack = "Scripted stack".into();
        ws.save().unwrap();
        std::fs::create_dir_all(ws.app_dir().join(".docs")).unwrap();
        std::fs::write(ws.app_dir().join(".docs").join("architecture.md"), ARCHITECTURE).unwrap();
        architecture::approve(&mut ws, None).unwrap();
        let cart = features::add(&ws.app_dir(), "Cart", None).unwrap();
        features::set_status(&cart, FeatureStatus::Building, false).unwrap();
        Shop { _dir: dir, ws }
    }

    fn cart(&self) -> Feature {
        features::find(&self.ws.app_dir(), "cart").unwrap()
    }

    /// One run (`None`: Try again) whose builder writes `files`: its result, and what the builder was asked.
    fn run(&mut self, message: Option<&str>, files: &[(&'static str, &'static str)], readers: Box<dyn Reads>) -> (Result<String, ToolError>, Vec<String>) {
        let mut worker = Worker { readers, ..check_worker(&self.ws, false) };
        let asked = Arc::default();
        let model = Box::new(Writes { app: self.ws.app_dir(), files: files.to_vec(), asked: Arc::clone(&asked) });
        let slot = ModelSlot { name: "Builder".into(), model, local: true, effort: None, max_turns: 10, context_tokens: 0, tools: Default::default() };
        let api = ApiConversation::start(Arc::new(EngineHost(worker.engine.clone())), vec![slot], LoopConfig::default()).unwrap();
        let config = crate::BackendConfig {
            name: "Builder".into(),
            kind: BackendKind::OpenaiCompatible,
            model: "writes".into(),
            base_url: None,
            ssh_host: None,
            enabled: true,
        };
        let mut kinds = KindRegistry::built_in();
        kinds.register(Arc::new(AlwaysGood));
        let opts = RunOptions { message: message.map(str::to_string), continuing: message.is_none(), kinds, max_rounds: 2, ..RunOptions::default() };
        let kept = super::super::KeptHistory { in_mode: message.is_none(), elsewhere: false };
        let result = worker.run(&mut self.ws, crate::BackendEntry { config, options: Default::default() }, Some(api), None, kept, &opts);
        if let Err(e) = &result {
            // As the end of a run does for a build that failed.
            super::super::failed(&self.ws, &e.message);
        }
        let asked = asked.lock().unwrap().clone();
        (result, asked)
    }
}

fn says(answers: &[&'static str]) -> Box<dyn Reads> {
    Box::new(Says(Mutex::new(answers.to_vec()), Mutex::default()))
}

#[test]
fn a_build_that_needs_another_architecture_stops_until_the_person_answers() {
    let mut shop = Shop::new();
    let change = "# Keep the cart in a store\n\nEvery page shows it.\n\n## Libraries\n- zustand: the cart\n";
    let (stopped, _) = shop.run(Some("Build the cart"), &[(".docs/architecture-changes/cart.md", change)], says(&[]));
    assert!(stopped.unwrap().contains("Keep the cart in a store"), "not a failure: what is queued behind it goes on");
    assert_eq!((shop.cart().status, shop.ws.manifest.status), (FeatureStatus::Blocked, Status::NeedsYou));
    assert!(shop.ws.manifest.checks.is_empty(), "there's nothing to check yet");
    // Trying again before the answer costs no turn.
    let (waits, asked) = shop.run(None, &[], says(&[]));
    assert!(waits.is_err() && asked.is_empty(), "{asked:?}");
    architecture::answer(&mut shop.ws, "cart", true, None).unwrap();
    assert_eq!(architecture::status(&shop.ws), ArchitectureStatus::Approved);
    let (done, _) = shop.run(None, &[], says(&["BLOCKING: 0"]));
    assert!(done.unwrap().starts_with("Ready"));
    assert_eq!(shop.cart().status, FeatureStatus::Built, "trying again went on with the feature");
}

/// What the person adds to what a project takes after is looked at before the next change.
#[test]
fn a_build_looks_first_at_what_was_added_to_what_a_project_takes_after() {
    let mut shop = Shop::new();
    shop.run(Some("Build the cart"), &[], says(&["BLOCKING: 0"])).0.unwrap();
    let old = shop._dir.path().join("Old Shop.exe");
    std::fs::write(&old, "an old shop").unwrap();
    let change = project::OriginalsChange { add: vec![TargetRef::Local { path: old }], ..Default::default() };
    project::change_originals(&mut shop.ws, &change).unwrap();
    let (_, asked) = shop.run(Some("Add a search box"), &[("src/search.ts", "export const search = 1;\n")], says(&["BLOCKING: 0"]));
    assert!(shop.ws.capture_dir().join("others/1-old-shop/README.md").is_file(), "{asked:?}");
    assert!(asked[0].contains("Old Shop.exe (capture/others/1-old-shop/)"), "{}", asked[0]);
}

/// Whoever starts it, no run begins in a project whose docs come first and aren't approved.
#[test]
fn no_run_starts_before_the_docs_that_come_first_are_approved() {
    let mut shop = Shop::new();
    let settings = tempfile::tempdir().unwrap();
    let engine = Arc::new(Engine::new(product_craft_engine::testing::session()));
    let keys = crate::KeyStore::file_only(settings.path().join("keys.toml"));
    let hub = AiHub::with_stores(engine, settings.path().join("settings.toml"), keys);
    let refused = |ws: &Workspace| RebuildRun::start(&hub, ws.clone(), RunOptions::default()).err().map(|e| e.message).unwrap_or_default();
    features::set_status(&shop.cart(), FeatureStatus::NeedsApproval, false).unwrap();
    let quick = refused(&shop.ws);
    shop.ws.set_person(|m| m.docs_first = true).unwrap();
    assert!(refused(&shop.ws).contains("docs come first"));
    features::set_status(&shop.cart(), FeatureStatus::Approved, false).unwrap();
    assert_eq!(refused(&shop.ws), quick, "what stops it now is only that no AI is set up here");
}

#[test]
fn an_architecture_its_builder_rewrote_is_left_to_the_person() {
    let mut shop = Shop::new();
    let rewritten = ARCHITECTURE.replace("Uses: nothing", "Uses: everything");
    let (stopped, asked) = shop.run(Some("Build the cart"), &[(".docs/architecture.md", rewritten.leak())], says(&["BLOCKING: 0"]));
    assert_eq!(asked.len(), 1, "no builder can put it right: {asked:?}");
    let next = stopped.unwrap_err().remediation.unwrap();
    assert!(next.contains("approve it as it is now"), "{next}");
    assert_eq!(architecture::status(&shop.ws), ArchitectureStatus::Changed);
}

#[test]
fn what_another_ai_finds_is_fixed_before_the_feature_counts_as_built() {
    let mut shop = Shop::new();
    let bug = "## Blocking\n1. src/cart.ts:1 never adds up.\n\nBLOCKING: 1";
    let files = [("src/cart.ts", "export const total = 0;\n"), ("src/cart.ts", "export const total = (a: number[]) => a.length;\n")];
    let (done, asked) = shop.run(Some("Build the cart"), &files, says(&[bug, "None.\nBLOCKING: 0"]));
    assert!(done.unwrap().starts_with("Ready"));
    assert!(asked.len() == 2 && asked[1].contains("src/cart.ts:1 never adds up"), "the builder is told what was found: {asked:?}");
    let cart = shop.cart();
    assert!(cart.status == FeatureStatus::Built && !cart.review_open(), "{cart:?}");
}

#[test]
fn a_feature_that_still_has_something_to_fix_fails_and_trying_again_goes_on_with_it() {
    let mut shop = Shop::new();
    let bug = "1. src/cart.ts:1 never adds up.\nBLOCKING: 1";
    let (failed, asked) = shop.run(Some("Build the cart"), &[], says(&[bug, bug, bug, bug]));
    assert!(failed.unwrap_err().message.contains("still finds 1 thing(s) to fix"));
    assert!(asked.len() <= 1 + crate::rebuild::review::FIX_ROUNDS as usize, "{} turns", asked.len());
    assert_eq!(shop.cart().status, FeatureStatus::Failing);
    let (done, asked) = shop.run(None, &[("src/cart.ts", "fixed\n")], says(&["BLOCKING: 0"]));
    assert!(done.unwrap().starts_with("Ready"));
    assert!(asked[0].contains("never adds up"), "the next run knows what is left to fix: {}", asked[0]);
    assert_eq!(shop.cart().status, FeatureStatus::Built);
}

/// A release is ready once its folder holds one. Trying again goes on with it, another request doesn't.
#[test]
fn a_release_is_made_when_its_folder_holds_it() {
    let mut shop = Shop::new();
    let app = shop.ws.app_dir();
    features::set_status(&shop.cart(), FeatureStatus::Done, false).unwrap();
    let begin = |ws: &Workspace| {
        let (release, request) = super::super::release::begin(ws, Some("Only for phones.")).unwrap();
        let file: &'static str = format!("releases/{}/shop.apk", release.name).leak();
        (release, request, file)
    };
    let (release, request, file) = begin(&shop.ws);
    assert!(request.contains(&format!("releases/{}/", release.name)) && request.contains("Only for phones."), "{request}");
    // Its builder works, but on something else.
    let elsewhere = [("src/a.ts", "1\n"), ("src/a.ts", "2\n"), ("src/a.ts", "3\n")];
    let (failed, _) = shop.run(Some(&request), &elsewhere, says(&[]));
    let why = failed.unwrap_err().message;
    assert!(why.contains("The release is in its folder"), "{why}");
    assert!(releases::making(&app).is_none() && releases::latest(&app).is_none());
    let (done, _) = shop.run(None, &[(file, "the shop")], says(&[]));
    assert!(done.unwrap().contains(&release.name), "trying again went on with it");
    assert_eq!((releases::latest(&app).map(|r| r.name), shop.cart().release), (Some(release.name.clone()), Some(release.name)));

    let (_, request, _) = begin(&shop.ws);
    shop.run(Some(&request), &[], says(&[])).0.unwrap_err();
    let (done, _) = shop.run(Some("Make it blue"), &[("src/blue.ts", "export const blue = 1;\n")], says(&[]));
    assert!(done.unwrap().starts_with("Ready"), "a release that failed doesn't hold up what comes after it");
    // One that stopped half-way ends when a feature is built.
    let (stopped, ..) = begin(&shop.ws);
    features::set_status(&shop.cart(), FeatureStatus::Building, false).unwrap();
    let (done, _) = shop.run(Some("Build the cart"), &[], says(&["BLOCKING: 0"]));
    assert!(done.unwrap().starts_with("Ready"));
    let ended = releases::list(&app).into_iter().find(|r| r.name == stopped.name).map(|r| r.status);
    assert_eq!((ended, shop.cart().release), (Some(releases::ReleaseStatus::Failed), None), "no release holds what was built since");
}

#[test]
fn a_feature_nobody_could_read_is_built_and_not_done() {
    let mut shop = Shop::new();
    let (done, _) = shop.run(Some("Build the cart"), &[], Box::new(Nobody));
    assert!(done.unwrap().starts_with("Ready"), "that isn't the build's fault");
    let cart = shop.cart();
    assert!(cart.status == FeatureStatus::Built && cart.review_open(), "{cart:?}");
}
