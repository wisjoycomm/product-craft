//! A project's own docs on its page: the list in the side panel (overview, architecture, each
//! feature's spec with its status, the reviews), and a window that reads one, where a spec is
//! approved or sent back to study (`project_feature_approve`, `project_feature_study`).

use crate::i18n::tr;
use crate::theme::{self, Tokens};
use crate::{CraftApp, chat, widgets};
use egui::{RichText, Ui};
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

/// The docs in `app_dir`, in reading order: overview, architecture, other docs, specs, reviews.
pub fn rows(app_dir: &Path) -> Vec<DocRow> {
    let docs = app_dir.join("docs");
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
    // Overview and architecture first, as a reader would start.
    top.sort_by_key(|p| match p.file_stem().and_then(|s| s.to_str()) {
        Some("overview") => 0,
        Some("architecture") => 1,
        _ => 2,
    });
    let mut out: Vec<DocRow> = top.into_iter().map(plain).collect();
    out.extend(features::list(app_dir).into_iter().map(|f| DocRow { path: f.path, title: f.title, feature: Some((f.slug, f.status)) }));
    let mut reviews = md_in(&docs.join("reviews"));
    reviews.reverse();
    out.extend(reviews.into_iter().map(plain));
    out
}

fn status_word(s: FeatureStatus) -> String {
    match s {
        FeatureStatus::Draft => tr("Draft"),
        FeatureStatus::NeedsApproval => tr("Waiting for you"),
        FeatureStatus::Approved => tr("Approved"),
    }
}

/// The side panel's list of docs; nothing when the project has none.
pub fn card(app: &mut CraftApp, ui: &mut Ui) {
    if app.facts.docs.is_empty() {
        return;
    }
    let t = Tokens::get(ui.ctx());
    let rows = app.facts.docs.clone();
    widgets::card(&t).inner_margin(theme::pad::TIGHT).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = theme::space::XXS;
        widgets::caption(ui, "Docs");
        for row in rows {
            let label = match &row.feature {
                Some((_, s)) => format!("{} · {}", row.title, status_word(*s)),
                None => row.title.clone(),
            };
            let icon = if row.feature.is_some() { "list-checks" } else { "book-open" };
            if widgets::action_row(ui, icon, &label, false).clicked() {
                app.open_doc(row);
            }
        }
        ui.add_space(theme::space::XS);
        ui.label(RichText::new(tr("Not right? Write what to change in the box below: the next study follows it.")).color(t.text_faint).size(theme::CAPTION));
    });
    ui.add_space(theme::space::LG);
}

/// The window that reads the open doc.
pub fn window(app: &mut CraftApp, ctx: &egui::Context) {
    let Some(view) = app.doc_view.clone() else { return };
    let Some(root) = app.workspace.as_ref().map(|w| w.root.clone()) else {
        app.doc_view = None;
        return;
    };
    let t = Tokens::get(ctx);
    let mut open = true;
    egui::Window::new(view.row.title.clone()).id(egui::Id::unique("project-doc")).open(&mut open).default_size([720.0, 640.0]).collapsible(false).show(
        ctx,
        |ui| {
            if let Some((slug, status)) = &view.row.feature {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(status_word(*status)).color(t.text_dim).size(theme::SMALL));
                    if *status != FeatureStatus::Approved {
                        if widgets::primary(ui, "Approve").on_hover_text(tr("This spec is right: its feature can be built from it.")).clicked() {
                            app.approve_feature(root.clone(), slug.clone());
                        }
                    } else if widgets::secondary(ui, None, "Study again").on_hover_text(tr("Opens this spec again for the next study.")).clicked() {
                        app.restudy_feature(root.clone(), slug.clone());
                    }
                });
                ui.separator();
            }
            ui.label(RichText::new(view.row.path.display().to_string()).color(t.text_faint).size(theme::CAPTION));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| chat::rich_text(ui, &view.text, false));
        },
    );
    if !open {
        app.doc_view = None;
    }
}

impl CraftApp {
    /// Read one of the open project's docs in its window.
    pub fn open_doc(&mut self, row: DocRow) {
        match std::fs::read_to_string(&row.path) {
            Ok(text) => self.doc_view = Some(DocView { row, text }),
            Err(e) => self.toast(format!("{} {e}", tr("Couldn't read it.")), true),
        }
    }

    /// Approve a feature's spec, as the person.
    pub fn approve_feature(&mut self, project: PathBuf, feature: String) {
        self.act("project_feature_approve", serde_json::json!({"project": project, "feature": feature}), tr("Approve the spec"));
    }

    /// Send a feature's spec back to study.
    pub fn restudy_feature(&mut self, project: PathBuf, feature: String) {
        self.act("project_feature_study", serde_json::json!({"project": project, "feature": feature}), tr("Study the spec again"));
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
        let docs = d.path().join("docs");
        std::fs::create_dir_all(docs.join("reviews")).unwrap();
        for f in ["zeta.md", "architecture.md", "overview.md", "reviews/round-1.md", "reviews/round-2.md"] {
            std::fs::write(docs.join(f), "# x\n").unwrap();
        }
        features::add(d.path(), "Web chat", None).unwrap();
        let names: Vec<String> = rows(d.path()).iter().map(|r| r.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["overview.md", "architecture.md", "zeta.md", "web-chat.md", "round-2.md", "round-1.md"]);
    }
}
