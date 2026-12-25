//! A project's architecture, for the person to decide on (`project_architecture_*`): over its text in
//! the Docs tab, where it stands, what changed since they approved it and what the code does against
//! it; and a card for each change a build asks for, shown wherever they look for the next step.

use crate::docs_view::DocRow;
use crate::features_view::TAB_DOCS;
use crate::i18n::{tr, trf};
use crate::theme::{self, Tokens};
use crate::{CraftApp, widgets};
use egui::{RichText, Ui};
use product_craft_engine::architecture::{self, ArchitectureStatus, Library, Part, Proposal};
use product_craft_engine::evidence::ToolError;
use product_craft_engine::features::{self, FeatureStatus};
use product_craft_engine::workspace::Workspace;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// How tall a list over the architecture's text gets before it scrolls.
const LIST_HEIGHT: f32 = 180.0;

/// What the person is deciding about the open project's architecture.
#[derive(Debug, Default)]
pub struct Deciding {
    /// What the code does against the text being read; none until it's known.
    against: Option<Against>,
    /// An approval, a return or an answer under way: one at a time.
    job: Option<u64>,
    /// What they typed for each change asked for, by feature.
    reasons: std::collections::HashMap<String, String>,
}

/// What the code does against one text of an architecture. Approving accepts it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Against {
    root: PathBuf,
    digest: String,
    /// In plain words, with the file and line.
    departures: Vec<String>,
    /// What no program could check.
    not_read: Vec<String>,
    /// Why the code couldn't be held against it.
    failed: Option<String>,
}

/// The changes to the architecture that wait for the person.
fn waiting(app: &CraftApp) -> Vec<Proposal> {
    app.facts.architecture.proposals.iter().filter(|p| p.refused.is_none()).cloned().collect()
}

/// Over the architecture's `text` in the Docs tab: where it stands and what the person can do.
pub(crate) fn head(app: &mut CraftApp, ui: &mut Ui, ws: &Workspace, text: &str) {
    let t = Tokens::get(ui.ctx());
    let now = app.facts.architecture.clone();
    let (stands, about) = match now.status {
        ArchitectureStatus::Missing => return,
        ArchitectureStatus::NeedsApproval => (
            tr("Waiting for you"),
            tr(
                "This is how the project is put together. No feature is built until you approve it. Every build is then held to it, whichever AI does the work.",
            ),
        ),
        ArchitectureStatus::Approved => (
            trf("You approved it on {date}.", &[("date", now.approved_on.as_deref().unwrap_or("-"))]),
            tr("Every build is held to it. One that needs something else stops and asks you."),
        ),
        ArchitectureStatus::Changed => (
            tr("It changed after you approved it."),
            tr("No feature is built until you approve it as it is now, or put the approved one back. Until then the approved one is what counts."),
        ),
    };
    ui.label(RichText::new(stands).font(theme::semibold(theme::SMALL)));
    ui.add(egui::Label::new(RichText::new(about).color(t.text_dim).size(theme::SMALL)).wrap());
    let open = now.status != ArchitectureStatus::Approved;
    let digest = architecture::digest(text);
    let against = app.architecture.against.clone().filter(|a| a.root == ws.root && a.digest == digest);
    let idle = app.architecture.job.is_none() && !app.studying_open();
    ui.horizontal_wrapped(|ui| {
        // Not before they can see what approving accepts.
        if open && now.architecture.problems.is_empty() && widgets::primary_icon(ui, None, "Approve", idle && against.is_some()).clicked() {
            app.approve_architecture(ws.root.clone(), digest.clone());
        }
        if now.status == ArchitectureStatus::Changed && idle && widgets::secondary(ui, Some("history"), "Put the approved one back").clicked() {
            app.restore_architecture(ws.root.clone());
        }
        let again = widgets::secondary(ui, Some("book-open"), "Write it again");
        if again.on_hover_text(tr("An AI writes it again from the specs and the code, another one checks it, and then it waits for you.")).clicked() && idle {
            app.write_architecture();
        }
    });
    if !now.architecture.problems.is_empty() {
        let why = tr("It can't be approved yet: a program has to be able to read its two lists. Have it written again, or put these lines right.");
        list(ui, "architecture-problems", &why, &now.architecture.problems, t.danger);
    }
    if !now.changed.is_empty() {
        let changed: Vec<String> = now.changed.iter().map(|l| l.replacen(" - ", " ", 1)).collect();
        list(ui, "architecture-changed", &tr("What changed since you approved it"), &changed, t.text);
    }
    if open {
        match against {
            None => {
                ui.label(RichText::new(tr("Checking the code against it…")).color(t.text_dim).size(theme::SMALL));
            }
            Some(a) => code_against_it(ui, &t, &a),
        }
    }
    asked(app, ui, ws);
}

fn code_against_it(ui: &mut Ui, t: &Tokens, a: &Against) {
    if let Some(why) = &a.failed {
        ui.add(egui::Label::new(RichText::new(format!("{} {why}", tr("The code couldn't be checked against it."))).color(t.danger).size(theme::SMALL)).wrap());
    } else if a.departures.is_empty() {
        ui.label(RichText::new(tr("The code keeps to it.")).color(t.text_dim).size(theme::SMALL));
    } else {
        let n = a.departures.len().to_string();
        let about = trf("The code goes against it in {n} place(s). Approving accepts these as they are; no build may add to them.", &[("n", &n)]);
        list(ui, "architecture-against", &about, &a.departures, t.text);
    }
    if !a.not_read.is_empty() {
        let about = trf("No program can check this here, so the AI that reviews each build reads it: {list}.", &[("list", &a.not_read.join(", "))]);
        ui.add(egui::Label::new(RichText::new(about).color(t.text_dim).size(theme::SMALL)).wrap());
    }
}

/// A titled list that scrolls when it's long.
fn list(ui: &mut Ui, id: &str, title: &str, lines: &[String], color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(theme::SMALL))).wrap());
    egui::ScrollArea::vertical().id_salt(id).max_height(LIST_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        for line in lines {
            ui.add(egui::Label::new(RichText::new(line).font(theme::mono(theme::CAPTION)).color(color)).wrap());
        }
    });
}

/// A card for each change to the architecture a build asks for, to accept or refuse.
pub(crate) fn asked(app: &mut CraftApp, ui: &mut Ui, ws: &Workspace) {
    let t = Tokens::get(ui.ctx());
    for p in waiting(app) {
        let feature = app.facts.features.iter().find(|f| f.slug == p.feature).map_or_else(|| p.feature.clone(), |f| f.title.clone());
        let mut reason = app.architecture.reasons.remove(&p.feature).unwrap_or_default();
        let mut answer = None;
        widgets::card(&t).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = trf("{feature} needs a change to the architecture", &[("feature", &feature)]);
            let title = ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(theme::BODY))).wrap());
            // It appears when a build stops, wherever the person's focus is.
            title.ctx.accesskit_node_builder(title.id, |node| node.set_live(egui::accesskit::Live::Polite));
            ui.add(egui::Label::new(RichText::new(&p.title).color(t.text)).wrap());
            if !p.why.is_empty() {
                ui.add(egui::Label::new(RichText::new(&p.why).color(t.text_dim).size(theme::SMALL)).wrap());
            }
            for line in p.parts.iter().map(Part::line).chain(p.libraries.iter().map(Library::line)) {
                ui.add(egui::Label::new(RichText::new(format!("+ {line}")).font(theme::mono(theme::CAPTION))).wrap());
            }
            if !p.problems.is_empty() {
                let why = trf("It can't be accepted as it's written: {why}.", &[("why", &p.problems.join("; "))]);
                ui.add(egui::Label::new(RichText::new(why).color(t.danger).size(theme::SMALL)).wrap());
            }
            let hint = "Why, or what to do instead (optional)";
            let field = ui.add(widgets::field(ui, &mut reason, hint).desired_width(f32::INFINITY));
            widgets::named(field, &tr(hint));
            ui.horizontal_wrapped(|ui| {
                let idle = app.architecture.job.is_none();
                if p.problems.is_empty() && widgets::primary_icon(ui, None, "Accept", idle).clicked() {
                    answer = Some(true);
                }
                if widgets::secondary(ui, Some("x"), "Refuse").clicked() && idle {
                    answer = Some(false);
                }
                ui.label(RichText::new(tr("Its build waits for you. The others go on.")).color(t.text_dim).size(theme::SMALL));
            });
        });
        ui.add_space(theme::space::SM);
        if let Some(accept) = answer {
            app.answer_architecture(ws.root.clone(), p.feature.clone(), accept, reason.clone());
        }
        app.architecture.reasons.insert(p.feature, reason);
    }
}

impl CraftApp {
    /// Read the open project's architecture in its Docs tab.
    pub fn open_architecture(&mut self) {
        let Some(path) = self.workspace.as_ref().map(|w| architecture::path(&w.app_dir())) else { return };
        self.project_tab = TAB_DOCS;
        self.open_doc(DocRow { path, title: "architecture".to_string(), feature: None });
    }

    /// The architecture is being read: see what the code does against it, unless it's approved.
    pub(crate) fn check_architecture(&mut self) {
        let Some(ws) = &self.workspace else { return };
        if architecture::status(ws) == ArchitectureStatus::Approved {
            return;
        }
        self.architecture.against = None;
        let root = ws.root.clone();
        self.act("project_architecture_show", json!({"project": root}), tr("Check the code against the architecture"));
    }

    /// What the code does against it is known, or why it isn't.
    pub(crate) fn architecture_checked(&mut self, params: &Value, result: Result<Value, ToolError>) {
        let Some(root) = params["project"].as_str().map(PathBuf::from) else { return };
        let now = result.as_ref().map(|v| &v["architecture"]).unwrap_or(&Value::Null);
        let texts = |v: &Value, key: &str| -> Vec<String> {
            let text = |d: &Value| d.as_str().or_else(|| d["text"].as_str()).map(str::to_string);
            v[key].as_array().into_iter().flatten().filter_map(text).collect()
        };
        let read = self.doc_view.as_ref().map(|v| architecture::digest(&v.text)).unwrap_or_default();
        self.architecture.against = Some(Against {
            root,
            digest: now["digest"].as_str().map_or(read, str::to_string),
            departures: texts(now, "departures"),
            not_read: texts(now, "not_read"),
            failed: result.as_ref().err().map(ToolError::for_people),
        });
    }

    /// Approve the architecture, as the person who read the text with this `digest`.
    pub fn approve_architecture(&mut self, project: PathBuf, digest: String) {
        self.architecture.job = Some(self.act("project_architecture_approve", json!({"project": project, "digest": digest}), tr("Approve the architecture")));
    }

    /// Put the approved architecture back in place of one that changed since.
    pub fn restore_architecture(&mut self, project: PathBuf) {
        self.architecture.job = Some(self.act("project_architecture_restore", json!({"project": project}), tr("Put the approved architecture back")));
    }

    /// Answer a change to the architecture that a feature's build asked for.
    pub fn answer_architecture(&mut self, project: PathBuf, feature: String, accept: bool, reason: String) {
        let reason = Some(reason.trim().to_string()).filter(|r| !r.is_empty());
        let params = json!({"project": project, "feature": feature, "accept": accept, "reason": reason});
        self.architecture.job = Some(self.act("project_architecture_answer", params, tr("Answer a change to the architecture")));
    }

    /// The architecture alone was written again: show it.
    pub(crate) fn architecture_written(&mut self, params: &Value) {
        self.toast(tr("The architecture is written. Read it, then approve it."), false);
        if self.workspace.as_ref().is_some_and(|w| params["project"].as_str().is_some_and(|p| w.root == Path::new(p))) {
            self.open_architecture();
        }
    }

    /// The architecture being read changed on the disk: read it again.
    pub(crate) fn follow_architecture(&mut self) {
        let now = &self.facts.architecture;
        let Some(view) = self.doc_view.as_ref().filter(|v| v.row.path == now.path) else { return };
        if now.digest.as_ref().is_some_and(|d| *d != architecture::digest(&view.text)) {
            let row = view.row.clone();
            self.open_doc(row);
        }
    }

    /// The person decided: show where it stands now, and go on with what waited for it.
    pub(crate) fn architecture_decided(&mut self, tool: &str, params: &Value, result: Result<Value, ToolError>) {
        self.architecture.job = None;
        self.refresh_side_panel();
        let reading = self.doc_view.as_ref().zip(self.workspace.as_ref()).is_some_and(|(v, ws)| v.row.path == architecture::path(&ws.app_dir()));
        let decided = match result {
            Ok(v) => v,
            Err(e) => {
                self.toast(e.for_people(), true);
                if reading {
                    // It may have changed under them: show what it is now.
                    self.open_architecture();
                }
                return;
            }
        };
        let Some(root) = params["project"].as_str().map(PathBuf::from) else { return };
        if let Some(ws) = self.workspace.as_mut().filter(|w| w.root == root) {
            let _ = ws.reload();
            // Said at once: the project's other facts are read again within a second.
            self.facts.architecture = architecture::standing(ws);
            if reading {
                self.open_architecture();
            }
        }
        match tool {
            "project_architecture_approve" => self.toast(tr("Approved. Every build is held to it from now on."), false),
            "project_architecture_restore" => self.toast(tr("The architecture you approved is back."), false),
            _ => {
                if let Some(f) = params["feature"].as_str() {
                    self.architecture.reasons.remove(f);
                }
            }
        }
        self.go_on_after(&root, &decided["answer"]);
    }

    /// Start what waited for the person's decision: the feature that asked for `answer`, the queue,
    /// or the work outside any feature that asked.
    fn go_on_after(&mut self, root: &Path, answer: &Value) {
        let Ok(ws) = Workspace::open(root) else { return };
        let feature = |slug: &Value| slug.as_str().and_then(|s| features::find(&ws.app_dir(), s).ok());
        if let Some(f) = feature(&answer["feature"]["slug"]).filter(|f| f.status == FeatureStatus::Approved) {
            return self.build_in(ws, &f);
        }
        if self.queue_active.contains(root) {
            return self.continue_queue(root, true);
        }
        let asked = &answer["proposal"];
        let Some(title) = asked["title"].as_str().filter(|_| feature(&asked["feature"]).is_none()) else { return };
        if self.workspace.as_ref().is_some_and(|w| w.root == root) {
            let accepted = answer["accepted"].as_bool() == Some(true);
            self.follow_up(Some(if accepted {
                format!("I accepted the change to the architecture you asked for, \"{title}\". Go on with it.")
            } else {
                format!("I refused the change to the architecture you asked for, \"{title}\" (the reason is in its file). Find another way inside the architecture as it is.")
            }));
        }
    }

    /// Whether the open project's architecture has to be approved before any feature is built; it is
    /// shown to the person then, with why.
    pub(crate) fn architecture_first(&mut self, ws: &Workspace) -> bool {
        let Some(why) = not_yet(ws) else { return false };
        if architecture::status(ws) != ArchitectureStatus::Missing {
            self.open_architecture();
        }
        self.toast(why, true);
        true
    }
}

/// Why no feature of `ws` can be built yet, for the person; none when its architecture is approved.
pub(crate) fn not_yet(ws: &Workspace) -> Option<String> {
    match architecture::status(ws) {
        ArchitectureStatus::Approved => None,
        ArchitectureStatus::Missing => Some(tr("This project has no architecture yet. Have it written and approve it first: every build is held to it.")),
        ArchitectureStatus::NeedsApproval => Some(tr("Read the architecture and approve it first: every build is held to it.")),
        ArchitectureStatus::Changed => Some(tr("The architecture changed after you approved it. Approve it as it is now, or put the approved one back.")),
    }
}
