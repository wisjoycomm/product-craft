//! `setup`, `doctor`, `uninstall`.

use crate::output::Format;
use crate::{Io, fail};
use clap::Args;
use product_craft_setup::{ActionKind, CheckStatus, DoctorRequest, PlanRequest};
use serde_json::{Value, json};

#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Show what would change without writing anything.
    #[arg(long)]
    pub dry_run: bool,
    /// Client to configure (repeatable): claude_code, codex, cursor, …
    #[arg(long = "client")]
    pub clients: Vec<String>,
    /// Configure every detected client.
    #[arg(long)]
    pub all_detected: bool,
    /// Apply without asking.
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Don't install the skill.
    #[arg(long)]
    pub no_skill: bool,
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// The project folder whose agents get instructions (its AGENTS.md). Default: this folder,
    /// when it holds a Product Craft project.
    pub folder: Option<std::path::PathBuf>,
    /// Apply each step without asking.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct DoctorArgs {
    /// Only check these clients (repeatable).
    #[arg(long = "client")]
    pub clients: Vec<String>,
}

#[derive(Debug, Args)]
pub struct UninstallArgs {}

fn human(f: Format) -> bool {
    matches!(f, Format::Text | Format::Md)
}

fn confirm(io: &mut Io<'_>, context: &crate::Context, question: &str) -> bool {
    if !context.can_ask() {
        return false;
    }
    errp!(io, "{question} [y/N] ");
    matches!(context.read_line().trim(), "y" | "Y" | "yes")
}

fn print_plan(io: &mut Io<'_>, plan: &product_craft_setup::Plan) {
    io.line(&format!("Register: {}", plan.command.join(" ")));
    for a in &plan.actions {
        let v = serde_json::to_value(a).unwrap_or(Value::Null);
        io.line(&format!("[{}] {} — {}", v["action"].as_str().unwrap_or_default(), a.display, v["path"].as_str().unwrap_or_default()));
        if let Some(r) = v["reason"].as_str() {
            io.line(&format!("    {r}"));
        }
        if let Some(r) = v["remediation"].as_str() {
            io.line(&format!("    → {r}"));
        }
        if matches!(a.action, ActionKind::Create | ActionKind::Update) {
            for l in v["preview"].as_str().unwrap_or_default().lines() {
                io.line(&format!("    {l}"));
            }
        }
    }
    for s in &plan.skills {
        let v = serde_json::to_value(s).unwrap_or(Value::Null);
        io.line(&format!("[skill] {}", v["dir"].as_str().unwrap_or_default()));
    }
    for n in &plan.notes {
        io.line(&format!("note: {n}"));
    }
}

fn print_report(io: &mut Io<'_>, report: &product_craft_setup::ApplyReport) {
    for r in &report.results {
        let v = serde_json::to_value(r).unwrap_or(Value::Null);
        io.line(&format!(
            "[{}] {} {}",
            v["outcome"].as_str().unwrap_or_default(),
            v["client"].as_str().unwrap_or_default(),
            v["error"].as_str().unwrap_or_default()
        ));
    }
    io.line(&format!("status: {}", report.status));
    if !report.restart.is_empty() {
        io.line(&format!("Restart {} to load Product Craft.", report.restart.join(", ")));
    }
}

/// Where the newest Product Craft is installed from.
const FROM_GIT: &str = concat!("cargo install --locked --git ", env!("CARGO_PKG_REPOSITORY"), " product-craft-cli product-craft");

/// `init`: the guided setup, one step at a time, each shown before it is asked for. It prints
/// text whatever the format: it is a conversation with the person at the terminal.
// ponytail: plain questions on the terminal, no full-screen interface and no download of its own
// (a running program can't be replaced on Windows): `cargo install --git` gets and updates it.
pub fn init(io: &mut Io<'_>, context: &crate::Context, a: &InitArgs) -> i32 {
    let mut failed = false;
    let ask = |io: &mut Io<'_>, question: &str| {
        let yes = a.yes || confirm(io, context, question);
        if !yes {
            io.line("Skipped. Run it again to be asked again, or with --yes to apply without asking.");
        }
        yes
    };
    io.line(&format!("Product Craft {}: setup in three steps.", env!("CARGO_PKG_VERSION")));

    io.line("\n1 of 3  This program");
    match product_craft_platform::which(&product_craft_platform::cli_file_name()) {
        Some(p) => io.line(&format!("[ok] product-craft-cli is on your PATH: {}", p.display())),
        None => io.line("[missing] product-craft-cli isn't on your PATH, so an agent in a terminal can't call it by name."),
    }
    io.line(&format!("To install it there, and to update it later, from git:\n    {FROM_GIT}"));

    io.line("\n2 of 3  Your coding-agent apps: the tool server and the skill");
    let plan = context
        .mcp_command()
        .and_then(|command| product_craft_setup::plan(&context.host(), &PlanRequest { clients: Vec::new(), all_detected: true, command, include_skill: true }));
    match plan {
        Err(e) => {
            failed = true;
            io.line(&format!("[FAIL] {}{}", e.message, e.remediation.map(|r| format!("\n       → {r}")).unwrap_or_default()));
        }
        Ok(plan) => {
            print_plan(io, &plan);
            if plan.blocked {
                failed = true;
                io.line("[FAIL] One of these files can't be changed safely, so nothing is written. Put it right as it says above.");
            } else if plan.actions.is_empty() {
                io.line("[missing] No coding-agent app was found on this computer. Install one (Claude Code, Codex, …), sign in, and run this again.");
            } else if plan.change_count() == 0 {
                io.line("[ok] Nothing to change.");
            } else if ask(io, &format!("Apply these {} changes?", plan.change_count())) {
                let report = product_craft_setup::apply(&plan);
                print_report(io, &report);
                failed |= !matches!(report.status, "configured" | "unchanged");
            }
        }
    }

    io.line("\n3 of 3  A project's instructions for agents: AGENTS.md");
    let manifest = product_craft_engine::workspace::MANIFEST;
    let folder = a.folder.clone().or_else(|| std::env::current_dir().ok().filter(|d| d.join(manifest).is_file()));
    match folder {
        None => io.line("No project here. Run `product-craft-cli init <folder>` with a project's folder to write its AGENTS.md."),
        Some(folder) if !folder.is_dir() => {
            failed = true;
            io.line(&format!("[FAIL] {} isn't a folder.", folder.display()));
        }
        Some(folder) => {
            io.line(&format!("Folder: {}", folder.display()));
            if !folder.join(manifest).is_file() {
                io.line(&format!(
                    "note: no Product Craft project here yet (no {manifest}). Make one with `product-craft-cli project-create --project-folder <folder>`."
                ));
            }
            io.line("AGENTS.md gets a marked block that says how to check, build and test with Product Craft, and CLAUDE.md a line that reads it. Your own lines stay.");
            if ask(io, "Write them?") {
                match product_craft_setup::skill::write_agents(&folder) {
                    Ok(written) if written.is_empty() => io.line("[ok] Already current."),
                    Ok(written) => {
                        for p in &written {
                            io.line(&format!("[written] {}", p.display()));
                        }
                        io.line("Commit them, so each worktree of this project has them.");
                    }
                    Err(e) => {
                        failed = true;
                        io.line(&format!("[FAIL] {}{}", e.message, e.remediation.map(|r| format!("\n       → {r}")).unwrap_or_default()));
                    }
                }
            }
        }
    }

    io.line("\nNext: `product-craft-cli doctor` checks the install, and in a project's folder:");
    io.line("    product-craft-cli --format text project-readiness-check --project .");
    i32::from(failed)
}

pub fn setup(io: &mut Io<'_>, context: &crate::Context, a: &SetupArgs, f: Format) -> i32 {
    let host = context.host();
    let command = match context.mcp_command() {
        Ok(c) => c,
        Err(e) => return fail(io, &e, f),
    };
    let req = PlanRequest { clients: a.clients.clone(), all_detected: a.all_detected, command, include_skill: !a.no_skill };
    let plan = match product_craft_setup::plan(&host, &req) {
        Ok(p) => p,
        Err(e) => return fail(io, &e, f),
    };
    let status = if plan.blocked {
        "blocked"
    } else if a.dry_run {
        "planned"
    } else if plan.change_count() == 0 {
        "unchanged"
    } else {
        ""
    };
    if !status.is_empty() {
        if human(f) {
            print_plan(io, &plan);
            io.line(&format!("status: {status}"));
        } else {
            io.emit(&json!({"status": status, "plan": plan}), f);
        }
        return if plan.blocked { 1 } else { 0 };
    }
    let approved = a.yes || {
        if human(f) {
            print_plan(io, &plan);
        }
        confirm(io, context, &format!("Apply these {} changes?", plan.change_count()))
    };
    if !approved {
        if human(f) {
            io.line("status: needs_confirmation (re-run with --yes to apply)");
        } else {
            io.emit(&json!({"status": "needs_confirmation", "plan": plan}), f);
        }
        return 1;
    }
    let report = product_craft_setup::apply(&plan);
    if human(f) {
        print_report(io, &report);
    } else {
        io.emit(&serde_json::to_value(&report).unwrap_or(Value::Null), f);
    }
    if matches!(report.status, "configured" | "unchanged") { 0 } else { 1 }
}

pub fn doctor(io: &mut Io<'_>, context: &crate::Context, a: &DoctorArgs, f: Format) -> i32 {
    let host = context.host();
    let req = DoctorRequest { clients: a.clients.clone(), extra: crate::ai_cmd::doctor_checks(context), ..DoctorRequest::default() };
    let report = product_craft_setup::doctor(&host, &req);
    if human(f) {
        for c in &report.checks {
            let st = match c.status {
                CheckStatus::Ok => "ok",
                CheckStatus::Warn => "warn",
                CheckStatus::Fail => "FAIL",
                CheckStatus::Info => "info",
            };
            io.line(&format!("[{st}] {}: {}", c.name, c.message));
            if let Some(r) = &c.remediation {
                io.line(&format!("       → {r}"));
            }
        }
        io.line(if report.healthy { "healthy" } else { "problems found" });
    } else {
        io.emit(&serde_json::to_value(&report).unwrap_or(Value::Null), f);
    }
    if report.healthy { 0 } else { 1 }
}

pub fn uninstall(io: &mut Io<'_>, context: &crate::Context, _a: &UninstallArgs, f: Format) -> i32 {
    let report = product_craft_setup::uninstall(&context.host());
    // Coding-agent sessions a build left running when the app was killed, which the agent's own
    // service would otherwise resume after we're gone (#1115).
    let logs = product_craft_ai::failure_log::dir_in(&context.config_dir());
    let sessions = product_craft_ai::cli_agents::unfinished::sweep(
        &product_craft_ai::cli_agents::unfinished::dir_in(&logs),
        &product_craft_ai::cli_agents::adapters::AgentAdapters::default(),
    );
    let mut v = serde_json::to_value(&report).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.insert("unfinished_sessions".into(), json!(sessions));
    }
    if human(f) {
        for s in &sessions {
            io.line(s);
        }
        for r in &report.removed_entries {
            let e = serde_json::to_value(r).unwrap_or(Value::Null);
            io.line(&format!("removed {} ({})", e["client"].as_str().unwrap_or_default(), e["path"].as_str().unwrap_or_default()));
        }
        for p in &report.removed_skill_files {
            io.line(&format!("removed {}", p.display()));
        }
        for b in &report.blocking {
            io.line(&format!("blocked by {}: {}", b.display, b.reason.as_deref().unwrap_or("its config can't be changed safely")));
            if let Some(fix) = &b.remediation {
                io.line(&format!("  {fix}"));
            }
        }
        io.line(&format!("status: {}", report.status));
    } else {
        io.emit(&v, f);
    }
    if matches!(report.status, "removed" | "nothing_to_remove") { 0 } else { 1 }
}
