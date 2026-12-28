//! A project's releases on its screen: make one from the features that passed in development, open
//! it as people get it, have it tested, or say how your own try went (on a phone above all, where no
//! AI can press the buttons).

use crate::features_view::TAB_CONVERSATION;
use crate::i18n::{tr, trf};
use crate::state::Modal;
use crate::theme::{self, Tokens};
use crate::{CraftApp, widgets};
use egui::{RichText, Ui};
use product_craft_ai::rebuild;
use product_craft_engine::evidence::ToolError;
use product_craft_engine::features::{Feature, FeatureStatus};
use product_craft_engine::feed::{FeedItem, UserItem};
use product_craft_engine::releases::{self, Release};
use product_craft_engine::workspace::Workspace;
use serde_json::{Value, json};
use std::path::Path;

/// The newest release that was made, and what of it opens on this computer.
#[derive(Debug, Clone)]
pub struct Newest {
    pub release: Release,
    pub site: bool,
    pub program: bool,
    /// When its files were made, by this computer's clock: its name is in UTC.
    pub made_ms: Option<u64>,
}

impl Newest {
    pub(crate) fn read(app: &Path) -> Option<Newest> {
        releases::latest(app).map(|release| {
            let made = std::fs::metadata(&release.dir).and_then(|m| m.modified()).ok();
            let made_ms = made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).and_then(|d| u64::try_from(d.as_millis()).ok());
            Newest { site: release.site().is_some(), program: release.program().is_some(), made_ms, release }
        })
    }
}

/// What the person is saying about their own try.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TriedDraft {
    /// The feature they tried, by slug; none: the whole release.
    feature: Option<String>,
    /// They tried the newest release, not the project's own build.
    release: bool,
    wrong: bool,
    on: String,
    notes: String,
}

/// What the features that passed in development need next: a release, then that release tried as
/// people get it.
pub(crate) fn next(app: &mut CraftApp, ui: &mut Ui) {
    let all = &app.facts.features;
    let newest = app.facts.release.clone();
    let held = |f: &&Feature| newest.as_ref().is_some_and(|n| n.release.holds(f));
    let passed: Vec<&Feature> = all.iter().filter(|f| f.status.tested()).collect();
    let waiting = passed.iter().copied().filter(held).filter(|f| f.status == FeatureStatus::Done).count();
    let new = passed.iter().any(|f| !held(f));
    // What didn't pass yet would go to people too.
    let unproven = all.iter().any(|f| matches!(f.status, FeatureStatus::Building | FeatureStatus::Blocked | FeatureStatus::Built | FeatureStatus::Failing));
    let (passed, last_step) = (passed.len(), passed.len() == all.len());
    let n = |key: &str, n: usize| trf(key, &[("n", &n.to_string())]);
    let idle = !app.running() && !app.studying_open() && !app.testing_open();
    if new && idle && !unproven {
        let label = n("Make a release ({n})", passed);
        let make = if last_step { widgets::primary(ui, &label) } else { widgets::secondary(ui, None, &label) };
        let about = tr("Builds what people get from the features that passed their test: a program, a phone app or a website's pages.");
        if make.on_hover_text(about).clicked() {
            app.make_release();
        }
    }
    let Some(newest) = newest else { return };
    let name = trf("Release {name}", &[("name", &newest.release.name)]);
    let line = newest.made_ms.map_or_else(|| name.clone(), |ms| format!("{name} · {}", crate::make::ago(ms)));
    ui.label(RichText::new(line).size(theme::SMALL).color(Tokens::get(ui.ctx()).text_dim)).on_hover_text(newest.release.dir.display().to_string());
    ui.horizontal_wrapped(|ui| {
        if waiting > 0 {
            if (newest.site || newest.program)
                && idle
                && widgets::primary(ui, &n("Test the release ({n})", waiting))
                    .on_hover_text(tr("An AI opens it as people get it and goes through each feature's acceptance cases."))
                    .clicked()
            {
                app.test_release();
            }
            tried_button(app, ui, None, true);
        }
        if (newest.site || newest.program) && widgets::secondary(ui, Some("external-link"), "Open the release").clicked() {
            app.open_release();
        }
        let folder = widgets::secondary(ui, Some("folder-open"), "Its folder");
        if folder.on_hover_text(tr("What to give people, or to copy to a phone.")).clicked() {
            app.open_release_folder();
        }
    });
}

/// "I tried it": the person says how `feature` did, or the whole release.
pub(crate) fn tried_button(app: &mut CraftApp, ui: &mut Ui, feature: Option<&str>, release: bool) {
    let button = widgets::secondary(ui, Some("check"), "I tried it");
    if button.on_hover_text(tr("Say how it went when you tried it yourself, on a phone for example.")).clicked() {
        app.state.tried = TriedDraft { feature: feature.map(str::to_string), release, ..Default::default() };
        app.state.modal = Some(Modal::Tried);
    }
}

pub(crate) fn tried_modal(app: &mut CraftApp, ui: &mut Ui, close: &mut bool) {
    let mut said = std::mem::take(&mut app.state.tried);
    let release = app.facts.release.as_ref().map(|n| &n.release).filter(|_| said.release);
    let held: Vec<(String, String)> =
        app.facts.features.iter().filter(|f| release.is_some_and(|r| r.holds(f))).map(|f| (f.slug.clone(), f.title.clone())).collect();
    let title = |slug: &str| app.facts.features.iter().find(|f| f.slug == slug).map_or_else(|| slug.to_string(), |f| f.title.clone());
    let what = said.feature.as_deref().map(title).or_else(|| release.map(|r| trf("Release {name}", &[("name", &r.name)])));
    ui.label(theme::heading(tr("How did it go?"), theme::SECTION));
    ui.label(RichText::new(what.unwrap_or_default()).color(Tokens::get(ui.ctx()).text_dim));
    ui.add_space(theme::space::SM);
    if said.release {
        let hint = "What you tried it on, e.g. \"Pixel 8, Android 16\"";
        let field = ui.add(widgets::field(ui, &mut said.on, hint).desired_width(f32::INFINITY));
        widgets::named(field, "What you tried it on");
        ui.add_space(theme::space::SM);
    }
    if let Some(i) = widgets::segmented(ui, &["It works", "Something is wrong"], usize::from(said.wrong), theme::ControlSize::Medium) {
        said.wrong = i == 1;
    }
    ui.add_space(theme::space::SM);
    if said.wrong {
        // A bug is one feature's: that one is built again.
        if said.release && (said.feature.is_none() || held.len() > 1) {
            let picked =
                said.feature.as_ref().and_then(|s| held.iter().find(|(slug, _)| slug == s)).map_or_else(|| tr("Which feature?"), |(_, title)| title.clone());
            let combo = widgets::combo(ui, widgets::dropdown("tried-feature"), ui.available_width(), picked, |ui| {
                for (slug, title) in &held {
                    if widgets::menu_item(ui, said.feature.as_deref() == Some(slug), title).clicked() {
                        said.feature = Some(slug.clone());
                    }
                }
            });
            widgets::named(combo.response, "Which feature?");
            ui.add_space(theme::space::SM);
        }
        let hint = tr("What you did, what you expected and what happened. Whoever builds it again is told.");
        let notes = egui::TextEdit::multiline(&mut said.notes).hint_text(hint).desired_rows(4).desired_width(f32::INFINITY);
        let notes = ui.add(notes.frame(widgets::text_field_frame(&Tokens::get(ui.ctx()))));
        widgets::named(notes, "What went wrong");
        ui.add_space(theme::space::SM);
    }
    let told = |text: &str| !text.trim().is_empty();
    let ready = (!said.release || told(&said.on)) && (!said.wrong || (told(&said.notes) && said.feature.is_some()));
    ui.add_space(theme::space::SM);
    ui.horizontal(|ui| {
        if widgets::primary_icon(ui, None, "Save", ready).clicked() && ready {
            app.say_tried(&said);
            *close = true;
        }
        if widgets::secondary(ui, None, "Cancel").clicked() {
            *close = true;
        }
    });
    app.state.tried = said;
}

impl CraftApp {
    /// Make a release of the open project from the features that passed (`project_release_make`), by
    /// the AI that builds and deploys: a follow-up in its conversation.
    pub fn make_release(&mut self) {
        let Some(ws) = self.workspace.clone() else { return };
        if self.architecture_first(&ws) || self.runs.is_busy(&ws.root) {
            return;
        }
        let wanted = rebuild::workers::worker(&self.hub.config(), "infra").map(|(b, _)| b.config.name).or_else(|| ws.manifest.builder.clone());
        let Some(backend) = self.builder_backend(wanted.as_deref()) else { return self.need_builder(false) };
        let ws = Workspace::open(&ws.root).unwrap_or(ws);
        let (release, asked) = match rebuild::release::begin(&ws, None) {
            Ok(begun) => begun,
            Err(e) => return self.toast(e.for_people(), true),
        };
        let root = ws.root.clone();
        let opts = self.run_options(Some(backend), Some(asked.clone()), Some(asked.clone()), Vec::new());
        self.project_tab = TAB_CONVERSATION;
        self.state.feed.push(FeedItem::User(UserItem::new(asked, Vec::new())));
        self.start_run_with(ws, opts);
        if self.start_refused.contains(&root) {
            releases::forget(&release);
        }
    }

    /// Have an AI test what the newest release holds, as people get it (`project_feature_test` with `release`).
    pub fn test_release(&mut self) {
        self.start_test(json!({"release": true}), tr("Test the release"));
    }

    /// Test a feature: its report and evidence go to .docs/tests/runs (`project_feature_test`).
    pub fn test_feature(&mut self, feature: String) {
        self.start_test(json!({"feature": feature}), tr("Test the feature"));
    }

    /// The person tried it themselves: keep how it went (`project_feature_test` with `tried`).
    pub fn say_tried(&mut self, said: &TriedDraft) {
        let tried = json!({"passed": !said.wrong, "on": said.on.trim(), "notes": said.notes.trim()});
        self.start_test(json!({"feature": said.feature, "release": said.release, "tried": tried}), tr("I tried it"));
    }

    /// One test at a time per project: it can take many minutes.
    fn start_test(&mut self, mut params: Value, title: String) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        if self.testing.insert(root.clone()) {
            params["project"] = json!(root);
            self.act("project_feature_test", params, title);
        }
    }

    pub(crate) fn testing_open(&self) -> bool {
        self.workspace.as_ref().is_some_and(|w| self.testing.contains(&w.root))
    }

    /// A test ended: say how it went, and show where the features stand now.
    pub(crate) fn tested(&mut self, params: &Value, result: Result<Value, ToolError>) {
        if let Some(root) = params["project"].as_str() {
            self.testing.remove(Path::new(root));
        }
        if let Ok(v) = &result {
            let count = |verdict: &str| v["runs"].as_array().into_iter().flatten().filter(|r| r["verdict"] == verdict).count();
            let (passed, failed, open) = (count("passed"), count("failed"), count("unmeasured"));
            let mut text = trf("Tested: {passed} passed, {failed} failed.", &[("passed", &passed.to_string()), ("failed", &failed.to_string())]);
            if open > 0 {
                let rest =
                    trf("{n} couldn't be checked in full: the report says why. You can try it yourself and say how it went.", &[("n", &open.to_string())]);
                text = format!("{text} {rest}");
            }
            self.toast(text, failed > 0);
        }
        self.feature_changed(result);
    }

    /// Open the newest release as people get it: its site or its program.
    pub fn open_release(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        let tool = if self.facts.release.as_ref().is_some_and(|n| n.site) { "project_preview" } else { "project_play" };
        self.act(tool, json!({"project": root, "release": true}), tr("Open the release"));
    }

    /// Show the newest release's files in the file manager (`project_open_folder` with `release`).
    pub fn open_release_folder(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        self.act("project_open_folder", json!({"project": root, "release": true}), tr("Open the folder"));
    }
}
