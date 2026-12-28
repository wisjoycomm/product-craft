//! Projects (what the person is making) as tools, so every client — the app, the CLI, an MCP
//! agent — can list them, read one with its conversation, and answer its questions without the
//! app. Ids follow docs/tool-ids.md.

use crate::inbox::{Answer, Inbox, RequestKind};
use crate::tool::{Ctx, Effects, Requires, ToolOutput, ToolSpec, Toolset, parse_params, schema_of};
use crate::workspace::{ACTION_KINDS, ActionKind, Approval, ProjectUsage, TargetRef, USAGE_FILE, Workspace};
use crate::{ai_requests, feed, journal};
use product_craft_evidence::{ErrorCode, ToolError};
use product_craft_platform::sync::Mutex;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

pub const AI_REQUESTS_TOOL: &str = "project_ai_requests_show";
const AI_REQUESTS_COVER: &str = "This covers finished requests to API backends. A request still in progress when the app ended has no record, and agent apps send their own requests, which aren't counted. Requests outside a project, such as model lists and connection tests in Settings, aren't saved.";

/// Sets an unreadable usage.json aside and starts counting again.
pub const USAGE_RESET_TOOL: &str = "project_usage_reset";

/// Most feed items one call returns.
const MAX_ITEMS: usize = 200;

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            id: "project_list",
            title: "List projects",
            summary: "List the projects in every project folder from settings (where new projects go, then `project_folders`), or in one folder, newest first: name, folder, app folder, request, target, stack, status, the latest check and how many questions are waiting.",
            beginner: "Shows everything you're making.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ListParams>,
            run: project_list,
        },
        ToolSpec {
            id: AI_REQUESTS_TOOL,
            title: "Show AI requests",
            summary: "The requests the open project sent to API backends, newest first (paged with offset/limit; one journal day with `day`): when each started, its backend, model and type, whether it was a retry, how long Product Craft held it, the time to first data and to first text, the total time, how it ended, its HTTP status, the retry time the service sent and the tokens it reported (null: unknown or none). With a request count, a count for each type, the count of HTTP 429 refusals and the slowest requests.",
            beginner: "Shows what Product Craft asked your AI service, and how long each request took.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<AiRequestsParams>,
            run: project_ai_requests_show,
        },
        ToolSpec {
            id: "project_show",
            title: "Show a project",
            summary: "One project: its request, target, stack, status, checks, questions still waiting for an answer, and its conversation (paged with offset/limit, newest last).",
            beginner: "Shows one project and what happened in it.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ShowParams>,
            run: project_show,
        },
        ToolSpec {
            id: "project_inbox_answer",
            title: "Answer a project's question",
            summary: "Answer a question or approval a project is waiting on (an id from project_show): a choice or text for questions, allow (and always) for approvals. The answer reaches a running build at once and is kept in the project's conversation. Anyone may answer a question; only the person answers an approval (an agent's call is refused).",
            beginner: "Answers a question the builder asked you.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::CHANGES_UI_STATE),
            requires: Requires::Nothing,
            input_schema: schema_of::<AnswerParams>,
            run: project_inbox_answer,
        },
        ToolSpec {
            id: "project_play",
            title: "Play a project's result",
            summary: "Start the finished game or app a project built (its program, a Unity or Unreal package, or a Godot project in Godot), in its own window. If it's already running, says so instead of starting a second copy, unless `another` is true. A start that quits within two seconds is reported with its exit code and last output. It runs the code the builder wrote, so it needs the person's consent. With `part`, starts one folder of a person's repository instead (`web` runs its npm start script). Websites use project_preview instead.",
            beginner: "Opens the game or app that was made.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS.union(Effects::EXECUTES_FOREIGN_CODE),
            requires: Requires::Nothing,
            input_schema: schema_of::<PlayParams>,
            run: project_play,
        },
        ToolSpec {
            id: "project_preview",
            title: "Preview a project's website",
            summary: "Serve a project's built website on this computer only (loopback) and return its address. It keeps serving for this session; with `wait`, the call itself serves until it's cancelled (Ctrl+C in the CLI).",
            beginner: "Shows the website that was made.",
            toolset: Toolset::Projects,
            effects: Effects::MUTATES_SESSION,
            requires: Requires::Nothing,
            input_schema: schema_of::<PreviewParams>,
            run: project_preview,
        },
        ToolSpec {
            id: "project_open_folder",
            title: "Open a project's folder",
            summary: "Open the project's folder (or its app/ folder) in the file manager, one of its pinned builds' folders, or one of its docs (`doc`, a .md file under .docs/) in the app that opens Markdown.",
            beginner: "Opens the project's files.",
            toolset: Toolset::Projects,
            effects: Effects::LAUNCHES_PROCESS,
            requires: Requires::Nothing,
            input_schema: schema_of::<FolderParams>,
            run: project_open_folder,
        },
        ToolSpec {
            id: "project_features_list",
            title: "List a project's features",
            summary: "The project's features: one spec each in .docs/specs/ of its app folder, with its title, how many review rounds it had and where it stands: draft, needs_approval, approved, queued, building, blocked, built, failing, done (it passed its test in development) or released (it passed on a real device too, in the newest release). The project's `releases` are listed too, the newest first. The state is in each spec's front matter, so it travels with the project's files.",
            beginner: "Shows the parts of what you're making.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: project_features_list,
        },
        ToolSpec {
            id: "project_feature_add",
            title: "Add a feature",
            summary: "Start a feature: a draft spec in .docs/specs/<slug>.md with its title and, when given, what the person asked for. Its study then writes, reviews and revises the spec until the person approves it. A feature with the same file name is refused.",
            beginner: "Adds a new part to what you're making.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<FeatureAddParams>,
            run: project_feature_add,
        },
        ToolSpec {
            id: "project_feature_study",
            title: "Study a feature again",
            summary: "Send a feature back to its study (status draft), keeping its spec: to add to it or change it after it was approved. It is built again only once it's approved again.",
            beginner: "Goes back to planning one part.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<FeatureParams>,
            run: project_feature_study,
        },
        ToolSpec {
            id: "project_feature_approve",
            title: "Approve a feature's spec",
            summary: "The person approves a feature's spec, so it can be built. Only the person approves: an agent asks with core_person_ask instead.",
            beginner: "Says the plan for one part is right.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<FeatureParams>,
            run: project_feature_approve,
        },
        ToolSpec {
            id: "project_features_approve_all",
            title: "Approve every spec",
            summary: "The person approves every spec waiting for them, so those features can be built. Drafts still being studied stay as they are. Only the person approves.",
            beginner: "Says every plan waiting for you is right.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: project_features_approve_all,
        },
        ToolSpec {
            id: "project_feature_priority",
            title: "Set a feature's priority",
            summary: "Set how soon a feature is built: 1 core, 2 important, 3 later. Kept in its spec's front matter (`priority:`); features are listed and built in this order.",
            beginner: "Says how soon one part is built.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<PriorityParams>,
            run: project_feature_priority,
        },
        ToolSpec {
            id: "project_architecture_show",
            title: "Show a project's architecture",
            summary: "How the project is put together (.docs/architecture.md in its app folder): its parts and which part may use which, its libraries, and where it stands (missing, needs_approval, approved, changed since). With what can't be checked as it's written, what the code does that it doesn't allow (file and line), the lines changed since the person approved it, the changes builds asked for (.docs/architecture-changes/<feature>.md), and the digest that names this text when approving it. No feature is built until the person approved it, and every build is held to it.",
            beginner: "Shows how what you're making is put together.",
            toolset: Toolset::Projects,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: project_architecture_show,
        },
        ToolSpec {
            id: "project_architecture_approve",
            title: "Approve a project's architecture",
            summary: "The person approves .docs/architecture.md as it is now, so features can be built and every build is held to it. `digest` (from project_architecture_show) names the text they read: one that changed since is refused. What the code already does outside it is accepted with it. Only the person approves: an agent asks with core_person_ask instead.",
            beginner: "Says the way it's put together is right.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<ArchitectureApproveParams>,
            run: project_architecture_approve,
        },
        ToolSpec {
            id: "project_architecture_restore",
            title: "Put the approved architecture back",
            summary: "Put .docs/architecture.md back as the person approved it, in place of one that changed since. Only the person does this.",
            beginner: "Undoes changes to how it's put together.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<ProjectParams>,
            run: project_architecture_restore,
        },
        ToolSpec {
            id: "project_architecture_answer",
            title: "Answer a change to the architecture",
            summary: "The person answers a change to the architecture that a feature's build asked for (.docs/architecture-changes/<feature>.md; project_architecture_show lists them). Accepted, its parts and libraries go into .docs/architecture.md with the reason; refused, the next build reads why. The feature that waited can then be built again (project_feature_build). Only the person answers.",
            beginner: "Says yes or no when a build wants to put it together differently.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<ArchitectureAnswerParams>,
            run: project_architecture_answer,
        },
        ToolSpec {
            id: "project_design_export",
            title: "Export a feature's design",
            summary: "Export each frame of a feature's page in the project's FigCraft design (.docs/design/*.figcraft, or a .fig, .penpot, .sketch or .xd FigCraft opens) as a picture, layout and assets drawn together, into .docs/design/<feature>/, and list that folder under the spec's Reference images: as layout, or art once the design's art is final. Exporting again replaces the pictures; the spec needs no new approval.",
            beginner: "Turns the screens you drew into the pictures the build is checked against.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::LAUNCHES_PROCESS),
            requires: Requires::Nothing,
            input_schema: schema_of::<DesignExportParams>,
            run: project_design_export,
        },
        ToolSpec {
            id: "project_rename",
            title: "Rename a project",
            summary: "Give a project a new name (its folder stays where it is).",
            beginner: "Renames something you're making.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<RenameParams>,
            run: project_rename,
        },
        ToolSpec {
            id: "project_plan_fold",
            title: "Fold a project's plan",
            summary: "Fold the builder's plan card away (#504). The steps stay in the project's conversation, and a later run's plan shows again. Call it between builds: a build saves its conversation as it goes, so a fold made during one can be overwritten by that build's next save.",
            beginner: "Hides the builder's checklist until it makes a new one.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<FoldPlanParams>,
            run: project_plan_fold,
        },
        ToolSpec {
            id: "project_duplicate",
            title: "Duplicate a project",
            summary: "Copy a project beside it under a new name, to try something else from where it is: what was built, the pictures of the original and the study come along; the conversation, questions and usage don't, and neither do dependencies or compiler output (the next build makes them again). An app edited in place is copied into the copy's app/ folder.",
            beginner: "Makes a copy to try something different.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<DuplicateParams>,
            run: project_duplicate,
        },
        ToolSpec {
            id: "project_delete",
            title: "Delete a project",
            summary: "Delete a project: everything Product Craft made in its folder (its records, checks, and what was built in app/). The person's own files stay (an app edited in place, the files a project started from). Can't be undone, so `confirm` must be true; stop a build first.",
            beginner: "Deletes something you made. Your own files are kept.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<DeleteParams>,
            run: project_delete,
        },
        ToolSpec {
            id: "project_questions_set",
            title: "Choose what the builder's questions get",
            summary: "Choose whether the builder's questions (core_person_ask) in a project are shown to the person to answer (`ask`) or answered with \"decide yourself and say what you chose\" (`decide`); `default` follows the app's setting (`questions` in settings, which follows Auto mode until set). With no mode, says what applies now. Takes effect from the builder's next question, also mid-build.",
            beginner: "Chooses whether the builder asks you or decides by itself.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<QuestionsParams>,
            run: project_questions_set,
        },
        ToolSpec {
            id: "project_approvals_set",
            title: "Choose what the builder's approvals get",
            summary: "Choose, for one kind of builder action in a project, whether it goes ahead (`allow`), waits for the person's OK on a card (`ask`) or is refused (`refuse`); `default` follows Auto mode. Kinds: `web` (reading websites, searching), `commands` (outside the usual build commands), `outside_files` (changing files outside the project), `publish` (git push, npm publish, gh pr create…), `delete_outside`, `system` (system changes and files, Product Craft's own records), `other_tools`. With no kind, says what every kind gets now. Takes effect from the builder's next action, also mid-build. Only the person changes these: an agent's call may only make a kind stricter.",
            beginner: "Chooses what the builder may do without asking you.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<ApprovalsParams>,
            run: project_approvals_set,
        },
        ToolSpec {
            id: "project_build_finish",
            title: "Call the build done",
            summary: "The person is happy with the build as it is (#210): its status becomes Ready and the conversation says they called it done, so a paused, stopped or failed build no longer offers to carry on. Everything so far is kept, and a new message carries on from here. It doesn't stop a build that is still running: pause it first.",
            beginner: "Keeps the build as it is and stops offering to carry on.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<FinishParams>,
            run: project_build_finish,
        },
        ToolSpec {
            id: "project_assets_budget",
            title: "Set a project's asset budget",
            summary: "Set what a project may spend on generated pictures and 3D models (US dollars), or read it with no amount. Shows what's been spent so far. Only the person raises it: an agent's call may only read or lower it.",
            beginner: "Changes how much a project may spend on generated art.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<BudgetParams>,
            run: project_assets_budget,
        },
        ToolSpec {
            id: BUILD_BUDGET_TOOL,
            title: "Set a project's build spending limit",
            summary: "Set what a project's builds billed to an API key may spend (US dollars) before the build stops and asks, remove the limit with no_limit, or read it with neither. Shows what API keys have been billed for its builds so far. Subscription and local-model builds don't count against it. Only the person raises or removes it: an agent's call may only read or lower it.",
            beginner: "Changes how much a project's builds may spend on an API key.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<BuildBudgetParams>,
            run: project_build_budget,
        },
        ToolSpec {
            id: COMMAND_LIMIT_TOOL,
            title: "Set a project's command time limit",
            summary: "Set the most minutes (1 to 480) one of the builder's own shell commands may run in a project, go back to the limit in Settings with from_settings, or read it with neither. A command that names no limit stops after 20 minutes, or at this limit if it is lower. Only the person raises it: an agent's call may only read or lower the limit in effect.",
            beginner: "Changes how long one of a project's build commands may run.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<CommandLimitParams>,
            run: project_command_limit,
        },
        ToolSpec {
            id: "project_assets_allow",
            title: "Let a project generate assets",
            summary: "Turn on or off whether the builder may generate pictures and 3D models for a project (paid per asset from its asset budget, and only with an asset provider's key), or read it with no value. Off until the person turns it on: an agent's call may only read it or turn it off.",
            beginner: "Chooses whether your game may get generated pictures and 3D models.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM.union(Effects::MUTATES_PROJECT),
            requires: Requires::Nothing,
            input_schema: schema_of::<AllowAssetsParams>,
            run: project_assets_allow,
        },
        ToolSpec {
            id: USAGE_RESET_TOOL,
            title: "Count a project's usage again",
            summary: "When a project's usage.json can't be read (project_show says `usage_unreadable`), no run can add to it, so nothing more is counted. This moves it aside as usage.unreadable.json, kept in the project folder, and starts a new record: later runs are counted again, and the new figures leave out what came before (`restarted`). A readable usage.json is never replaced.",
            beginner: "Starts counting a project's AI use again when its record is broken.",
            toolset: Toolset::Projects,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<UsageResetParams>,
            run: project_usage_reset,
        },
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiRequestsParams {
    /// Only this journal day (`YYYY-MM-DD`, UTC); every day when omitted.
    #[serde(default)]
    pub day: Option<String>,
    /// How many of the newest records to skip.
    #[serde(default)]
    pub offset: usize,
    /// At most 500; default 50.
    #[serde(default)]
    pub limit: Option<usize>,
}

fn project_ai_requests_show(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: AiRequestsParams = parse_params(params)?;
    let root = ctx.session.project.as_ref().map(|pr| pr.root.clone()).ok_or_else(|| {
        ToolError::unavailable("Request records are kept per project, and no project is open.").with_remediation("Open or create a project (.cany) first.")
    })?;
    if p.day.as_deref().is_some_and(|day| !journal::is_day(day)) {
        return Err(ToolError::invalid("`day` is a journal day, written as YYYY-MM-DD."));
    }
    let (days, unlisted) = journal::list_days(&root);
    let wanted: Vec<String> = days.iter().filter(|d| p.day.as_ref().is_none_or(|day| day == *d)).cloned().collect();
    let mut found = ai_requests::read(&root, &wanted, || ctx.cancel.check())?;
    found.unreadable = found.unreadable.saturating_add(unlisted);
    let total = found.requests.len();
    let mut by_type = BTreeMap::<ai_requests::RequestType, usize>::new();
    for request in &found.requests {
        *by_type.entry(request.request_type).or_default() += 1;
    }
    let rate_limited = found.requests.iter().filter(|r| r.result == ai_requests::RequestResult::RateLimited).count();
    let mut slowest: Vec<&ai_requests::AiRequest> = found.requests.iter().collect();
    slowest.sort_by_key(|r| std::cmp::Reverse(r.total_ms));
    slowest.truncate(5);
    let limit = p.limit.unwrap_or(50).clamp(1, 500);
    let page: Vec<&ai_requests::AiRequest> = found.requests.iter().skip(p.offset).take(limit).collect();
    let next = p.offset.saturating_add(page.len());
    let mut out = json!({
        "covers": AI_REQUESTS_COVER,
        "day": p.day,
        "days": days,
        "request_count": total,
        "by_type": by_type,
        "rate_limited_count": rate_limited,
        "slowest": slowest,
        "requests": page,
        "next_offset": (next < total).then_some(next),
        "partial": found.unreadable > 0,
        "unreadable_entries": found.unreadable,
    });
    if total == 0
        && let Some(o) = out.as_object_mut()
    {
        let message = match &p.day {
            _ if found.unreadable > 0 => "Some request records can't be read, and no other AI request is recorded here.".to_string(),
            Some(day) => format!("No AI requests are recorded for {day}."),
            None => "No AI requests are recorded here.".to_string(),
        };
        o.insert("message".into(), json!(message));
    }
    Ok(ToolOutput::Value(out))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UsageResetParams {
    /// The project's folder.
    pub project: PathBuf,
}

fn project_usage_reset(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: UsageResetParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let aside = ProjectUsage::reset(&ws.root)?;
    Ok(ToolOutput::Value(json!({"project": ws.root.display().to_string(), "set_aside": aside.display().to_string(), "usage": ws.usage().known()})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameParams {
    /// The project's folder.
    pub project: PathBuf,
    /// Its new name.
    pub name: String,
}

fn project_rename(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: RenameParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    ws.rename(&p.name)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "name": ws.manifest.name})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FoldPlanParams {
    /// The project's folder.
    pub project: PathBuf,
}

fn project_plan_fold(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FoldPlanParams = parse_params(params)?;
    let ws = open(&p.project)?;
    // `folded` is false when there's no plan to fold, or it's folded already.
    let folded = crate::feed::dismiss_plan_saved(&ws)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "folded": folded})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DuplicateParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The copy's name (default: "<name> copy").
    #[serde(default)]
    pub name: Option<String>,
}

fn project_duplicate(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: DuplicateParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("{} copy", ws.manifest.name));
    let copy = ws.duplicate(&name)?;
    Ok(ToolOutput::Value(json!({"project": copy.root, "name": copy.manifest.name})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteParams {
    /// The project's folder.
    pub project: PathBuf,
    /// Must be true: deleting can't be undone.
    #[serde(default)]
    pub confirm: bool,
}

fn project_delete(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: DeleteParams = parse_params(params)?;
    if !p.confirm {
        return Err(ToolError::invalid("Deleting a project can't be undone.").with_remediation("Pass confirm: true to delete it."));
    }
    let ws = open(&p.project)?;
    let kept = ws.manifest.app_in_root || !ws.manifest.start_files.is_empty();
    ws.delete()?;
    Ok(ToolOutput::Value(json!({"deleted": p.project, "your_files_kept": kept})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The new budget in US dollars (0 to 10 000); leave out to only read it.
    #[serde(default)]
    pub budget_usd: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildBudgetParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The new limit in US dollars (0 to 10 000); leave out to only read it.
    #[serde(default)]
    pub budget_usd: Option<f64>,
    /// Remove the limit: builds may spend without stopping to ask.
    #[serde(default)]
    pub no_limit: bool,
}

/// The tool that reads and sets a project's build spending limit, named where a stop tells the
/// person how to raise it.
pub const BUILD_BUDGET_TOOL: &str = "project_build_budget";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommandLimitParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The project's own limit in minutes (1 to 480); leave out to only read it.
    #[serde(default)]
    pub minutes: Option<u32>,
    /// Drop the project's own limit and use the one in Settings again.
    #[serde(default)]
    pub from_settings: bool,
}

/// The tool that reads and sets a project's own ceiling for the builder's shell commands.
pub const COMMAND_LIMIT_TOOL: &str = "project_command_limit";

/// An AI caller: an MCP client, or a CLI a coding agent Product Craft started runs. What the
/// person allows (approvals, spending, settings) is theirs to loosen; such a caller may only tighten it.
pub(crate) fn agent(ctx: &Ctx<'_>) -> bool {
    matches!(ctx.caller, crate::Caller::Mcp | crate::Caller::Agent)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeatureAddParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature's title, in the project's language.
    pub title: String,
    /// What the person asked for, kept in the spec for its study.
    #[serde(default)]
    pub request: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeatureParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature's slug (its spec's file name) or title.
    pub feature: String,
}

fn project_features_list(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let features = crate::features::list(&ws.app_dir());
    let releases = crate::releases::list(&ws.app_dir());
    Ok(ToolOutput::Value(json!({"project": ws.root, "count": features.len(), "features": features, "releases": releases})))
}

fn project_feature_add(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FeatureAddParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let feature = crate::features::add(&ws.app_dir(), &p.title, p.request.as_deref())?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "feature": feature})))
}

fn project_feature_study(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FeatureParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let feature = crate::features::find(&ws.app_dir(), &p.feature)?;
    let feature = crate::features::set_status(&feature, crate::features::FeatureStatus::Draft, false)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "feature": feature})))
}

fn project_feature_approve(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FeatureParams = parse_params(params)?;
    if agent(ctx) {
        return Err(ToolError::new(ErrorCode::NoPermission, "Only the person approves a feature's spec.")
            .with_remediation("Ask them with core_person_ask, or leave it waiting for approval."));
    }
    let ws = open(&p.project)?;
    let feature = crate::features::find(&ws.app_dir(), &p.feature)?;
    let feature = crate::features::set_status(&feature, crate::features::FeatureStatus::Approved, false)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "feature": feature})))
}

fn project_features_approve_all(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    if agent(ctx) {
        return Err(ToolError::new(ErrorCode::NoPermission, "Only the person approves a feature's spec.")
            .with_remediation("Ask them with core_person_ask, or leave it waiting for approval."));
    }
    let ws = open(&p.project)?;
    let approved = crate::features::approve_all(&ws.app_dir())?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "count": approved.len(), "features": approved})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchitectureApproveParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The digest of the text that was read (from project_architecture_show); a text that changed
    /// since is refused.
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchitectureAnswerParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature whose build asked for the change (its slug or title).
    pub feature: String,
    /// True puts the change into the architecture; false refuses it.
    pub accept: bool,
    /// Why, for the next build to read: what to do instead when it's refused.
    #[serde(default)]
    pub reason: Option<String>,
}

/// How a project is put together is the person's to decide; an agent asks them.
fn only_the_person_decides(ctx: &Ctx<'_>) -> Result<(), ToolError> {
    if agent(ctx) {
        return Err(ToolError::new(ErrorCode::NoPermission, "Only the person decides how the project is put together.")
            .with_remediation("Ask them with core_person_ask, or leave it waiting for them."));
    }
    Ok(())
}

fn project_architecture_show(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    let ws = open(&p.project)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "architecture": crate::architecture::overview(&ws)})))
}

fn project_architecture_approve(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ArchitectureApproveParams = parse_params(params)?;
    only_the_person_decides(ctx)?;
    let mut ws = open(&p.project)?;
    crate::architecture::approve(&mut ws, p.digest.as_deref())?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "architecture": crate::architecture::standing(&ws)})))
}

fn project_architecture_restore(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ProjectParams = parse_params(params)?;
    only_the_person_decides(ctx)?;
    let ws = open(&p.project)?;
    crate::architecture::restore(&ws)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "architecture": crate::architecture::standing(&ws)})))
}

fn project_architecture_answer(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ArchitectureAnswerParams = parse_params(params)?;
    only_the_person_decides(ctx)?;
    let mut ws = open(&p.project)?;
    let answered = crate::architecture::answer(&mut ws, &p.feature, p.accept, p.reason.as_deref())?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "answer": answered})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PriorityParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature's slug (its spec's file name) or title.
    pub feature: String,
    /// 1 core, 2 important, 3 later.
    pub priority: u8,
}

fn project_feature_priority(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: PriorityParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let feature = crate::features::find(&ws.app_dir(), &p.feature)?;
    let feature = crate::features::set_priority(&feature, p.priority)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "feature": feature})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignExportParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The feature's slug (its spec's file name) or title.
    pub feature: String,
    /// The design file, from the project folder (default: the one design file in .docs/design).
    #[serde(default)]
    pub file: Option<String>,
    /// The page holding the feature's screens, one frame each (default: the feature's title).
    #[serde(default)]
    pub page: Option<String>,
    /// The design's art is final, so its look is compared too (default: as the spec has it, else layout).
    #[serde(default)]
    pub art: Option<bool>,
}

fn project_design_export(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    use crate::design;
    let p: DesignExportParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let app = ws.app_dir();
    let feature = crate::features::find(&app, &p.feature)?;
    let file = design::file(&app, p.file.as_deref())?.ok_or_else(|| {
        ToolError::new(ErrorCode::NotFound, "No design in .docs/design.").with_remediation(
            "Have an AI draw the screens (project_design_draw), or save a design there as a .figcraft file (or a .fig FigCraft opens), one page per feature and one frame per screen.",
        )
    })?;
    let cli = design::needs_figcraft(&ctx.session.settings)?;
    let page = p.page.clone().unwrap_or_else(|| feature.title.clone());
    let out = design::export(&cli, &app, &feature, &file, &page, p.art)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "feature": out.feature, "folder": out.folder, "files": out.files, "kind": out.kind})))
}

fn project_assets_budget(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: BudgetParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    if let Some(b) = p.budget_usd {
        if !b.is_finite() || !(0.0..=10_000.0).contains(&b) {
            return Err(ToolError::invalid("budget_usd must be between 0 and 10000."));
        }
        let agent = agent(ctx);
        ws.try_set_person(|m| {
            if agent && b > m.asset_budget_usd {
                return Err(ToolError::new(ErrorCode::NoPermission, "An agent can't raise what this project may spend on generated assets.")
                    .with_remediation("Ask the person to change it in the app (the project's asset budget) or with the CLI. An agent may lower it."));
            }
            m.asset_budget_usd = b;
            Ok(())
        })?;
    }
    Ok(ToolOutput::Value(json!({"budget_usd": ws.manifest.asset_budget_usd, "spent_usd": ws.assets_spent()})))
}

fn project_build_budget(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: BuildBudgetParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    let next = match (p.budget_usd, p.no_limit) {
        (Some(_), true) => return Err(ToolError::invalid("Give budget_usd or no_limit, not both.")),
        (Some(b), false) if !b.is_finite() || !(0.0..=10_000.0).contains(&b) => return Err(ToolError::invalid("budget_usd must be between 0 and 10000.")),
        (Some(b), false) => Some(Some(b)),
        (None, true) => Some(None),
        (None, false) => None,
    };
    if let Some(next) = next {
        let agent = agent(ctx);
        ws.try_set_person(|m| {
            // No limit is the most a project may spend, so removing it raises it.
            let raises = match (m.build_budget(), next) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(now), Some(b)) => b > now,
            };
            if agent && raises {
                return Err(ToolError::new(ErrorCode::NoPermission, "An agent can't raise or remove what this project's builds may spend.")
                    .with_remediation("Ask the person to change it in the app (the project's page) or with the CLI. An agent may lower it."));
            }
            m.build_budget_usd = next;
            Ok(())
        })?;
    }
    // An unreadable usage.json is never shown as nothing billed.
    let usage = ws.usage();
    Ok(ToolOutput::Value(json!({
        "budget_usd": ws.manifest.build_budget(),
        "api_billed_usd": usage.clone().known().map(|u| u.api_billed_usd),
        "usage_unreadable": usage.is_unreadable(),
    })))
}

fn project_command_limit(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: CommandLimitParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    let range = crate::settings::COMMAND_LIMIT_MINUTES;
    let next = match (p.minutes, p.from_settings) {
        (Some(_), true) => return Err(ToolError::invalid("Give minutes or from_settings, not both.")),
        (Some(m), false) if !range.contains(&m) => return Err(ToolError::invalid(format!("minutes must be between {} and {}.", range.start(), range.end()))),
        (Some(m), false) => Some(Some(m)),
        (None, true) => Some(None),
        (None, false) => None,
    };
    let build = ctx.session.settings.build.clone();
    if let Some(next) = next {
        // An agent's session may have loaded Settings long ago, so its change is held against the
        // Settings saved now too: the ceiling before is the lower of the two readings, the one
        // after the higher, and a change that could raise it either way is refused.
        let saved = if agent(ctx) {
            let saved = crate::settings::Settings::saved_in(&ctx.session.config_dir()).ok_or_else(|| {
                ToolError::new(ErrorCode::NoPermission, "The saved settings can't be read, so an agent's change to this limit can't be checked.")
                    .with_remediation("Ask the person to change it in the app (the project's page) or with the CLI.")
            })?;
            Some(saved.build)
        } else {
            None
        };
        ws.try_set_person(|m| {
            let readings = |m: &crate::workspace::Manifest| {
                let session = build.command_limit_for(m);
                saved.as_ref().map_or((session, session), |s| {
                    let on_disk = s.command_limit_for(m);
                    (session.min(on_disk), session.max(on_disk))
                })
            };
            // Going back to Settings raises the ceiling when the project's own was lower.
            let (before, _) = readings(m);
            m.command_limit_minutes = next;
            let (_, after) = readings(m);
            if saved.is_some() && after > before {
                return Err(ToolError::new(ErrorCode::NoPermission, "An agent can't raise how long this project's build commands may run.")
                    .with_remediation("Ask the person to change it in the app (the project's page) or with the CLI. An agent may lower it."));
            }
            Ok(())
        })?;
    }
    let minutes = |d: std::time::Duration| d.as_secs() / 60;
    Ok(ToolOutput::Value(json!({
        "minutes": ws.manifest.command_limit_minutes,
        "settings_minutes": minutes(build.command_limit()),
        "in_effect_minutes": minutes(build.command_limit_for(&ws.manifest)),
    })))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AllowAssetsParams {
    /// The project's folder.
    pub project: PathBuf,
    /// true lets the builder generate assets, false stops it; leave out to only read it.
    #[serde(default)]
    pub allow: Option<bool>,
}

fn project_assets_allow(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: AllowAssetsParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    if let Some(allow) = p.allow {
        let agent = agent(ctx);
        ws.try_set_person(|m| {
            if agent && allow && !m.generate_assets {
                return Err(ToolError::new(ErrorCode::NoPermission, "An agent can't turn on generated assets for this project.")
                    .with_remediation("Ask the person to turn it on in the app (the project's assets) or with the CLI. An agent may turn it off."));
            }
            m.generate_assets = allow;
            Ok(())
        })?;
    }
    Ok(ToolOutput::Value(json!({"generate_assets": ws.manifest.generate_assets})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectParams {
    /// The project's folder.
    pub project: PathBuf,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewParams {
    /// The project's folder.
    pub project: PathBuf,
    /// Serve until the call is cancelled instead of returning at once (for the CLI).
    #[serde(default)]
    pub wait: bool,
    /// Serve the site in the newest release, as people get it, instead of the project's own build.
    #[serde(default)]
    pub release: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderParams {
    /// The project's folder.
    pub project: PathBuf,
    /// Open the app/ folder (what was built) instead of the project folder.
    #[serde(default)]
    pub app: bool,
    /// Open a pinned build's folder.
    #[serde(default)]
    pub pin: Option<u32>,
    /// Open the newest release's folder: what to give people, or to copy to a phone.
    #[serde(default)]
    pub release: bool,
    /// Open one of the project's docs in the app that opens Markdown: a `.md` file under
    /// `.docs/`, relative to the app folder (`.docs/specs/web-chat.md`); or its design in FigCraft
    /// (`.docs/design/screens.figcraft`).
    #[serde(default)]
    pub doc: Option<String>,
}

/// Websites being previewed in this session, by project folder (kept serving until it ends).
#[derive(Default)]
struct Previews(Mutex<HashMap<PathBuf, product_craft_platform::serve::StaticServer>>);

/// What a project's questions should get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QuestionsChoice {
    Ask,
    Decide,
    /// The app's setting.
    Default,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishParams {
    /// The project's folder.
    pub project: PathBuf,
}

/// What the conversation and the project say when the person calls a build done.
pub const CALLED_DONE: &str = "Ready: you called it done. Everything so far is kept; a new message carries on from here.";

fn project_build_finish(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    use crate::workspace::{Status, Step};
    let p: FinishParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    ws.set_status(Status::Ready, CALLED_DONE)?;
    let mut items = feed::load_for_write(&ws);
    items.push(feed::FeedItem::Step { step: Step::Done, text: CALLED_DONE.into() });
    feed::save(&ws.root, &mut items)?;
    Ok(ToolOutput::Value(json!({"project": ws.root, "status": ws.manifest.status})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionsParams {
    /// The project's folder.
    pub project: PathBuf,
    /// `ask`, `decide` or `default`; none just reads what applies.
    #[serde(default)]
    pub mode: Option<QuestionsChoice>,
}

fn project_questions_set(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    use crate::workspace::Questions;
    let p: QuestionsParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    if let Some(mode) = p.mode {
        let chosen = match mode {
            QuestionsChoice::Ask => Some(Questions::Ask),
            QuestionsChoice::Decide => Some(Questions::Decide),
            QuestionsChoice::Default => None,
        };
        ws.set_person(|m| m.questions = chosen)?;
    }
    let settings = &ctx.session.settings;
    Ok(ToolOutput::Value(json!({
        "project": ws.root,
        "questions": settings.questions_in(Some(&ws.manifest)),
        "chosen": ws.manifest.questions,
        "app_default": settings.questions(),
    })))
}

/// What one kind of a project's builder actions should get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalChoice {
    Allow,
    Ask,
    Refuse,
    /// What Auto mode gives it.
    Default,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The kind of action (`publish`, `web`…); none just reads what every kind gets.
    #[serde(default)]
    pub kind: Option<ActionKind>,
    /// `allow`, `ask`, `refuse` or `default`; needed with `kind`.
    #[serde(default)]
    pub mode: Option<ApprovalChoice>,
}

fn project_approvals_set(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ApprovalsParams = parse_params(params)?;
    let mut ws = open(&p.project)?;
    let auto_mode = ctx.session.settings.auto_mode;
    let mut set = None;
    match (p.kind, p.mode) {
        (Some(kind), Some(mode)) => {
            set = Some(kind);
            let chosen = match mode {
                ApprovalChoice::Allow => Some(Approval::Allow),
                ApprovalChoice::Ask => Some(Approval::Ask),
                ApprovalChoice::Refuse => Some(Approval::Refuse),
                ApprovalChoice::Default => None,
            };
            // A builder (or any agent) can't let itself do more: what it's held to is the person's
            // to loosen, from the app or the CLI. Checked with Auto mode on and off, so switching it
            // later doesn't hand over what the agent changed (an unchosen kind set to its default
            // now, or a refusal given back to a default that asks).
            // Compared with the approvals as saved now, in the save itself.
            let agent = agent(ctx);
            ws.try_set_person(|m| {
                let looser =
                    [true, false].into_iter().any(|auto| chosen.unwrap_or_else(|| kind.default_in(auto)).strictness() < m.approval(kind, auto).strictness());
                if agent && looser {
                    return Err(ToolError::new(ErrorCode::NoPermission, format!("An agent can't loosen what \"{}\" gets in this project.", kind.name()))
                        .with_remediation("Ask the person to change it in the app (the project's approvals) or with the CLI."));
                }
                match chosen {
                    Some(a) => {
                        m.approvals.insert(kind, a);
                    }
                    None => {
                        m.approvals.remove(&kind);
                    }
                }
                Ok(())
            })?;
        }
        (Some(_), None) => return Err(ToolError::invalid("mode is needed with kind: allow, ask, refuse or default")),
        (None, Some(_)) => return Err(ToolError::invalid("kind is needed with mode")),
        (None, None) => {}
    }
    let kinds: Vec<Value> = ACTION_KINDS
        .iter()
        .map(|r| {
            json!({
                "kind": r.kind,
                "what": r.what,
                "gets": ws.manifest.approval(r.kind, auto_mode),
                "chosen": ws.manifest.approvals.get(&r.kind),
                "default": r.kind.default_in(auto_mode),
            })
        })
        .collect();
    // The kind just set and what it gets now, so a client can say what changed.
    let set = set.map(|k| json!({"kind": k, "gets": ws.manifest.approval(k, auto_mode), "chosen": ws.manifest.approvals.get(&k)}));
    Ok(ToolOutput::Value(json!({"project": ws.root, "auto_mode": auto_mode, "set": set, "kinds": kinds})))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayParams {
    /// The project's folder.
    pub project: PathBuf,
    /// Start another copy even if one is running.
    #[serde(default)]
    pub another: bool,
    /// Start one part of a person's repository: a folder right inside it that runs on its own
    /// (`web`) with a built program, a launch its toolchain knows, or an npm start or dev script.
    #[serde(default)]
    pub part: Option<String>,
    /// Start the program in the newest release, as people get it, instead of the project's own build.
    #[serde(default)]
    pub release: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {
    /// Only this folder (default: every project folder from settings).
    #[serde(default)]
    pub projects_dir: Option<PathBuf>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowParams {
    /// The project's folder.
    pub project: PathBuf,
    /// Skip this many conversation items from the start.
    #[serde(default)]
    pub offset: Option<usize>,
    /// Return at most this many items (default and maximum 200; the newest when no offset).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnswerParams {
    /// The project's folder.
    pub project: PathBuf,
    /// The question's or approval's id.
    pub id: String,
    /// The chosen suggestion (questions).
    #[serde(default)]
    pub choice: Option<String>,
    /// A typed answer (questions), or a reason (approvals).
    #[serde(default)]
    pub text: Option<String>,
    /// Allow the action (approvals).
    #[serde(default)]
    pub allow: Option<bool>,
    /// Allow this kind of action for the rest of the project (approvals).
    #[serde(default)]
    pub always: bool,
}

fn open(project: &std::path::Path) -> Result<Workspace, ToolError> {
    Workspace::open(project).map_err(|e| {
        let why = e.message.clone();
        ToolError::new(ErrorCode::NotFound, format!("{} isn't a project folder: {why}", project.display()))
            .with_remediation("Pass a folder from project_list (it holds craft.json).")
    })
}

fn summary(ws: &Workspace) -> Value {
    let m = &ws.manifest;
    // An unreadable usage.json is never shown as zeros: `usage` is null and `usage_unreadable` says why.
    let usage = ws.usage();
    let usage_unreadable = usage.is_unreadable();
    let mut out = json!({
        "name": m.name,
        "folder": ws.root.display().to_string(),
        "app_folder": ws.app_dir().display().to_string(),
        "request": m.request,
        "target": m.target,
        "originals": m.originals().map(TargetRef::full_name).collect::<Vec<_>>(),
        "likeness": m.likeness,
        "stack": m.stack,
        "status": m.status,
        "status_label": m.status.label(),
        "note": m.note,
        "updated_ms": m.updated_ms,
        "last_check": m.checks.last(),
        "waiting": Inbox::new(ws.inbox_dir()).pending().len(),
        "usage": usage.known(),
        "usage_unreadable": usage_unreadable,
    });
    if usage_unreadable && let Some(o) = out.as_object_mut() {
        o.insert(
            "usage_note".into(),
            json!(format!("The project's {USAGE_FILE} couldn't be read, so what its builds used and spent isn't known, and no run adds to it. {USAGE_RESET_TOOL} sets it aside and starts counting again.")),
        );
    }
    out
}

fn project_list(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ListParams = parse_params(params)?;
    let settings = &ctx.session.settings;
    let locations = p.projects_dir.map_or_else(|| settings.project_locations(), |d| vec![d]);
    let projects: Vec<Value> = Workspace::list_in(&locations).iter().map(summary).collect();
    Ok(ToolOutput::Value(json!({
        "projects_dir": settings.projects_dir().display().to_string(),
        "locations": locations.iter().map(|l| l.display().to_string()).collect::<Vec<_>>(),
        "count": projects.len(),
        "projects": projects,
    })))
}

fn project_show(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: ShowParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let items = feed::for_display(&ws);
    let limit = p.limit.unwrap_or(MAX_ITEMS).clamp(1, MAX_ITEMS);
    let offset = p.offset.unwrap_or_else(|| items.len().saturating_sub(limit)).min(items.len());
    let page: Vec<&feed::FeedItem> = items.iter().skip(offset).take(limit).collect();
    let mut out = summary(&ws);
    if let Some(o) = out.as_object_mut() {
        o.insert("checks".into(), json!(ws.manifest.checks));
        o.insert("last_reply".into(), json!(ws.manifest.last_reply));
        o.insert("questions".into(), json!(Inbox::new(ws.inbox_dir()).pending()));
        o.insert("conversation".into(), json!({"total": items.len(), "offset": offset, "items": page}));
    }
    Ok(ToolOutput::Value(out))
}

fn project_inbox_answer(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: AnswerParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let inbox = Inbox::new(ws.inbox_dir());
    // An approval lets the builder do what the person is asked about (spend past the budget,
    // publish, run code), so only the person answers one. A request that has ended reports why
    // when answered below.
    if agent(ctx) && inbox.request_kind(&p.id)? == Some(RequestKind::Approval) {
        return Err(ToolError::new(ErrorCode::NoPermission, "An agent can't answer an approval: only the person allows what the builder asked for.")
            .with_remediation("Ask the person to answer it in the app (the project's inbox) or with the CLI. An agent may answer the builder's questions."));
    }
    let answer = Answer { choice: p.choice, text: p.text, allow: p.allow, always: p.always };
    let shown = match answer.allow {
        Some(true) if answer.always => "Always allowed".to_string(),
        Some(true) => "Allowed".to_string(),
        Some(false) => "Not allowed".to_string(),
        None => answer.as_text(),
    };
    inbox.answer_recorded(&ws, &p.id, &answer, &shown)?;
    Ok(ToolOutput::Value(json!({"answered": p.id, "shown": shown})))
}

fn project_play(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: PlayParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let mut app = ws.app_dir();
    if p.release {
        if p.part.is_some() {
            return Err(ToolError::invalid("Give `part` or `release`, not both: a release is started as a whole."));
        }
        let release = crate::releases::latest_or_why(&app)?;
        let Some(program) = release.program() else {
            return Err(if release.site().is_some() {
                ToolError::new(ErrorCode::NotSupported, "The release is a website.").with_remediation("Use project_preview with `release` to see it.")
            } else {
                ToolError::new(ErrorCode::NotFound, "The release has no program this computer can start.")
                    .with_remediation("Open its folder (project_open_folder with `release`): it may be for a phone, or have to be installed or unpacked first.")
            });
        };
        let log = crate::pins::play_log(&ws).with_file_name("play-release.log");
        return Ok(ToolOutput::Value(super::pin_tools::start_release(ctx, &release.dir, &log, p.another, program)?));
    }
    if let Some(part) = p.part.as_deref() {
        if !crate::outputs::runnable_parts(&app).iter().any(|r| r == part) {
            return Err(ToolError::invalid(format!("{part:?} isn't a part of this project that can be started."))
                .with_remediation("Name a folder right inside the project that has a program or an npm start script."));
        }
        app = app.join(part);
    }
    // A part starts its own way (a web part's server), even when it also holds a built page.
    if p.part.is_none() && crate::outputs::site_dir(&app).is_some() {
        return Err(ToolError::new(ErrorCode::NotSupported, "This project made a website.").with_remediation("Use project_preview to see it."));
    }
    let Some(part) = p.part.as_deref() else {
        let out = super::pin_tools::start(ctx, &app, &crate::pins::play_log(&ws), p.another, "the finished project")?;
        return Ok(ToolOutput::Value(out));
    };
    let log = crate::pins::play_log(&ws).with_file_name(format!("play-{part}.log"));
    let mut out = super::pin_tools::start(ctx, &app, &log, p.another, part)?;
    // A server says where it listens: wait a few seconds for the first local address it prints.
    if out["already_running"] != json!(true) {
        for _ in 0..16 {
            if let Some(url) = local_url(&crate::pins::tail(&log)) {
                out["url"] = json!(url);
                break;
            }
            if ctx.cancel.is_cancelled() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
    Ok(ToolOutput::Value(out))
}

fn project_preview(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: PreviewParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let app = ws.app_dir();
    // A release is its own site beside the project's: both can be open at once.
    let release = if p.release { Some(crate::releases::latest_or_why(&app)?) } else { None };
    let served = release.as_ref().map_or_else(|| ws.root.clone(), |r| r.dir.clone());
    let Some(site) = release.as_ref().map_or_else(|| crate::outputs::site_dir(&app), crate::releases::Release::site) else {
        let what = if p.release { "The release holds no website." } else { "There's no built website in this project yet." };
        return Err(ToolError::new(ErrorCode::NotFound, what).with_remediation("Finish a build first (rebuild); a game or app is started with project_play."));
    };
    let previews = match ctx.session.ext.get::<Previews>() {
        Some(p) => p,
        None => {
            let p = Arc::new(Previews::default());
            ctx.session.ext.insert(p.clone());
            p
        }
    };
    let url = {
        let mut map = previews.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(server) = map.get(&served) {
            server.url()
        } else {
            let server = product_craft_platform::serve::serve_dir(&site).map_err(|e| ToolError::io(site.display(), e))?;
            let url = server.url();
            map.insert(served.clone(), server);
            url
        }
    };
    if p.wait {
        ctx.report(None, format!("Serving {url} (stop to end)"));
        while !ctx.cancel.is_cancelled() {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        previews.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&served);
    }
    Ok(ToolOutput::Value(json!({"url": url, "site": site.display().to_string()})))
}

fn project_open_folder(_ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FolderParams = parse_params(params)?;
    let ws = open(&p.project)?;
    let dir = match p.doc.as_deref() {
        Some(doc) => doc_to_open(&ws.app_dir(), doc)?,
        None if p.release => crate::releases::latest_or_why(&ws.app_dir())?.dir,
        None => folder_to_open(&ws, p.app, p.pin)?,
    };
    product_craft_platform::open_path(&dir)?;
    Ok(ToolOutput::Value(json!({"opened": dir.display().to_string()})))
}

/// The first local web address in a program's output (`http://127.0.0.1:4310`).
fn local_url(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .map(|w| w.trim_end_matches(['.', ',', ')', '"', '\'']))
        .find(|w| ["http://localhost", "http://127.0.0.1", "http://0.0.0.0", "http://[::1]"].iter().any(|p| w.starts_with(p)))
        .map(|w| w.replace("0.0.0.0", "127.0.0.1"))
}

/// A doc `project_open_folder` opens: only Markdown under `.docs/`, the design and its folder, so the
/// call never starts a program.
fn doc_to_open(app: &std::path::Path, doc: &str) -> Result<PathBuf, ToolError> {
    let doc = doc.replace('\\', "/");
    let parts: Vec<&str> = doc.split('/').collect();
    let design = doc == crate::design::DIR || doc.rsplit_once('.').is_some_and(|(_, x)| crate::design::FILES.contains(&x));
    if parts.first() != Some(&".docs") || !(doc.ends_with(".md") || design) || parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return Err(ToolError::invalid(format!("{doc:?} isn't a doc: give a .md file or a design under .docs/.")));
    }
    let path = parts.iter().fold(app.to_path_buf(), |p, part| p.join(part));
    if !path.exists() {
        return Err(ToolError::new(ErrorCode::NotFound, format!("{} isn't there.", path.display())));
    }
    Ok(path)
}

/// The folder `project_open_folder` opens: the project, its app, or a pinned build's copy.
fn folder_to_open(ws: &Workspace, app: bool, pin: Option<u32>) -> Result<PathBuf, ToolError> {
    Ok(match (pin, app) {
        (Some(id), app) => {
            let pin = crate::pins::get(ws, id)?;
            if app { pin.app_dir(ws) } else { pin.dir(ws) }
        }
        (None, true) => ws.app_dir(),
        (None, false) => ws.root.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::TargetRef;
    use crate::{CallOptions, Caller, Engine};

    /// Only a Markdown file under .docs/ is opened as a doc, so the call can't start a program.
    #[test]
    fn a_servers_first_local_address_is_found_in_its_output() {
        assert_eq!(local_url("Phòng marketing: http://127.0.0.1:4310\nGET /").as_deref(), Some("http://127.0.0.1:4310"));
        assert_eq!(local_url("listening on http://0.0.0.0:3000.").as_deref(), Some("http://127.0.0.1:3000"));
        assert_eq!(local_url("see https://example.com"), None);
    }

    #[test]
    fn only_markdown_under_docs_opens_as_a_doc() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".docs").join("specs")).unwrap();
        std::fs::write(d.path().join(".docs").join("specs").join("a.md"), "x").unwrap();
        std::fs::write(d.path().join("run.md"), "x").unwrap();
        assert!(doc_to_open(d.path(), ".docs\\specs\\a.md").is_ok());
        for bad in ["run.md", ".docs/../run.md", ".docs/specs/a.exe", ".docs//specs/a.md", ".docs/missing.md"] {
            assert!(doc_to_open(d.path(), bad).is_err(), "{bad}");
        }
    }

    /// The project-list writers declare the effect that makes the app read the list again; tools
    /// that write inside a project without changing its `craft.json` don't hold the list back.
    #[test]
    fn project_list_writers_declare_the_project_effect() {
        let writers = [
            "project_rename",
            "project_duplicate",
            "project_delete",
            "project_questions_set",
            "project_approvals_set",
            "project_build_finish",
            "project_assets_budget",
            BUILD_BUDGET_TOOL,
            COMMAND_LIMIT_TOOL,
            "project_assets_allow",
            "project_architecture_approve",
            "project_architecture_answer",
        ];
        for spec in specs() {
            assert_eq!(spec.effects.contains(Effects::MUTATES_PROJECT), writers.contains(&spec.id), "{}", spec.id);
        }
    }

    /// #210: "enough now". A paused build becomes Ready, says so in its conversation, and keeps
    /// everything it had.
    #[test]
    fn a_build_called_done_is_ready_and_says_so() {
        use crate::workspace::{Status, Step};
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Site", "A website", TargetRef::None).unwrap();
        ws.set_status(Status::Stopped, "Paused.").unwrap();
        let e = Engine::new(crate::testing::session());
        let r = e.call("project_build_finish", json!({"project": ws.root}), CallOptions::new(Caller::Cli)).unwrap().to_json();
        assert_eq!(r["result"]["status"], "ready", "{r}");
        let ws = Workspace::open(&ws.root).unwrap();
        assert_eq!((ws.manifest.status, ws.manifest.note.as_str()), (Status::Ready, CALLED_DONE));
        let items = feed::load(&ws);
        assert!(
            matches!(items.as_slice(), [feed::FeedItem::User(a), feed::FeedItem::Step { step: Step::Done, text }] if a.text() == "A website" && text == CALLED_DONE),
            "{items:?}"
        );
        let err = e.call("project_build_finish", json!({"project": d.path().join("nope")}), CallOptions::new(Caller::Cli)).unwrap_err();
        assert!(err.message.contains("isn't a project folder"), "{err:?}");
    }

    #[test]
    fn list_show_and_answer_a_project_without_the_app() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Snake", "A snake game", TargetRef::None).unwrap();
        let q = Inbox::new(ws.inbox_dir()).post(RequestKind::Question, "Blue or red?", "", vec!["Blue".into(), "Red".into()], true, None).unwrap();
        let e = Engine::new(crate::testing::session());
        let call = |id: &str, p: Value| e.call(id, p, CallOptions::new(Caller::Cli)).map(|o| o.to_json()["result"].clone());

        let list = call("project_list", json!({"projects_dir": d.path()})).unwrap();
        assert_eq!(list["count"], 1);
        assert_eq!(list["projects"][0]["name"], "Snake");
        assert_eq!(list["projects"][0]["waiting"], 1);

        let show = call("project_show", json!({"project": ws.root})).unwrap();
        assert_eq!(show["questions"][0]["id"], q.as_str());
        assert_eq!(show["conversation"]["items"][0]["User"], "A snake game");

        let r = call("project_inbox_answer", json!({"project": ws.root, "id": q, "choice": "Blue"})).unwrap();
        assert_eq!(r["shown"], "Blue");
        assert!(Inbox::new(ws.inbox_dir()).pending().is_empty(), "answered");
        let again = call("project_inbox_answer", json!({"project": ws.root, "id": q, "choice": "Red"}));
        assert!(again.is_err(), "a question is answered once");
        assert!(call("project_show", json!({"project": d.path().join("nope")})).is_err());
    }

    /// An unreadable usage.json is said to be unknown, never shown as zeros.
    #[test]
    fn a_projects_unreadable_usage_is_unknown_not_zero() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Snake", "A snake game", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let show = || e.call("project_show", json!({"project": ws.root}), CallOptions::new(Caller::Cli)).unwrap().to_json()["result"].clone();

        let none = show();
        assert_eq!((none["usage_unreadable"].clone(), none["usage"]["cost_usd"].clone()), (json!(false), json!(0.0)), "{none}");
        assert!(none.get("usage_note").is_none());

        std::fs::write(ws.root.join(USAGE_FILE), b"{ not json").unwrap();
        let bad = show();
        assert_eq!(bad["usage_unreadable"], true, "{bad}");
        assert!(bad["usage"].is_null(), "no zeros stand in for it: {bad}");
        assert!(bad["usage_note"].as_str().unwrap().contains("isn't known"));
        let list = e.call("project_list", json!({"projects_dir": d.path()}), CallOptions::new(Caller::Cli)).unwrap().to_json();
        assert_eq!(list["result"]["projects"][0]["usage_unreadable"], true);

        assert!(bad["usage_note"].as_str().unwrap().contains(USAGE_RESET_TOOL));

        // Set aside, it's counted again, and said to leave out what came before.
        let reset = e.call(USAGE_RESET_TOOL, json!({"project": ws.root}), CallOptions::new(Caller::Cli)).unwrap().to_json()["result"].clone();
        assert_eq!(reset["usage"]["restarted"], true, "{reset}");
        assert!(ws.root.join(crate::workspace::USAGE_SET_ASIDE).is_file());
        let counted = show();
        assert_eq!((counted["usage_unreadable"].clone(), counted["usage"]["restarted"].clone()), (json!(false), json!(true)), "{counted}");
        let readable = e.call(USAGE_RESET_TOOL, json!({"project": ws.root}), CallOptions::new(Caller::Cli)).unwrap_err();
        assert!(readable.message.contains("can be read"), "{readable:?}");

        std::fs::write(ws.root.join(USAGE_FILE), br#"{"version":1,"cost_usd":2.5,"priced":true}"#).unwrap();
        let known = show();
        assert_eq!((known["usage_unreadable"].clone(), known["usage"]["cost_usd"].clone()), (json!(false), json!(2.5)), "{known}");
    }

    /// CLI and MCP see the latest run's tally through project_show, so the line isn't app-only.
    #[test]
    fn a_projects_last_run_is_shown_to_cli_and_mcp() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Snake", "A snake game", TargetRef::None).unwrap();
        std::fs::write(
            ws.root.join(USAGE_FILE),
            br#"{"version":3,"input_tokens":17,"output_tokens":9,"last_run":{"turns":1,"input_tokens":17,"output_tokens":9,"tokens_incomplete":false,"cost_usd":0.25,"api_billed_usd":0.25,"priced":true,"unpriced":false}}"#,
        )
        .unwrap();
        let e = Engine::new(crate::testing::session());
        let show = e.call("project_show", json!({"project": ws.root}), CallOptions::new(Caller::Cli)).unwrap().to_json()["result"].clone();
        assert_eq!((show["usage"]["last_run"]["turns"].as_u64(), show["usage"]["last_run"]["input_tokens"].as_u64()), (Some(1), Some(17)), "{show}");
    }

    #[test]
    fn only_the_person_approves_a_features_spec() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let call = |id: &str, by: Caller, p: Value| e.call(id, p, CallOptions::new(by)).map(|o| o.to_json()["result"].clone());
        call("project_feature_add", Caller::Agent, json!({"project": ws.root, "title": "Checkout"})).unwrap();
        let named = json!({"project": ws.root, "feature": "checkout"});
        assert!(call("project_feature_approve", Caller::Agent, named.clone()).is_err(), "an agent can't approve");
        assert!(call("project_feature_approve", Caller::Mcp, named.clone()).is_err(), "nor an MCP client");
        assert_eq!(call("project_feature_approve", Caller::Cli, named.clone()).unwrap()["feature"]["status"], "approved");
        assert_eq!(call("project_feature_study", Caller::Agent, named).unwrap()["feature"]["status"], "draft");
        assert_eq!(call("project_features_list", Caller::Cli, json!({"project": ws.root})).unwrap()["count"], 1);
    }

    #[test]
    fn only_the_person_decides_on_the_architecture_and_a_builder_cannot_write_over_it() {
        use crate::tools::interaction_tools::{Decision, decide};
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        let file = ws.app_dir().join(".docs").join("architecture.md");
        product_craft_platform::write_atomic(&file, b"## Parts\n- src/: all. Uses: nothing\n\n## Libraries\n- none\n").unwrap();
        let e = Engine::new(crate::testing::session());
        let call = |id: &str, by: Caller, p: Value| e.call(id, p, CallOptions::new(by)).map(|o| o.to_json()["result"].clone());
        let named = json!({"project": ws.root});
        let seen = call("project_architecture_show", Caller::Agent, named.clone()).unwrap();
        assert_eq!(seen["architecture"]["status"], "needs_approval");
        let write = json!({"file_path": file.display().to_string()});
        assert_eq!(decide(Some(&ws), "Write", &write), Decision::Allow, "nobody approved it yet");
        let approval = json!({"project": ws.root, "digest": seen["architecture"]["digest"]});
        let answer = json!({"project": ws.root, "feature": "cart", "accept": true});
        for by in [Caller::Agent, Caller::Mcp] {
            for (id, p) in [("project_architecture_approve", &approval), ("project_architecture_restore", &named), ("project_architecture_answer", &answer)] {
                assert_eq!(call(id, by, p.clone()).unwrap_err().code, ErrorCode::NoPermission, "{id} by {by:?}");
            }
        }
        assert_eq!(call("project_architecture_approve", Caller::Cli, approval).unwrap()["architecture"]["status"], "approved");
        let ws = Workspace::open(&ws.root).unwrap();
        for path in [file.display().to_string(), "app/.docs/architecture.md".into(), ".docs/../.docs/architecture.md".into()] {
            let asked = decide(Some(&ws), "Edit", &json!({"file_path": path}));
            assert!(matches!(&asked, Decision::Deny(why) if why.contains(".docs/architecture-changes/")), "{path}: {asked:?}");
        }
        let change = ws.app_dir().join(".docs/architecture-changes/cart.md").display().to_string();
        assert_eq!(decide(Some(&ws), "Write", &json!({"file_path": change})), Decision::Allow);
        // A spec is the builder's to write until the person approved it.
        let cart = crate::features::add(&ws.app_dir(), "Cart", None).unwrap();
        let edit = json!({"file_path": cart.path.display().to_string()});
        assert_eq!(decide(Some(&ws), "Edit", &edit), Decision::Allow);
        crate::features::set_status(&cart, crate::features::FeatureStatus::Building, false).unwrap();
        assert!(matches!(decide(Some(&ws), "Edit", &edit), Decision::Deny(why) if why.contains(".docs/specs/cart.md")));
        // Its case files are part of what was approved.
        let cases = json!({"file_path": ws.app_dir().join(".docs/specs/cart/buttons.md").display().to_string()});
        assert!(matches!(decide(Some(&ws), "Write", &cases), Decision::Deny(_)));
        // Nor does it write the pictures its screens are compared with.
        let picture = json!({"file_path": ws.app_dir().join(".docs/design/cart/Basket.png").display().to_string()});
        assert_eq!(decide(Some(&ws), "Write", &picture), Decision::Allow);
        crate::features::set_reference(&cart, ".docs/design/cart/", crate::features::RefKind::Layout, "Cart").unwrap();
        assert!(matches!(decide(Some(&ws), "Write", &picture), Decision::Deny(why) if why.contains(".docs/tests/shots/cart/")));
    }

    #[test]
    fn a_projects_asset_budget_is_read_and_set() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let call = |p: Value| e.call("project_assets_budget", p, CallOptions::new(Caller::Cli)).map(|o| o.to_json()["result"].clone());
        assert_eq!(call(json!({"project": ws.root})).unwrap()["budget_usd"], 5.0);
        assert_eq!(call(json!({"project": ws.root, "budget_usd": 12.5})).unwrap()["budget_usd"], 12.5);
        assert_eq!(Workspace::open(&ws.root).unwrap().manifest.asset_budget_usd, 12.5);
        assert!(call(json!({"project": ws.root, "budget_usd": -1})).is_err());
        // #1825: a model wrote the number as text; it is read as the number it is, not refused.
        assert_eq!(call(json!({"project": ws.root, "budget_usd": "7.5"})).unwrap()["budget_usd"], 7.5);
    }

    /// #504: the plan card is folded by a tool too (the app's button calls it), and says whether
    /// it folded anything.
    #[test]
    fn a_plan_is_folded_by_its_tool_and_says_whether_it_did() {
        use crate::feed::{FeedItem, PlanStep, load_for_write, save, visible_plan};
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let steps = vec![PlanStep { text: "Lay out".into(), doing: "Laying out".into(), status: crate::feed::PlanStatus::Todo }];
        let mut items = load_for_write(&ws);
        items.push(FeedItem::Plan(steps));
        save(&ws.root, &mut items).unwrap();
        let e = Engine::new(crate::testing::session());
        let fold = || e.call("project_plan_fold", json!({"project": ws.root}), CallOptions::new(Caller::Cli)).map(|o| o.to_json()["result"]["folded"].clone());
        assert_eq!(fold().unwrap(), true);
        assert!(visible_plan(&crate::feed::load(&ws)).is_none());
        assert_eq!(fold().unwrap(), false, "already folded");
    }

    #[test]
    fn a_project_generates_assets_only_once_allowed() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let call = |p: Value| e.call("project_assets_allow", p, CallOptions::new(Caller::Cli)).map(|o| o.to_json()["result"].clone());
        assert_eq!(call(json!({"project": ws.root})).unwrap()["generate_assets"], false, "off until the person turns it on");
        assert_eq!(call(json!({"project": ws.root, "allow": true})).unwrap()["generate_assets"], true);
        assert!(Workspace::open(&ws.root).unwrap().manifest.generate_assets, "saved with the project");
        assert_eq!(call(json!({"project": ws.root, "allow": false})).unwrap()["generate_assets"], false);
        assert!(call(json!({"project": ws.root, "allow": "yes"})).is_err());
    }

    /// An approval is the person's to give: an agent (over MCP, or a CLI a builder runs) can't
    /// answer one, though it may answer a question; the person can answer either.
    #[test]
    fn only_the_person_answers_an_approval() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let inbox = Inbox::new(ws.inbox_dir());
        let e = Engine::new(crate::testing::session());
        let answer = |caller, id: &str, p: Value| {
            let mut p = p;
            p["project"] = json!(ws.root);
            p["id"] = json!(id);
            e.call("project_inbox_answer", p, CallOptions::new(caller))
        };
        for caller in [Caller::Mcp, Caller::Agent] {
            let approval = inbox.post(RequestKind::Approval, "Run `npm publish`", "", vec![], false, Some("publish".into())).unwrap();
            let refused = answer(caller, &approval, json!({"allow": true})).unwrap_err();
            assert_eq!(refused.code, ErrorCode::NoPermission, "{caller:?}: {refused:?}");
            assert!(inbox.pending().iter().any(|r| r.id == approval), "{caller:?}: the approval still waits");
            let question = inbox.post(RequestKind::Question, "Blue or red?", "", vec!["Blue".into()], true, None).unwrap();
            assert!(answer(caller, &question, json!({"choice": "Blue"})).is_ok(), "{caller:?} may answer a question");
            // The person answers the approval.
            assert!(answer(Caller::Cli, &approval, json!({"allow": true})).is_ok());
            assert!(inbox.pending().is_empty());
        }
    }

    /// What a project may spend on generated assets is the person's to loosen: an agent may read
    /// it, lower the budget and turn generation off, never the other way.
    #[test]
    fn an_agent_may_only_tighten_asset_spending() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let call = |caller, id: &str, p: Value| e.call(id, p, CallOptions::new(caller));
        let saved = || Workspace::open(&ws.root).unwrap().manifest;
        for caller in [Caller::Mcp, Caller::Agent] {
            let before = saved().asset_budget_usd;
            let raised = call(caller, "project_assets_budget", json!({"project": ws.root, "budget_usd": before + 10.0})).unwrap_err();
            assert_eq!(raised.code, ErrorCode::NoPermission, "{caller:?}: {raised:?}");
            assert_eq!(saved().asset_budget_usd, before, "{caller:?}: unchanged");
            assert!(call(caller, "project_assets_budget", json!({"project": ws.root, "budget_usd": before / 2.0})).is_ok());
            assert!(saved().asset_budget_usd < before, "{caller:?} may lower it");

            assert!(!saved().generate_assets);
            let on = call(caller, "project_assets_allow", json!({"project": ws.root, "allow": true})).unwrap_err();
            assert_eq!(on.code, ErrorCode::NoPermission, "{caller:?}: {on:?}");
            assert!(!saved().generate_assets, "{caller:?}: still off");
            // The person turns it on and raises the budget again; the agent may turn it off.
            call(Caller::Cli, "project_assets_allow", json!({"project": ws.root, "allow": true})).unwrap();
            call(Caller::Cli, "project_assets_budget", json!({"project": ws.root, "budget_usd": before})).unwrap();
            assert!(call(caller, "project_assets_allow", json!({"project": ws.root, "allow": false})).is_ok());
            assert!(!saved().generate_assets, "{caller:?} may turn it off");
        }
    }

    /// #399: the person raises, lowers and removes a project's build spending limit; an agent may
    /// read and lower it, never raise or remove it (no limit is the most a build may spend).
    #[test]
    fn only_the_person_raises_or_removes_the_build_spending_limit() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let call = |caller, p: Value| e.call(BUILD_BUDGET_TOOL, p, CallOptions::new(caller)).map(|o| o.to_json()["result"].clone());
        let saved = || Workspace::open(&ws.root).unwrap().manifest.build_budget();
        let project = json!(ws.root);
        call(Caller::Cli, json!({"project": project, "budget_usd": 10.0})).unwrap();
        call(Caller::Cli, json!({"project": project, "budget_usd": 20.0})).unwrap();
        assert!(saved() > Some(10.0), "the person raises it");
        assert_eq!(call(Caller::Cli, json!({"project": project, "budget_usd": 5.0})).unwrap()["budget_usd"], 5.0, "and lowers it");
        for caller in [Caller::Mcp, Caller::Agent] {
            let before = saved();
            for p in [json!({"project": project, "budget_usd": 50.0}), json!({"project": project, "no_limit": true})] {
                let refused = call(caller, p.clone()).unwrap_err();
                assert_eq!(refused.code, ErrorCode::NoPermission, "{caller:?} {p}: {refused:?}");
                assert_eq!(saved(), before, "{caller:?} {p}: unchanged");
            }
            assert!(call(caller, json!({"project": project, "budget_usd": 2.0})).is_ok());
            assert!(saved() < before, "{caller:?} may lower it");
            assert!(call(caller, json!({"project": project})).is_ok(), "{caller:?} may read it");
            call(Caller::Cli, json!({"project": project, "budget_usd": 5.0})).unwrap();
        }
        let read = call(Caller::Cli, json!({"project": project, "no_limit": true})).unwrap();
        assert_eq!((saved(), read["budget_usd"].clone()), (None, Value::Null), "the person removes it");
        assert!(call(Caller::Cli, json!({"project": project, "budget_usd": 5.0, "no_limit": true})).is_err(), "not both");
    }

    /// #2429: the person raises, lowers and clears a project's own command limit; an agent may
    /// read and lower the limit in effect, never raise it, also not by going back to a higher
    /// Settings value.
    #[test]
    fn only_the_person_raises_a_projects_command_limit() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        e.session().settings.build.command_limit_minutes = 120;
        let call = |caller, p: Value| e.call(COMMAND_LIMIT_TOOL, p, CallOptions::new(caller)).map(|o| o.to_json()["result"].clone());
        let saved = || Workspace::open(&ws.root).unwrap().manifest.command_limit_minutes;
        let project = json!(ws.root);
        call(Caller::Cli, json!({"project": project, "minutes": 30})).unwrap();
        call(Caller::Cli, json!({"project": project, "minutes": 240})).unwrap();
        assert!(saved() > Some(30), "the person raises it");
        let lowered = call(Caller::Cli, json!({"project": project, "minutes": 60})).unwrap();
        assert!(lowered["in_effect_minutes"].as_u64() < lowered["settings_minutes"].as_u64(), "and lowers it below Settings: {lowered}");
        for caller in [Caller::Mcp, Caller::Agent] {
            let before = saved();
            for p in [json!({"project": project, "minutes": 90}), json!({"project": project, "from_settings": true})] {
                let refused = call(caller, p.clone()).unwrap_err();
                assert_eq!(refused.code, ErrorCode::NoPermission, "{caller:?} {p}: {refused:?}");
                assert_eq!(saved(), before, "{caller:?} {p}: unchanged");
            }
            assert!(call(caller, json!({"project": project, "minutes": 10})).is_ok());
            assert!(saved() < before, "{caller:?} may lower it");
            assert!(call(caller, json!({"project": project})).is_ok(), "{caller:?} may read it");
            call(Caller::Cli, json!({"project": project, "minutes": 60})).unwrap();
        }
        let back = call(Caller::Cli, json!({"project": project, "from_settings": true})).unwrap();
        assert_eq!((saved(), &back["in_effect_minutes"]), (None, &back["settings_minutes"]), "the person goes back to Settings");
        call(Caller::Cli, json!({"project": project, "minutes": 480})).unwrap();
        assert!(call(Caller::Agent, json!({"project": project, "from_settings": true})).is_ok(), "going back to a lower Settings value lowers it");
        assert!(call(Caller::Cli, json!({"project": project, "minutes": 0})).is_err(), "at least a minute");
        assert!(call(Caller::Cli, json!({"project": project, "minutes": 5, "from_settings": true})).is_err(), "not both");
    }

    /// The Settings a long-lived agent session loaded may be out of date: its change to a
    /// project's command limit is held against the Settings saved now as well, either way round,
    /// and refused when those can't be read.
    #[test]
    fn stale_settings_dont_let_an_agent_raise_a_projects_command_limit() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Game", "A game", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let config = e.session().config_dir().join("config.toml");
        let save = |minutes: u32| std::fs::write(&config, format!("[build]\ncommand_limit_minutes = {minutes}\n")).unwrap();
        let call = |caller, p: Value| e.call(COMMAND_LIMIT_TOOL, p, CallOptions::new(caller)).map(|o| o.to_json()["result"].clone());
        let saved = || Workspace::open(&ws.root).unwrap().manifest.command_limit_minutes;
        let project = json!(ws.root);
        let refused = |r: Result<Value, ToolError>| r.is_err_and(|e| e.code == ErrorCode::NoPermission);
        // Loaded at 10, since saved at 120: going back to Settings would give a new run 120.
        e.session().settings.build.command_limit_minutes = 10;
        save(120);
        call(Caller::Cli, json!({"project": project, "minutes": 30})).unwrap();
        assert!(refused(call(Caller::Agent, json!({"project": project, "from_settings": true}))));
        assert_eq!(saved(), Some(30), "kept");
        // Loaded at 120, since saved at 10: 60 would raise a new run's ceiling from 10.
        e.session().settings.build.command_limit_minutes = 120;
        save(10);
        call(Caller::Cli, json!({"project": project, "from_settings": true})).unwrap();
        assert!(refused(call(Caller::Agent, json!({"project": project, "minutes": 60}))));
        assert_eq!(saved(), None, "kept");
        assert!(call(Caller::Agent, json!({"project": project, "minutes": 5})).is_ok(), "lower than both may be set");
        // Saved settings that can't be read can't be checked.
        std::fs::write(&config, "not = [toml").unwrap();
        assert!(refused(call(Caller::Agent, json!({"project": project, "minutes": 1}))));
        assert!(call(Caller::Cli, json!({"project": project, "minutes": 1})).is_ok(), "the person still can");
    }

    #[test]
    fn a_built_site_is_previewed_and_nothing_to_play_says_so() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Site", "A page", TargetRef::None).unwrap();
        let e = Engine::new(crate::testing::session());
        let granted = || CallOptions::new(Caller::Cli).with_consent(crate::Consent::Granted);
        let call = |id: &str, p: Value| e.call(id, p, granted()).map(|o| o.to_json()["result"].clone());
        assert!(call("project_preview", json!({"project": ws.root})).is_err(), "nothing built yet");
        assert!(call("project_play", json!({"project": ws.root})).is_err(), "nothing to start yet");
        std::fs::create_dir_all(ws.app_dir().join("dist")).unwrap();
        std::fs::write(ws.app_dir().join("dist").join("index.html"), b"<h1>hi</h1>").unwrap();
        let first = call("project_preview", json!({"project": ws.root})).unwrap();
        let url = first["url"].as_str().unwrap().to_string();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert_eq!(call("project_preview", json!({"project": ws.root})).unwrap()["url"], url.as_str(), "one server per project");
        let err = call("project_play", json!({"project": ws.root})).unwrap_err();
        assert!(err.remediation.unwrap_or_default().contains("project_preview"));
        // Playing runs the builder's code: refused without consent.
        assert!(e.call("project_play", json!({"project": ws.root}), CallOptions::new(Caller::Mcp)).is_err());
    }

    #[test]
    fn a_pinned_builds_folder_is_opened_from_its_project() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Snake", "A snake game", TargetRef::None).unwrap();
        let pin = ws.root.join(crate::pins::PINNED).join("7");
        std::fs::create_dir_all(pin.join("app")).unwrap();
        std::fs::write(pin.join(crate::pins::PIN_FILE), r#"{"version":1,"id":7,"name":"Pinned","mode":"frozen","created_ms":0}"#).unwrap();
        assert_eq!(folder_to_open(&ws, false, Some(7)).unwrap(), pin);
        assert_eq!(folder_to_open(&ws, true, Some(7)).unwrap(), pin.join("app"));
        assert_eq!(folder_to_open(&ws, false, None).unwrap(), ws.root);
        assert_eq!(folder_to_open(&ws, true, None).unwrap(), ws.app_dir());
        assert!(folder_to_open(&ws, false, Some(8)).is_err(), "no such pin");
    }
}
