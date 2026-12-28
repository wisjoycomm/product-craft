//! A project's features in its Features tab: one row each with where it stands, the one thing to do
//! next (approve, study, build), who builds it, its last build and its review. The same rows as
//! `.docs/feature-status.md`, read from the specs.

use crate::docs_view::{DocRow, status_word};
use crate::i18n::{tr, trf};
use crate::theme::{self, Tokens};
use crate::{CraftApp, widgets};
use egui::{RichText, Ui};
use product_craft_engine::architecture::ArchitectureStatus;
use product_craft_engine::features::{self, Feature, FeatureStatus};

/// The project tabs: what the conversation, features and docs are at.
pub const TAB_CONVERSATION: usize = 0;
pub const TAB_FEATURES: usize = 1;
pub const TAB_DOCS: usize = 2;

/// Room for a feature's priority and its builder's name in the table.
const PRIORITY_WIDTH: f32 = 110.0;
const BUILDER_WIDTH: f32 = 180.0;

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
    let done = all.iter().filter(|f| f.status.tested()).count();
    // With nothing left in work, what is done is what there is to see.
    let show_done = ui.data(|d| d.get_temp::<bool>(done_id)).unwrap_or(done == all.len());
    let labels = [format!("{} ({})", tr("In work"), all.len() - done), format!("{} ({done})", tr("Done"))];
    if let Some(i) = widgets::segmented(ui, &[labels[0].as_str(), labels[1].as_str()], usize::from(show_done), theme::ControlSize::Small) {
        ui.data_mut(|d| d.insert_temp(done_id, i == 1));
    }
    ui.add_space(theme::space::SM);
    let cfg = app.hub.config();
    let agents: Vec<String> =
        cfg.backends.iter().filter(|b| b.config.enabled && b.config.kind == product_craft_ai::BackendKind::AgentCli).map(|b| b.config.name.clone()).collect();
    let rows: Vec<&Feature> = all.iter().filter(|f| f.status.tested() == show_done).collect();
    egui::ScrollArea::both().id_salt("features-table").auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("features-grid").striped(true).spacing([theme::space::LG, theme::space::SM]).show(ui, |ui| {
            // What to do next stays in sight: the long texts are at the end, to scroll to. A combo
            // box is as wide as its column already is, so its heading makes the room.
            let heads = [
                ("Feature", 0.0),
                ("Status", 0.0),
                ("Next step", 0.0),
                ("Priority", PRIORITY_WIDTH),
                ("Built by", BUILDER_WIDTH),
                ("Area", 0.0),
                ("Pictures", 0.0),
                ("Last build", 0.0),
                ("Last review", 0.0),
                ("Last test", 0.0),
            ];
            for (head, width) in heads {
                ui.horizontal(|ui| {
                    let label = ui.label(RichText::new(tr(head)).font(theme::semibold(theme::SMALL)).color(t.text_dim));
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space((width - label.rect.width()).max(0.0));
                });
            }
            ui.end_row();
            for f in rows {
                if ui.link(RichText::new(&f.title).size(theme::SMALL)).on_hover_text(tr("Read its spec")).clicked() {
                    app.project_tab = TAB_DOCS;
                    app.open_doc(DocRow { path: f.path.clone(), title: f.title.clone(), feature: Some((f.slug.clone(), f.status)) });
                }
                let color = if f.status == FeatureStatus::Failing { t.danger } else { t.text };
                ui.label(RichText::new(status_word(f.status)).size(theme::SMALL).color(color));
                buttons(ui, |ui| next_step(app, ui, &ws.root, f));
                let names = [tr("Core"), tr("Important"), tr("Later")];
                let now = names[usize::from(f.priority.clamp(1, 3) - 1)].clone();
                let mut priority = None;
                let combo = widgets::combo(ui, widgets::dropdown(("feature-priority", &f.slug)), PRIORITY_WIDTH, now, |ui| {
                    for (i, name) in (1u8..).zip(&names) {
                        if widgets::menu_item(ui, f.priority == i, name.clone()).clicked() {
                            priority = Some(i);
                        }
                    }
                });
                widgets::named(combo.response, "Priority");
                if let Some(p) = priority {
                    app.set_feature_priority(ws.root.clone(), f.slug.clone(), p);
                }
                let builds = product_craft_ai::rebuild::workers::feature_builder(&cfg, f).unwrap_or_else(|| tr("the project's builder"));
                let mut picked: Option<Option<String>> = None;
                let combo = widgets::combo(ui, widgets::dropdown(("feature-builder", &f.slug)), BUILDER_WIDTH, builds, |ui| {
                    if widgets::menu_item(ui, f.builder.is_none(), tr("Who suits its area")).clicked() {
                        picked = Some(None);
                    }
                    for a in &agents {
                        if widgets::menu_item(ui, f.builder.as_deref() == Some(a), a).clicked() {
                            picked = Some(Some(a.clone()));
                        }
                    }
                });
                widgets::named(combo.response, "Built by");
                if let Some(choice) = picked {
                    app.assign_feature(ws.root.clone(), f.slug.clone(), choice);
                }
                ui.label(RichText::new(f.area.as_deref().unwrap_or("-")).size(theme::SMALL).color(t.text_dim));
                buttons(ui, |ui| {
                    let missing = f.images.iter().any(|i| !i.exists);
                    let pics = ui.label(RichText::new(features::pictures(f)).size(theme::SMALL).color(if missing { t.danger } else { t.text_dim }));
                    if !f.images.is_empty() {
                        let list: Vec<String> = f.images.iter().map(|i| format!("{} ({:?}){}", i.path, i.kind, if i.exists { "" } else { " ✗" })).collect();
                        pics.on_hover_text(list.join("\n"));
                    }
                    if app.facts.design.is_some()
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
                ui.label(RichText::new(f.last_review.as_deref().unwrap_or("-")).size(theme::SMALL).color(if f.review_open() { t.text } else { t.text_dim }));
                last_test(app, ui, &ws.app_dir(), f);
                ui.end_row();
            }
        });
    });
}

/// What moves the whole project on: study it, approve its architecture and every waiting spec, answer
/// what a build asks, build what's approved. Shown under the conversation and over the features, so
/// there's always a next thing to press.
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
    let count = |wanted: &[FeatureStatus]| app.facts.features.iter().filter(|f| wanted.contains(&f.status)).count();
    let waiting = count(&[FeatureStatus::NeedsApproval]);
    let ready = count(&[FeatureStatus::Approved, FeatureStatus::Failing]);
    let queued = count(&[FeatureStatus::Queued]);
    let undrawn = app.facts.undrawn;
    let study = waiting == 0 && (app.facts.docs_pending || app.facts.features.is_empty());
    let idle = !app.running();
    let n = |key: &str, n: usize| trf(key, &[("n", &n.to_string())]);
    crate::architecture_view::asked(app, ui, &ws);
    // How it's put together is the person's to decide, as each spec is. Only a project with specs
    // has it asked: a quick build has none.
    let architecture = if app.facts.features.is_empty() { None } else { Some(app.facts.architecture.status) };
    ui.horizontal_wrapped(|ui| {
        if study && idle && widgets::primary(ui, "Create docs and features").clicked() {
            app.study_project();
        }
        if undrawn > 0
            && idle
            && widgets::secondary(ui, Some("layers"), &n("Draw the screens ({n})", undrawn))
                .on_hover_text(tr("An AI draws the screens of the features that have no pictures yet, as a design you can look at and change in FigCraft. Each build is then compared with it."))
                .clicked()
        {
            app.draw_screens(None);
        }
        if let Some(design) = app.facts.design.clone()
            && widgets::secondary(ui, Some("external-link"), "Open the design")
                .on_hover_text(tr("Opens it in FigCraft. After you change and save it, press Export design on the feature."))
                .clicked()
        {
            app.open_doc_outside(&ws.root, &design);
        }
        match architecture {
            Some(ArchitectureStatus::Missing) if !study && idle && widgets::primary(ui, "Write the architecture").clicked() => app.write_architecture(),
            Some(ArchitectureStatus::NeedsApproval | ArchitectureStatus::Changed) => {
                let gone = app.facts.architecture.digest.is_none();
                if gone && widgets::primary(ui, "Put the approved architecture back").clicked() {
                    app.restore_architecture(ws.root.clone());
                } else if !gone && widgets::primary(ui, "Read the architecture and approve it").clicked() {
                    app.open_architecture();
                }
            }
            _ => {}
        }
        if waiting > 0 && widgets::primary(ui, &n("Approve all ({n})", waiting)).clicked() {
            app.approve_all_features(ws.root.clone());
        }
        let agreed = architecture == Some(ArchitectureStatus::Approved);
        if queued > 0 {
            if agreed && idle && widgets::primary(ui, &n("Build next ({n} waiting)", queued)).clicked() {
                app.build_all();
            }
            if widgets::secondary(ui, Some("x"), "Stop the queue").clicked() {
                app.stop_build_all();
            }
        } else if ready > 0 && agreed && idle && widgets::primary(ui, &n("Build all ({n})", ready)).clicked() {
            app.build_all();
        }
        if queued + ready > 0 && !agreed {
            ui.label(RichText::new(tr("Nothing is built until you approve the architecture.")).color(Tokens::get(ui.ctx()).text_dim));
        }
    });
    if app.testing_open() {
        widgets::working(ui, "Testing it, as a person would…", None);
    }
    crate::release_view::next(app, ui);
}

/// How its last test went, on a real device if there was one: a link to that test's report.
fn last_test(app: &mut CraftApp, ui: &mut Ui, dir: &std::path::Path, f: &Feature) {
    let t = Tokens::get(ui.ctx());
    let Some(line) = f.last_release_test.as_deref().or(f.last_test.as_deref()) else {
        ui.label(RichText::new("-").size(theme::SMALL).color(t.text_dim));
        return;
    };
    let (said, report) = line.rsplit_once(" · ").unwrap_or((line, ""));
    if ui.link(RichText::new(said).size(theme::SMALL)).on_hover_text(tr("Read its report")).clicked() {
        app.project_tab = TAB_DOCS;
        app.open_doc(DocRow { path: features::doc_path(dir, report), title: f.title.clone(), feature: None });
    }
}

/// The one thing to do next for a feature, by where it stands.
fn next_step(app: &mut CraftApp, ui: &mut Ui, root: &std::path::Path, f: &Feature) {
    let busy = app.studying_open() || app.testing_open();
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
            review_step(app, ui, f);
        }
        FeatureStatus::Built if !busy => {
            if widgets::primary(ui, "Test")
                .on_hover_text(tr("Checks it against its spec: the project's tests, its pictures and its acceptance cases, with a report and evidence."))
                .clicked()
            {
                app.test_feature(f.slug.clone());
            }
            crate::release_view::tried_button(app, ui, Some(&f.slug), false);
            review_step(app, ui, f);
        }
        FeatureStatus::Done | FeatureStatus::Released if !busy => {
            // Also how a bug seen later is told: whoever builds it again reads it.
            let held = app.facts.release.as_ref().is_some_and(|n| n.release.holds(f));
            crate::release_view::tried_button(app, ui, Some(&f.slug), held);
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

/// Buttons beside each other in one cell of the table, as tall as a button so they're level with it.
fn buttons(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let size = egui::vec2(ui.available_width(), widgets::control_height());
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), add);
}

/// For a build that hasn't passed its review: have it read (again), or say it's fine.
fn review_step(app: &mut CraftApp, ui: &mut Ui, f: &Feature) {
    if !f.review_open() {
        return;
    }
    let review = widgets::secondary(ui, Some("search"), "Review");
    if review.on_hover_text(tr("An AI other than its builder reads what the build changed, looking for mistakes.")).clicked() {
        app.review_feature(f.slug.clone());
    }
    let fine = widgets::secondary(ui, Some("check"), "It's fine");
    if fine.on_hover_text(tr("You read the change yourself, or don't agree with the review: it counts as passed.")).clicked() {
        app.accept_review(f.slug.clone());
    }
}
