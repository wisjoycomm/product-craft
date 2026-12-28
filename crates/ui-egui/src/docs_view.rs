//! A project's own docs in its Docs tab: a tree of them (overview, architecture, each feature's
//! spec with its status, the reviews) and the one being read beside it, where a spec is
//! approved or sent back to study (`project_feature_approve`, `project_feature_study`), and the
//! architecture decided on ([`crate::architecture_view`]).

use crate::i18n::{tr, trf};
use crate::theme::{self, Tokens};
use crate::{CraftApp, chat, widgets};
use egui::{RichText, Ui};
use product_craft_engine::architecture::{self, ArchitectureStatus};
use product_craft_engine::features::{self, FeatureStatus};
use std::path::{Path, PathBuf};

/// One doc in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct DocRow {
    pub path: PathBuf,
    pub title: String,
    /// A feature's spec: its slug and status.
    pub feature: Option<(String, FeatureStatus)>,
}

/// The doc being read.
#[derive(Debug, Clone)]
pub struct DocView {
    pub row: DocRow,
    pub text: String,
}

/// The docs in `app_dir`, in reading order: overview, architecture, the plan, other docs, specs, reviews.
pub fn rows(app_dir: &Path) -> Vec<DocRow> {
    let docs = app_dir.join(".docs");
    let plain = |p: PathBuf| {
        let title = p.file_stem().map(|s| s.to_string_lossy().replace('-', " ")).unwrap_or_default();
        DocRow { path: p, title, feature: None }
    };
    let md_in = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
        v.sort();
        v
    };
    let mut top = md_in(&docs);
    // Overview and architecture first, as a reader would start, then where the features stand.
    top.sort_by_key(|p| match p.file_stem().and_then(|s| s.to_str()) {
        Some("overview") => 0,
        Some("architecture") => 1,
        Some("feature-status") => 2,
        _ => 3,
    });
    let mut out: Vec<DocRow> = top.into_iter().map(plain).collect();
    for f in features::list(app_dir) {
        let mut cases = features::case_files(&f);
        cases.extend(features::art_file(&f));
        out.push(DocRow { path: f.path, title: f.title, feature: Some((f.slug, f.status)) });
        out.extend(cases.into_iter().map(plain));
    }
    let mut reviews = md_in(&docs.join("reviews"));
    reviews.reverse();
    out.extend(reviews.into_iter().map(plain));
    out
}

pub(crate) fn status_word(s: FeatureStatus) -> String {
    match s {
        FeatureStatus::Draft => tr("Draft"),
        FeatureStatus::NeedsApproval => tr("Waiting for you"),
        FeatureStatus::Approved => tr("Approved"),
        FeatureStatus::Queued => tr("Waiting to build"),
        FeatureStatus::Building => tr("Building"),
        FeatureStatus::Blocked => tr("Waiting for your answer"),
        FeatureStatus::Built => tr("Built, to test"),
        FeatureStatus::Failing => tr("Failing"),
        FeatureStatus::Done => tr("Tested in development"),
        FeatureStatus::Released => tr("Tested on a real device"),
    }
}

/// The tree of docs, folder by folder (`.docs`, `.docs/specs`, `.docs/reviews`), and the open
/// doc beside it: the project's Docs tab.
pub fn tab(app: &mut CraftApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let Some(ws) = app.workspace.clone() else { return };
    let rows = app.facts.docs.clone();
    if rows.is_empty() {
        ui.add_space(theme::space::LG);
        ui.label(RichText::new(tr("No docs yet. Study the project to write them.")).color(t.text_dim));
        ui.add_space(theme::space::SM);
        crate::features_view::next_steps(app, ui);
        return;
    }
    let app_dir = ws.app_dir();
    let architecture = architecture::path(&app_dir);
    let mut folders: Vec<(String, Vec<DocRow>)> = Vec::new();
    for row in rows {
        let folder = row.path.parent().and_then(|p| p.strip_prefix(&app_dir).ok()).map(|p| p.display().to_string().replace('\\', "/")).unwrap_or_default();
        match folders.iter_mut().find(|(f, _)| *f == folder) {
            Some((_, v)) => v.push(row),
            None => folders.push((folder, vec![row])),
        }
    }
    let tree_w = (ui.available_width() * 0.3).clamp(200.0, 320.0);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(tree_w);
            egui::ScrollArea::vertical().id_salt("docs-tree").auto_shrink([false, false]).show(ui, |ui| {
                for (folder, rows) in &folders {
                    egui::CollapsingHeader::new(RichText::new(format!("{folder}/")).font(theme::semibold(theme::SMALL)))
                        .id_salt(("docs-folder", folder))
                        .default_open(true)
                        .icon(widgets::disclosure_icon)
                        .show(ui, |ui| {
                            for row in rows {
                                let open = app.doc_view.as_ref().is_some_and(|v| v.row.path == row.path);
                                let label = match &row.feature {
                                    Some((_, s)) => format!("{} · {}", row.title, status_word(*s)),
                                    None if row.path == architecture && app.facts.architecture.status != ArchitectureStatus::Approved => {
                                        format!("{} · {}", row.title, tr("Waiting for you"))
                                    }
                                    None if row.path == architecture => format!("{} · {}", row.title, tr("Approved")),
                                    None => row.title.clone(),
                                };
                                if ui.selectable_label(open, RichText::new(label).size(theme::SMALL)).clicked() {
                                    app.open_doc(row.clone());
                                }
                            }
                        });
                }
            });
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(view) = app.doc_view.clone().filter(|v| v.row.path.starts_with(&app_dir)) else {
                ui.label(RichText::new(tr("Pick a doc on the left to read it.")).color(t.text_dim));
                return;
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::heading(view.row.title.clone(), theme::CARD));
                if let Some((_, status)) = &view.row.feature {
                    ui.label(RichText::new(status_word(*status)).color(t.text_dim).size(theme::SMALL));
                }
            });
            ui.horizontal_wrapped(|ui| {
                if let Some((slug, status)) = &view.row.feature {
                    if !status.agreed() && widgets::primary(ui, "Approve").on_hover_text(tr("This spec is right: its feature can be built from it.")).clicked()
                    {
                        app.approve_feature(ws.root.clone(), slug.clone());
                    }
                    if !app.studying_open()
                        && widgets::secondary(ui, Some("book-open"), "Study this feature")
                            .on_hover_text(tr(
                                "Writes this spec again from the code and your notes, and has it reviewed. An approved spec then waits for you again.",
                            ))
                            .clicked()
                    {
                        app.study_with(None, Some(slug.clone()));
                    }
                    if !app.studying_open()
                        && !app.running()
                        && widgets::secondary(ui, Some("layers"), "Draw its screens")
                            .on_hover_text(tr(
                                "An AI draws the screens this spec names, in the project's design. An earlier drawing is kept beside the new one.",
                            ))
                            .clicked()
                    {
                        app.draw_screens(Some(slug.clone()));
                    }
                }
                if widgets::secondary(ui, Some("external-link"), "Open in its app")
                    .on_hover_text(tr("Opens it in the app your computer uses for Markdown."))
                    .clicked()
                {
                    app.open_doc_outside(&ws.root, &view.row.path);
                }
            });
            ui.label(RichText::new(view.row.path.display().to_string()).color(t.text_faint).size(theme::CAPTION));
            ui.separator();
            egui::ScrollArea::vertical().id_salt("docs-reader").auto_shrink([false, false]).show(ui, |ui| {
                if view.row.path == architecture {
                    crate::architecture_view::head(app, ui, &ws, &view.text);
                    ui.separator();
                }
                chat::rich_text(ui, &view.text, false);
            });
        });
    });
}

/// Which AI does which kind of work: the person's choice, or the one its strengths suggest.
pub(crate) fn workers(app: &mut CraftApp, ui: &mut Ui) {
    let cfg = app.hub.config();
    let agents: Vec<String> =
        cfg.backends.iter().filter(|b| b.config.enabled && b.config.kind == product_craft_ai::BackendKind::AgentCli).map(|b| b.config.name.clone()).collect();
    egui::CollapsingHeader::new(RichText::new(tr("Who does what")).font(theme::semibold(theme::SMALL)))
        .id_salt("docs-workers")
        .icon(widgets::disclosure_icon)
        .show(ui, |ui| {
            for w in product_craft_ai::rebuild::workers::workers(&cfg) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(&w.covers)).size(theme::SMALL)).on_hover_text(&w.work);
                    let shown = match (&w.backend, w.chosen) {
                        (Some(b), true) => b.clone(),
                        (Some(b), false) => format!("{b} ({})", tr("suggested")),
                        (None, _) => tr("the project's builder"),
                    };
                    let mut picked: Option<Option<String>> = None;
                    let combo = widgets::combo(ui, widgets::dropdown(("worker", &w.work)), 220.0, shown, |ui| {
                        if widgets::menu_item(ui, !w.chosen, tr("Suggested by its strengths")).clicked() {
                            picked = Some(None);
                        }
                        for a in &agents {
                            if widgets::menu_item(ui, w.chosen && w.backend.as_deref() == Some(a), a).clicked() {
                                picked = Some(Some(a.clone()));
                            }
                        }
                    });
                    widgets::named(combo.response, &w.covers);
                    if let Some(choice) = picked {
                        app.act("ai_worker_set", serde_json::json!({"work": w.work, "backend": choice}), tr("Choose who does a kind of work"));
                    }
                });
            }
        });
}

impl CraftApp {
    /// Have an AI other than its builder read what a feature's build changed (`project_feature_review`).
    pub fn review_feature(&mut self, feature: String) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        self.act("project_feature_review", serde_json::json!({"project": root, "feature": feature}), tr("Review the feature"));
    }

    /// The person read a feature's change themselves, or overrules its review.
    pub fn accept_review(&mut self, feature: String) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        self.act("project_feature_review", serde_json::json!({"project": root, "feature": feature, "accept": true}), tr("Review the feature"));
    }

    /// A review ended: say what it found, and show where the feature stands now.
    pub(crate) fn feature_reviewed(&mut self, result: Result<serde_json::Value, product_craft_engine::evidence::ToolError>) {
        if let Ok(v) = &result
            && let (Some(feature), Some(found)) = (v["feature"]["title"].as_str(), v["review"]["blocking"].as_u64())
        {
            let report = v["review"]["report"].as_str().unwrap_or_default();
            let (n, words) = (found.to_string(), [("feature", feature), ("report", report)]);
            let text = if found == 0 {
                trf("{feature}: the review found nothing to fix.", &words)
            } else {
                trf("{feature}: the review found {n} thing(s) to fix. They are in {report}; Build again has them fixed.", &[words[0], words[1], ("n", &n)])
            };
            self.toast(text, found > 0);
        }
        self.feature_changed(result);
    }

    /// Have an AI draw one feature's screens, or those of every feature that has no pictures yet, in
    /// the project's design (`project_design_draw`).
    pub fn draw_screens(&mut self, feature: Option<String>) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        // Like a study, it reads the project and says in the conversation where it is.
        if self.studying.insert(root.clone()) {
            self.act("project_design_draw", serde_json::json!({"project": root, "feature": feature}), tr("Draw the screens"));
        }
    }

    /// Export a feature's screens from the project's design as its reference pictures (`project_design_export`).
    pub fn export_design(&mut self, feature: String) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        self.act("project_design_export", serde_json::json!({"project": root, "feature": feature}), tr("Export the design"));
    }

    /// Choose the AI that builds one feature (`project_feature_assign`).
    pub fn assign_feature(&mut self, project: PathBuf, feature: String, builder: Option<String>) {
        self.act(
            "project_feature_assign",
            serde_json::json!({"project": project, "feature": feature, "builder": builder}),
            tr("Choose who builds the feature"),
        );
    }

    /// Open a doc in the app the computer uses for Markdown (`project_open_folder` with `doc`).
    pub fn open_doc_outside(&mut self, root: &Path, path: &Path) {
        let Some(rel) = self.workspace.as_ref().and_then(|w| path.strip_prefix(w.app_dir()).ok()) else { return };
        let doc = rel.display().to_string().replace('\\', "/");
        self.act("project_open_folder", serde_json::json!({"project": root, "doc": doc}), tr("Open the doc"));
    }

    /// Read one of the open project's docs in its Docs tab.
    pub fn open_doc(&mut self, row: DocRow) {
        let architecture = self.workspace.as_ref().is_some_and(|w| row.path == architecture::path(&w.app_dir()));
        match std::fs::read_to_string(&row.path) {
            Ok(text) => {
                self.doc_view = Some(DocView { row, text });
                if architecture {
                    self.check_architecture();
                }
            }
            Err(e) => self.toast(format!("{} {e}", tr("Couldn't read it.")), true),
        }
    }

    /// Approve a feature's spec, as the person.
    pub fn approve_feature(&mut self, project: PathBuf, feature: String) {
        self.act("project_feature_approve", serde_json::json!({"project": project, "feature": feature}), tr("Approve the spec"));
    }

    /// Approve every spec waiting for the person.
    pub fn approve_all_features(&mut self, project: PathBuf) {
        self.act("project_features_approve_all", serde_json::json!({"project": project}), tr("Approve the spec"));
    }

    /// Say how soon a feature is built.
    pub fn set_feature_priority(&mut self, project: PathBuf, feature: String, priority: u8) {
        self.act("project_feature_priority", serde_json::json!({"project": project, "feature": feature, "priority": priority}), tr("Priority"));
    }

    /// Add a feature by its title, then study it (`project_feature_add`, then `project_study`).
    pub fn add_feature(&mut self, title: String) {
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        if title.trim().is_empty() {
            return;
        }
        self.act("project_feature_add", serde_json::json!({"project": root, "title": title.trim()}), tr("Add a feature"));
    }

    /// A feature was added: study it.
    pub(crate) fn feature_added(&mut self, result: Result<serde_json::Value, product_craft_engine::evidence::ToolError>) {
        match result {
            Ok(v) => {
                self.refresh_side_panel();
                self.state.new_feature.clear();
                if let Some(slug) = v["feature"]["slug"].as_str() {
                    self.study_with(None, Some(slug.to_string()));
                }
            }
            Err(e) => self.toast(e.for_people(), true),
        }
    }

    /// A spec's status changed: read the list and the open doc again.
    pub(crate) fn feature_changed(&mut self, result: Result<serde_json::Value, product_craft_engine::evidence::ToolError>) {
        if let Err(e) = result {
            return self.toast(e.for_people(), true);
        }
        self.refresh_side_panel();
        if let Some(view) = self.doc_view.take() {
            let row = features::read(&view.row.path).map(|f| DocRow { path: f.path, title: f.title, feature: Some((f.slug, f.status)) }).unwrap_or(view.row);
            self.open_doc(row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docs_read_overview_first_then_specs_then_the_newest_review() {
        let d = tempfile::tempdir().unwrap();
        let docs = d.path().join(".docs");
        std::fs::create_dir_all(docs.join("reviews")).unwrap();
        for f in ["zeta.md", "architecture.md", "overview.md", "reviews/round-1.md", "reviews/round-2.md"] {
            std::fs::write(docs.join(f), "# x\n").unwrap();
        }
        features::add(d.path(), "Web chat", None).unwrap();
        let names: Vec<String> = rows(d.path()).iter().map(|r| r.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["overview.md", "architecture.md", "feature-status.md", "zeta.md", "web-chat.md", "round-2.md", "round-1.md"]);
    }
}
