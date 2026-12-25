//! Headless parity (R1.6): everything a person can do in the app, the CLI and MCP can do too.
//!
//! **The rule:** a new action in the app (a `CraftApp` method that does something, a button,
//! a setting) gets a row in [`ACTIONS`] naming its headless counterpart: a tool id (MCP and
//! `product-craft-cli <tool-id-in-kebab-case>`) or a built-in CLI command (`rebuild …`). An
//! action with no counterpart yet is `Pending`, naming the tool it waits for and the roadmap item;
//! a pure view action (theme, panels, the palette) is `UiOnly` with the reason.
//!
//! The tests check that:
//! - every tool named here is registered and reachable by its CLI spelling;
//! - every CLI command and flag named here exists in `apps/product-craft-cli/src`;
//! - a pending tool that now exists fails the test, so its row is moved to `Tool`;
//! - every `&mut self` method on `CraftApp` is either a row here or in [`PLUMBING`], so a new
//!   method can't slip in without a decision.
//!
//! **RFC-0052.** This table is Product Craft's parity report for
//! [RFC-0052](https://github.com/storytold/craft-contrib/blob/main/rfcs/0052-headless-reach.md)'s
//! `headless:` column, which it already carries in another shape. The mapping ([`rfc0052`]):
//! `Tool` is `yes` (a registered tool, so the CLI and the MCP server both reach it), and so is a
//! `Cli` row run through `tool <id>` (the CLI's door to the same registry). Any other `Cli` row
//! is `partial` with `reach: engine-gap`: the CLI reaches it, but the MCP server lists only
//! registered tools, so it waits for a tool. `Pending` is `no` with `reach: engine-gap` (a tool
//! could do it; it isn't one yet), `UiOnly` is `no` with `reach: window` (a view action, nothing
//! lost without the app). No row is `unknown`: every action must have a row. [`summary`] prints
//! the counts.

use product_craft_engine::Registry;
use std::path::{Path, PathBuf};

/// How a person does the same thing without the app.
enum Headless {
    /// Tool ids (MCP, and the CLI as `product-craft-cli <id-in-kebab-case>`).
    Tool(&'static [&'static str]),
    /// A built-in CLI command; `<…>` are arguments, `--flags` must exist.
    Cli(&'static str),
    /// No counterpart yet. `tool` is the id it waits for (if one is planned).
    Pending { tool: Option<&'static str>, why: &'static str },
    /// A view action with no product logic behind it.
    UiOnly(&'static str),
}
use Headless::*;

struct Action {
    /// A `CraftApp` method name, or (with spaces) where the control lives in the app.
    ui: &'static str,
    /// What the person gets, in a few words.
    does: &'static str,
    headless: Headless,
}

const fn a(ui: &'static str, does: &'static str, headless: Headless) -> Action {
    Action { ui, does, headless }
}

#[rustfmt::skip]
const ACTIONS: &[Action] = &[
    // ---- Projects: making something --------------------------------------------------------
    a("start_make",          "start a new project from the create screen",     Tool(&["project_create", "project_study"])),
    a("New project › Choose a folder", "work on a project the person already has, in place", Tool(&["project_create"])),
    a("set_backend_enabled", "turn an AI on or off",                           Cli("ai on <name> / ai off <name>")),
    a("remove_backend",      "remove an AI and its key",                       Cli("ai remove <name>")),
    a("set_agent_program",   "run an agent app from a program it isn't found as", Cli("ai program <name> <path>")),
    a("set_agent_folder",    "keep Claude Code's sign-in in another folder (another account)", Cli("ai folder <name> <path>")),
    a("refresh_projects",    "list the projects",                              Tool(&["project_list"])),
    a("remember_project",    "keep a project in a picked folder in the list",  Tool(&["rebuild_start"])),
    a("add_project_folder",  "list projects from another folder too",          Tool(&["settings_set"])),
    a("remove_project_folder", "stop listing a folder's projects",             Tool(&["settings_set"])),
    a("open_workspace",      "show one project, its feed and checks",          Tool(&["project_show"])),
    a("fold_plan",           "fold the builder's plan card away (between builds)", Tool(&["project_plan_fold"])),
    a("rename_project",      "give a project a new name",                      Tool(&["project_rename"])),
    a("duplicate_project",   "copy a project to try something else",           Tool(&["project_duplicate"])),
    a("delete_project",      "delete a project, keeping the person's files",   Tool(&["project_delete"])),
    a("follow_up",           "ask a finished project for a change",            Cli("rebuild <target> <request> --continue-in")),
    a("send_message",        "send the project's prompt box (a follow-up)",    Cli("rebuild <target> <request> --continue-in")),
    a("answer_request",      "answer a question or approval card",             Tool(&["project_inbox_answer"])),
    a("pause",               "stop the running build",                         Tool(&["rebuild_stop"])),
    a("unsend",              "take back a note the builder hasn't read yet",   Tool(&["rebuild_note_withdraw"])),
    a("continue_build",      "carry on a build that stopped part-way",         Cli("rebuild <target> <request> --continue-in --resume")),
    a("open_preview",        "open the built website in the browser",          Tool(&["project_preview"])),
    a("play",                "play the built game or start the built app",     Tool(&["project_play"])),
    a("ask_about_build",     "a question about the build, answered without building", Tool(&["rebuild_question_ask"])),
    a("set_questions",       "ask me, or let the builder decide its questions", Tool(&["project_questions_set"])),
    a("set_approval",        "what one kind of builder action gets: allow, ask or refuse", Tool(&["project_approvals_set"])),
    a("ask_pin",             "pin a build, frozen or light (its size first)",  Tool(&["project_pin_create"])),
    a("refresh_pins",        "the sidebar's pinned builds, and which run",     Tool(&["project_pins_list"])),
    a("open_pin",            "open a pinned build (or another copy)",          Tool(&["project_pin_open"])),
    a("stop_pin",            "close what a pin opened",                        Tool(&["project_pin_stop"])),
    a("add_pictures",        "pictures of the original for the builder",       Tool(&["rebuild_start"])),
    a("attach",              "attach pictures to the next message",            Pending { tool: None, why: "rebuild_note and rebuild_start take text; attachments with a message come next" }),
    a("paste_pictures",      "attach pictures from the clipboard (Ctrl+V)",    UiOnly("the clipboard belongs to the app; headless callers name picture files")),
    a("reset_usage",         "set an unreadable usage record aside and count a project's builds again", Tool(&["project_usage_reset"])),
    a("raise_asset_budget",  "give a project another default budget for generated assets", Tool(&["project_assets_budget"])),
    a("set_build_budget",    "set or remove a project's build spending limit",     Tool(&["project_build_budget"])),
    a("set_command_limit",   "set a project's own command time limit, or use the one in Settings", Tool(&["project_command_limit"])),
    a("set_generate_assets", "let a game's builder generate pictures and 3D models, or not", Tool(&["project_assets_allow"])),
    a("run_part",            "start one folder of a person's repository (web, server)", Tool(&["project_play"])),
    a("open_doc_outside",    "open a project doc in the computer's Markdown app", Tool(&["project_open_folder"])),
    a("open_doc",            "read one of a project's docs in a window",    Tool(&["project_features_list"])),
    a("approve_feature",     "approve a feature's spec",                     Tool(&["project_feature_approve"])),
    a("approve_all_features", "approve every waiting spec",                  Tool(&["project_features_approve_all"])),
    a("set_feature_priority", "set how soon a feature is built",             Tool(&["project_feature_priority"])),
    a("build_all",           "build every approved feature, one at a time",  Tool(&["project_features_build_all"])),
    a("stop_build_all",      "empty the build queue",                        Tool(&["project_features_build_all"])),
    a("assign_feature",      "choose the AI that builds one feature",          Tool(&["project_feature_assign"])),
    a("test_feature",        "test one feature, with a report and evidence",   Tool(&["project_feature_test"])),
    a("say_tried",           "say how your own try of a feature or a release went", Tool(&["project_feature_test"])),
    a("make_release",        "make what people are given, from the features that passed", Tool(&["project_release_make"])),
    a("test_release",        "test what a release holds, as people get it",    Tool(&["project_feature_test"])),
    a("open_release",        "open the newest release: its site or its program", Tool(&["project_preview", "project_play"])),
    a("open_release_folder", "show the newest release's files",                Tool(&["project_open_folder"])),
    a("review_feature",      "have another AI read what a feature's build changed", Tool(&["project_feature_review"])),
    a("accept_review",       "say that a feature's change was read, or overrule its review", Tool(&["project_feature_review"])),
    a("open_architecture",   "read how the project is put together, and what the code does against it", Tool(&["project_architecture_show"])),
    a("write_architecture",  "have the architecture alone written again",      Tool(&["project_study"])),
    a("approve_architecture", "approve the architecture that was read",        Tool(&["project_architecture_approve"])),
    a("restore_architecture", "put the approved architecture back",            Tool(&["project_architecture_restore"])),
    a("answer_architecture", "accept or refuse a change a build asked for",    Tool(&["project_architecture_answer"])),
    a("export_design",       "export a feature's screens as its pictures",     Tool(&["project_design_export"])),
    a("draw_screens",        "have an AI draw the screens before they're built", Tool(&["project_design_draw"])),
    a("build_feature",       "build one approved feature by the AI that suits it", Tool(&["project_feature_build"])),
    a("add_feature",         "add a feature by its title, then study it",     Tool(&["project_feature_add", "project_study"])),
    a("study_project",       "write and review a project's own docs from its code", Tool(&["project_study"])),
    a("Project › Skills and MCP servers", "see what a project's AI can use, and ask for one with /name", Tool(&["project_extras_list", "rebuild_start"])),
    a("Project › Before it's built", "see what a project still needs before a build is worth starting", Tool(&["project_readiness_check"])),
    a("try_original",        "have an AI use what the project takes after, to learn how it works", Tool(&["project_original_try"])),
    a("find_open_apps",      "add the game open in an emulator to what a project takes after", Tool(&["adb_open_apps_find", "project_originals"])),
    a("ask_takes_after",     "change what a project takes after, for the next study", Tool(&["project_originals"])),
    a("Project › Open folder","show the project folder in the file manager",  Tool(&["project_open_folder"])),
    a("Project › Details",   "switch to the Experienced workbench",            UiOnly("a view switch")),

    // ---- Engines, Deep mode and assets --------------------------------------------------------
    a("refresh_game_engines","which game engines are on this computer",        Tool(&["engines_list"])),
    a("get_engine",          "download or install a game engine",              Tool(&["engines_install"])),
    a("get_ghidra",          "download Ghidra for Deep mode",                  Tool(&["engines_install"])),
    a("look_up_engine",      "find the engine the original game was made with", Tool(&["project_create"])),
    a("set_deep",            "Clean room or Deep mode (Ghidra)",               Tool(&["settings_set"])),
    a("check_asset_keys",    "which asset providers have a key set up",        Tool(&["assets_key_status"])),
    a("save_asset_key",      "save an asset provider's key in the keychain",   Tool(&["assets_key_set"])),
    a("remove_asset_key",    "forget an asset provider's key",                 Tool(&["assets_key_remove"])),
    a("Engine › Open",       "open Unity Hub or the Epic Games Launcher",      Tool(&["engines_app_open"])),
    a("Download pages",      "open an engine's or fal.ai's download page",     UiOnly("a link; engines_install returns the page for vendor installs")),

    // ---- Settings ----------------------------------------------------------------------------
    a("set_mode",            "Beginner or Experienced",                        Tool(&["settings_set"])),
    a("finish_first_run",    "finish the welcome steps",                       Tool(&["settings_set"])),
    a("First run › Limits",  "the command time limit and new projects' spending limit, as Settings defaults", Tool(&["settings_set"])),
    a("Settings › Language", "the app's language",                             Tool(&["settings_set"])),
    a("Settings › Projects folder", "where new projects go",                   Tool(&["settings_set"])),
    a("Settings › Ghidra folder and Java", "where Ghidra and Java are",        Tool(&["settings_set"])),
    a("Settings › Engine paths", "where external engines are",                 Tool(&["settings_set"])),
    a("Settings › Ask before running", "consent before running programs",     Tool(&["settings_set"])),
    a("Settings › Auto mode", "decide routine questions automatically",        Tool(&["settings_set"])),
    a("Settings › Asset budget", "budget for generated assets",                Tool(&["settings_set"])),
    a("Settings › Command time limit", "the ceiling for a builder's own commands", Tool(&["settings_set"])),
    a("Settings › Spending limit for new projects", "what a new project's API-key builds may spend", Tool(&["settings_set"])),
    a("Settings › Show the limits before a new project's first build", "a card naming a new project's limits before its first build, or a feed line", Tool(&["settings_set"])),
    a("Settings › Draw the window with", "the renderer the window starts with (Windows)", Tool(&["settings_set"])),
    a("Settings (all)",      "see every setting",                              Tool(&["settings_show"])),
    a("Theme",               "light or dark",                                  UiOnly("a look, not a product action (it is stored in settings, so settings_set theme also works)")),
    a("set_ui_scale",        "magnify the app window or reset to 100%",       UiOnly("window presentation only; does not change documents or the system display scale")),
    a("Title bar › Request rate", "see the live request figures of this window", UiOnly("they belong to this window's process; project_ai_requests_show reads a project's saved records")),
    a("Request list",        "see where the time of each request went",       UiOnly("the list is this window's own; project_ai_requests_show reads only the saved records of a project")),

    // ---- AI brains ---------------------------------------------------------------------------
    a("refresh_backends",    "the connected AI brains",                        Cli("ai list")),
    a("detect_backends",     "find AI on this computer",                       Cli("ai detect")),
    a("check_agent_connection", "check a selected local agent's executable and adapter sign-in", Cli("ai test <name>")),
    a("add_backend",         "connect an AI brain",                            Cli("ai add <name> --kind --model --base-url --ssh-host --program --key-env --key-stdin")),
    a("add_backend_with_options", "connect an SSH agent with a command given for that host", Cli("ai add <name> --kind --model --ssh-host --program")),
    a("add_server",          "connect an AI server by its address",            Cli("ai add <name> --kind --base-url --key-env --key-stdin")),
    a("save_backend_key",    "replace an API key saved in the app",            Cli("ai key <name> --key-env --key-stdin")),
    a("remove_backend_key",  "forget an API key saved in the app",             Cli("ai key <name> --forget")),
    a("list_models_for",     "look up the models an address or key offers",    Cli("ai models --kind --base-url --key-env --key-stdin")),
    a("test_endpoint",       "try an AI by its address before adding it",      Cli("ai test --kind --base-url --model --key-env --key-stdin")),
    a("test_comfyui",        "try the ComfyUI server: its version, card and checkpoints", UiOnly("connection checks require an explicit Test in Settings")),
    a("test_backend",        "try a connected AI with a short question",       Cli("ai test <name>")),
    a("pick_model",          "list the models an AI can use",                  Cli("ai model <name>")),
    a("set_model",           "change the model an AI uses",                    Cli("ai model <name> <model>")),
    a("set_requests_per_minute", "set an API backend's request rate",            Cli("ai request-rate <name> <requests-per-minute>")),
    a("set_tool_list",       "choose an API builder's tool list",              Cli("ai tools <name> <auto|lean|full>")),
    a("set_effort",          "change how hard an AI thinks",                   Cli("ai effort <name> <level>")),
    a("pick_agent_model",    "list an agent's visible models and thinking depths", Tool(&["ai_models_list"])),
    a("reload_agent_model",  "reload model-specific thinking choices",         Tool(&["ai_models_list"])),
    a("set_agent_model",     "choose an agent's model and thinking depth",     Tool(&["ai_model_set"])),
    a("pick_model_options",  "discover context and reasoning for a model",     Tool(&["ai_model_options_show"])),
    a("set_model_options",   "save a model's context and reasoning choices",   Tool(&["ai_model_options_set"])),
    a("choose_backend",      "pick the AI brain",                              Cli("chat <question> --backend")),
    a("set_role",            "choose which AI builds or extracts",             Cli("ai extractor <name>")),

    // ---- Studying a target -------------------------------------------------------------------
    a("open_path",           "open an app or file as the target",              Tool(&["core_target_open"])),
    a("first_look",          "a first look at the target",                     Tool(&["core_target_triage"])),
    a("Home › Open a website", "open a web page as the target",                Tool(&["web_site_open"])),
    a("sign_in_to_site",     "sign in to a website so studies see it signed in", Tool(&["web_site_sign_in"])),
    a("forget_site_sign_in", "forget a website's saved sign-in",               Tool(&["web_site_sign_out"])),
    a("Workbench › Targets", "switch between open targets",                    Tool(&["core_target_select", "core_targets_list"])),
    a("send",                "ask about the target",                           Cli("chat <question> --target")),
    a("answer_consent",      "allow or refuse running a program",              Cli("tool <id> --allow-run")),
    a("export_report",       "save a Markdown report",                         Tool(&["core_report_save"])),
    a("run_tool",            "run any tool (palette, rails, views)",           Cli("tool <id>")),
    a("stop",                "stop answering and cancel running work",         UiOnly("cancelling belongs to the caller: Ctrl-C in the CLI, notifications/cancelled over MCP")),
    a("load_rail",           "fill a workbench list",                          UiOnly("a view; each list is a tool call by id")),
    a("load_view",           "fill a workbench view",                          UiOnly("a view; each view is a tool call by id")),
    a("load_saved",          "fill the Saved findings list",                   Tool(&["core_evidence_groups_list"])),
    a("ensure_rail_loaded",  "fill the current list if empty",                 UiOnly("a view")),
    a("pick",                "a native open or save dialog",                   UiOnly("dialogs never open for programmatic calls; headless callers pass paths")),
    a("open_log",            "show a failure log in the system's text viewer", UiOnly("a native viewer; headless callers read the reported log file")),
    a("Palette",             "find a command or tool",                         UiOnly("a view; `commands` and `tool <id> --help` list the same tools")),
    a("Panels and screens",  "Home, Ask, Workbench, Settings, panels",         UiOnly("navigation")),
];

/// `CraftApp` methods that aren't person-facing actions: callbacks, polling, drawing, helpers.
#[rustfmt::skip]
const PLUMBING: &[(&str, &str)] = &[
    ("approval_set", "shows the project_approvals_set result for set_approval"),
    ("feature_changed", "shows the project_feature_approve and project_feature_study result for approve_feature"),
    ("build_waiting", "goes on with build_feature once the game engine it waited for is here"),
    ("say_how_build_all_ended", "says in the conversation how features stand once the build_all queue is empty"),
    ("continue_queue", "starts the next queued feature when a build of build_all ends"),
    ("build_in", "starts the build for build_feature, build_all, the queue, and a feature whose architecture change was answered"),
    ("study_as", "starts project_study for study_with and write_architecture"),
    ("feature_reviewed", "shows the project_feature_review result for review_feature and accept_review"),
    ("study_ended", "shows what project_study or project_design_draw said, for study_project and draw_screens"),
    ("start_test", "starts project_feature_test for test_feature, test_release and say_tried, one at a time per project"),
    ("tested", "shows the project_feature_test result for test_feature, test_release and say_tried"),
    ("check_architecture", "holds the code against the architecture being read, for open_architecture"),
    ("architecture_checked", "shows the project_architecture_show result for open_architecture"),
    ("architecture_written", "opens the architecture project_study wrote for write_architecture"),
    ("follow_architecture", "reads the open architecture again when it changed on the disk"),
    ("architecture_decided", "shows the result of approve_architecture, restore_architecture and answer_architecture"),
    ("architecture_first", "shows the architecture instead of building, for build_feature and build_all, until it is approved"),
    ("go_on_after", "starts what waited for the person's answer about the architecture"),
    ("feature_added", "studies the feature project_feature_add made for add_feature"),
    ("study_with", "starts project_study with the person's notes or one feature for study_project, a message sent at Study, and a spec's Study this feature"),
    ("follow_study", "reads a studied project's saved feed while project_study runs"),
    ("offer_what_was_chosen", "shows ask_takes_after's dialog with what the create screen had, for open_project"),
    ("picked_original", "puts what was picked for ask_takes_after, or for the create screen, where it was asked for"),
    ("change_originals", "calls project_originals for ask_takes_after"),
    ("open_apps_found", "puts the apps adb_open_apps_find copied in ask_takes_after's dialog, for find_open_apps"),
    ("refresh_extras", "reads the open project's skills, MCP servers and what it needs before a build again, for its side panel and the list / opens"),
    ("ask_where_to_try", "shows the emulators project_original_try named, for try_original"),
    ("originals_changed", "shows the project_originals result, then starts study_project when that was asked for"),
    ("load_asked", "loads kept questions for open_workspace and ask_about_build"),
    ("question_done", "shows the rebuild_question_ask result for ask_about_build"),
    ("run_tool_with", "dispatches run_tool with the caller's investigation-detachment choice"),
    ("act_detached", "dispatches a button's registered tool after detaching its investigation"),
    ("act_with", "shared worker dispatch for act and act_detached"),
    ("open_path_with", "implements open_path with the caller's investigation-detachment choice"),
    ("first_look_with", "dispatches first_look with the caller's investigation-detachment choice"),
    ("take_finished_jobs", "polls finished workers and delivers their results"),
    ("managed", "shows project rename, duplicate and delete tool results"),
    ("poll_pins", "refreshes the existing pin list while a pinned build runs"),
    ("pin_done", "shows the existing pin tools' results"),
    ("start_draft", "continues start_make with its original or deferred draft"),
    ("created", "continues start_make after its creation worker finishes"),
    ("open_workspace_mode", "implements open_workspace and startup restoration"),
    ("conversation_read", "applies a matching display worker result for read_conversation"),
    ("conversation_job_failed", "recovers a failed conversation worker without discarding its visible history"),
    ("answer_written", "completes answer_request and refreshes its delivery projection"),
    ("pictures_checked", "continues attachment or reference-picture actions after their preflight"),
    ("pictures_added", "shows the add_pictures worker's result"),
    ("read_facts", "starts a requested side-panel read on a worker"),
    ("facts_read", "applies a matching side-panel read result"),
    ("usage_reset", "shows the project_usage_reset result and refreshes its tally"),
    ("assets_changed", "refreshes the project after its asset-setting tools finish"),
    ("paste_done", "continues a requested send after its pending paste finishes"),
    ("pasted", "applies the paste_pictures worker's result to the original screen"),
    ("deliver", "continues send_message after its attachments are copied"),
    ("renderer_choice_set_aside", "native startup says the chosen renderer was set aside; the start decides it, not a document action"),
    ("show_update_outcome_on_start","native startup queues the previous helper result for the first window frame; no document action"),
    ("check_for_updates_on_start", "native startup queues the release check Help ▸ Check for Updates runs, for Home's notice; no document action"),
    ("load_agent_model_catalog", "worker dispatch shared by the model picker and its reload action"),
    ("check_backend_keys", "a worker that fills the saved-key status rows"),
    ("stuck_banner", "draws what the lock watchdog found; `sync::problems` and its log are the headless side"),
    ("act", "runs a button's tool on a worker (play, preview, open folder)"),
    ("waiting_question", "finds the question an answer is for"),
    ("acted", "shows a button tool's result (toast, open the preview)"),
    ("engines_found", "a job's result"), ("engine_got", "a job's result"), ("ghidra_got", "a job's result"),
    ("sign_in_saved", "a query; web_site_open with signed_in: true fails when none is saved"), ("ghidra_ready", "a query"), ("ghidra_found", "a query"), ("ghidra_missing", "a query"), ("ghidra_status_cached", "a query; the remembered status verdict the other ghidra queries read"),
    ("save_roles", "part of set_role: saves the queued role choices in order"),
    ("roles_saved_next", "part of a role save's result: sends the next choices and a waiting Start"),
    ("load_prefs", "startup"), ("after_first_frames", "startup"), ("install_menu_bar", "startup; its items run palette commands"), ("log", "the log panel"), ("toast", "a message"),
    ("check_pictures", "a picture-size preflight"), ("picture_check_finished", "a preflight's result"),
    ("keep_attachments", "part of pictures_checked"),
    ("attach_checked", "part of pictures_checked"), ("add_pictures_checked", "part of pictures_checked"),
    ("show_picture_refused", "a job's refusal"), ("restore_attachments", "part of unsend"),
    ("settings_changed", "marks settings dirty; each setting has its row"), ("flush_settings", "saves settings"),
    ("refresh_view", "redraw data"), ("resolve_chat_evidence", "redraw data"), ("mark_dirty", "redraw data"),
    ("poll_conversation", "polling"), ("allow_for_project", "part of answer_consent"),
    ("handle_done", "a job's result"), ("tool_done", "a job's result"),
    ("apply_backends", "shows a numbered worker snapshot shared by the existing Settings actions"),
    ("select_backend", "part of choose_backend; also selects an AI that finished connecting"),
    ("tick", "the frame loop"), ("show", "drawing"), ("draw", "drawing"), ("toasts", "drawing"), ("shortcuts", "keys"),
    ("builder_backend", "part of start_make"), ("need_builder", "part of start_make"), ("start_run_with", "part of follow_up, build_feature and continue_build"),
    ("resume", "part of follow_up"), ("resume_with_notes", "part of follow_up and poll_run; carries saved waiting-note identities"),
    ("read_conversation", "requests an existing project's display snapshot without changing its conversation"),
    ("read_conversation_from", "dispatches receipt projection for an existing conversation snapshot"),
    ("remember_queued_user", "keeps the waiting request visible until its run adopts it"),
    ("poll_run", "polling"), ("launch", "part of start_run_with: RunSet::start, the queue rebuild_start uses too"), ("clear_last_run", "part of launch: forgets the displayed and saved tally for a new attempt"),
    ("thumb_ready", "a job's result"), ("thumb", "drawing"), ("refresh_side_panel", "a view tally"),
    ("previews", "drawing"), ("preview", "drawing"), ("preview_ready", "a job's result"),
];

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "rs")).collect();
    out.sort();
    out
}

/// Names of `&mut self` methods inside `impl CraftApp { … }` blocks.
fn craft_app_methods() -> Vec<String> {
    let mut names = Vec::new();
    for f in rust_files(&crate_dir().join("src")) {
        let text = std::fs::read_to_string(&f).unwrap();
        let mut inside = false;
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if line.starts_with("impl CraftApp ") {
                inside = true;
            } else if line == "}" {
                inside = false;
            } else if inside {
                let declaration = line.trim_start();
                let declaration = declaration
                    .strip_prefix("pub(")
                    .and_then(|rest| rest.split_once(')'))
                    .map(|(_, rest)| rest.trim_start())
                    .or_else(|| declaration.strip_prefix("pub "))
                    .unwrap_or(declaration);
                let Some((name, mut sig)) = declaration.strip_prefix("fn ").and_then(|rest| rest.split_once('(')) else { continue };
                // Rustfmt places a long method's receiver on the next line. Its visibility
                // and wrapping must not decide whether the action needs an inventory row.
                if sig.trim().is_empty() {
                    sig = lines.find(|line| !line.trim().is_empty()).unwrap_or_default();
                }
                if sig.trim_start().starts_with("&mut self") {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

fn is_method_row(ui: &str) -> bool {
    !ui.contains(' ') && ui.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

/// Every tool the shipped apps have: the engine's plus the AI and setup layers' (as `Engine::shared`).
fn registry() -> Registry {
    Registry::new(product_craft_engine::tools::all().into_iter().chain(product_craft_ai::tools()).chain(product_craft_setup::tools::specs()).collect())
}

#[test]
fn named_tools_exist_and_are_reachable_from_the_cli() {
    let r = registry();
    let mut missing = Vec::new();
    for act in ACTIONS {
        if let Tool(ids) = act.headless {
            for id in ids {
                match r.get(id) {
                    Some(s) if s.id == *id => {}
                    _ => missing.push(format!("{} -> {id}: not a registered tool", act.ui)),
                }
                let cli = id.replace('_', "-");
                if r.get(&cli).map(|s| s.id) != Some(*id) {
                    missing.push(format!("{} -> {id}: `product-craft-cli {cli}` doesn't reach it", act.ui));
                }
            }
        }
    }
    assert!(missing.is_empty(), "headless parity:\n{}", missing.join("\n"));
}

#[test]
fn pending_tools_do_not_exist_yet() {
    let r = registry();
    let landed: Vec<String> = ACTIONS
        .iter()
        .filter_map(|act| match act.headless {
            Pending { tool: Some(id), .. } if r.get(id).is_some() => Some(format!("{} -> {id} exists now: make this row `Tool(&[\"{id}\"])`", act.ui)),
            _ => None,
        })
        .collect();
    assert!(landed.is_empty(), "headless parity:\n{}", landed.join("\n"));
}

#[test]
fn named_cli_commands_and_flags_exist() {
    let cli_src = crate_dir().join("../../apps/product-craft-cli/src");
    let text: String = rust_files(&cli_src).iter().map(|f| std::fs::read_to_string(f).unwrap()).collect::<Vec<_>>().join("\n");
    let mut missing = Vec::new();
    for act in ACTIONS {
        let Cli(command) = act.headless else { continue };
        for word in command.split_whitespace().filter(|w| !w.starts_with('<')) {
            let found = if let Some(flag) = word.strip_prefix("--") {
                // A clap field (`pub continue_in:`, `out:`) or a flag the CLI reads by hand (`"--allow-run"`).
                text.contains(&format!(" {}:", flag.replace('-', "_"))) || text.contains(&format!("\"{word}\""))
            } else {
                // A subcommand: an enum variant (`Rebuild(…)`, `Add {`, `List,`).
                let variant: String = word.split('-').map(|p| p[..1].to_uppercase() + &p[1..]).collect();
                text.contains(&format!("\n    {variant}"))
            };
            if !found {
                missing.push(format!("{} -> `{command}`: no `{word}` in the CLI", act.ui));
            }
        }
    }
    assert!(missing.is_empty(), "headless parity:\n{}", missing.join("\n"));
}

#[test]
fn every_craft_app_action_has_a_row() {
    let methods = craft_app_methods();
    assert!(methods.iter().any(|m| m == "start_make"), "the method scan found nothing: {methods:?}");
    let listed = |m: &str| ACTIONS.iter().any(|a| a.ui == m) || PLUMBING.iter().any(|(p, _)| *p == m);
    let new: Vec<&String> = methods.iter().filter(|m| !listed(m)).collect();
    assert!(new.is_empty(), "new CraftApp methods: add each to ACTIONS (with its tool or CLI command) or PLUMBING: {new:?}");
    let gone: Vec<&str> = ACTIONS
        .iter()
        .map(|a| a.ui)
        .filter(|ui| is_method_row(ui))
        .chain(PLUMBING.iter().map(|(p, _)| *p))
        .filter(|m| !methods.iter().any(|x| x == m))
        .collect();
    assert!(gone.is_empty(), "rows name CraftApp methods that no longer exist (renamed or removed): {gone:?}");
}

#[test]
fn every_row_says_why_when_there_is_no_counterpart() {
    for act in ACTIONS {
        match act.headless {
            Pending { why, .. } | UiOnly(why) => assert!(!why.trim().is_empty(), "{}: give the reason", act.ui),
            Tool(ids) => assert!(!ids.is_empty(), "{}: name a tool", act.ui),
            Cli(c) => assert!(!c.trim().is_empty(), "{}: name a command", act.ui),
        }
        assert!(!act.does.is_empty());
    }
}

/// A CLI command that runs a registered tool (`tool <id> …`), which the MCP server lists too.
fn is_tool_command(c: &str) -> bool {
    c == "tool <id>" || c.starts_with("tool <id> ")
}

/// A row's RFC-0052 `(headless, reach)` (see the module docs).
fn rfc0052(h: &Headless) -> (&'static str, Option<&'static str>) {
    match h {
        Tool(_) => ("yes", None),
        Cli(c) if is_tool_command(c) => ("yes", None),
        Cli(_) => ("partial", Some("engine-gap")),
        Pending { .. } => ("no", Some("engine-gap")),
        UiOnly(_) => ("no", Some("window")),
    }
}

#[test]
fn only_a_registered_tool_is_headless_yes() {
    assert_eq!(rfc0052(&Tool(&["project_list"])), ("yes", None));
    assert_eq!(rfc0052(&Cli("tool <id>")), ("yes", None));
    assert_eq!(rfc0052(&Cli("tool <id> --allow-run")), ("yes", None));
    assert_eq!(rfc0052(&Cli("ai on <name>")), ("partial", Some("engine-gap")));
    assert_eq!(rfc0052(&Cli("toolbox")), ("partial", Some("engine-gap")));
    assert_eq!(rfc0052(&Pending { tool: None, why: "x" }), ("no", Some("engine-gap")));
    assert_eq!(rfc0052(&UiOnly("x")), ("no", Some("window")));
    let yes = ACTIONS.iter().filter(|a| rfc0052(&a.headless).0 == "yes").count();
    let tools = ACTIONS.iter().filter(|a| matches!(a.headless, Tool(_)) || matches!(a.headless, Cli(c) if is_tool_command(c))).count();
    assert_eq!(yes, tools, "only a row that reaches a registered tool is yes");
}

/// Counts, for the PR and the roadmap: `cargo test -p product-craft-ui-egui --test headless_parity -- --nocapture`.
#[test]
fn summary() {
    let (mut covered, mut pending, mut ui_only) = (0, 0, 0);
    for act in ACTIONS {
        match act.headless {
            Tool(_) | Cli(_) => covered += 1,
            Pending { .. } => pending += 1,
            UiOnly(_) => ui_only += 1,
        }
    }
    println!("headless parity: {covered} covered, {pending} pending, {ui_only} UI-only ({} actions)", ACTIONS.len());
    let count = |v: &str, r: Option<&str>| ACTIONS.iter().filter(|a| rfc0052(&a.headless) == (v, r)).count();
    println!(
        "RFC-0052: {} yes, {} no (window {}, os 0, engine-gap {}), {} partial, 0 unknown",
        count("yes", None),
        count("no", Some("window")) + count("no", Some("engine-gap")),
        count("no", Some("window")),
        count("no", Some("engine-gap")),
        count("partial", Some("engine-gap"))
    );
}
