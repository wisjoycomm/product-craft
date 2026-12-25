//! What the open project takes after, changed once it's made: something more to look at, something
//! left out, and how near to them it's to be. The next study looks at what was added.

use crate::i18n::tr;
use crate::make;
use crate::state::{Also, Modal};
use crate::theme::{self, Tokens};
use crate::{CraftApp, Pick, icons, widgets};
use egui::{RichText, Ui};
use product_craft_engine::evidence::ToolError;
use product_craft_engine::workspace::{Likeness, TargetRef, Workspace};
use serde_json::{Value, json};

/// What the person is changing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TakesAfterDraft {
    /// What it's to take after besides what it recreates.
    others: Vec<Also>,
    /// The website's address being typed.
    url: String,
    typing: bool,
    /// Art of its own; none: not chosen yet, as for a project that took after nothing
    /// ([`TakesAfterDraft::own_art`]).
    own_art: Option<bool>,
    /// The apps open in emulators are being copied.
    copying: bool,
}

impl TakesAfterDraft {
    fn of(ws: &Workspace) -> Self {
        let m = &ws.manifest;
        let others = m.other_originals.iter().map(|o| Also { original: o.clone(), game: false }).collect();
        TakesAfterDraft { others, own_art: m.likeness.map(|l| l == Likeness::OwnArt), ..Default::default() }
    }

    /// What is chosen, or else what fits: the person's own project has a look already, and keeps it.
    fn own_art(&self, ws: &Workspace) -> bool {
        self.own_art.unwrap_or(ws.manifest.own_project())
    }

    /// One more, unless the project or the draft has it.
    fn add(&mut self, original: TargetRef, game: bool, main: &TargetRef) {
        if !original.same_as(main) && !self.others.iter().any(|a| a.original.same_as(&original)) {
            self.others.push(Also { original, game });
        }
    }

    /// The whole address in the field goes with the rest, whether Add was pressed or not.
    fn add_typed(&mut self, main: &TargetRef) {
        let url = make::normalize_url(&self.url);
        if !url.is_empty() && make::url_problem(&url).is_none() {
            self.add(TargetRef::Website { url }, false, main);
            self.url.clear();
            self.typing = false;
        }
    }

    /// What `project_originals` is called with; none when nothing changes.
    fn change(&self, ws: &Workspace) -> Option<Value> {
        let now = &ws.manifest.other_originals;
        let wanted = |o: &TargetRef| self.others.iter().any(|a| a.original.same_as(o));
        let add: Vec<String> = self.others.iter().map(|a| &a.original).filter(|o| !now.iter().any(|n| n.same_as(o))).map(TargetRef::full_name).collect();
        let remove: Vec<String> = now.iter().filter(|o| !wanted(o)).map(TargetRef::full_name).collect();
        let any = ws.manifest.target != TargetRef::None || !self.others.is_empty();
        let likeness = if self.own_art(ws) { Likeness::OwnArt } else { Likeness::Same };
        let likeness = Some(likeness).filter(|l| any && Some(*l) != ws.manifest.likeness);
        (!add.is_empty() || !remove.is_empty() || likeness.is_some()).then(|| json!({"project": ws.root, "add": add, "remove": remove, "likeness": likeness}))
    }
}

/// Where the apps copied from emulators are kept.
fn apps_dir(ws: &Workspace) -> std::path::PathBuf {
    ws.reference_dir().join("apps")
}

/// "What should it be like?" for the open project.
pub(crate) fn modal(app: &mut CraftApp, ui: &mut Ui, close: &mut bool) {
    let Some(ws) = app.workspace.clone() else {
        *close = true;
        return;
    };
    let t = Tokens::get(ui.ctx());
    let mut draft = std::mem::take(&mut app.state.takes_after);
    let main = ws.manifest.target.clone();
    ui.label(theme::heading(tr("What should it be like?"), theme::SECTION));
    let says = if main == TargetRef::None {
        tr("The next study looks at these and plans what they do and your project doesn't. What it does already stays as it is.")
    } else {
        tr("Your version is compared with the main one. The others are looked at too.")
    };
    ui.add(egui::Label::new(RichText::new(says).color(t.text_dim)).wrap());
    ui.add_space(theme::space::MD);
    let mut opened = false;
    match make::tiles(ui, draft.typing) {
        Some(Some(pick)) => app.pick(pick),
        Some(None) => {
            draft.typing = !draft.typing || !draft.url.is_empty();
            opened = true;
        }
        None => {}
    }
    // Deep mode: an app is copied whole, to be read. TapTap for Windows never gives its games' files.
    if app.settings.deep_mode {
        ui.add_space(theme::space::SM);
        ui.horizontal(|ui| {
            let button = widgets::Button::new(widgets::ButtonKind::Secondary, "The game open in an emulator").icon(Some("smartphone")).enabled(!draft.copying);
            if ui
                .add(button)
                .on_hover_text(tr("Open the game in TapTap, LDPlayer or another emulator first. Its app file is copied into this project."))
                .clicked()
            {
                draft.copying = true;
                app.find_open_apps(&ws);
            }
            if draft.copying {
                ui.add(widgets::Spinner::new().size(theme::icon::SM));
                ui.label(RichText::new(tr("Copying it. A big game takes a few minutes…")).size(theme::SMALL).color(t.text_dim));
            }
        });
    }
    ui.add_space(theme::space::SM);
    if main != TargetRef::None {
        make::original_line(ui, &Also { original: main.clone(), game: false }, |ui, _| {
            ui.label(RichText::new(tr("the main one")).size(theme::SMALL).color(t.text_dim));
        });
    }
    let mut out = None;
    for (i, one) in draft.others.iter().enumerate() {
        make::original_line(ui, one, |ui, name| {
            if make::leave_out(ui, name) {
                out = Some(i);
            }
        });
    }
    if let Some(i) = out {
        draft.others.remove(i);
    }
    if draft.typing || !draft.url.is_empty() {
        ui.add_space(theme::space::SM);
        if make::address_field(ui, &mut draft.url, opened) {
            draft.add_typed(&main);
        }
    }
    let all = || std::iter::once(&main).chain(draft.others.iter().map(|a| &a.original)).filter(|o| **o != TargetRef::None);
    if all().next().is_some() || !draft.url.is_empty() {
        let local = all().any(|o| o.local().is_some());
        ui.add_space(theme::space::MD);
        if let Some(own_art) = make::how_near(ui, draft.own_art(&ws), local, app.settings.deep_mode, 0.0) {
            draft.own_art = Some(own_art);
        }
    }
    ui.add_space(theme::space::MD);
    let mut to_save = draft.clone();
    to_save.add_typed(&main);
    // An address that isn't whole is put right, or taken out, first.
    let change = to_save.change(&ws).filter(|_| to_save.url.trim().is_empty());
    ui.horizontal(|ui| {
        let save = widgets::primary_icon(ui, Some("book-open"), "Save and study", change.is_some())
            .on_hover_text(tr("Looks at what you added, updates the docs and plans what is missing. Nothing is built until you approve it."));
        let later = ui.add(widgets::Button::new(widgets::ButtonKind::Secondary, "Save").enabled(change.is_some()));
        if let Some(change) = change.filter(|_| save.clicked() || later.clicked()) {
            app.change_originals(change, save.clicked());
            *close = true;
        }
        if widgets::secondary(ui, None, "Cancel").clicked() {
            *close = true;
        }
    });
    if !app.settings.deep_mode && all().next().is_some() {
        ui.add_space(theme::space::SM);
        ui.horizontal_wrapped(|ui| {
            icons::show(ui, "shield-check", theme::icon::MD, t.icon);
            ui.label(RichText::new(tr("Clean room is on: nothing inside them is read.")).size(theme::SMALL).color(t.text_dim));
        });
    }
    app.state.takes_after = draft;
}

impl CraftApp {
    /// Ask what the open project is to take after besides what it does now.
    pub fn ask_takes_after(&mut self) {
        if let Some(ws) = &self.workspace {
            self.state.takes_after = TakesAfterDraft::of(ws);
            self.state.modal = Some(Modal::TakesAfter);
        }
    }

    /// A folder picked on the create screen is a project already: what was chosen there for it to
    /// take after is offered to that project.
    pub(crate) fn offer_what_was_chosen(&mut self) {
        let chosen = make::originals(&self.state.make);
        let Some(ws) = self.workspace.as_ref().filter(|_| !chosen.is_empty()) else { return };
        let mut draft = TakesAfterDraft::of(ws);
        for original in chosen {
            draft.add(original, false, &ws.manifest.target);
        }
        draft.own_art = draft.own_art.or(Some(self.state.make.own_art));
        if draft.change(ws).is_some() {
            self.state.takes_after = draft;
            self.state.modal = Some(Modal::TakesAfter);
        }
    }

    /// What was picked while the dialog is open is for it, not for the create screen behind it.
    pub(crate) fn picked_original(&mut self, original: TargetRef, pick: Pick) {
        let game = pick == Pick::TargetFolder;
        match &self.workspace {
            Some(ws) if self.state.modal == Some(Modal::TakesAfter) => {
                let main = ws.manifest.target.clone();
                self.state.takes_after.add(original, game, &main);
            }
            _ => make::add(self, original, game),
        }
    }

    /// Copy the app that is open in each emulator into the project (`adb_open_apps_find`).
    fn find_open_apps(&mut self, ws: &Workspace) {
        let dir = apps_dir(ws);
        self.act("adb_open_apps_find", json!({"save_in": dir}), tr("The game open in an emulator"));
    }

    /// Those apps were copied: each is added to the dialog, where one that isn't wanted is taken out.
    pub(crate) fn open_apps_found(&mut self, params: &Value, result: Result<Value, ToolError>) {
        self.state.takes_after.copying = false;
        let found = match result {
            Ok(found) => found,
            Err(e) => return self.toast(e.for_people(), true),
        };
        let apks: Vec<&str> = found["emulators"].as_array().into_iter().flatten().filter_map(|e| e["apk"].as_str()).collect();
        if apks.is_empty() {
            return self.toast(tr("No game is open in an emulator. Open it in TapTap, LDPlayer or another emulator, leave it open and try again."), true);
        }
        let Some(ws) = self.workspace.as_ref().filter(|w| params["save_in"].as_str().is_some_and(|d| apps_dir(w) == std::path::Path::new(d))) else { return };
        if self.state.modal != Some(Modal::TakesAfter) {
            self.state.takes_after = TakesAfterDraft::of(ws);
            self.state.modal = Some(Modal::TakesAfter);
        }
        for apk in apks {
            self.picked_original(TargetRef::Local { path: apk.into() }, Pick::TargetPhone);
        }
    }

    /// Save the change (`project_originals`), then `study` the project.
    fn change_originals(&mut self, change: Value, study: bool) {
        self.study_after_originals = study;
        self.act("project_originals", change, tr("What should it be like?"));
    }

    /// The change was saved, or wasn't: the study it was for starts only then.
    pub(crate) fn originals_changed(&mut self, params: &Value, result: Result<Value, ToolError>) {
        let study = std::mem::take(&mut self.study_after_originals);
        if let Err(e) = result {
            return self.toast(e.for_people(), true);
        }
        // What the create screen had for it is used up.
        let used = make::originals(&self.state.make);
        let open = self.workspace.as_mut().filter(|w| params["project"].as_str().is_some_and(|p| w.root == std::path::Path::new(p)));
        let Some(ws) = open else { return };
        let _ = ws.reload();
        if !used.is_empty() && used.iter().all(|o| ws.manifest.originals().any(|known| known.same_as(o))) {
            make::clear_originals(&mut self.state.make);
        }
        self.refresh_side_panel();
        if study {
            self.study_project();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use product_craft_engine::Mode;
    use product_craft_engine::workspace::ExistingFiles;

    fn site(name: &str) -> TargetRef {
        TargetRef::Website { url: format!("https://{name}.test") }
    }

    /// Only what changes is saved: an address that was typed and not added counts, one the project
    /// has already doesn't, and a project that takes after nothing has nothing to be near to.
    #[test]
    fn only_what_changes_is_saved() {
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        let mut draft = TakesAfterDraft::of(&ws);
        assert_eq!(draft.change(&ws), None);
        draft.url = "tea.test".into();
        draft.add_typed(&TargetRef::None);
        draft.url = "https://tea.test/".into();
        draft.add_typed(&TargetRef::None);
        draft.own_art = Some(true);
        let change = draft.change(&ws).unwrap();
        assert_eq!((&change["add"], &change["remove"], &change["likeness"]), (&json!(["https://tea.test"]), &json!([]), &json!("own_art")));

        ws.manifest.other_originals = vec![site("tea"), site("cake")];
        ws.manifest.likeness = Some(Likeness::OwnArt);
        assert_eq!(TakesAfterDraft::of(&ws).change(&ws), None);
        let change = draft.change(&ws).unwrap();
        assert_eq!((&change["add"], &change["remove"], &change["likeness"]), (&json!([]), &json!(["https://cake.test"]), &Value::Null));
        draft.others.clear();
        assert_eq!(draft.change(&ws).unwrap()["likeness"], Value::Null, "nothing is left for it to be near to");
    }

    /// A folder that is a project already gets what was chosen for it, and the create screen lets
    /// go of it once it's saved. What is picked while the dialog is open goes there.
    #[test]
    fn what_was_chosen_is_offered_to_a_project_that_is_there_already() {
        let d = tempfile::tempdir().unwrap();
        let mine = d.path().join("mine");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("index.html"), "<p>Mine</p>").unwrap();
        let mut ws = Workspace::create_at(&mine, "Mine", "Tidy it", TargetRef::None, Some(ExistingFiles::Edit)).unwrap();
        let mut app = crate::demo::app(crate::demo::engine(Mode::Beginner, true));
        app.workspace = Some(ws.clone());
        app.offer_what_was_chosen();
        assert_eq!(app.state.modal, None, "nothing was chosen");

        app.state.make.url = "tea.test".into();
        app.offer_what_was_chosen();
        assert_eq!(app.state.modal, Some(Modal::TakesAfter));
        app.picked_original(TargetRef::Local { path: d.path().join("old.exe") }, Pick::TargetFile);
        let names = |d: &TakesAfterDraft| d.others.iter().map(|a| a.original.label()).collect::<Vec<_>>();
        assert_eq!(names(&app.state.takes_after), ["https://tea.test", "old.exe"]);
        assert_eq!(make::originals(&app.state.make).len(), 1, "it isn't for the create screen");

        // The game open in an emulator goes there too, also when the dialog was closed meanwhile.
        app.state.modal = None;
        app.workspace = Some(ws.clone());
        let found = json!({"emulators": [{"app": null, "apk": null}, {"app": "a.game", "apk": apps_dir(&ws).join("a.game.apk")}]});
        app.open_apps_found(&json!({"save_in": apps_dir(&ws)}), Ok(found));
        assert_eq!((app.state.modal.clone(), names(&app.state.takes_after)), (Some(Modal::TakesAfter), vec!["a.game.apk".to_string()]));

        ws.set_person(|m| m.other_originals = vec![site("tea")]).unwrap();
        app.originals_changed(&json!({"project": mine}), Ok(json!({})));
        assert!(make::originals(&app.state.make).is_empty());
        assert!(app.workspace.as_ref().unwrap().manifest.has_originals());
    }
}
