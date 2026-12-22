//! A project's features in its Features tab: one row each with where it stands, who builds it,
//! its last build and the one thing to do next (approve, study, build). The same rows as
//! `docs/PLAN.md`, read from the specs.

use crate::docs_view::{DocRow, status_word};
use crate::i18n::{tr, trf};
use crate::theme::{self, Tokens};
use crate::{CraftApp, widgets};
use egui::{RichText, Ui};
use product_craft_engine::features::{self, Feature, FeatureStatus};

/// The project tabs: what the conversation, features and docs are at.
pub const TAB_CONVERSATION: usize = 0;
pub const TAB_FEATURES: usize = 1;
pub const TAB_DOCS: usize = 2;

pub fn tab(app: &mut CraftApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let Some(ws) = app.workspace.clone() else { return };
    // A new feature: its title here, then its spec is written and reviewed.
    ui.horizontal(|ui| {
        let field = ui.add(egui::TextEdit::singleline(&mut app.state.new_feature).hint_text(tr("New feature, e.g. \"Export to PDF\"")).desired_width(280.0));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (widgets::secondary(ui, Some("plus"), "Add a feature").clicked() || enter) && !app.studying_open() {
            app.add_feature(app.state.new_feature.clone());
        }
    });
    crate::docs_view::workers(app, ui);
    ui.add_space(theme::space::SM);
    next_steps(app, ui);
    let all = app.facts.features.clone();
    if all.is_empty() {
        ui.label(RichText::new(tr("No features yet. Study the project, or add one above.")).color(t.text_dim));
        return;
    }
    let done_id = ui.scope_id().with(("features-done", &ws.root));
    let show_done = ui.data(|d| d.get_temp::<bool>(done_id)).unwrap_or(false);
    let done = all.iter().filter(|f| f.status == FeatureStatus::Done).count();
    let labels = [format!("{} ({})", tr("In work"), all.len() - done), format!("{} ({done})", tr("Done"))];
    if let Some(i) = widgets::segmented(ui, &[labels[0].as_str(), labels[1].as_str()], usize::from(show_done), theme::ControlSize::Small) {
        ui.data_mut(|d| d.insert_temp(done_id, i == 1));
    }
    ui.add_space(theme::space::SM);
    let cfg = app.hub.config();
    let agents: Vec<String> =
        cfg.backends.iter().filter(|b| b.config.enabled && b.config.kind == product_craft_ai::BackendKind::AgentCli).map(|b| b.config.name.clone()).collect();
    let rows: Vec<&Feature> = all.iter().filter(|f| (f.status == FeatureStatus::Done) == show_done).collect();
    egui::ScrollArea::both().id_salt("features-table").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("features-grid").striped(true).spacing([theme::space::LG, theme::space::SM]).show(ui, |ui| {
            for head in ["Feature", "Priority", "Status", "Area", "Built by", "Pictures", "Last build", ""] {
                ui.label(RichText::new(tr(head)).font(theme::semibold(theme::SMALL)).color(t.text_dim));
            }
            ui.end_row();
            for f in rows {
                if ui.link(RichText::new(&f.title).size(theme::SMALL)).on_hover_text(tr("Read its spec")).clicked() {
                    app.project_tab = TAB_DOCS;
                    app.open_doc(DocRow { path: f.path.clone(), title: f.title.clone(), feature: Some((f.slug.clone(), f.status)) });
                }
                let names = [tr("Core"), tr("Important"), tr("Later")];
                let now = names[usize::from(f.priority.clamp(1, 3) - 1)].clone();
                let mut priority = None;
                widgets::combo(ui, widgets::dropdown(("feature-priority", &f.slug)), 110.0, now, |ui| {
                    for (i, name) in (1u8..).zip(&names) {
                        if widgets::menu_item(ui, f.priority == i, name.clone()).clicked() {
                            priority = Some(i);
                        }
                    }
                });
                if let Some(p) = priority {
                    app.set_feature_priority(ws.root.clone(), f.slug.clone(), p);
                }
                let color = if f.status == FeatureStatus::Failing { t.danger } else { t.text };
                ui.label(RichText::new(status_word(f.status)).size(theme::SMALL).color(color));
                ui.label(RichText::new(f.area.as_deref().unwrap_or("-")).size(theme::SMALL).color(t.text_dim));
                let builds = product_craft_ai::rebuild::workers::feature_builder(&cfg, f).unwrap_or_else(|| tr("the project's builder"));
                let mut picked: Option<Option<String>> = None;
                widgets::combo(ui, widgets::dropdown(("feature-builder", &f.slug)), 180.0, builds, |ui| {
                    if widgets::menu_item(ui, f.builder.is_none(), tr("Who suits its area")).clicked() {
                        picked = Some(None);
                    }
                    for a in &agents {
                        if widgets::menu_item(ui, f.builder.as_deref() == Some(a), a).clicked() {
                            picked = Some(Some(a.clone()));
                        }
                    }
                });
                if let Some(choice) = picked {
                    app.assign_feature(ws.root.clone(), f.slug.clone(), choice);
                }
                ui.horizontal(|ui| {
                    let missing = f.images.iter().any(|i| !i.exists);
                    let pics = ui.label(RichText::new(features::pictures(f)).size(theme::SMALL).color(if missing { t.danger } else { t.text_dim }));
                    if !f.images.is_empty() {
                        let list: Vec<String> = f.images.iter().map(|i| format!("{} ({:?}){}", i.path, i.kind, if i.exists { "" } else { " ✗" })).collect();
                        pics.on_hover_text(list.join("\n"));
                    }
                    if app.facts.design
                        && widgets::secondary(ui, Some("layers"), "Export design")
                            .on_hover_text(tr(
                                "Exports each screen of its page in the design, layout and assets together, as the pictures its build is compared with.",
                            ))
                            .clicked()
                    {
                        app.export_design(f.slug.clone());
                    }
                });
                ui.label(RichText::new(f.last_build.as_deref().unwrap_or("-")).size(theme::SMALL).color(t.text_dim));
                next_step(app, ui, &ws.root, f);
                ui.end_row();
            }
        });
    });
}

/// What moves the whole project on: study it, approve every waiting spec, build what's approved.
/// Shown under the conversation and over the features, so there's always a next thing to press.
pub fn next_steps(app: &mut CraftApp, ui: &mut Ui) {
    let Some(ws) = app.workspace.clone() else { return };
    if app.studying_open() {
        // What it's doing now, so a long study doesn't look like nothing happening.
        let step = app.state.feed.iter().rev().find_map(|i| match i {
            product_craft_engine::feed::FeedItem::Step { text, .. } => Some(text.clone()),
            _ => None,
        });
        ui.label(step.unwrap_or_else(|| tr("Writing the docs and features…")));
        return;
    }
    let own = ws.manifest.target == product_craft_engine::workspace::TargetRef::None;
    let count = |wanted: &[FeatureStatus]| app.facts.features.iter().filter(|f| wanted.contains(&f.status)).count();
    let waiting = count(&[FeatureStatus::NeedsApproval]);
    let ready = count(&[FeatureStatus::Approved, FeatureStatus::Failing]);
    let queued = count(&[FeatureStatus::Queued]);
    // A project recreating an original is offered it until it has a spec.
    let study = waiting == 0 && if own { app.facts.docs_pending } else { app.facts.features.is_empty() };
    let idle = !app.running();
    let n = |key: &str, n: usize| trf(key, &[("n", &n.to_string())]);
    ui.horizontal_wrapped(|ui| {
        if study && idle && widgets::primary(ui, "Create docs and features").clicked() {
            app.study_project();
        }
        if waiting > 0 && widgets::primary(ui, &n("Approve all ({n})", waiting)).clicked() {
            app.approve_all_features(ws.root.clone());
        }
        if queued > 0 {
            if idle && widgets::primary(ui, &n("Build next ({n} waiting)", queued)).clicked() {
                app.build_all();
            }
            if widgets::secondary(ui, Some("x"), "Stop the queue").clicked() {
                app.stop_build_all();
            }
        } else if ready > 0 && idle && widgets::primary(ui, &n("Build all ({n})", ready)).clicked() {
            app.build_all();
        }
    });
}

/// The one thing to do next for a feature, by where it stands.
fn next_step(app: &mut CraftApp, ui: &mut Ui, root: &std::path::Path, f: &Feature) {
    let busy = app.studying_open();
    match f.status {
        FeatureStatus::Draft if !busy => {
            if widgets::secondary(ui, Some("book-open"), "Study")
                .on_hover_text(tr("Writes its spec from the code and your notes, and has it reviewed."))
                .clicked()
            {
                app.study_with(None, Some(f.slug.clone()));
            }
        }
        FeatureStatus::NeedsApproval => {
            if widgets::primary(ui, "Approve").on_hover_text(tr("This spec is right: its feature can be built from it.")).clicked() {
                app.approve_feature(root.to_path_buf(), f.slug.clone());
            }
        }
        FeatureStatus::Approved | FeatureStatus::Failing if !busy => {
            let label = if f.status == FeatureStatus::Failing { "Build again" } else { "Build" };
            if widgets::primary(ui, label).on_hover_text(tr("Builds only what this spec says, by the AI shown here.")).clicked() {
                app.build_feature(f.slug.clone());
            }
        }
        FeatureStatus::Built if !busy => {
            if widgets::primary(ui, "Test")
                .on_hover_text(tr("Checks it against its spec: the project's tests, its pictures and its acceptance cases, with a report and evidence."))
                .clicked()
            {
                app.test_feature(f.slug.clone());
            }
        }
        FeatureStatus::Done if !busy => {
            if widgets::secondary(ui, Some("book-open"), "Study again").on_hover_text(tr("Change it: its spec is studied again, then waits for you.")).clicked()
            {
                app.study_with(None, Some(f.slug.clone()));
            }
        }
        _ => {
            ui.label("");
        }
    }
}
