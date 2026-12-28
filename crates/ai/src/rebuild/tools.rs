//! Rebuild control as tools, registered from this layer next to the engine's own
//! ([`product_craft_engine::Engine::shared`]): start a build (new or a follow-up), see whether
//! it's running, add a note while it works, and stop it. The conversation, questions and result
//! are the project tools' (`project_show`, `project_inbox_answer`, `project_play`…).

use super::*;
use product_craft_engine::EngineRef;
use product_craft_engine::questions::{self, AskedQuestion};
use product_craft_engine::tool::{Ctx, Effects, Requires, ToolOutput, ToolSpec, Toolset, parse_params, schema_of};
use schemars::JsonSchema;
use serde::Deserialize;

/// The AI layer's tools, for [`product_craft_engine::Engine::shared`].
pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            id: "rebuild_start",
            title: "Start a rebuild",
            summary: "Start building: a new project from a request and a target (a web address, an absolute path, or - for none), or a follow-up on an existing project. A coding agent studies, builds, checks and refines in the background; follow it with rebuild_status and project_show, answer its questions with project_inbox_answer. Up to `build.parallel` projects build at once (2 by default); more are queued and start on their own as others finish. It runs a coding agent that writes and builds code, so it needs consent.",
            beginner: "Starts making something.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::EXECUTES_FOREIGN_CODE).union(Effects::WRITES_FILESYSTEM).union(Effects::ACCESSES_NETWORK),
            requires: Requires::Nothing,
            input_schema: schema_of::<StartParams>,
            run: rebuild_start,
        },
        ToolSpec {
            id: "rebuild_status",
            title: "Rebuild status",
            summary: "Whether a project's build is running in this session (or queued, and where), its status and note, the latest check, and how many questions are waiting.",
            beginner: "Shows how a build is going.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: rebuild_status,
        },
        ToolSpec {
            id: "project_builder_set",
            title: "Choose what builds a project",
            summary: "Choose the coding agent that builds a project's later changes, by an enabled AI backend's name; with `default`, the app's own choice builds it again. With no name, says which one is chosen and which one builds now (`builds` is null when no AI can build). Takes effect from the next build, also from the CLI and over MCP.",
            beginner: "Chooses which AI makes the changes in this project.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<BuilderParams>,
            run: project_builder_set,
        },
        ToolSpec {
            id: "project_stack_set",
            title: "Set what a project is built with",
            summary: "Set the stack a project is built with, by name or engine (`rebuild --build-with` names), when the one it started with is wrong: a person's repository with its projects in folders below the root is `Builder's choice`. With no stack, says the current one. Takes effect from the next build.",
            beginner: "Changes what the project is built with.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<StackParams>,
            run: project_stack_set,
        },
        ToolSpec {
            id: "project_create",
            title: "Create a project",
            summary: "Make a new project and stop there: nothing is studied or built yet. `originals` are what it takes after, none or several: web addresses and absolute paths (an app, a game, an Android package, a file or a folder), the one it recreates first; `likeness` says how near to them it is to be, the `same` or with `own_art`. It goes in a new folder in the projects folder, in `projects_dir`, or in `project_folder` itself, where files the person has already are the product, edited in place, or material to start from (`existing`). What kind of product it is (a website, an app, a game) is recognised from these unless `build_with` names what to build it with. Next: `project_study`.",
            beginner: "Starts a project from an idea, from what you already have, or from something it should be like.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<CreateParams>,
            run: project_create,
        },
        ToolSpec {
            id: "project_originals",
            title: "What a project takes after",
            summary: "Change what an existing project takes after: `add` web addresses and absolute paths (an app, a game, an Android package, a file or a folder), `remove` ones that were added, and say with `likeness` how near to them it is to be. With none of these, says what they are. What the project recreates (its target, which every version is compared with) stays; the others are only looked at, by the next `project_study` or build, so the person's own project goes on being checked by its own build and tests. An agent may add, and ask for `own_art`; only the person takes one out or asks for `same` after `own_art`. Next: `project_study`, which updates the docs and adds specs for what they do and the project doesn't.",
            beginner: "Adds something your project should be like, for the next study to look at.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<OriginalsParams>,
            run: project_originals,
        },
        ToolSpec {
            id: "project_study",
            title: "Study a project",
            summary: "Write a project's docs, an overview, its architecture and one spec per feature, and have them reviewed. What it takes after is looked at first, unless it was in this mode already: from outside only in Clean room, inside too in Deep mode (`capture/`). The writer goes by the project's code, by what was seen, by the pictures in `reference/` and by what the person asked for; a reviewer checks the docs against the same, up to `rounds` rounds (default 2) or until no blocking point is left. The person's `notes` (and notes typed while it works) go to the writer first. Both AIs only read, and research the web except in Clean room for a project that takes after something: the docs are written under `.docs/` and each review under `.docs/reviews/`. What the person approved is left as it is; the architecture and the other specs then wait for their approval (`project_architecture_approve`, `project_feature_approve`). With `feature`, studies only that feature's spec (its reviews are `.docs/reviews/<slug>-round-N.md`); with `architecture`, writes only the architecture. It opens what the project takes after, so it needs consent. Needs an AI that can be held to reading: Claude Code, or one with an API key.",
            beginner: "Looks at what your project takes after, then writes its docs, with a second AI checking them.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::ACCESSES_NETWORK).union(Effects::WRITES_FILESYSTEM).union(Effects::EXECUTES_FOREIGN_CODE),
            requires: Requires::Nothing,
            input_schema: schema_of::<StudyParams>,
            run: project_study,
        },
        ToolSpec {
            id: "project_design_draw",
            title: "Draw a project's screens",
            summary: "Have an AI draw the screens a feature's spec names (with `feature`; else those of every feature that has no pictures yet) and put them in the project's FigCraft design, .docs/design/screens.figcraft: a page per feature, a component per screen, and a Flow page where arrows show which screen leads where, playable in FigCraft. Each screen's picture goes to .docs/design/<feature>/, with its places, sizes and words in layout.md, and is listed under the spec's Reference images as the layout its build is compared with. A program checks that the words fit and sends what doesn't back once. Drawing a feature again keeps its earlier page as \"<title> (before)\". The person can change everything in FigCraft, then project_design_export takes the pictures again. `notes` go to the AI first. Needs FigCraft and an AI that can be held to reading: Claude Code, or one with an API key.",
            beginner: "Draws the screens before anything is built, so you can see and change them.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::ACCESSES_NETWORK).union(Effects::WRITES_FILESYSTEM),
            requires: Requires::Nothing,
            input_schema: schema_of::<DrawParams>,
            run: project_design_draw,
        },
        ToolSpec {
            id: "project_feature_build",
            title: "Build one feature",
            summary: "Build one approved feature of a project, as its spec says and inside the project's approved architecture: a follow-up run asked to change only what the feature needs and pass its acceptance cases. It's built by the feature's own builder (its spec's `builder`), else the worker for its `area` (`ai_workers_list`), else the project's builder. Once it works, another AI reads what changed (`project_feature_review`) and it is tested. Refused until the person approved its spec and the architecture (`project_architecture_show`). A build that needs another architecture asks for it, stops, and the feature is `blocked` until the person answers.",
            beginner: "Builds one feature from its approved spec.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::ACCESSES_NETWORK).union(Effects::WRITES_FILESYSTEM).union(Effects::EXECUTES_FOREIGN_CODE),
            requires: Requires::Nothing,
            input_schema: schema_of::<FeatureBuildParams>,
            run: project_feature_build,
        },
        ToolSpec {
            id: "project_features_build_all",
            title: "Build all features",
            summary: "Queue every approved or failing feature, core first, and start building the first. One builds at a time; the app starts the next when a build ends. While features are queued, calling this again starts the next one. With `stop`, empties the queue. Refused until the person approved the project's architecture.",
            beginner: "Builds the approved parts one after another.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::ACCESSES_NETWORK).union(Effects::WRITES_FILESYSTEM).union(Effects::EXECUTES_FOREIGN_CODE),
            requires: Requires::Nothing,
            input_schema: schema_of::<BuildAllParams>,
            run: project_features_build_all,
        },
        ToolSpec {
            id: "project_feature_review",
            title: "Review one feature",
            summary: "Have an AI other than the one that built it read what a feature's build changed, against its spec and the approved architecture, and write .docs/reviews/<feature>-build-<n>.md. It only reads. Something to fix makes the feature failing, to build again; nothing to fix lets its test make it done. Every feature build does this by itself: call it when nobody could read it then, or after fixing by hand what a review found. With `accept`, the person says they read it themselves, or overrules the review; an AI can't. Needs an AI that can be held to reading: Claude Code, or one with an API key.",
            beginner: "Has a second AI read what was built, to find mistakes before you do.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::ACCESSES_NETWORK).union(Effects::WRITES_FILESYSTEM),
            requires: Requires::Nothing,
            input_schema: schema_of::<FeatureReviewParams>,
            run: project_feature_review,
        },
        ToolSpec {
            id: "project_feature_test",
            title: "Test one feature",
            summary: "Test one feature as a tester would, or with `feature` left out every one that waits for its test, and write the report and evidence to .docs/tests/runs/<when>-<feature>/: the project's own tests, each reference picture against ours of the same screen (saved by the build in .docs/tests/shots/<feature>/), and its acceptance cases, run by an AI tester (the tester work, Claude Code) from outside with only the tools that start, look at and click through the app; a pass needs evidence that's there. Passed makes the feature done, failed makes it failing; otherwise it stays as it was and the report says what couldn't be checked. A build that ends ready runs this by itself. With `release`, its acceptance cases are run in the newest release (project_release_make), as people get it: passed makes it released. With `tried`, the person says how their own try went, on a phone above all; an AI can't.",
            beginner: "Checks a feature against its spec and says what passed, with proof.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::WRITES_FILESYSTEM).union(Effects::EXECUTES_FOREIGN_CODE),
            requires: Requires::Nothing,
            input_schema: schema_of::<FeatureTestParams>,
            run: project_feature_test,
        },
        ToolSpec {
            id: "project_api_call",
            title: "Ask the project's server",
            summary: "Send one HTTP request to a server of a project that runs on this computer (project_play with `part` starts it and says its `url`) and return the status, headers and body of its answer: to see that each operation of a spec's API section does what it says, takes what it should and refuses what it shouldn't. Only addresses on this computer; no redirect is followed. It changes whatever the operation changes in that server's data.",
            beginner: "Checks that your product's server answers as it should.",
            toolset: Toolset::Projects,
            effects: Effects::EVIDENCE.union(Effects::ACCESSES_NETWORK).union(Effects::EXECUTES_FOREIGN_CODE),
            requires: Requires::Nothing,
            input_schema: schema_of::<ApiCallParams>,
            run: project_api_call,
        },
        ToolSpec {
            id: "project_original_try",
            title: "Try out the original",
            summary: "Deep mode: use what a project takes after, to learn what its files and first page don't show, and keep it in its folder in capture/ for the next project_study: played/README.md (what each screen and flow does, its rules and numbers), played/screens/, for a website played/api.json (the form of what it asked its server), and what it stored, by its form (tables, keys, types): played/data/ for a website, data/ for an app. By default an AI (the tester work, Claude Code) plays it for up to half an hour with only the tools that look and touch: a website in a private browser, with the sign-in the person saved for it, an Android app on an emulator that is on and has it installed, the one it is open in when several have it (a phone only when `device` names it). It's told not to pay, sign up, send or delete, but it does use the app and the account that are there. With `by` person, the person uses it for `minutes` while it's recorded (a website) or before what it stored is read (an app). It replaces what an earlier try kept.",
            beginner: "Has an AI use the app or site yours takes after, to learn how it really works.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS
                .union(Effects::ACCESSES_NETWORK)
                .union(Effects::WRITES_FILESYSTEM)
                .union(Effects::EXECUTES_FOREIGN_CODE)
                .union(Effects::MUTATES_DEVICE),
            requires: Requires::Nothing,
            input_schema: schema_of::<TryParams>,
            run: project_original_try,
        },
        ToolSpec {
            id: "project_release_make",
            title: "Make a release",
            summary: "Make what people are given of a project, from the features that passed their test in development: an AI (the infra work under who does what, else the project's builder) builds it in release configuration into releases/<when>/ in the app's folder, which git leaves out, for each platform the docs name that this computer can build for. It's ready only when the project's own checks pass and the folder holds something to give but no key and no file of the original; .docs/releases/<when>.md then lists every file with its SHA-256. Test it next: project_feature_test with `release`. Nothing is uploaded or published. Refused while something built hasn't passed its test. `besides` is anything the builder should know, such as the platforms wanted or where a signing key is. Follow it with rebuild_status.",
            beginner: "Makes the version you can give to people.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::ACCESSES_NETWORK).union(Effects::WRITES_FILESYSTEM).union(Effects::EXECUTES_FOREIGN_CODE),
            requires: Requires::Nothing,
            input_schema: schema_of::<ReleaseMakeParams>,
            run: project_release_make,
        },
        ToolSpec {
            id: "project_feature_assign",
            title: "Choose who builds a feature",
            summary: "Choose the AI (an enabled backend's name) that builds one feature, kept in its spec's front matter (`builder:`). With no builder, the worker for its area (or the project's builder) builds it again. Returns who builds it now.",
            beginner: "Chooses which AI builds this feature.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<FeatureAssignParams>,
            run: project_feature_assign,
        },
        ToolSpec {
            id: "rebuild_activity_show",
            title: "Show a build's activity",
            summary: "What a project's builds did, line by line, newest last: each stage, every command and file the builder touched and how it ended, what it said, and what programs printed outside the conversation. Secrets are hidden. Works while a build runs and after. `limit` lines (200 by default, at most 2000), `offset` lines back from the newest.",
            beginner: "Shows the details of what a build has been doing.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY.union(Effects::CARRIES_TARGET_CONTENT),
            requires: Requires::Nothing,
            input_schema: schema_of::<ActivityParams>,
            run: rebuild_activity_show,
        },
        ToolSpec {
            id: "rebuild_note",
            title: "Add to a running build",
            summary: "Tell a running build something more; the agent reads it at its next step. With no build running, start a follow-up with rebuild_start instead.",
            beginner: "Adds information while it builds.",
            toolset: Toolset::Projects,
            effects: Effects::CHANGES_UI_STATE.union(Effects::WRITES_FILESYSTEM),
            requires: Requires::Nothing,
            input_schema: schema_of::<NoteParams>,
            run: rebuild_note,
        },
        ToolSpec {
            id: "rebuild_note_withdraw",
            title: "Take back a note",
            summary: "Take back a note given with rebuild_note (by the id it returned) while the agent hasn't read it yet; it returns the note's text. Once the agent has read it, it can't be taken back.",
            beginner: "Takes back something you added before the builder reads it.",
            toolset: Toolset::Projects,
            effects: Effects::CHANGES_UI_STATE,
            requires: Requires::Nothing,
            input_schema: schema_of::<WithdrawParams>,
            run: rebuild_note_withdraw,
        },
        ToolSpec {
            id: "rebuild_stop",
            title: "Stop a rebuild",
            summary: "Pause a project's running build. Its work so far is kept; a follow-up continues it.",
            beginner: "Pauses a build.",
            toolset: Toolset::Projects,
            effects: Effects::CHANGES_UI_STATE,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: rebuild_stop,
        },
        ToolSpec {
            id: QUESTION_TOOL,
            title: "Ask about a build",
            summary: "Ask a question about a project's build (\"where are the latest files?\", \"why this engine?\") without starting a build or a round, and without changing anything. Claude Code answers from a copy of the builder's own session, which isn't kept, reading files only (none in Clean room); an AI with an API key answers with the tools that change nothing. Other coding agents are refused. Safe while a build runs: it doesn't interrupt it. Returns the answer, how it was answered and its cost, and keeps it in the project (`rebuild_questions_list`); `usage_not_kept` says why when the cost couldn't be added to the project's usage.",
            beginner: "Asks about what was made, without changing it.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::ACCESSES_NETWORK),
            requires: Requires::Nothing,
            input_schema: schema_of::<QuestionParams>,
            run: rebuild_question_ask,
        },
        ToolSpec {
            id: "rebuild_questions_list",
            title: "List questions about a build",
            summary: "The questions asked about a project's build and their answers, oldest first (the newest 200).",
            beginner: "Shows what you've asked about this project.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: rebuild_questions_list,
        },
        ToolSpec {
            id: "project_extras_list",
            title: "List a project's skills and MCP servers",
            summary: "The skills and MCP servers an AI can use in a project: `skills` (the project's own first, then the person's, from the .claude, .agents and .codex folders) and `servers` (from its .mcp.json and Codex's config.toml: whether one on this computer answers, and which coding agents get it when they build here; its address without the path, which can hold a key). A message to the builder that starts with `/<name>` asks for that one: a skill's instructions go along with it. Servers from .mcp.json are given in Deep mode only.",
            beginner: "Shows the skills and tools the AI can use in this project.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: project_extras_list,
        },
        ToolSpec {
            id: "project_readiness_check",
            title: "Check a project is ready to build",
            summary: "What a project needs before a build is worth starting, most needed first, as `items`: each with an `id` (compiles, tester, plays, cases, approved, own_tests, pictures), a `state` (ready; missing: no feature's test passes without it; note: worth knowing), what was `found` and how to `fix` it. It asks a Unity project's open editor whether it answers, reads the specs for acceptance cases and approvals, and looks for an AI that can test. `missing` counts the missing ones: put those right first, in order. Nothing is changed.",
            beginner: "Checks what is still needed before the AI builds this project.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: project_readiness_check,
        },
        ToolSpec {
            id: "rebuild_check",
            title: "Check my build",
            summary: "For the builder: test the project's current build against the original now, with the same checks Product Craft runs after each turn (a website's likeness at each width with the padding, colour, font and layout differences; an app's or game's picture against the original's; whether it builds; the mechanics sheet; credits). The project's running build answers it, so the builder can fix what it lists and check again before replying. Not counted as a round. project defaults to the project this tool server works for.",
            beginner: "Lets the builder test its work against the original while it builds.",
            toolset: Toolset::Core,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<CheckParams>,
            run: rebuild_check,
        },
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartParams {
    /// What to make (a new project), or the follow-up message (with `project`, or a
    /// `project_folder` that already holds one).
    pub request: String,
    /// For a new project: a web address, an absolute path to an app, game or file, or `-` for none.
    /// A `project_folder` that already holds one keeps its saved target.
    #[serde(default)]
    pub target: Option<String>,
    /// Continue this project folder instead of starting a new one.
    #[serde(default)]
    pub project: Option<PathBuf>,
    /// With `project`: carry on where its last run stopped (paused, or the app or the computer
    /// stopped) instead of sending `request` as a follow-up.
    #[serde(default)]
    pub resume: bool,
    /// Where a new project's folder goes (default: the projects folder from settings).
    #[serde(default)]
    pub projects_dir: Option<PathBuf>,
    /// Start the new project in this folder itself instead (it's added to the project list). If
    /// it already has files, `existing` says what they are; if it already holds a project, its
    /// saved target, settings and stack are kept and `request` becomes its follow-up.
    #[serde(default)]
    pub project_folder: Option<PathBuf>,
    /// With `project_folder` that has files and isn't a project yet: `edit` (they're the app,
    /// edited in place) or `start_from` (material to start from; the app is built in app/ beside
    /// them).
    #[serde(default)]
    pub existing: Option<product_craft_engine::workspace::ExistingFiles>,
    /// What to build with: an engine (unity, unreal, godot, rust) or a stack's full name.
    #[serde(default)]
    pub build_with: Option<String>,
    /// For a new game: the builder may generate pictures and 3D models (paid from the person's
    /// asset provider key, within the project's budget). Default false; change it later with
    /// project_assets_allow. Only the person turns it on: from an MCP client or a coding agent it
    /// is ignored, and the result says so.
    #[serde(default)]
    pub generate_assets: bool,
    /// The coding agent to use (an enabled backend name), kept with a new project for its later
    /// changes; default: the one set up for building.
    #[serde(default)]
    pub backend: Option<String>,
    /// Refinement rounds after the first build (default 2).
    #[serde(default)]
    pub rounds: Option<u32>,
    /// Pictures of the original (absolute paths): the look the person expects. They're copied
    /// into the project's reference/ folder for the builder.
    #[serde(default)]
    pub pictures: Vec<PathBuf>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckParams {
    /// The project's folder; default: the project this tool server was started for.
    #[serde(default)]
    pub project: Option<PathBuf>,
    /// Longest wait for the result, in minutes (1..=60, default 35): a website with several pages
    /// or a game's engine build takes a few minutes, and the run stops a check at 30.
    #[serde(default = "d_wait_minutes")]
    pub wait_minutes: u64,
}

/// Longer than the run's own limit on the check ([`self_check::SELF_CHECK_LIMIT`]), so a check
/// that hangs is stopped and reported by the run before the builder stops waiting for it.
fn d_wait_minutes() -> u64 {
    self_check::SELF_CHECK_LIMIT.as_secs() / 60 + 5
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuilderParams {
    /// The project's folder.
    pub project: PathBuf,
    /// An enabled AI backend's name; `default` gives the project back to the app's choice. None
    /// just reads what applies.
    #[serde(default)]
    pub builder: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StackParams {
    /// The project's folder.
    pub project: PathBuf,
    /// A stack's name or engine; None just reads the current one.
    #[serde(default)]
    pub stack: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectParams {
    /// The project's folder.
    pub project: PathBuf,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivityParams {
    /// The project's folder.
    pub project: PathBuf,
    /// How many lines to return (200 by default, at most 2000).
    #[serde(default)]
    pub limit: Option<usize>,
    /// How many lines back from the newest to end at (0 by default).
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteParams {
    /// The project's folder.
    pub project: PathBuf,
    /// What to tell the builder.
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WithdrawParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The note's id, as rebuild_note returned it.
    pub id: u64,
}

/// Builds started by tools in this session, by project folder.
struct Runs(Arc<Mutex<RunSet>>);

/// How often queued builds are checked for a free place between tool calls.
const QUEUE_TICK: Duration = Duration::from_secs(2);

fn runs(ctx: &mut Ctx<'_>) -> Arc<Runs> {
    match ctx.session.ext.get::<Runs>() {
        Some(r) => r,
        None => {
            let r = Arc::new(Runs(Arc::new(Mutex::new(RunSet::new(ctx.session.settings.build.parallel)))));
            ctx.session.ext.insert(r.clone());
            r
        }
    }
}

/// The engine the rebuild tools were registered on.
fn engine(ctx: &Ctx<'_>) -> Option<Arc<Engine>> {
    ctx.session.ext.get::<EngineRef>().and_then(|r| r.0.upgrade())
}

/// Bring every run up to date and start queued ones in free places. Events are kept in each
/// project's feed by the run itself, so they're dropped here.
fn refresh(ctx: &Ctx<'_>, set: &mut RunSet) {
    set.set_limit(ctx.session.settings.build.parallel);
    if let Some(engine) = engine(ctx) {
        let hub = AiHub::with_stores(engine, ctx.session.config_dir().join("config.toml"), crate::KeyStore::system());
        let _ = set.poll(&hub);
    }
}

/// Refuse while a build works on the project at `root`.
fn not_building(ctx: &mut Ctx<'_>, root: &Path) -> Result<(), ToolError> {
    let runs = runs(ctx);
    let mut set = runs.0.lock().unwrap_or_else(PoisonError::into_inner);
    refresh(ctx, &mut set);
    if set.is_busy(root) || super::self_check::building_here(root) {
        return Err(ToolError::new(ErrorCode::BadInput, "This project is already building.")
            .with_remediation("Add to it with rebuild_note, or stop it with rebuild_stop."));
    }
    if super::self_check::building_elsewhere(root) {
        return Err(super::self_check::busy_elsewhere());
    }
    Ok(())
}

/// The call comes from an AI rather than the person.
fn agent(ctx: &Ctx<'_>) -> bool {
    matches!(ctx.caller, product_craft_engine::Caller::Mcp | product_craft_engine::Caller::Agent)
}

fn open(project: &Path) -> Result<Workspace, ToolError> {
    Workspace::open(project).map_err(|e| {
        ToolError::new(ErrorCode::NotFound, format!("{} isn't a project folder: {}", project.display(), e.message))
            .with_remediation("Pass a folder from project_list (it holds craft.json).")
    })
}

/// The question tool's id.
pub const QUESTION_TOOL: &str = "rebuild_question_ask";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The question, in plain words.
    pub question: String,
}

fn rebuild_question_ask(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: QuestionParams = parse_params(params)?;
    let engine = engine(ctx).ok_or_else(|| {
        ToolError::new(ErrorCode::FeatureMissing, "Questions about a build aren't available in this engine.")
            .with_remediation("Use the app or `product-craft-cli`.")
    })?;
    let ws = open(&p.project)?;
    let after = product_craft_engine::feed::load(&ws).len();
    ctx.report(None, "Asking…");
    // The session is this call's while it runs: the question gets its settings from here.
    let mut settings = ctx.session.settings.clone();
    settings.deep_mode = !ctx.session.clean_room();
    let answered =
        super::question::ask(&AiHub::new(engine), &settings, Some(crate::failure_log::dir_in(&ctx.session.config_dir())), &ws, &p.question, &ctx.cancel)?;
    let question = p.question.trim();
    // The replacement notice is for this caller; the saved question keeps the AI that answered.
    // An answer that couldn't be kept is still the answer.
    Ok(ToolOutput::Value(keep_answer(&ws, question, &answered, after, settings.deep_mode)))
}

/// Keep the answer and its cost, and say what couldn't be kept. The answer is returned even when
/// its cost or its saved copy isn't, because the AI already answered it.
fn keep_answer(ws: &Workspace, question: &str, answered: &super::question::Answered, after: usize, deep: bool) -> Value {
    let asked = AskedQuestion {
        deep,
        ..AskedQuestion::new(
            question.to_string(),
            answered.answer.clone(),
            answered.from == super::question::AnsweredFrom::BuildersSession,
            answered.backend.clone(),
            answered.cost_usd,
            after,
        )
    };
    // The answer goes first: a busy usage record must not keep it out of the project.
    let not_kept = questions::add(ws, asked).err().map(|e| e.message);
    let usage_not_kept = record_question_usage(ws, answered).err().map(|e| e.message);
    json!({"project": ws.root, "question": question, "answered": answered, "not_kept": not_kept, "usage_not_kept": usage_not_kept})
}

/// Add a question's reported cost to the project's usage, as a build turn's cost is added.
fn record_question_usage(ws: &Workspace, answered: &super::question::Answered) -> Result<(), ToolError> {
    let Some(cost) = answered.cost_usd.filter(|cost| cost.is_finite() && *cost > 0.0) else { return Ok(()) };
    super::question::add_usage(ws, 0, 0, Some(cost), answered.cost_is_estimate)
}

/// What builds a project's later changes. A name is checked first, so a refused choice leaves
/// the project's own choice as it was.
fn project_builder_set(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: BuilderParams = parse_params(params)?;
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    let mut ws = open(&p.project)?;
    if let Some(name) = p.builder.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        if name.eq_ignore_ascii_case("default") {
            ws.set_person(|m| m.builder = None)?;
        } else {
            let entry = builder_backend(&cfg, Some(name))?;
            ws.set_person(|m| m.builder = Some(entry.config.name.clone()))?;
        }
    }
    // With no AI able to build, the choice is still read (and `default` still clears it): the
    // answer says so with `builds: null` instead of failing after the project changed.
    let builds = match builder_backend(&cfg, project_builder(&cfg, &ws)) {
        Ok(b) => Some(b.config.name),
        Err(e) => {
            log::debug!("no AI is able to build: {:?}", e.code);
            None
        }
    };
    Ok(ToolOutput::Value(json!({
        "project": ws.root,
        "builder": ws.manifest.builder,
        "builds": builds,
    })))
}

/// The stack a project is built with. An unknown name is refused before anything changes; a new
/// stack drops the toolchain a move was confirmed with, so the next check finds its own.
fn project_stack_set(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: StackParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    if let Some(name) = p.stack.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        let stack = stacks::resolve(name).ok_or_else(|| {
            let known = stacks::catalogue().iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ");
            ToolError::invalid(format!("Unknown stack {name:?}.")).with_remediation(format!("Use one of: {known}."))
        })?;
        ws.set_person(|m| {
            m.stack = stack.name.clone();
            m.toolchain = None;
        })?;
    }
    Ok(ToolOutput::Value(json!({"project": ws.root, "stack": ws.manifest.stack})))
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateParams {
    /// What it takes after, the one it recreates first: web addresses, and absolute paths to an
    /// app, a game, an Android package, a file or a folder. None: a product of its own.
    #[serde(default)]
    pub originals: Vec<String>,
    /// How near to `originals` it is to be: `same` (what it does and how it looks) or `own_art`
    /// (it does the same, laid out the same, with pictures, models and sounds of its own).
    #[serde(default)]
    pub likeness: Option<Likeness>,
    /// What to make, in the person's words; it may be left out when `originals` or files they
    /// have already say it.
    #[serde(default)]
    pub request: String,
    /// Where the project's own folder goes (default: the projects folder from settings).
    #[serde(default)]
    pub projects_dir: Option<PathBuf>,
    /// Make this folder itself the project instead (it's added to the project list).
    #[serde(default)]
    pub project_folder: Option<PathBuf>,
    /// With a `project_folder` that has files: `edit` (they're the product, edited in place) or
    /// `start_from` (material to start from; the product is made in app/ beside them).
    #[serde(default)]
    pub existing: Option<product_craft_engine::workspace::ExistingFiles>,
    /// What to build with: an engine (unity, unreal, godot, rust) or a stack's full name.
    #[serde(default)]
    pub build_with: Option<String>,
    /// For a game: the builder may generate pictures and 3D models, paid from the person's asset
    /// provider key within the project's budget. Only the person turns it on: from an MCP client
    /// or a coding agent it is ignored, and the result says so.
    #[serde(default)]
    pub generate_assets: bool,
    /// The coding agent that builds it (an enabled backend name); default: the one set up for
    /// building.
    #[serde(default)]
    pub backend: Option<String>,
    /// Pictures of what the person expects (absolute paths), copied into the project's reference/.
    #[serde(default)]
    pub pictures: Vec<PathBuf>,
}

/// Said when an AI asked for assets that cost the person money.
const ASSETS_IGNORED: &str =
    "generate_assets was ignored: only the person can turn on generated assets. Ask them to turn it on in the app or with project_assets_allow.";

/// Make the project `p` describes, or open the one its folder already holds. With it, whether the
/// asked-for generated assets were left out: they are paid from the person's keys, so an MCP
/// client or a coding agent can't turn them on (the person does, in the app or the CLI).
fn make_project(ctx: &mut Ctx<'_>, p: &CreateParams, docs_first: bool) -> Result<(Workspace, bool), ToolError> {
    let place = match (&p.project_folder, &p.projects_dir) {
        (Some(_), Some(_)) => return Err(ToolError::invalid("Pass projects_dir or project_folder, not both.")),
        (Some(f), None) => project::Place::At(f, p.existing),
        (None, Some(d)) => project::Place::In(d),
        (None, None) => project::Place::Projects,
    };
    let generate_assets = p.generate_assets && !agent(ctx);
    let new = project::NewProject {
        originals: project::typed_originals(p.originals.iter().map(String::as_str))?,
        likeness: p.likeness,
        request: &p.request,
        place,
        build_with: p.build_with.as_deref(),
        generate_assets,
        builder: p.backend.as_deref(),
        docs_first,
    };
    let ws = project::new_project(&ctx.session.settings, &new)?;
    if p.project_folder.is_some() {
        ctx.session.remember_project(&ws.root)?;
    }
    if !p.pictures.is_empty() {
        ws.add_references(&p.pictures)?;
    }
    Ok((ws, p.generate_assets && !generate_assets))
}

/// Make a project from what the person has, wants or wants it to be like; nothing is built.
fn project_create(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: CreateParams = parse_params(params)?;
    if let Some(folder) = p.project_folder.as_deref().filter(|f| project::has_project(f)) {
        return Err(ToolError::invalid(format!("{} already holds a project.", folder.display()))
            .with_remediation("Go on with it (project_originals for what it should be like, project_study, project_feature_add), or pass another folder."));
    }
    // A name that can't build is refused before anything is made.
    if let Some(name) = p.backend.as_deref() {
        builder_backend(&crate::AiConfig::from_settings(&ctx.session.settings), Some(name))?;
    }
    let (ws, assets_ignored) = make_project(ctx, &p, true)?;
    let m = &ws.manifest;
    let mut out = json!({
        "project": ws.root,
        "name": m.name,
        "request": m.request,
        "originals": m.originals().map(TargetRef::label).collect::<Vec<_>>(),
        "likeness": m.likeness,
        "next": "project_study writes its overview, its architecture and one spec per feature, for the person to approve.",
    });
    if assets_ignored {
        out["generate_assets_note"] = json!(ASSETS_IGNORED);
    }
    Ok(ToolOutput::Value(out))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OriginalsParams {
    /// The project's folder.
    project: PathBuf,
    /// What it is to take after too: web addresses, and absolute paths to an app, a game, an
    /// Android package, a file or a folder.
    #[serde(default)]
    add: Vec<String>,
    /// What it isn't to take after any more, as this tool names it.
    #[serde(default)]
    remove: Vec<String>,
    /// How near to all of them it is to be: `same` (what they do and how they look) or `own_art`
    /// (it does the same, with pictures, models and sounds of its own). Left out: as it was, and
    /// `own_art` for the person's own project, which has a look already.
    #[serde(default)]
    likeness: Option<Likeness>,
}

/// What an existing project takes after, changed or only read.
fn project_originals(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: OriginalsParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    if !p.add.is_empty() || !p.remove.is_empty() || p.likeness.is_some() {
        // Clean room keeps what a project takes after closed, and art of its own keeps the
        // originals' out of it: an agent can't take either away.
        if agent(ctx) && (!p.remove.is_empty() || (p.likeness == Some(Likeness::Same) && ws.manifest.own_art())) {
            return Err(ToolError::new(
                ErrorCode::NoPermission,
                "Only the person can take out what a project takes after, or drop art of its own for the originals'.",
            )
            .with_remediation("Ask them to do it in the app (the project's side panel) or with the CLI."));
        }
        not_building(ctx, &ws.root)?;
        let named = |typed: &String| {
            let typed = typed.trim();
            let is = |o: &&TargetRef| o.full_name() == typed || o.label() == typed || o.same_as(&TargetRef::parse(typed));
            ws.manifest.originals().find(is).cloned().ok_or_else(|| {
                let known: Vec<String> = ws.manifest.originals().map(TargetRef::full_name).collect();
                ToolError::invalid(format!("This project doesn't take after {typed:?}.")).with_remediation(if known.is_empty() {
                    "It takes after nothing.".to_string()
                } else {
                    format!("It takes after: {}.", known.join(", "))
                })
            })
        };
        let change = project::OriginalsChange {
            add: project::typed_originals(p.add.iter().map(String::as_str))?,
            leave_out: p.remove.iter().map(named).collect::<Result<_, _>>()?,
            likeness: p.likeness,
        };
        project::change_originals(&mut ws, &change)?;
    }
    let m = &ws.manifest;
    let recreates = Some(&m.target).filter(|t| **t != TargetRef::None).map(TargetRef::full_name);
    let mut out = json!({
        "project": ws.root,
        "recreates": recreates,
        "originals": m.originals().map(TargetRef::full_name).collect::<Vec<_>>(),
        "likeness": m.likeness,
    });
    if super::study::something_new(&ws) {
        out["next"] =
            json!("project_study looks at what was added, updates the docs and writes specs for what the project doesn't have yet, for the person to approve.");
    }
    Ok(ToolOutput::Value(out))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StudyParams {
    /// The project's folder.
    pub project: PathBuf,
    /// Most write-and-review rounds, 1 to 5 (default 2).
    #[serde(default)]
    pub rounds: Option<u32>,
    /// The AI backend that reviews, by name; the reviewer role when left out, else the project's builder.
    #[serde(default)]
    pub reviewer: Option<String>,
    /// The person's notes on the docs (what to add, fix or research), ahead of the reviewer's.
    #[serde(default)]
    pub notes: Option<String>,
    /// Study only this feature's spec (its slug or title) instead of the whole project. An
    /// approved spec studied again waits for the person's approval again.
    #[serde(default)]
    pub feature: Option<String>,
    /// Write only .docs/architecture.md: the project's parts, what each may use, and its libraries.
    /// An approved one is written again only when this asks for it, and waits for the person's
    /// approval again.
    #[serde(default)]
    pub architecture: bool,
    /// The person's language (a tag such as `vi`), for docs that neither the project nor its
    /// request gives one; default: the app's language in settings, else English.
    #[serde(default)]
    pub language: Option<String>,
}

/// Look at what a project takes after, and have its docs written and reviewed, waiting for the person.
fn project_study(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: StudyParams = parse_params(params)?;
    if p.architecture && p.feature.is_some() {
        return Err(ToolError::invalid("Study one feature or the architecture, not both at once."));
    }
    let engine = engine(ctx).ok_or_else(|| {
        ToolError::new(ErrorCode::FeatureMissing, "Studying a project isn't available in this engine.").with_remediation("Use the app or `product-craft-cli`.")
    })?;
    let mut ws = open(&p.project)?;
    not_building(ctx, &ws.root)?;
    let _held = super::self_check::hold(&ws.root);
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    // The planner writes the docs when there is one; else the project's builder.
    let writer = match super::workers::worker(&cfg, "planner") {
        Some((b, _)) => b,
        None => super::builder_backend(&cfg, super::project_builder(&cfg, &ws))?,
    };
    let reviewer = match p.reviewer.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => super::builder_backend(&cfg, Some(n))?,
        // The reviewer role in Settings → AI, when it's set; else the writer reviews too.
        None => super::workers::worker(&cfg, "reviewer").map_or_else(|| writer.clone(), |(b, _)| b),
    };
    let logs = Some(crate::failure_log::dir_in(&ctx.session.config_dir()));
    let cancel = ctx.cancel.clone();
    let language = p.language.or_else(|| Some(ctx.session.settings.language.clone())).filter(|l| !l.trim().is_empty());
    // The session is this call's while it runs, so the originals are looked at in one beside it.
    let hub = AiHub::new(engine.for_a_tool(ctx.session.for_a_run()));
    let plan = super::docs_study::StudyPlan {
        writer: &writer,
        reviewer: &reviewer,
        logs,
        rounds: p.rounds.unwrap_or(2),
        notes: p.notes,
        feature: p.feature,
        architecture: p.architecture,
        standby: super::workers::standby(&cfg),
        language,
    };
    let out = super::docs_study::study(&hub, &plan, &mut ws, &cancel, &|s| ctx.report(None, s))?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "study": out})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DrawParams {
    /// The project's folder.
    project: PathBuf,
    /// The feature's slug or title; left out: every feature that has no pictures yet.
    #[serde(default)]
    feature: Option<String>,
    /// What the person wants of the drawing.
    #[serde(default)]
    notes: Option<String>,
}

fn project_design_draw(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: DrawParams = parse_params(params)?;
    let engine = engine(ctx).ok_or_else(|| {
        ToolError::new(ErrorCode::FeatureMissing, "Drawing a project's screens isn't available in this engine.")
            .with_remediation("Use the app or `product-craft-cli`.")
    })?;
    let mut ws = open(&p.project)?;
    not_building(ctx, &ws.root)?;
    let cli = product_craft_engine::design::needs_figcraft(&ctx.session.settings)?;
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    let artist = match super::workers::worker(&cfg, "frontend").or_else(|| super::workers::worker(&cfg, "planner")) {
        Some((b, _)) => b,
        None => super::builder_backend(&cfg, super::project_builder(&cfg, &ws))?,
    };
    let logs = Some(crate::failure_log::dir_in(&ctx.session.config_dir()));
    let cancel = ctx.cancel.clone();
    let hub = AiHub::new(engine.for_a_tool(ctx.session.for_a_run()));
    let plan = super::docs_study::StudyPlan {
        writer: &artist,
        reviewer: &artist,
        logs,
        rounds: 1,
        notes: p.notes,
        feature: p.feature,
        architecture: false,
        standby: super::workers::standby(&cfg),
        language: None,
    };
    let out = super::docs_study::draw::draw(&hub, &plan, &mut ws, &cli, &cancel, &|s| ctx.report(None, s))?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "drawing": out})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeatureBuildParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature's slug or title.
    pub feature: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeatureAssignParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature's slug or title.
    pub feature: String,
    /// An enabled AI backend's name; left out: its area's worker builds it.
    #[serde(default)]
    pub builder: Option<String>,
}

/// Build one approved feature, by the AI that suits it.
fn project_feature_build(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FeatureBuildParams = parse_params(params)?;
    let ws = open(&p.project)?;
    not_building(ctx, &ws.root)?;
    let feature = features::find(&ws.app_dir(), &p.feature)?;
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    let backend = super::workers::feature_builder(&cfg, &feature);
    // The run looks at once for the feature it builds, so that is said before it starts.
    let request = super::workers::begin(&ws, &feature)?;
    let started = rebuild_start(ctx, json!({"project": ws.root, "request": request, "backend": backend})).inspect_err(|_| {
        if let Err(e) = features::set_status(&feature, feature.status, false) {
            log::warn!("{} is still marked as being built: {}", feature.slug, e.message);
        }
    })?;
    let ToolOutput::Value(mut out) = started else {
        return Err(ToolError::internal("rebuild_start returned no value"));
    };
    out["feature"] = json!(feature.slug);
    out["builder"] = json!(backend);
    Ok(ToolOutput::Value(out))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BuildAllParams {
    /// The project's folder.
    project: PathBuf,
    /// Empty the queue instead of building.
    #[serde(default)]
    stop: bool,
}

fn project_features_build_all(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: BuildAllParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let app = ws.app_dir();
    if p.stop {
        let stopped = features::unqueue(&app)?;
        return Ok(ToolOutput::Value(json!({"project": ws.root, "unqueued": stopped.len()})));
    }
    product_craft_engine::architecture::must_be_approved(&ws)?;
    let queued: Vec<String> = features::queue_all(&app)?.into_iter().map(|f| f.slug).collect();
    let building = features::list(&app).iter().any(|f| f.status == features::FeatureStatus::Building);
    let started = match queued.first() {
        Some(first) if !building => Some(project_feature_build(ctx, json!({"project": ws.root, "feature": first}))?),
        _ => None,
    };
    let started = match started {
        Some(ToolOutput::Value(v)) => v["feature"].clone(),
        _ => Value::Null,
    };
    Ok(ToolOutput::Value(json!({"project": ws.root, "queued": queued, "started": started})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeatureReviewParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature's slug or title.
    pub feature: String,
    /// The person read the change themselves, or overrules the review: it counts as passed and no
    /// AI reads it. Only the person can say so.
    #[serde(default)]
    pub accept: bool,
}

fn project_feature_review(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FeatureReviewParams = parse_params(params)?;
    if p.accept && agent(ctx) {
        return Err(ToolError::new(ErrorCode::NoPermission, "Only the person can say that they read it.")
            .with_remediation("Leave `accept` out to have an AI read it, or ask the person with core_person_ask."));
    }
    let ws = open(&p.project)?;
    not_building(ctx, &ws.root)?;
    let feature = features::find(&ws.app_dir(), &p.feature)?;
    if p.accept {
        let feature = super::review::accept(&ws, &feature)?;
        return Ok(ToolOutput::Value(json!({"project": ws.root, "feature": feature})));
    }
    let readers = super::review::Readers {
        settings: product_craft_engine::Settings { deep_mode: !ctx.session.clean_room(), ..ctx.session.settings.clone() },
        keys: crate::KeyStore::system(),
        logs: Some(crate::failure_log::dir_in(&ctx.session.config_dir())),
    };
    let done = super::review::now(&ws, &feature, &readers, &ctx.cancel, &|s| ctx.report(None, s))?;
    let review = json!({"by": done.by, "blocking": done.blocking, "report": done.report, "text": done.text});
    Ok(ToolOutput::Value(json!({"project": ws.root, "feature": done.feature, "review": review})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FeatureTestParams {
    /// The project's folder.
    project: PathBuf,
    /// The feature's slug or title. Left out: every feature that waits for this test.
    #[serde(default)]
    feature: Option<String>,
    /// Test it in the newest release, as people get it, instead of the project's own build.
    #[serde(default)]
    release: bool,
    /// The person tried it themselves and says how it went: no AI tests it. Only the person can say so.
    #[serde(default)]
    tried: Option<super::tester::Tried>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ApiCallParams {
    /// GET, POST, PUT, PATCH or DELETE.
    method: String,
    /// The whole address, on this computer: http://127.0.0.1:4310/api/cart
    url: String,
    /// Sent as JSON.
    #[serde(default)]
    body: Option<Value>,
    /// Headers to send, such as the sign-in an earlier answer gave.
    #[serde(default)]
    headers: std::collections::BTreeMap<String, String>,
}

/// The most of an answer that is returned.
const ANSWER_BYTES: u64 = 20_000;

fn project_api_call(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    use product_craft_evidence::{Authority, Environment, EvidenceBuilder, Subject};
    let p: ApiCallParams = parse_params(params)?;
    let method = p.method.trim().to_ascii_uppercase();
    if !["GET", "POST", "PUT", "PATCH", "DELETE"].contains(&method.as_str()) {
        return Err(ToolError::invalid("method must be GET, POST, PUT, PATCH or DELETE"));
    }
    let bad = |e: &dyn std::fmt::Display| ToolError::invalid(format!("this request can't be sent: {e}"));
    let uri: ureq::http::Uri = p.url.parse().map_err(|e| bad(&e))?;
    let here = uri.host().is_some_and(|h| ["127.0.0.1", "localhost", "[::1]"].contains(&h)) && uri.authority().is_some_and(|a| !a.as_str().contains('@'));
    if uri.scheme_str() != Some("http") || !here {
        return Err(ToolError::invalid("only a server on this computer is asked: http://127.0.0.1:<port>/…")
            .with_remediation("Start the project's server with project_play and its `part`; the result says its `url`."));
    }
    let mut request = ureq::http::Request::builder().method(method.as_str()).uri(uri);
    for (name, value) in &p.headers {
        request = request.header(name, value);
    }
    let sent = p.body.as_ref().map(Value::to_string).unwrap_or_default();
    if p.body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let request = request.body(sent).map_err(|e| bad(&e))?;
    let wait = Duration::from_secs(30);
    let agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).proxy(None).timeout_global(Some(wait)).build().new_agent();
    let started = Instant::now();
    let mut answer = agent.run(request).map_err(|e| {
        ToolError::new(ErrorCode::ProgramFailed, format!("The server at {} didn't answer: {e}", p.url))
            .with_remediation("Is it running? project_play starts a part of the project and says where it listens.")
    })?;
    let headers: std::collections::BTreeMap<String, String> =
        answer.headers().iter().map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
    let mut text = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(answer.body_mut().as_reader(), ANSWER_BYTES), &mut text).map_err(|e| ToolError::io(&p.url, e))?;
    let text = String::from_utf8_lossy(&text).into_owned();
    let status = answer.status().as_u16();
    let body = serde_json::from_str::<Value>(&text).unwrap_or(json!(text));
    let e = EvidenceBuilder::new("project_api_call", Subject { kind: "server".into(), sha256: None, name: Some(p.url.clone()) }, Environment::builtin(false))
        .params(product_craft_engine::journal::redacted(&json!({"method": method, "url": p.url, "body": p.body, "headers": p.headers})))
        .result(
            json!({"status": status, "headers": headers, "body": body, "cut": text.len() as u64 >= ANSWER_BYTES, "ms": started.elapsed().as_millis() as u64}),
        )
        .summary(format!("{method} {} answered {status}.", p.url))
        .authority(Authority::OurRun)
        .build()?;
    Ok(ToolOutput::evidence(e))
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum TriedBy {
    #[default]
    Ai,
    Person,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TryParams {
    /// The project's folder.
    project: PathBuf,
    /// Which of the things it takes after, as project_originals names it; left out: each website and
    /// Android app among them.
    #[serde(default)]
    original: Option<String>,
    #[serde(default)]
    by: TriedBy,
    /// How long the person has, 1 to 9 (default 5).
    #[serde(default)]
    minutes: Option<u32>,
    /// The phone or emulator to use an app on, from adb_devices_find; default: the emulator it is open in, or the only one that has it.
    #[serde(default)]
    device: Option<String>,
}

/// Use what a project takes after, and keep what is learned for its next study.
fn project_original_try(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    use super::play::{By, PERSON_MINUTES, Player};
    let p: TryParams = parse_params(params)?;
    let minutes = p.minutes.unwrap_or(5);
    if !(1..=PERSON_MINUTES).contains(&minutes) {
        return Err(ToolError::invalid(format!("minutes must be 1 to {PERSON_MINUTES}")));
    }
    let engine = engine(ctx).ok_or_else(|| {
        ToolError::new(ErrorCode::FeatureMissing, "Trying out an original isn't available in this engine.")
            .with_remediation("Use the app or `product-craft-cli`.")
    })?;
    let ws = open(&p.project)?;
    not_building(ctx, &ws.root)?;
    let can = |o: &TargetRef| matches!(o, TargetRef::Website { .. }) || o.local().is_some_and(super::is_android_app);
    let chosen: Vec<_> = super::study::seen_in(&ws)
        .into_iter()
        .filter(|(o, _)| match p.original.as_deref().map(str::trim) {
            Some(name) => o.full_name() == name || o.label() == name || o.same_as(&TargetRef::parse(name)),
            None => can(o),
        })
        .collect();
    if chosen.is_empty() {
        return Err(ToolError::new(ErrorCode::NotFound, "This project takes after no such website or Android app.")
            .with_remediation("Add one with project_originals (`add`); called with only the project it lists them."));
    }
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    let logs = Some(crate::failure_log::dir_in(&ctx.session.config_dir()));
    let driver = super::tester::Driver::pick(&cfg, &crate::KeyStore::system(), &ws, logs);
    let by = match (p.by, &driver) {
        (TriedBy::Person, _) => By::Person(minutes),
        (TriedBy::Ai, Some(d)) => By::Ai(d),
        (TriedBy::Ai, None) => {
            return Err(ToolError::new(ErrorCode::FeatureMissing, "No AI here can try it out: only Claude Code can be held to looking and touching.")
                .with_remediation("In Settings → AI, add Claude Code (Detect finds it on this computer), or use it yourself: `by` person."));
        }
    };
    let (own, stop) = (engine.for_a_tool(ctx.session.for_a_run()), ctx.cancel.clone());
    let say = |s: &str| ctx.report(None, s);
    let player = Player { engine: &own, ws: &ws, stop: &stop, say: &say, device: p.device.as_deref() };
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for (original, dir) in &chosen {
        match player.play(original, dir, by) {
            Ok(played) => done.push(played),
            Err(e) if e.code == ErrorCode::Cancelled || chosen.len() == 1 => return Err(e),
            Err(e) => failed.push(format!("{}: {}", original.full_name(), e.for_people())),
        }
    }
    if done.is_empty() {
        return Err(ToolError::new(ErrorCode::ProgramFailed, format!("None of them could be tried out. {}", failed.join(" "))));
    }
    let next = "project_study brings the docs up to date with what was learned.";
    Ok(ToolOutput::Value(json!({"project": ws.root, "tried": done, "failed": failed, "next": next})))
}

fn project_feature_test(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    use super::tester::{Driver, Place, test_feature, tried};
    let p: FeatureTestParams = parse_params(params)?;
    if p.tried.is_some() && agent(ctx) {
        return Err(ToolError::new(ErrorCode::NoPermission, "Only the person can say how their own try went.")
            .with_remediation("Leave `tried` out to have an AI test it, or ask the person with core_person_ask."));
    }
    let ws = open(&p.project)?;
    let app = ws.app_dir();
    let release = if p.release { Some(releases::latest_or_why(&app)?) } else { None };
    let place = release.as_ref().map_or(Place::Development, Place::Release);
    let wanted = match &p.feature {
        Some(name) => vec![features::find(&app, name)?],
        None => features::list(&app)
            .into_iter()
            .filter(|f| match &release {
                Some(r) => f.status == FeatureStatus::Done && r.holds(f),
                None => f.status == FeatureStatus::Built,
            })
            .collect(),
    };
    if wanted.is_empty() {
        return Err(ToolError::new(ErrorCode::NotFound, "No feature waits for this test.")
            .with_remediation("List them with project_features_list, or name the `feature` to test again."));
    }
    // Nothing is said of one feature that a test of another found, or of a build that isn't there.
    if let Some(r) = &release
        && let Some(f) = wanted.iter().find(|f| !r.holds(f))
    {
        return Err(ToolError::new(ErrorCode::BadInput, format!("\"{}\" as it is now isn't in the release {}.", f.title, r.name))
            .with_remediation("Test it in development, then make a release with it (project_release_make)."));
    }
    let mut runs = Vec::new();
    if let Some(said) = &p.tried {
        let at_work =
            |f: &features::Feature| !f.status.agreed() || matches!(f.status, FeatureStatus::Building | FeatureStatus::Queued | FeatureStatus::Blocked);
        if let Some(f) = wanted.iter().find(|f| at_work(f)) {
            return Err(ToolError::new(ErrorCode::BadInput, format!("There's nothing of \"{}\" to try yet.", f.title))
                .with_remediation("Try it once its spec is approved and its build ended."));
        }
        if !said.passed && wanted.len() > 1 {
            return Err(ToolError::invalid("Say which feature doesn't work (`feature`)."));
        }
        for f in &wanted {
            runs.push(tried(&ws, f, place, said)?);
        }
    } else {
        let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
        let keys = crate::KeyStore::system();
        let driver = Driver::pick(&cfg, &keys, &ws, Some(crate::failure_log::dir_in(&ctx.session.config_dir())));
        for (i, f) in wanted.iter().enumerate() {
            ctx.cancel.check()?;
            ctx.report(Some(i as f32 / wanted.len() as f32), format!("Testing {}", f.title));
            runs.push(test_feature(&ws, f, place, driver.as_ref(), &ctx.cancel)?);
        }
    }
    Ok(ToolOutput::Value(json!({"project": ws.root, "release": release.map(|r| r.name), "runs": runs})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReleaseMakeParams {
    /// The project's folder.
    project: PathBuf,
    /// What its builder should know besides: the platforms wanted, where a signing key is.
    #[serde(default)]
    besides: Option<String>,
}

fn project_release_make(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ReleaseMakeParams = parse_params(params)?;
    let ws = open(&p.project)?;
    not_building(ctx, &ws.root)?;
    let backend = super::workers::worker(&crate::AiConfig::from_settings(&ctx.session.settings), "infra").map(|(b, _)| b.config.name);
    let (release, request) = super::release::begin(&ws, p.besides.as_deref())?;
    let started = rebuild_start(ctx, json!({"project": ws.root, "request": request, "backend": backend})).inspect_err(|_| releases::forget(&release))?;
    let ToolOutput::Value(mut out) = started else {
        return Err(ToolError::internal("rebuild_start returned no value"));
    };
    out["release"] = json!(release);
    out["builder"] = json!(backend);
    Ok(ToolOutput::Value(out))
}

fn project_feature_assign(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FeatureAssignParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    let name = p.builder.as_deref().map(str::trim).filter(|b| !b.is_empty());
    if let Some(n) = name {
        builder_backend(&cfg, Some(n))?;
    }
    let feature = features::set_builder(&features::find(&ws.app_dir(), &p.feature)?, name)?;
    let builds = super::workers::feature_builder(&cfg, &feature);
    Ok(ToolOutput::Value(json!({"project": ws.root, "feature": feature, "builds": builds})))
}

fn project_extras_list(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    Ok(ToolOutput::Value(json!(super::extras::list(&open(&p.project)?.app_dir()))))
}

fn project_readiness_check(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    let items = super::readiness::of(&ws, &cfg);
    let missing = items.iter().filter(|i| i.state == super::readiness::State::Missing).count();
    Ok(ToolOutput::Value(json!({"project": ws.root, "missing": missing, "items": items})))
}

fn rebuild_questions_list(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    let questions = questions::load(&open(&p.project)?);
    Ok(ToolOutput::Value(json!({"count": questions.len(), "questions": questions})))
}

/// Start a build: a new project, or a follow-up on an existing one, through the run queue.
fn rebuild_start(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: StartParams = parse_params(params)?;
    let engine = engine(ctx).ok_or_else(|| {
        ToolError::new(ErrorCode::FeatureMissing, "Building isn't available in this engine.").with_remediation("Use the app or `product-craft-cli rebuild`.")
    })?;
    let runs = runs(ctx);
    let cfg = crate::AiConfig::from_settings(&ctx.session.settings);
    // Refuse an unknown or switched-off name before opening or making a project or adding pictures:
    // a refused start must not leave anything behind.
    if let Some(name) = p.backend.as_deref() {
        builder_backend(&cfg, Some(name))?;
    }
    let mut assets_ignored = false;
    let (ws, message) = match &p.project {
        Some(dir) => {
            if p.build_with.is_some() {
                return Err(ToolError::invalid("build_with is for new projects; a project keeps the stack it was built with."));
            }
            if p.generate_assets {
                return Err(ToolError::invalid("generate_assets is for new projects.").with_remediation("Use project_assets_allow for an existing project."));
            }
            let ws = open(dir)?;
            ctx.session.remember_project(&ws.root)?;
            (ws, (!p.resume).then(|| p.request.clone()))
        }
        None if p.resume => return Err(ToolError::invalid("resume is for an existing project.").with_remediation("Pass its folder as `project`.")),
        None => {
            let attached = p.project_folder.as_deref().is_some_and(project::has_project);
            if attached {
                if p.existing.is_some() {
                    return Err(ToolError::invalid("This folder already holds a project; pass it as `project` to continue it."));
                }
                if p.build_with.is_some() {
                    return Err(ToolError::invalid("build_with is for new projects; a project keeps the stack it was built with."));
                }
                if p.generate_assets {
                    return Err(
                        ToolError::invalid("generate_assets is for new projects.").with_remediation("Use project_assets_allow for an existing project.")
                    );
                }
            }
            let new = CreateParams {
                originals: p.target.iter().cloned().collect(),
                request: p.request.clone(),
                projects_dir: p.projects_dir.clone(),
                project_folder: p.project_folder.clone(),
                existing: p.existing,
                build_with: p.build_with.clone(),
                generate_assets: p.generate_assets,
                backend: p.backend.clone(),
                ..Default::default()
            };
            let (ws, ignored) = make_project(ctx, &new, false)?;
            assets_ignored = ignored;
            (ws, project::attached_request(attached, &p.request))
        }
    };
    if !p.pictures.is_empty() {
        ws.add_references(&p.pictures)?;
    }
    // A headless start can't show the app's toast: say which AI builds when the saved one is gone.
    let builder_notice =
        p.project.as_ref().and_then(|_| super::builder_replacement(&cfg, &ws, p.backend.as_deref()).map(|r| super::replaced_builder_notice(&r.saved, &r.used)));
    let mut set = runs.0.lock().unwrap_or_else(PoisonError::into_inner);
    refresh(ctx, &mut set);
    if set.is_busy(&ws.root) {
        return Err(ToolError::new(ErrorCode::BadInput, "This project is already building.")
            .with_remediation("Add to it with rebuild_note, or stop it with rebuild_stop."));
    }
    let root = ws.root.clone();
    let opts = RunOptions {
        backend: p.backend,
        shown: message.clone(),
        message,
        continuing: p.resume,
        max_rounds: p.rounds.unwrap_or(2),
        beginner: false,
        clean_room: Some(ctx.session.clean_room()),
        ..RunOptions::default()
    };
    // A tool runs with the session locked, so the hub reads the saved file: use this session's
    // config file (the person's own in the app), not the machine's default one.
    let hub = AiHub::with_stores(engine, ctx.session.config_dir().join("config.toml"), crate::KeyStore::system());
    let mut out = match set.start(&hub, ws, opts)? {
        Started::Running => json!({"project": root.display().to_string(), "started": true}),
        Started::Queued { position } => {
            // It starts when a place comes free, whether or not another tool is called.
            drop(set);
            runs::keep_queue_moving(&runs.0, &hub.engine, ctx.session.config_dir().join("config.toml"), QUEUE_TICK);
            json!({"project": root.display().to_string(), "started": false, "queued": position})
        }
    };
    if let Some(notice) = builder_notice {
        out["builder_notice"] = json!(notice);
    }
    if assets_ignored {
        out["generate_assets"] = json!(false);
        out["generate_assets_note"] = json!(ASSETS_IGNORED);
    }
    Ok(ToolOutput::Value(out))
}

fn rebuild_status(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let runs = runs(ctx);
    let mut set = runs.0.lock().unwrap_or_else(PoisonError::into_inner);
    refresh(ctx, &mut set);
    let m = &ws.manifest;
    Ok(ToolOutput::Value(json!({
        "project": ws.root.display().to_string(),
        "running": set.is_running(&ws.root),
        "queued": set.position(&ws.root),
        "status": m.status,
        "status_label": m.status.label(),
        "note": m.note,
        "last_check": m.checks.last(),
        "waiting": Inbox::new(ws.inbox_dir()).pending().len(),
    })))
}

fn rebuild_activity_show(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ActivityParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let limit = p.limit.unwrap_or(200).min(2000);
    let (lines, total) = super::activity::read_log(&ws.root, p.offset.unwrap_or(0), limit)?;
    Ok(ToolOutput::Value(json!({
        "project": ws.root.display().to_string(),
        "log": ws.root.join(product_craft_engine::workspace::ACTIVITY_LOG).display().to_string(),
        "lines": lines,
        "total_lines_read": total,
    })))
}

fn rebuild_note(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: NoteParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let runs = runs(ctx);
    let mut set = runs.0.lock().unwrap_or_else(PoisonError::into_inner);
    refresh(ctx, &mut set);
    match set.get(&ws.root).filter(|r| r.is_running()) {
        Some(run) => {
            let id = run.add_note(p.text.clone(), p.text, Vec::new());
            Ok(ToolOutput::Value(json!({"id": id, "queued": run.queued()})))
        }
        None => Err(ToolError::new(ErrorCode::BadInput, "No build is running for this project in this session.")
            .with_remediation("Start a follow-up with rebuild_start (pass project and your message).")),
    }
}

fn rebuild_note_withdraw(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: WithdrawParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let runs = runs(ctx);
    let mut set = runs.0.lock().unwrap_or_else(PoisonError::into_inner);
    refresh(ctx, &mut set);
    match set.get(&ws.root).and_then(|r| r.unsend(p.id)) {
        Some(note) => Ok(ToolOutput::Value(json!({"withdrawn": note.text}))),
        None => Err(ToolError::new(ErrorCode::BadInput, format!("Note {} isn't waiting: the agent has read it, or it isn't from this session.", p.id))),
    }
}

fn rebuild_stop(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let runs = runs(ctx);
    let mut set = runs.0.lock().unwrap_or_else(PoisonError::into_inner);
    refresh(ctx, &mut set);
    match set.stop(&ws.root) {
        Stopped::Stopping => Ok(ToolOutput::Value(json!({"stopping": ws.root.display().to_string()}))),
        Stopped::Unqueued => Ok(ToolOutput::Value(json!({"unqueued": ws.root.display().to_string()}))),
        Stopped::Nothing => Err(ToolError::new(ErrorCode::BadInput, "No build is running for this project in this session.")),
    }
}

/// Ask the project's running build to check the current build (see [`super::self_check`]) and
/// wait for what it found.
fn rebuild_check(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: CheckParams = parse_params(params)?;
    if !(1..=60).contains(&p.wait_minutes) {
        return Err(ToolError::invalid("wait_minutes must be 1..=60"));
    }
    // The tool server is started with the project's inbox (<project>/inbox).
    let project = p
        .project
        .or_else(|| ctx.session.ext.get::<InboxDir>().and_then(|d| d.0.parent().map(Path::to_path_buf)))
        .ok_or_else(|| ToolError::invalid("No project given.").with_remediation("Pass project: the project's folder (it holds craft.json)."))?;
    let ws = open(&project)?;
    if self_check::building_here(&ws.root) {
        return Err(ToolError::new(ErrorCode::FeatureMissing, "This builder can't check its own work while it builds.")
            .with_remediation("Finish the turn: Product Craft checks the build after it."));
    }
    let asks = Inbox::new(self_check::asks_dir(&ws.root));
    let id = asks.post(product_craft_engine::inbox::RequestKind::Question, "Check the build", "", Vec::new(), false, None)?;
    ctx.report(None, "Checking the build against the original…");
    let cancel = ctx.cancel.clone();
    let answer = asks.wait(&id, Duration::from_secs(p.wait_minutes.saturating_mul(60)), &|| cancel.is_cancelled());
    // The run marks a request it has taken: without the mark, no run took it.
    let mark = self_check::taken_mark(&ws.root, &id);
    let taken = mark.as_ref().is_some_and(|m| m.is_file());
    if let Some(mark) = &mark {
        crate::fsio::present(std::fs::remove_file(mark), "Removing a check mark file");
    }
    match answer {
        Some(a) => Ok(ToolOutput::Value(json!({"project": ws.root.display().to_string(), "report": a.text.unwrap_or_default()}))),
        None if ctx.cancel.is_cancelled() => Err(ToolError::new(ErrorCode::Cancelled, "Stopped.")),
        None => Err(unanswered(taken, p.wait_minutes)),
    }
}

/// Why `rebuild_check` got no report: a run took the check and it is still going (a step may be
/// stuck), or no run took it at all.
fn unanswered(taken: bool, minutes: u64) -> ToolError {
    if taken {
        ToolError::new(ErrorCode::TimedOut, format!("The running build took the check, but it hadn't finished after {minutes} minutes."))
            .with_remediation("A step of the check may be stuck (the project's feed says which step it's on). Don't ask again: finish the turn, and the build is checked after it, with a time limit.")
    } else {
        ToolError::new(ErrorCode::NotFound, format!("No build is running for this project: nothing took the check in {minutes} minutes."))
            .with_remediation("Use this while Product Craft is building the project; otherwise build it and finish the turn, and it is checked after.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use product_craft_engine::{CallOptions, Caller, Consent, Engine};

    fn answered(cost_usd: Option<f64>, cost_is_estimate: bool) -> crate::rebuild::question::Answered {
        crate::rebuild::question::Answered {
            answer: "It is a notes app.".into(),
            from: crate::rebuild::question::AnsweredFrom::BuildersSession,
            backend: "Claude".into(),
            cost_usd,
            cost_is_estimate,
            builder_notice: None,
            builder_replacement: None,
        }
    }

    #[test]
    fn only_a_server_on_this_computer_is_asked_and_its_refusal_is_an_answer() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api/cart", server.local_addr().unwrap());
        let serving = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let (mut asked, mut some) = (Vec::new(), [0u8; 4096]);
            while !asked.ends_with(b"{\"count\":0}") {
                let n = s.read(&mut some).unwrap();
                asked.extend_from_slice(&some[..n]);
            }
            let body = r#"{"error":"count must be 1 or more"}"#;
            write!(s, "HTTP/1.1 422 Unprocessable\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
                .unwrap();
            String::from_utf8(asked).unwrap()
        });
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let call = |v: Value| e.call("project_api_call", v, CallOptions::new(Caller::Cli).with_consent(Consent::Granted));
        let out = call(json!({"method": "post", "url": url, "body": {"count": 0}, "headers": {"authorization": "Bearer abc-private"}})).unwrap().to_json();
        assert_eq!((&out["result"]["status"], &out["result"]["body"]["error"]), (&json!(422), &json!("count must be 1 or more")), "{out}");
        assert!(!out.to_string().contains("abc-private"), "{out}");
        assert!(serving.join().unwrap().starts_with("POST /api/cart "));
        for away in ["https://example.com/", "http://192.168.1.2/", "http://localhost@example.com/", "http://127.0.0.1.example.com/"] {
            assert_eq!(call(json!({"method": "GET", "url": away})).unwrap_err().code, ErrorCode::BadInput, "{away}");
        }
    }

    #[test]
    fn a_questions_cost_is_counted_in_the_projects_usage() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let response = serde_json::to_value(answered(None, false)).unwrap();
        assert!(response.get("builder_notice").is_none() && response.get("builder_replacement").is_none());
        record_question_usage(&ws, &answered(Some(0.02), true)).unwrap();
        let u = ws.usage().known().unwrap();
        assert!((u.cost_usd - 0.02).abs() < 1e-9 && u.api_billed_usd == 0.0 && u.priced, "an agent's estimate: {u:?}");
        record_question_usage(&ws, &answered(Some(0.03), false)).unwrap();
        let u = ws.usage().known().unwrap();
        assert!((u.cost_usd - 0.05).abs() < 1e-9 && (u.api_billed_usd - 0.03).abs() < 1e-9, "a key's charge: {u:?}");
        record_question_usage(&ws, &answered(None, true)).unwrap();
        record_question_usage(&ws, &answered(Some(0.0), true)).unwrap();
        assert!((ws.usage().known().unwrap().cost_usd - 0.05).abs() < 1e-9, "no cost is no change");
    }

    /// A run saving usage beside a question must not make the question drop its cost: the first
    /// try times out after the lock's two seconds, so the save tries again once it is free.
    #[test]
    fn a_question_cost_waits_out_a_busy_usage_lock() {
        use std::time::Duration;
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let held = product_craft_platform::fs::open_lock_file(&ws.root.join(product_craft_engine::workspace::USAGE_LOCK), true).unwrap();
        held.try_lock().unwrap();
        let releasing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2_100));
            drop(held);
        });
        record_question_usage(&ws, &answered(Some(0.02), false)).expect("the cost is saved once the lock is free");
        releasing.join().unwrap();
        let u = ws.usage().known().unwrap();
        assert!((u.cost_usd - 0.02).abs() < 1e-9, "{u:?}");
    }

    /// The answer stays kept when its cost can't be saved, and the result says the total is short
    /// instead of reporting a plain success.
    #[test]
    fn an_answer_is_kept_and_a_cost_that_cant_be_saved_is_said() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let broken = b"{ not a usage record";
        std::fs::write(ws.root.join(product_craft_engine::workspace::USAGE_FILE), broken).unwrap();
        let v = keep_answer(&ws, "why?", &answered(Some(0.02), false), 0, false);
        assert_eq!(v["not_kept"], Value::Null, "the answer is kept: {v}");
        assert!(v["usage_not_kept"].as_str().is_some_and(|why| why.contains("usage.json")), "{v}");
        assert_eq!(std::fs::read(ws.root.join(product_craft_engine::workspace::USAGE_FILE)).unwrap(), broken, "the unreadable record is left alone");
        assert_eq!(questions::load(&ws).len(), 1, "the answer is in the project");
    }

    #[test]
    fn a_question_through_the_engine_comes_back_instead_of_waiting_for_the_session() {
        // The tool runs while the call holds the session; reading it again would wait forever.
        let mut s = product_craft_engine::testing::session();
        s.settings.ai =
            toml::from_str("[[backends]]\nname = \"Agent\"\nkind = \"agent_cli\"\nmodel = \"claude-code\"\ncommand = \"product-craft-no-such-agent\"\n")
                .unwrap();
        let e = std::sync::Arc::new(Engine::shared(s, specs()));
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Snake", "A snake game", TargetRef::None).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let e2 = e.clone();
        std::thread::spawn(move || {
            let r = e2.call(QUESTION_TOOL, json!({"project": ws.root, "question": "where are the files?"}), CallOptions::new(Caller::Cli));
            let _ = tx.send(r.map(|o| o.to_json()));
        });
        let r = rx.recv_timeout(std::time::Duration::from_secs(60)).expect("the question came back");
        // No such agent here: an error that says so, not a hang.
        assert!(r.is_err(), "{r:?}");
    }

    #[test]
    fn rebuild_tools_are_registered_from_the_ai_layer_and_check_their_input() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let ok = || CallOptions::new(Caller::Cli).with_consent(Consent::Granted);
        for id in ["rebuild_start", "rebuild_status", "rebuild_note", "rebuild_note_withdraw", "rebuild_stop", "rebuild_check"] {
            assert!(e.registry().get(id).is_some(), "{id}");
        }
        // Starting runs a coding agent: refused without consent, before anything is created.
        let p = json!({"request": "A page", "target": "-", "projects_dir": d.path()});
        assert!(e.call("rebuild_start", p, CallOptions::new(Caller::Mcp)).is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0, "nothing created without consent");
        // A bad target or stack is refused before a project is made.
        assert!(e.call("rebuild_start", json!({"request": "x", "target": "not a path", "projects_dir": d.path()}), ok()).is_err());
        assert!(e.call("rebuild_start", json!({"request": "x", "build_with": "cobol", "projects_dir": d.path()}), ok()).is_err());
        // Status, notes and stop on a project with nothing running.
        let ws = Workspace::create(d.path(), "Snake", "A snake game", TargetRef::None).unwrap();
        // A project's activity reads through the tool, none yet being no lines, not an error.
        let shown = e.call("rebuild_activity_show", json!({"project": ws.root}), ok()).unwrap().to_json();
        assert_eq!(shown["result"]["lines"], json!([]), "{shown}");
        std::fs::write(ws.root.join(product_craft_engine::workspace::ACTIVITY_LOG), "one\ntwo\nthree\n").unwrap();
        let shown = e.call("rebuild_activity_show", json!({"project": ws.root, "limit": 1, "offset": 1}), ok()).unwrap().to_json();
        assert_eq!(shown["result"]["lines"], json!(["two"]), "{shown}");
        let st = e.call("rebuild_status", json!({"project": ws.root}), ok()).unwrap().to_json();
        assert_eq!(st["result"]["running"], false);
        assert_eq!(st["result"]["queued"], Value::Null);
        assert!(e.call("rebuild_note", json!({"project": ws.root, "text": "blue"}), ok()).is_err());
        assert!(e.call("rebuild_note_withdraw", json!({"project": ws.root, "id": 1}), ok()).is_err());
        assert!(e.call("rebuild_stop", json!({"project": ws.root}), ok()).is_err());
    }

    /// An existing project is attached, not treated as new: its saved settings stay,
    /// new-project-only options are refused, and the request becomes a follow-up.
    #[test]
    fn starting_at_a_folder_that_already_holds_a_project_attaches() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let ok = || CallOptions::new(Caller::Cli).with_consent(Consent::Granted);
        let mut ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        ws.set_person(|m| {
            m.builder = Some("Claude".into());
            m.asset_budget_usd = 42.0;
            m.generate_assets = true;
        })
        .unwrap();
        for (p, said) in [
            (json!({"project_folder": ws.root, "request": "change it", "build_with": "unity"}), "build_with is for new projects"),
            (json!({"project_folder": ws.root, "request": "change it", "generate_assets": true}), "generate_assets is for new projects"),
            (json!({"project_folder": ws.root, "request": "change it", "existing": "edit"}), "already holds a project"),
        ] {
            let err = e.call("rebuild_start", p, ok()).unwrap_err();
            assert!(err.message.contains(said), "{err:?}");
        }
        let saved = Workspace::open(&ws.root).unwrap().manifest;
        assert_eq!(saved.builder.as_deref(), Some("Claude"));
        assert_eq!(saved.asset_budget_usd, 42.0);
        assert!(saved.generate_assets);
    }

    /// The success path: an attached folder keeps its manifest settings, and its typed request
    /// lands in the run's feed as the follow-up.
    #[test]
    fn starting_at_an_existing_project_sends_its_request_as_a_follow_up() {
        let d = tempfile::tempdir().unwrap();
        let mut s = product_craft_engine::testing::session();
        let mut ai = crate::AiConfig::default();
        ai.upsert(crate::BackendEntry {
            config: crate::BackendConfig {
                name: "Local".into(),
                kind: crate::BackendKind::OpenaiCompatible,
                model: "qwen3:8b".into(),
                // Nothing listens there: the run only has to start and write its feed.
                base_url: Some("http://127.0.0.1:0/v1".into()),
                ssh_host: None,
                enabled: true,
            },
            options: Default::default(),
        });
        s.settings.ai = ai.to_table().unwrap();
        s.settings.save_to(&s.config_dir().join("config.toml")).unwrap();
        let e = Engine::shared(s, specs());
        let mut ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        ws.set_person(|m| {
            m.builder = Some("Claude".into());
            m.asset_budget_usd = 42.0;
            m.generate_assets = true;
        })
        .unwrap();
        ws.manifest.stack = "Godot".into();
        ws.save().unwrap();
        let ok = || CallOptions::new(Caller::Mcp).with_consent(Consent::Granted);
        let out =
            e.call("rebuild_start", json!({"project_folder": ws.root, "request": "add a jump", "rounds": 0, "backend": "Local"}), ok()).unwrap().to_json();
        assert_eq!(out["result"]["started"].as_bool(), Some(true), "{out}");
        let saved = Workspace::open(&ws.root).unwrap().manifest;
        assert_eq!(saved.builder.as_deref(), Some("Claude"), "the saved builder is kept");
        assert_eq!(saved.asset_budget_usd, 42.0, "the saved budget is kept");
        assert!(saved.generate_assets, "the saved asset setting is kept");
        assert_eq!(saved.stack, "Godot", "the saved stack is kept");
        let feed = product_craft_engine::feed::load(&ws);
        assert!(
            feed.iter().any(|i| matches!(i, product_craft_engine::feed::FeedItem::User(u) if u.text() == "add a jump")),
            "the request is the run's follow-up: {feed:?}"
        );
        let _ = e.call("rebuild_stop", json!({"project": ws.root}), ok());
    }

    /// Generated assets are paid from the person's keys: an MCP client or a coding agent starts a
    /// new project with them off (and is told), and can't turn them on for an existing one; the
    /// person still can.
    #[test]
    fn only_the_person_starts_a_project_with_generated_assets() {
        let d = tempfile::tempdir().unwrap();
        let mut s = product_craft_engine::testing::session();
        let mut ai = crate::AiConfig::default();
        ai.upsert(crate::BackendEntry {
            config: crate::BackendConfig {
                name: "Local".into(),
                kind: crate::BackendKind::OpenaiCompatible,
                model: "qwen3:8b".into(),
                // Nothing listens there: the run only has to start.
                base_url: Some("http://127.0.0.1:0/v1".into()),
                ssh_host: None,
                enabled: true,
            },
            options: Default::default(),
        });
        s.settings.ai = ai.to_table().unwrap();
        s.settings.save_to(&s.config_dir().join("config.toml")).unwrap();
        let e = Engine::shared(s, specs());
        let start = |caller, n: usize| {
            let dir = d.path().join(n.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            let p = json!({"request": "A snake game", "target": "-", "projects_dir": dir, "generate_assets": true, "rounds": 0, "backend": "Local"});
            let out = e.call("rebuild_start", p, CallOptions::new(caller).with_consent(Consent::Granted)).unwrap().to_json();
            let root = PathBuf::from(out["result"]["project"].as_str().unwrap());
            let _ = e.call("rebuild_stop", json!({"project": root}), CallOptions::new(Caller::Cli));
            (out, Workspace::open(&root).unwrap().manifest.generate_assets, root)
        };
        for (n, caller) in [Caller::Mcp, Caller::Agent].into_iter().enumerate() {
            let (out, saved, root) = start(caller, n);
            assert!(!saved, "{caller:?} can't turn generated assets on");
            assert!(out["result"]["generate_assets_note"].as_str().is_some_and(|n| n.contains("ignored")), "{out}");
            let again = json!({"project": root, "request": "add enemies", "generate_assets": true});
            assert!(e.call("rebuild_start", again, CallOptions::new(caller).with_consent(Consent::Granted)).is_err(), "nor on a follow-up");
            assert!(!Workspace::open(&root).unwrap().manifest.generate_assets);
        }
        let (out, saved, _) = start(Caller::Cli, 2);
        assert!(saved, "the person's choice is kept: {out}");
        assert!(out["result"].get("generate_assets_note").is_none());
    }

    #[test]
    fn a_disabled_or_unknown_backend_is_refused_before_the_tool_makes_a_project() {
        let d = tempfile::tempdir().unwrap();
        let mut s = product_craft_engine::testing::session();
        s.settings.ai = toml::from_str("[[backends]]\nname = \"Off\"\nkind = \"anthropic\"\nmodel = \"claude-test\"\nenabled = false\n").unwrap();
        let e = Engine::shared(s, specs());
        let ok = || CallOptions::new(Caller::Cli).with_consent(Consent::Granted);
        for (backend, expected) in [("Off", "turned off"), ("No Such AI", "No AI backend named")] {
            let p = json!({"request": "A page", "target": "-", "projects_dir": d.path(), "backend": backend});
            let err = e.call("rebuild_start", p, ok()).unwrap_err();
            assert!(err.message.contains(expected), "{backend}: {err:?}");
            assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0, "{backend}: a refused start must not make a project");
        }
    }

    /// The person's own try is a test's result, of the build and of a release, and isn't an AI's to give.
    #[test]
    fn the_person_says_how_their_own_try_went_and_an_agent_cannot() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        let app = ws.app_dir();
        let test = |caller: Caller, p: Value| {
            let mut all = json!({"project": ws.root});
            all.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
            e.call("project_feature_test", all, CallOptions::new(caller).with_consent(Consent::Granted)).map(|o| o.to_json()["result"]["runs"].clone())
        };
        let cart = features::add(&app, "Cart", None).unwrap();
        let status = || features::find(&app, "cart").unwrap().status;
        assert!(test(Caller::Cli, json!({"feature": "cart", "tried": {"passed": true}})).is_err(), "its spec isn't approved");
        features::set_status(&cart, FeatureStatus::Built, false).unwrap();
        let refused = test(Caller::Mcp, json!({"tried": {"passed": true}})).unwrap_err();
        assert_eq!((refused.code, status()), (ErrorCode::NoPermission, FeatureStatus::Built));
        test(Caller::Cli, json!({"tried": {"passed": true}})).unwrap();
        assert_eq!(status(), FeatureStatus::Done);

        let phone = |passed: bool| json!({"release": true, "feature": "cart", "tried": {"passed": passed, "on": "a phone", "notes": "The total is 0."}});
        assert!(test(Caller::Cli, phone(true)).is_err(), "there's no release yet");
        std::fs::write(releases::begin(&ws).unwrap().dir.join("shop.apk"), "the shop").unwrap();
        releases::finish(&ws, &CancelToken::default()).unwrap();
        let runs = test(Caller::Mcp, json!({"release": true})).unwrap();
        assert_eq!((runs[0]["verdict"].as_str(), status()), (Some("unmeasured"), FeatureStatus::Done), "no AI can try it here: {runs}");
        test(Caller::Cli, phone(true)).unwrap();
        assert_eq!(status(), FeatureStatus::Released);
        let runs = test(Caller::Cli, phone(false)).unwrap();
        let report = std::fs::read_to_string(app.join(runs[0]["dir"].as_str().unwrap()).join("report.md")).unwrap();
        assert!(report.contains("a phone") && report.contains("The total is 0."), "{report}");
        assert_eq!(status(), FeatureStatus::Failing);
        assert!(test(Caller::Cli, phone(true)).is_err(), "that release holds a bug: it's another build that is tried next");
    }

    /// An agent makes a project of several originals, but can't spend the person's money with it,
    /// and a folder that already holds one isn't made anew. An AI that can't build makes nothing.
    #[test]
    fn a_project_is_made_from_several_originals_without_building_it() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let call = |p: Value| e.call("project_create", p, CallOptions::new(Caller::Mcp));
        let folder = d.path().join("shop");
        let p = |extra: Value| {
            let mut p = json!({"project_folder": folder, "originals": ["https://tea.test", "https://cake.test"], "likeness": "own_art"});
            p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            p
        };
        assert!(call(p(json!({"backend": "No Such AI"}))).is_err() && !folder.join(product_craft_engine::workspace::MANIFEST).exists());
        let out = call(p(json!({"generate_assets": true}))).unwrap().to_json();
        let ws = Workspace::open(&folder).unwrap();
        assert!(ws.manifest.own_art() && ws.manifest.originals().count() == 2 && !ws.manifest.generate_assets, "{:?}", ws.manifest);
        assert_eq!(out["result"]["originals"].as_array().map(Vec::len), Some(2), "{out}");
        assert!(out["result"]["generate_assets_note"].as_str().is_some_and(|n| n.contains("ignored")), "{out}");
        assert!(call(p(json!({"request": "Another"}))).unwrap_err().message.contains("already holds a project"));
        assert_eq!(Workspace::open(&folder).unwrap().manifest.request, ws.manifest.request);
    }

    /// An agent adds to what the person's project takes after, and may keep it further from that,
    /// never nearer: Clean room holds for what is on the list. The person changes all of it.
    #[test]
    fn an_agent_only_adds_to_what_a_project_takes_after() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let call = |by: Caller, extra: Value| {
            let mut p = json!({"project": ws.root});
            p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            e.call("project_originals", p, CallOptions::new(by)).map(|o| o.to_json()["result"].clone())
        };
        let added = call(Caller::Mcp, json!({"add": ["https://tea.test"], "likeness": "own_art"})).unwrap();
        assert_eq!((&added["originals"], &added["likeness"], &added["recreates"]), (&json!(["https://tea.test"]), &json!("own_art"), &Value::Null));
        assert!(added["next"].as_str().is_some_and(|n| n.contains("project_study")), "{added}");
        for loosen in [json!({"remove": ["https://tea.test"]}), json!({"likeness": "same"})] {
            assert_eq!(call(Caller::Mcp, loosen).unwrap_err().code, ErrorCode::NoPermission);
        }
        assert_eq!(call(Caller::Cli, json!({"likeness": "same"})).unwrap()["likeness"], "same");
        assert!(call(Caller::Cli, json!({"remove": ["https://jam.test"]})).unwrap_err().remediation.is_some_and(|r| r.contains("tea.test")));
        call(Caller::Cli, json!({"remove": ["https://tea.test/"]})).unwrap();
        assert_eq!(call(Caller::Mcp, json!({})).unwrap()["originals"], json!([]));
    }

    /// A project's builder is chosen by name, a name it can't use is refused before anything is
    /// saved, and `default` gives it back to the app's own choice.
    #[test]
    fn a_project_keeps_the_builder_it_is_given() {
        let d = tempfile::tempdir().unwrap();
        let mut s = product_craft_engine::testing::session();
        s.settings.ai = toml::from_str(
            "[[backends]]\nname = \"Claude\"\nkind = \"anthropic\"\nmodel = \"claude-test\"\n\
             [[backends]]\nname = \"Off\"\nkind = \"anthropic\"\nmodel = \"claude-test\"\nenabled = false\n",
        )
        .unwrap();
        let e = Engine::shared(s, specs());
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let call = |p: Value| e.call("project_builder_set", p, CallOptions::new(Caller::Cli)).map(|o| o.to_json()["result"].clone());

        // Nothing chosen yet: the app's own choice builds.
        let read = call(json!({"project": ws.root})).unwrap();
        assert_eq!((read["builder"].as_str(), read["builds"].as_str()), (None, Some("Claude")));

        // A name that can't build is refused, and the project keeps what it had.
        for (name, expected) in [("Off", "turned off"), ("No Such AI", "No AI backend named")] {
            let err = call(json!({"project": ws.root, "builder": name})).unwrap_err();
            assert!(err.message.contains(expected), "{name}: {err:?}");
            assert_eq!(Workspace::open(&ws.root).unwrap().manifest.builder, None, "{name}: nothing saved");
        }

        // A builder it can use is kept in the project.
        let set = call(json!({"project": ws.root, "builder": "Claude"})).unwrap();
        assert_eq!((set["builder"].as_str(), set["builds"].as_str()), (Some("Claude"), Some("Claude")));
        assert_eq!(Workspace::open(&ws.root).unwrap().manifest.builder.as_deref(), Some("Claude"));

        // `default` gives it back to the app's choice.
        let back = call(json!({"project": ws.root, "builder": "default"})).unwrap();
        assert_eq!((back["builder"].as_str(), back["builds"].as_str()), (None, Some("Claude")));
        assert_eq!(Workspace::open(&ws.root).unwrap().manifest.builder, None);
    }

    #[test]
    fn a_wrong_stack_can_be_corrected_and_an_unknown_one_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let call = |p: Value| e.call("project_stack_set", p, CallOptions::new(Caller::Cli)).map(|o| o.to_json()["result"].clone());
        assert!(call(json!({"project": ws.root, "stack": "No such stack"})).unwrap_err().message.contains("Unknown stack"));
        let before = Workspace::open(&ws.root).unwrap().manifest.stack;
        assert_eq!(call(json!({"project": ws.root})).unwrap()["stack"].as_str(), Some(before.as_str()), "nothing saved");
        assert_eq!(call(json!({"project": ws.root, "stack": stacks::BUILDERS_CHOICE})).unwrap()["stack"], stacks::BUILDERS_CHOICE);
        assert_eq!(Workspace::open(&ws.root).unwrap().manifest.stack, stacks::BUILDERS_CHOICE);
    }

    /// Clean room is the default mode, and this tool reads and writes only the project's own
    /// choice, so it runs there: the chosen builder is part of the project, not the target.
    #[test]
    fn a_builder_is_chosen_in_clean_room() {
        let d = tempfile::tempdir().unwrap();
        let mut s = product_craft_engine::testing::session();
        s.settings.deep_mode = false;
        assert!(s.clean_room());
        s.settings.ai = toml::from_str("[[backends]]\nname = \"Claude\"\nkind = \"anthropic\"\nmodel = \"claude-test\"\n").unwrap();
        let e = Engine::shared(s, specs());
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let set = e
            .call("project_builder_set", json!({"project": ws.root, "builder": "Claude"}), CallOptions::new(Caller::Cli))
            .map(|o| o.to_json()["result"].clone())
            .unwrap();
        assert_eq!(set["builder"], "Claude");
        assert_eq!(Workspace::open(&ws.root).unwrap().manifest.builder.as_deref(), Some("Claude"));
    }

    /// With nothing able to build, the tool still reads the choice and still accepts `default`:
    /// the answer says no AI builds instead of failing after the project changed.
    #[test]
    fn a_project_with_no_builder_says_nothing_builds_and_still_resets() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let mut ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        ws.set_person(|m| m.builder = Some("Gone".into())).unwrap();
        let call = |p: Value| e.call("project_builder_set", p, CallOptions::new(Caller::Cli)).map(|o| o.to_json()["result"].clone());
        let read = call(json!({"project": ws.root})).unwrap();
        assert_eq!((read["builder"].as_str(), read["builds"].is_null()), (Some("Gone"), true), "{read}");
        let reset = call(json!({"project": ws.root, "builder": "default"})).unwrap();
        assert_eq!((reset["builder"].is_null(), reset["builds"].is_null()), (true, true), "{reset}");
        assert_eq!(Workspace::open(&ws.root).unwrap().manifest.builder, None);
    }

    /// #1102: a tool holds the session while it runs, so starting a build on an API backend must not
    /// ask for it again; over MCP the call waited on itself until the deadlock was broken.
    #[test]
    fn rebuild_start_on_an_api_backend_does_not_wait_on_its_own_session() {
        let d = tempfile::tempdir().unwrap();
        let mut s = product_craft_engine::testing::session();
        let mut ai = crate::AiConfig::default();
        ai.upsert(crate::BackendEntry {
            config: crate::BackendConfig {
                name: "Local".into(),
                kind: crate::BackendKind::OpenaiCompatible,
                model: "qwen3:8b".into(),
                // Nothing listens there: the run only has to start, not to get an answer.
                base_url: Some("http://127.0.0.1:9/v1".into()),
                ssh_host: None,
                enabled: true,
            },
            options: Default::default(),
        });
        s.settings.ai = ai.to_table().unwrap();
        s.settings.save_to(&s.config_dir().join("config.toml")).unwrap();
        let e = Engine::shared(s, specs());
        let ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        let ok = || CallOptions::new(Caller::Mcp).with_consent(Consent::Granted);
        let (tx, rx) = std::sync::mpsc::channel();
        let (call, root) = (e.clone(), ws.root.clone());
        std::thread::spawn(move || {
            let _ = tx.send(call.call("rebuild_start", json!({"project": root, "request": "make it blue", "rounds": 0, "backend": "Local"}), ok()));
        });
        let started = rx.recv_timeout(std::time::Duration::from_secs(60)).expect("rebuild_start returned instead of waiting on its own session");
        assert!(started.is_ok(), "{:?}", started.err());
        let _ = e.call("rebuild_stop", json!({"project": ws.root}), ok());
    }

    /// A saved builder that is off is named in the start result, so MCP callers see the
    /// replacement too.
    #[cfg(unix)]
    #[test]
    fn rebuild_start_names_a_replaced_saved_builder() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("claude");
        std::fs::write(
            &script,
            "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Made it blue.\"}]}}'\nprintf '%s\\n' '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut s = product_craft_engine::testing::session();
        let mut ai = crate::AiConfig::default();
        ai.upsert(crate::BackendEntry {
            config: crate::BackendConfig {
                name: "Off".into(),
                kind: crate::BackendKind::Anthropic,
                model: "claude-test".into(),
                base_url: None,
                ssh_host: None,
                enabled: false,
            },
            options: Default::default(),
        });
        ai.upsert(crate::BackendEntry {
            config: crate::BackendConfig {
                name: "Claude".into(),
                kind: crate::BackendKind::AgentCli,
                model: "claude-code".into(),
                base_url: None,
                ssh_host: None,
                enabled: true,
            },
            options: crate::BackendOptions { command: Some(script.display().to_string()), ..Default::default() },
        });
        s.settings.ai = ai.to_table().unwrap();
        // The tool runs with the session locked; save the same settings where its hub reads them.
        s.settings.save_to(&s.config_dir().join("config.toml")).unwrap();
        let e = Engine::shared(s, specs());
        let mut ws = Workspace::create(d.path(), "Notes", "A notes app", TargetRef::None).unwrap();
        ws.set_person(|m| m.builder = Some("Off".into())).unwrap();
        let ok = || CallOptions::new(Caller::Cli).with_consent(Consent::Granted);
        let out = e.call("rebuild_start", json!({"project": ws.root, "request": "make it blue", "rounds": 0}), ok()).unwrap().to_json();
        let notice = out["result"]["builder_notice"].as_str().unwrap_or_default();
        assert!(notice.contains("Off") && notice.contains("Claude"), "{out}");
        let _ = e.call("rebuild_stop", json!({"project": ws.root}), ok());
    }

    #[test]
    fn the_builder_asks_the_running_build_for_a_check_and_gets_its_report() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::shared(product_craft_engine::testing::session(), specs());
        let ok = || CallOptions::new(Caller::Mcp);
        let ws = Workspace::create(d.path(), "Snake", "A snake game", TargetRef::None).unwrap();
        assert!(e.call("rebuild_check", json!({"project": ws.root, "wait_minutes": 0}), ok()).is_err(), "wait is checked");
        assert!(e.call("rebuild_check", json!({"project": d.path().join("nope")}), ok()).is_err(), "not a project");
        assert!(e.call("rebuild_check", json!({"wait_minutes": 1}), ok()).is_err(), "no project and no inbox to infer it from");
        // A stand-in for the run: answer the first check request with a report.
        let asks = Inbox::new(self_check::asks_dir(&ws.root));
        let answerer = std::thread::spawn(move || {
            for _ in 0..200 {
                if let Some(r) = asks.pending().first() {
                    asks.answer(&r.id, &Answer { text: Some("build: passed — Build succeeded.".into()), ..Default::default() }).unwrap();
                    return true;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            false
        });
        // The project comes from the tool server's inbox (<project>/inbox) when not given.
        e.session().ext.insert(Arc::new(InboxDir(ws.inbox_dir())));
        let v = e.call("rebuild_check", json!({"wait_minutes": 1}), ok()).unwrap().to_json();
        assert!(answerer.join().unwrap(), "the request reached checks/asks/");
        assert_eq!(v["result"]["report"], "build: passed — Build succeeded.");
        // A build running in this process can't answer a check asked from inside it.
        let _here = self_check::BuildingHere::new(&ws.root);
        let err = e.call("rebuild_check", json!({"project": ws.root}), ok()).err().unwrap();
        assert_eq!(err.code, ErrorCode::FeatureMissing);
    }

    /// A check the run took but didn't finish isn't reported as "no build is running", and the
    /// builder waits longer than the run's own limit on a check, so the run reports a stuck one.
    #[test]
    fn a_check_still_going_is_told_apart_from_no_build() {
        assert!(Duration::from_secs(d_wait_minutes() * 60) > self_check::SELF_CHECK_LIMIT);
        let root = Path::new("project");
        assert!(self_check::taken_mark(root, "1762700000000-42-1").is_some_and(|m| m.starts_with(self_check::asks_dir(root))));
        for bad in ["", "../../x", "..\\x", "c:x", "a/b"] {
            assert!(self_check::taken_mark(root, bad).is_none(), "{bad:?} would put the mark outside checks/asks/");
        }
        let going = unanswered(true, 35);
        assert_eq!(going.code, ErrorCode::TimedOut);
        assert!(going.message.contains("took the check") && !going.message.contains("No build is running"), "{}", going.message);
        let none = unanswered(false, 35);
        assert_eq!(none.code, ErrorCode::NotFound);
        assert!(none.message.contains("No build is running") && none.message.contains("35 minutes"), "{}", none.message);
    }
}
