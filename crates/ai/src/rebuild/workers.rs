//! Who does which work: each kind of work (planning, review, screens, server, tooling) goes to the
//! AI best at it. The person chooses in Settings (`ai.roles`, by the work's key); until they do, an
//! AI is suggested by what it's known to be good at. A feature's spec names its kind of work
//! (`area:`), and may name its own builder (`builder:`), which wins.

use crate::{AiConfig, BackendEntry, BackendKind};
use product_craft_engine::architecture;
use product_craft_engine::features::{self, Feature, FeatureStatus};
use product_craft_engine::tool::{Ctx, Effects, Requires, ToolOutput, ToolSpec, Toolset, parse_params, schema_of};
use product_craft_engine::workspace::Workspace;
use product_craft_evidence::ToolError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The kinds of work, by key, with what each covers. `reviewer` is the review role.
pub const WORKS: &[(&str, &str)] = &[
    ("planner", "Studying a project: writing its docs and specs"),
    ("reviewer", "Reviewing docs and specs against the code, and what each build changed"),
    ("frontend", "Screens, pages and what people click"),
    ("backend", "Server, data and the logic behind it"),
    ("infra", "Building, deploying, scripts and tooling"),
    ("tester", "Testing a built feature as a person would: running it, clicking through it, comparing its screens"),
];

/// What each kind of work suits, matched in an AI's name and model: the first match wins.
// ponytail: a fixed list of known strengths; let the person tag their own AIs when this guesses wrong.
const STRENGTHS: &[(&str, &[&str])] = &[
    ("planner", &["opus", "fable"]),
    ("reviewer", &["opus", "codex", "gpt"]),
    ("frontend", &["codex", "gpt"]),
    ("backend", &["sonnet"]),
    ("infra", &["sonnet", "haiku"]),
    ("tester", &["sonnet"]),
];

/// One kind of work and who does it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Worker {
    pub work: String,
    pub covers: String,
    /// The AI that does it; None: the project's builder.
    pub backend: Option<String>,
    /// The person chose it, rather than it being suggested.
    pub chosen: bool,
}

/// Coding agents that can build and be held to reading: the ones work goes to.
fn agents(cfg: &AiConfig) -> impl Iterator<Item = &BackendEntry> {
    cfg.backends.iter().filter(|b| b.config.enabled && b.config.kind == BackendKind::AgentCli)
}

/// Who does `work`: the person's choice while it's enabled, else the agent its strengths suggest.
pub fn worker(cfg: &AiConfig, work: &str) -> Option<(BackendEntry, bool)> {
    if let Some(b) = cfg.roles.get(work).and_then(|n| cfg.get(n)).filter(|b| b.config.enabled) {
        return Some((b.clone(), true));
    }
    let wanted = STRENGTHS.iter().find(|(w, _)| *w == work)?.1;
    let text = |b: &BackendEntry| format!("{} {} {}", b.config.name, b.config.model, b.options.cli_model.as_deref().unwrap_or_default()).to_lowercase();
    wanted.iter().find_map(|w| agents(cfg).find(|b| text(b).contains(w))).map(|b| (b.clone(), false))
}

/// The coding agents that take over when the one at work can't go on: those in the fallback chain
/// (Settings → AI) first, then the other enabled ones, in their listed order.
pub fn standby(cfg: &AiConfig) -> Vec<BackendEntry> {
    let chained = cfg.fallback_chain.iter().filter_map(|n| cfg.get(n));
    let mut out: Vec<BackendEntry> = Vec::new();
    for b in chained.chain(agents(cfg)).filter(|b| b.config.enabled && b.config.kind == BackendKind::AgentCli) {
        if !out.iter().any(|o| o.config.name == b.config.name) {
            out.push(b.clone());
        }
    }
    out
}

/// Every kind of work and who does it.
pub fn workers(cfg: &AiConfig) -> Vec<Worker> {
    WORKS
        .iter()
        .map(|(work, covers)| {
            let w = worker(cfg, work);
            Worker {
                work: work.to_string(),
                covers: covers.to_string(),
                backend: w.as_ref().map(|(b, _)| b.config.name.clone()),
                chosen: w.is_some_and(|(_, c)| c),
            }
        })
        .collect()
}

/// The AI that builds `feature`: its own choice, else its kind of work's worker; None: the project's builder.
pub fn feature_builder(cfg: &AiConfig, feature: &Feature) -> Option<String> {
    let own = feature.builder.as_deref().and_then(|n| cfg.get(n)).filter(|b| b.config.enabled).map(|b| b.config.name.clone());
    own.or_else(|| feature.area.as_deref().and_then(|a| worker(cfg, a)).map(|(b, _)| b.config.name))
}

/// Take `feature` into building, and what to ask its builder. Refused until the person agreed to all
/// it rests on ([`architecture::may_build`]): every way to start one goes through here.
pub fn begin(ws: &Workspace, feature: &Feature) -> Result<String, ToolError> {
    architecture::may_build(ws, feature)?;
    features::set_status(feature, FeatureStatus::Building, false)?;
    Ok(build_request(feature))
}

/// What the builder is asked when one feature is built.
fn build_request(feature: &Feature) -> String {
    let mut request = format!(
        "Build the feature \"{}\" as its approved spec {} says, inside the approved architecture {}. Read both first, change only what this feature needs, and make each of its acceptance cases pass; say which pass and which don't. Where the spec has an API or a Data section, build that side for real: a server that keeps its data in a database and does each operation with its rules and errors, never a recorded or made-up answer, and a test for each operation.",
        feature.title,
        product_craft_engine::features::spec_paths(feature),
        architecture::FILE
    );
    let wrong = feature.found_wrong();
    if !wrong.is_empty() {
        request.push_str(&format!(" Its last build didn't hold: read what was found first, find the cause and fix that:\n- {}", wrong.join("\n- ")));
    }
    request
}

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            id: "ai_workers_list",
            title: "List who does which work",
            summary: "Each kind of work (planner: studying and writing specs; reviewer; frontend; backend; infra) and the AI that does it: the person's choice, or one suggested by its strengths (`chosen` false). A feature is built by its spec's `builder`, else by the worker for its `area`, else by the project's builder.",
            beginner: "Shows which AI does which kind of work.",
            toolset: Toolset::Setup,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: schema_of::<NoParams>,
            run: ai_workers_list,
        },
        ToolSpec {
            id: "ai_worker_set",
            title: "Choose who does a kind of work",
            summary: "Choose the AI (an enabled backend's name) that does a kind of work: planner, reviewer, frontend, backend or infra. With no backend, goes back to the one its strengths suggest.",
            beginner: "Chooses which AI does a kind of work.",
            toolset: Toolset::Setup,
            effects: Effects::WRITES_FILESYSTEM,
            requires: Requires::Nothing,
            input_schema: schema_of::<WorkerParams>,
            run: ai_worker_set,
        },
    ]
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WorkerParams {
    /// planner, reviewer, frontend, backend or infra.
    work: String,
    /// An AI backend's name; left out: back to the suggested one.
    #[serde(default)]
    backend: Option<String>,
}

fn ai_workers_list(ctx: &mut Ctx<'_>, _params: Value) -> Result<ToolOutput, ToolError> {
    let cfg = AiConfig::from_table(&ctx.session.settings.ai)?;
    Ok(ToolOutput::Value(json!({"workers": workers(&cfg)})))
}

fn ai_worker_set(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: WorkerParams = parse_params(params)?;
    let work = p.work.trim().to_lowercase();
    if !WORKS.iter().any(|(w, _)| *w == work) {
        let known = WORKS.iter().map(|(w, _)| *w).collect::<Vec<_>>().join(", ");
        return Err(ToolError::invalid(format!("Unknown work {work:?}.")).with_remediation(format!("Use one of: {known}.")));
    }
    let path = ctx.session.config_dir().join("config.toml");
    let mut next = crate::config::settings_for_selection(&path, &ctx.session.settings)?;
    let mut cfg = AiConfig::from_table(&next.ai)?;
    match p.backend.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        Some(name) if cfg.get(name).is_none() => {
            return Err(
                ToolError::invalid(format!("No AI backend named {name:?}")).with_remediation("See `product-craft-cli ai list`, or add one in Settings → AI.")
            );
        }
        Some(name) => {
            cfg.roles.insert(work.clone(), name.to_string());
        }
        None => {
            cfg.roles.remove(&work);
        }
    }
    next.ai = cfg.to_table()?;
    next.save_to(&path)?;
    ctx.session.settings = next;
    let cfg = AiConfig::from_table(&ctx.session.settings.ai)?;
    Ok(ToolOutput::Value(json!({"workers": workers(&cfg)})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BackendConfig, BackendOptions};

    fn agent(name: &str, cli_model: Option<&str>) -> BackendEntry {
        BackendEntry {
            config: BackendConfig {
                name: name.into(),
                kind: BackendKind::AgentCli,
                model: "claude-code".into(),
                base_url: None,
                ssh_host: None,
                enabled: true,
            },
            options: BackendOptions { cli_model: cli_model.map(String::from), ..Default::default() },
        }
    }

    #[test]
    fn work_goes_to_the_agent_it_suits_until_the_person_chooses_and_a_spec_choice_wins() {
        let mut cfg = AiConfig::default();
        cfg.upsert(agent("Claude Opus", Some("opus")));
        cfg.upsert(agent("Claude Sonnet", Some("sonnet")));
        let mut codex = agent("Codex", None);
        codex.config.model = "codex".into();
        cfg.upsert(codex);
        let name = |cfg: &AiConfig, w: &str| worker(cfg, w).map(|(b, chosen)| (b.config.name, chosen));
        assert_eq!(name(&cfg, "planner"), Some(("Claude Opus".into(), false)));
        assert_eq!(name(&cfg, "frontend"), Some(("Codex".into(), false)));
        assert_eq!(name(&cfg, "backend"), Some(("Claude Sonnet".into(), false)));
        cfg.roles.insert("frontend".into(), "Claude Sonnet".into());
        assert_eq!(name(&cfg, "frontend"), Some(("Claude Sonnet".into(), true)), "the person's choice wins");
        let d = tempfile::tempdir().unwrap();
        let mut f = product_craft_engine::features::add(d.path(), "Export", None).unwrap();
        assert_eq!(feature_builder(&cfg, &f), None, "no area, no choice: the project's builder");
        f.area = Some("backend".into());
        assert_eq!(feature_builder(&cfg, &f).as_deref(), Some("Claude Sonnet"));
        f.builder = Some("Codex".into());
        assert_eq!(feature_builder(&cfg, &f).as_deref(), Some("Codex"), "the spec's own choice wins");
        f.builder = Some("Gone".into());
        assert_eq!(feature_builder(&cfg, &f).as_deref(), Some("Claude Sonnet"), "an unknown choice falls back to the area");
    }

    #[test]
    fn a_feature_built_again_is_told_what_was_wrong_with_it() {
        let d = tempfile::tempdir().unwrap();
        let mut f = features::add(d.path(), "Export", None).unwrap();
        f.last_test = Some("2026-12-23 · passed: 3 passed · .docs/tests/runs/dev/report.md".into());
        assert!(!build_request(&f).contains("report.md"), "nothing was wrong");
        f.last_release_test = Some("2026-12-23 · failed on a phone: 0 passed, 1 failed · .docs/tests/runs/phone/report.md".into());
        let asked = build_request(&f);
        assert!(asked.contains("runs/phone/report.md") && !asked.contains("runs/dev/report.md"), "{asked}");
    }

    #[test]
    fn the_standby_is_the_fallback_chain_first_then_the_other_coding_agents() {
        let mut cfg = AiConfig::default();
        cfg.upsert(agent("Claude", None));
        let mut off = agent("Off", None);
        off.config.enabled = false;
        cfg.upsert(off);
        let mut api = agent("adnx", None);
        api.config.kind = BackendKind::OpenaiCompatible;
        cfg.upsert(api);
        cfg.upsert(agent("Codex", None));
        cfg.fallback_chain = vec!["Codex".into(), "adnx".into(), "Gone".into()];
        let names: Vec<String> = standby(&cfg).into_iter().map(|b| b.config.name).collect();
        assert_eq!(names, ["Codex", "Claude"], "no API backend, nothing turned off, none twice");
    }
}
