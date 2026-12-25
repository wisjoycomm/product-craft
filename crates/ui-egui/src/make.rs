//! The front door, for people new to computers: one screen that starts any project. Where it goes,
//! what it should be like (any number of websites, apps, games and phone apps, or nothing), how near
//! to that it's to be, and one big Start button. Words are asked for only when nothing else says what
//! to make. The first run is always the study: nothing is built until its docs are approved.

use crate::i18n::{tr, trf};
use crate::state::{Also, MakeDraft, Screen};
use crate::theme::{self, Tokens};
use crate::{CraftApp, Pick, icons, widgets};
use egui::{RichText, Sense, Ui, Vec2};
use product_craft_engine::Mode;
use product_craft_engine::tools::web_common;
use product_craft_engine::workspace::{ExistingFiles, Status, TargetRef};

/// Offered while nothing says what to make.
const SUGGESTIONS: &[&str] = &["A website for my bakery", "A simple snake game"];

/// The first http(s) address in some text.
pub fn find_url(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '<' | '>' | ',' | '.' | ';')))
        .find(|w| w.starts_with("http://") || w.starts_with("https://"))
        .map(str::to_string)
}

/// Why a typed web address can't be used, or `None` when it's fine (or empty).
pub fn url_problem(typed: &str) -> Option<&'static str> {
    let t = typed.trim();
    if t.is_empty() {
        return None;
    }
    let url = normalize_url(t);
    let host = url.split("://").nth(1).unwrap_or_default().split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default();
    let ok = (url.starts_with("http://") || url.starts_with("https://"))
        && !t.chars().any(char::is_whitespace)
        && (host == "localhost" || (host.contains('.') && !host.starts_with('.') && !host.ends_with('.')));
    (!ok).then_some("Enter a full web address, like example.com or https://example.com/page.")
}

/// "example.com" → "https://example.com"; anything with a scheme is kept.
pub fn normalize_url(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() || t.contains("://") { t.to_string() } else { format!("https://{t}") }
}

/// The person's own files are the app, edited in place: it recreates nothing, and what it takes after
/// is only looked at.
pub fn own(d: &MakeDraft) -> bool {
    d.existing == Some(ExistingFiles::Edit)
}

/// The address being typed, once it's a whole one: it counts before Add is pressed.
fn typed(d: &MakeDraft) -> Option<TargetRef> {
    let url = normalize_url(&d.url);
    (!url.is_empty() && url_problem(&url).is_none()).then_some(TargetRef::Website { url })
}

/// What was picked or typed for it to take after, the main one first.
fn chosen(d: &MakeDraft) -> Vec<TargetRef> {
    let picked = std::iter::once(&d.target).chain(d.also.iter().map(|a| &a.original)).filter(|o| **o != TargetRef::None);
    let mut all: Vec<TargetRef> = picked.cloned().collect();
    all.extend(typed(d).filter(|t| !all.contains(t)));
    all
}

/// Everything the draft takes after, the main one first: what was picked or typed, else an address in
/// the request of something new (in the person's own project that is a link to add).
pub fn originals(d: &MakeDraft) -> Vec<TargetRef> {
    let mut all = chosen(d);
    if all.is_empty() && !own(d) {
        all.extend(find_url(&d.request).map(|url| TargetRef::Website { url }));
    }
    all
}

/// What the draft recreates, and what its app is compared with.
pub fn resolve_target(d: &MakeDraft) -> TargetRef {
    product_craft_ai::rebuild::project::split_originals(originals(d), d.existing).0
}

/// Something says what to make: words, what it takes after, or files that are there already.
pub fn enough(d: &MakeDraft) -> bool {
    !d.request.trim().is_empty() || says_itself(d)
}

/// It's clear what to make without a word typed.
fn says_itself(d: &MakeDraft) -> bool {
    d.existing.is_some() || !chosen(d).is_empty()
}

/// Take after one more thing. The first is the main one.
pub fn add(app: &mut CraftApp, original: TargetRef, game: bool) {
    let d = &mut app.state.make;
    // An address typed before this was picked comes before it.
    let before = typed(d);
    if before.is_some() {
        d.url.clear();
    }
    d.editing_url = !d.url.is_empty();
    for (original, game) in before.map(|b| (b, false)).into_iter().chain([(original, game)]) {
        let d = &mut app.state.make;
        if d.target == TargetRef::None {
            set_main(app, Also { original, game });
        } else if d.target != original && d.also.iter().all(|a| a.original != original) {
            d.also.push(Also { original, game });
        }
    }
}

/// Nothing is chosen any more for the next project to take after.
pub(crate) fn clear_originals(d: &mut MakeDraft) {
    (d.target, d.game, d.found, d.builder, d.editing_url) = (TargetRef::None, false, None, None, false);
    d.also.clear();
    d.url.clear();
}

/// The main one is another now: what was looked up or picked for the last one goes.
fn set_main(app: &mut CraftApp, main: Also) {
    let d = &mut app.state.make;
    (d.target, d.game, d.found, d.builder) = (main.original, main.game, None, None);
    app.look_up_engine();
}

/// Leave out the `i`th thing it takes after; the next becomes the main one when that was it.
fn remove(app: &mut CraftApp, i: usize) {
    let also = &mut app.state.make.also;
    match i.checked_sub(1) {
        Some(i) if i < also.len() => drop(also.remove(i)),
        Some(_) => {}
        None => {
            let next = if also.is_empty() { Also { original: TargetRef::None, game: false } } else { also.remove(0) };
            set_main(app, next);
        }
    }
}

/// The `i`th thing it takes after changes places with the main one.
fn make_main(app: &mut CraftApp, i: usize) {
    let d = &mut app.state.make;
    let main = Also { original: d.target.clone(), game: d.game };
    if let Some(other) = i.checked_sub(1).and_then(|i| d.also.get_mut(i)) {
        let other = std::mem::replace(other, main);
        set_main(app, other);
    }
}

/// Why Start can't start yet; none when it can.
pub fn why_not(app: &CraftApp) -> Option<String> {
    let d = &app.state.make;
    if app.creating.is_some() {
        Some(tr("Wait until the new project is made."))
    } else if app.signing_in.is_some() {
        Some(tr("Finish signing in to the site first."))
    } else if let Some(problem) = url_problem(&d.url) {
        Some(tr(problem))
    } else if d.folder_files.is_some() && d.existing.is_none() {
        Some(tr("Say how to use the files in that folder first."))
    } else if !enough(d) {
        Some(tr("Say what you want first."))
    } else {
        (closed(app) && untold(d)).then(|| tr("Say what it does, add pictures of it, or choose Deep: in Clean room nothing inside it is read."))
    }
}

/// Clean room leaves nothing to go by in what it takes after: programs alone, not to be read, and not to
/// be started for a look either.
fn closed(app: &CraftApp) -> bool {
    let d = &app.state.make;
    let all = originals(d);
    !app.settings.deep_mode && !app.settings.runtime_study && d.existing.is_none() && !all.is_empty() && all.iter().all(|o| o.local().is_some())
}

/// Nothing was said or shown.
fn untold(d: &MakeDraft) -> bool {
    d.request.trim().is_empty() && d.pictures.is_empty()
}

/// A game is being copied or made, so it's built with a game engine ("Build with").
pub fn is_game(kinds: &product_craft_ai::rebuild::KindRegistry, d: &MakeDraft) -> bool {
    use product_craft_ai::rebuild::GameKind;
    if let Some(stack) = own_stack(kinds, d) {
        return product_craft_engines::game::Builder::from_stack(stack).is_some();
    }
    d.found.is_some()
        || (d.game && matches!(d.target, TargetRef::Local { .. }))
        || kinds.choose(&d.request, &resolve_target(d), false).is_some_and(|(k, _)| k.id() == GameKind::ID)
}

/// What the person's own files are built with, when they're the app and the request names no
/// other stack (the run decides the same way: `project::first_stack`).
pub fn own_stack<'a>(kinds: &product_craft_ai::rebuild::KindRegistry, d: &'a MakeDraft) -> Option<&'a str> {
    let own = d.existing == Some(ExistingFiles::Edit) && kinds.named(&d.request, &resolve_target(d)).is_none();
    d.folder_stack.as_deref().filter(|_| own)
}

/// The front door: make something, or just look inside something.
pub fn hero(app: &mut CraftApp, ui: &mut Ui, w: f32) {
    let t = Tokens::get(ui.ctx());
    // The ways in, with Simple / Advanced at the row's end (it adds no height above Start), or
    // on a line of its own when the window is too narrow for both.
    let (picked, fits) = ui
        .horizontal(|ui| {
            let picked = widgets::segmented(ui, &["Make something", "Just look inside"], usize::from(app.state.make.look), theme::ControlSize::Large);
            let fits = ui.available_width() >= mode_choice_width(ui);
            if fits {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| mode_choice(app, ui));
            }
            (picked, fits)
        })
        .inner;
    if !fits {
        ui.add_space(theme::space::SM);
        ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| mode_choice(app, ui)));
    }
    if let Some(i) = picked {
        app.state.make.look = i == 1;
    }
    ui.add_space(theme::space::LG);
    if app.state.make.look {
        look(app, ui, w);
        return;
    }
    ui.label(theme::heading(tr("What do you want to make?"), theme::TITLE));
    ui.add_space(theme::space::SM);
    let lead = tr("Its docs come first: the features, how it's put together and how it's tested. You approve them, then it's built.");
    ui.label(RichText::new(lead).size(theme::LEAD).color(t.text_dim));
    ui.add_space(theme::space::LG);
    widgets::card(&t).inner_margin(theme::pad::ROOMY).show(ui, |ui| {
        ui.set_width(w - 50.0);
        step_title(ui, 1, &tr("Where does it go?"), false);
        ui.add_space(theme::space::XS);
        crate::folders::place(app, ui);
        ui.add_space(theme::space::MD);
        step_title(ui, 2, &tr("What should it be like?"), true);
        ui.add_space(theme::space::SM);
        takes_after(app, ui);
        ui.add_space(theme::space::MD);
        let sent = words(app, ui);
        engine_choices(app, ui);
        ui.add_space(theme::space::MD);
        start(app, ui, sent);
    });
}

/// Who builds it, and Start. `sent`: it was asked for from the keyboard.
fn start(app: &mut CraftApp, ui: &mut Ui, sent: bool) {
    widgets::tall_row(ui, theme::ControlSize::Hero.height(), |ui| {
        crate::builders::built_by(app, ui);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let why = why_not(app);
            let button = widgets::Button::new(widgets::ButtonKind::Primary, "Start").icon(Some("sparkles")).size(theme::ControlSize::Hero);
            let start = ui.add(button.enabled(why.is_none()));
            let start = match &why {
                None => start.on_hover_text(tr("Studies it and writes its docs. Nothing is built until you approve them.")),
                Some(why) => start.on_disabled_hover_text(why),
            };
            match why {
                None if sent || start.clicked() => app.start_make(),
                Some(why) if sent => app.toast(why, true),
                _ => {}
            }
        });
    });
}

/// What it takes after: each tile adds one, as many as wanted, and each has a line of its own. Then
/// how near to them it's to be, and how closely they may be looked at.
fn takes_after(app: &mut CraftApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let opened = tiles(ui, app.state.make.editing_url).is_some_and(|picked| match picked {
        Some(pick) => {
            app.pick(pick);
            false
        }
        None => {
            // Pressed again with nothing typed, the address field goes away.
            let d = &mut app.state.make;
            d.editing_url = !d.editing_url || !d.url.is_empty();
            true
        }
    });
    list(app, ui);
    // Read after the tile was pressed, so the field shows on that very frame.
    let typing = app.state.make.editing_url || !app.state.make.url.is_empty();
    if typing {
        ui.add_space(theme::space::SM);
        address(app, ui, opened);
    }
    let from_request = chosen(&app.state.make).is_empty();
    let all = originals(&app.state.make);
    if app.signing_in.is_some() {
        // A window already open stays in view, with its way out, whatever is picked meanwhile.
        sign_in(app, ui, None, false);
    } else if from_request && let Some(TargetRef::Website { url }) = all.first() {
        sign_in(app, ui, Some(url), true);
    }
    if !typing && all.is_empty() {
        ui.add_space(theme::space::SM);
        let any = tr("Add as many as you like, or nothing: then it's all your own idea.");
        ui.label(RichText::new(any).size(theme::SMALL).color(t.text_dim));
        return;
    }
    ui.add_space(theme::space::MD);
    let local = all.iter().any(|o| o.local().is_some());
    let near = |app: &mut CraftApp, ui: &mut Ui, ask_h| {
        if let Some(own_art) = how_near(ui, app.state.make.own_art, local, app.settings.deep_mode, ask_h) {
            app.state.make.own_art = own_art;
        }
    };
    // Side by side where both have the room to be read.
    let half = ((ui.available_width() - theme::space::XL) / 2.0).floor();
    if half >= 340.0 {
        // The switches stay on one line where one question takes two.
        let ask_h = [how_near_ask(), how_closely_ask()].map(|ask| ui.painter().layout(ask, theme::semibold(theme::BODY), t.text, half).size().y);
        let ask_h = ask_h[0].max(ask_h[1]);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(half);
                near(app, ui, ask_h);
            });
            ui.add_space(theme::space::XL - ui.spacing().item_spacing.x);
            ui.vertical(|ui| {
                ui.set_width(half);
                how_closely(app, ui, local, ask_h);
            });
        });
    } else {
        near(app, ui, 0.0);
        ui.add_space(theme::space::MD);
        how_closely(app, ui, local, 0.0);
    }
    // Ghidra reads programs, not websites.
    if local {
        ghidra_line(app, ui);
    }
}

/// A tile per kind of thing to take after. What was pressed: what to pick for it, or none for a
/// website, whose address is typed (`typing`: its field is open).
pub(crate) fn tiles(ui: &mut Ui, typing: bool) -> Option<Option<Pick>> {
    let phone = tr("A phone app");
    let tile = |icon, label, on| widgets::Tile { icon, label, blurb: "", on };
    let tiles = [tile("globe", "A website", typing), tile("app-window", "An app", false), tile("puzzle", "A game", false), tile("smartphone", &phone, false)];
    widgets::action_tiles(ui, &tiles, 4, 52.0).map(|i| match i {
        0 => None,
        1 => Some(Pick::TargetFile),
        2 => Some(Pick::TargetFolder),
        _ => Some(Pick::TargetPhone),
    })
}

/// One thing it takes after on a line: what it is, and what can be done with it at the end (`acts`,
/// from the right).
pub(crate) fn original_line(ui: &mut Ui, Also { original, game }: &Also, acts: impl FnOnce(&mut Ui, &str)) {
    let t = Tokens::get(ui.ctx());
    let name = original.label();
    widgets::control_line(ui, |ui| {
        let icon = match original {
            TargetRef::Website { .. } => "globe",
            _ if *game => "puzzle",
            TargetRef::Local { path } if product_craft_ai::rebuild::is_android_app(path) => "smartphone",
            _ => "app-window",
        };
        icons::show(ui, icon, theme::icon::MD, t.icon);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            acts(ui, &name);
            // The name takes what's left: a long one (an app from a mirror) is cut short, whole on hover.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(&name).font(theme::semibold(theme::BODY))).truncate()).on_hover_text(&name);
                if let Some(path) = original.local() {
                    ui.add(egui::Label::new(RichText::new(crate::short_path(path)).color(t.text_faint).size(theme::SMALL)).truncate());
                }
            });
        });
    });
}

/// The button that leaves one of them out.
pub(crate) fn leave_out(ui: &mut Ui, name: &str) -> bool {
    icons::button(ui, "x", theme::ControlSize::Small, false, &trf("Remove {name}", &[("name", name)])).clicked()
}

/// Each thing it takes after on a line, with a way to leave it out or make it the main one.
fn list(app: &mut CraftApp, ui: &mut Ui) {
    enum Act {
        Remove(usize),
        MakeMain(usize),
    }
    let t = Tokens::get(ui.ctx());
    let d = &app.state.make;
    let main = Also { original: d.target.clone(), game: d.game };
    let all: Vec<Also> = std::iter::once(main).chain(d.also.iter().cloned()).filter(|a| a.original != TargetRef::None).collect();
    // The person's own project isn't compared with any of them.
    let ranked = all.len() > 1 && !own(d);
    let mut act = None;
    for (i, one) in all.iter().enumerate() {
        ui.add_space(if i == 0 { theme::space::SM } else { 0.0 });
        original_line(ui, one, |ui, name| {
            if leave_out(ui, name) {
                act = Some(Act::Remove(i));
            }
            if ranked && i == 0 {
                ui.label(RichText::new(tr("the main one")).size(theme::SMALL).color(t.text_dim));
            } else if ranked && widgets::link(ui, "Make it the main one").clicked() {
                act = Some(Act::MakeMain(i));
            }
        });
        if let TargetRef::Website { url } = &one.original
            && app.signing_in.is_none()
        {
            sign_in(app, ui, Some(url), false);
        }
    }
    if ranked {
        ui.add_space(theme::space::XS);
        let compared = tr("Your version is compared with the main one. The others are looked at too.");
        ui.label(RichText::new(compared).size(theme::SMALL).color(t.text_dim));
    }
    match act {
        Some(Act::Remove(i)) => remove(app, i),
        Some(Act::MakeMain(i)) => make_main(app, i),
        None => {}
    }
}

/// The field for a website's address, with Add. Whether that was pressed on a whole address.
/// `opened`: the field was just asked for.
pub(crate) fn address_field(ui: &mut Ui, url: &mut String, opened: bool) -> bool {
    let t = Tokens::get(ui.ctx());
    let label = ui.label(RichText::new(tr("Type the website's address:")).size(theme::BODY).color(t.text_dim));
    ui.add_space(theme::space::XS);
    let mut add_it = false;
    widgets::tall_row(ui, theme::ControlSize::Large.height(), |ui| {
        let r = ui.add(
            egui::TextEdit::singleline(url)
                .hint_text("example.com")
                .desired_width((ui.available_width() - 120.0).clamp(120.0, 520.0))
                .font(egui::FontId::proportional(theme::LEAD))
                .frame(widgets::text_field_frame(&t).inner_margin(theme::pad::ROW)),
        );
        // Named by the line above it; the hint text isn't a name (#2813).
        let r = r.labelled_by(label.id);
        if opened {
            r.request_focus();
        }
        let whole = !url.trim().is_empty() && url_problem(url).is_none();
        let button = ui.add(widgets::Button::new(widgets::ButtonKind::Secondary, "Add").icon(Some("plus")).enabled(whole));
        add_it = whole && (button.clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))));
    });
    // Say what's wrong right under the field, once something has been typed.
    if let Some(problem) = url_problem(url) {
        ui.add_space(theme::space::XS);
        ui.horizontal(|ui| {
            icons::show(ui, "triangle-alert", theme::icon::MD, t.danger);
            ui.label(RichText::new(tr(problem)).color(t.danger).size(theme::BODY));
        });
    }
    add_it
}

/// The address of a website it takes after. Add puts it in the list, for another to be typed.
fn address(app: &mut CraftApp, ui: &mut Ui, opened: bool) {
    let add_it = address_field(ui, &mut app.state.make.url, opened);
    let Some(TargetRef::Website { url }) = typed(&app.state.make) else { return };
    if add_it {
        app.state.make.url.clear();
        add(app, TargetRef::Website { url }, false);
    } else if app.signing_in.is_none() {
        sign_in(app, ui, Some(&url), false);
    }
}

/// A question answered by a switch: the question (at least `ask_h` tall), the switch, and what the
/// answer means.
fn question(ui: &mut Ui, (ask, ask_h): (String, f32), note: &str, options: &[&str], on: usize, means: &str) -> Option<usize> {
    let t = Tokens::get(ui.ctx());
    ui.vertical(|ui| {
        ui.set_min_height(ask_h);
        ui.label(RichText::new(ask).font(theme::semibold(theme::BODY)));
    });
    let picked = widgets::segmented(ui, options, on, theme::ControlSize::Medium);
    let line = |text: &str, color| egui::Label::new(RichText::new(text).size(theme::SMALL).color(color)).wrap();
    ui.add(line(means, t.text_dim));
    if !note.is_empty() {
        ui.add(line(note, t.text_faint));
    }
    picked
}

fn how_near_ask() -> String {
    tr("How near should it be?")
}

/// The same as what it takes after, or art of its own (`own_art`, when that's chosen now).
pub(crate) fn how_near(ui: &mut Ui, own_art: bool, local: bool, deep: bool, ask_h: f32) -> Option<bool> {
    let means = if own_art {
        tr("It works like it, with pictures, models and sounds made for it or free to use.")
    } else if !local {
        tr("It works like it and looks like it.")
    } else if deep {
        tr("It works like it and looks like it. Its own art stays in your copy: loaded from there when yours runs, never saved with your project.")
    } else {
        tr("It works like it and looks like it, as near as can be seen. Using its own art from your copy needs Deep.")
    };
    let (same, art) = (tr("The same"), tr("My own art"));
    question(ui, (how_near_ask(), ask_h), "", &[&same, &art], usize::from(own_art), &means).map(|i| i == 1)
}

fn how_closely_ask() -> String {
    tr("How closely may Product Craft look at it?")
}

/// Clean room or Deep for what it takes after: the title bar's switch, as a plain choice.
fn how_closely(app: &mut CraftApp, ui: &mut Ui, local: bool, ask_h: f32) {
    let deep = app.settings.deep_mode;
    let means = if deep {
        tr("Product Craft reads its code and files with every tool it has. For your private use.")
    } else if local {
        tr("Nothing inside it is read: say below what it does, or add pictures.")
    } else {
        tr("Nothing inside it is read; Product Craft works from what a visitor sees.")
    };
    // The app's one setting (the title bar's switch), not this project's: said where it's chosen.
    let note = tr("For everything you make, like the switch in the title bar.");
    if let Some(i) = question(ui, (how_closely_ask(), ask_h), &note, &["Clean room", "Deep"], usize::from(deep), &means) {
        app.set_deep(i == 1);
    }
}

/// Deep mode on a program: how much memory Ghidra may use, or that it isn't here yet.
fn ghidra_line(app: &mut CraftApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    if app.settings.deep_mode && !app.ghidra_missing() {
        ui.add_space(theme::space::SM);
        ui.horizontal_wrapped(|ui| {
            icons::show(ui, "cpu", theme::icon::MD, t.icon);
            let line = format!("{} {}", crate::engine_ui::ghidra_memory_words(app), tr("More makes a big program's first look faster."));
            ui.label(RichText::new(line).size(theme::SMALL).color(t.text_dim)).on_hover_text(crate::engine_ui::ghidra_memory_guide());
            if widgets::link_sized(ui, "Change", theme::SMALL).clicked() {
                app.state.settings_open = true;
                app.state.settings_tab = crate::state::SettingsTab::Engines;
            }
        });
    }
    if app.settings.deep_mode && app.ghidra_missing() {
        ui.add_space(theme::space::SM);
        widgets::control_row(ui, |ui| {
            icons::show(ui, "triangle-alert", theme::icon::MD, t.warning);
            ui.label(RichText::new(tr("Ghidra isn't on this computer yet, so the built-in decompiler stands in.")).size(theme::SMALL).color(t.text_dim));
            if app.ghidra.job.is_none() && widgets::secondary(ui, Some("download"), "Get Ghidra").clicked() {
                app.state.modal = Some(crate::state::Modal::Ghidra);
            }
        });
    }
}

/// What to make in the person's own words: asked when nothing else says it, or when Clean room keeps
/// what it takes after closed; otherwise there for whoever wants it. True when it was sent from the
/// keyboard.
fn words(app: &mut CraftApp, ui: &mut Ui) -> bool {
    let d = &mut app.state.make;
    let all = chosen(d);
    let local = all.iter().any(|o| o.local().is_some());
    // Once written in, it stays, also while it's emptied to write something else.
    d.say |= !d.request.is_empty() || !d.pictures.is_empty();
    let (told, unread) = (d.say, local && !app.settings.deep_mode);
    let alone = !says_itself(&app.state.make);
    let needed = alone || closed(app);
    let d = &mut app.state.make;
    let mut opened = false;
    if !needed && !unread && !told {
        if !widgets::link(ui, "Add your own words or pictures (optional)").clicked() {
            return false;
        }
        (d.say, opened) = (true, true);
    }
    step_title(ui, 3, &tr("Say what you want"), !needed);
    ui.add_space(theme::space::SM);
    let d = &app.state.make;
    let hint = match all.first() {
        _ if own(d) => tr("For example: add a dark mode"),
        // Clean room can't tell what it does: the words do.
        Some(TargetRef::Local { .. }) if unread && d.game => tr("For example: a game where you dig for gems, dodge monsters and buy better tools"),
        Some(TargetRef::Local { .. }) if unread => tr("For example: a notes app with folders, tags and search"),
        Some(TargetRef::Local { .. }) if d.game => tr("For example: the same game, with a high-score table"),
        Some(TargetRef::Local { .. }) => tr("For example: the same app, but simpler"),
        Some(_) => tr("For example: only its start page, in darker colours"),
        None => tr("For example: a website for my bakery"),
    };
    // Websites are photographed for the builder; anything else looks right from pictures.
    let attach = if local {
        Some("Add pictures of the original (optional: screenshots help it look right)")
    } else {
        (alone || own(d)).then_some("Attach pictures (or drop or paste them here)")
    };
    let sent = request_box(app, ui, hint, attach, opened);
    if alone && app.state.make.request.trim().is_empty() {
        ui.add_space(theme::space::SM);
        suggestions(app, ui);
    }
    sent
}

/// "Say what you want": the request, and the pictures that go with it (`attach` names the
/// paperclip; `None` takes none). `opened`: it was just asked for, so it's ready to type in. True when
/// it was sent from the keyboard.
fn request_box(app: &mut CraftApp, ui: &mut Ui, hint: String, attach: Option<&str>, opened: bool) -> bool {
    // The id the prompt box gives its editor, made in the same place.
    let editor = ui.make_persistent_id(("prompt-box", "Say what you want"));
    let previews = app.previews(ui.ctx(), &app.state.make.pictures.clone());
    let out = crate::prompt_box::show(
        ui,
        &mut app.state.make.request,
        &app.state.make.pictures,
        crate::prompt_box::PromptBox {
            name: "Say what you want",
            hint,
            min_rows: 2,
            viewport_height: crate::prompt_box::ViewportHeight::PaneWithRowFloor(10),
            text_height_limit: None,
            attach,
            previews: &previews,
            stop_button: None,
            stopping: false,
            send: false,
            recall: false,
            history: None,
            commands: &[],
            font_size: theme::LEAD,
        },
    );
    if opened {
        // After it's drawn: the click that opened it was outside it, which takes its focus.
        ui.memory_mut(|m| m.request_focus(editor));
    }
    if let Some(i) = out.remove {
        app.state.make.pictures.remove(i);
    }
    if out.attach {
        app.pick(Pick::Pictures);
    }
    if out.paste {
        app.paste_pictures(false);
    }
    out.send
}

/// For a game: the engine it's built with, and whether the builder may generate its assets.
fn engine_choices(app: &mut CraftApp, ui: &mut Ui) {
    if is_game(&app.kinds, &app.state.make) {
        ui.add_space(theme::space::LG);
        crate::engine_ui::build_with(app, ui);
        ui.add_space(theme::space::LG);
        let on = app.state.make.generate_assets;
        crate::engine_ui::assets_toggle(app, ui, on);
        extracted_by(app, ui);
    }
}

/// "Extracted by": the AI that takes a game's own files out after the study, before the build
/// (`Role::Extractor`). Shown only where a run uses it: an original game on this computer, in Deep
/// mode. The choices are the AIs reached over their API that are on and can start: a hosted one
/// needs its key (`missing_key`, read with the backends off the UI thread), a local server needs
/// none, and coding agents can't take this job. While one is chosen the row stays, so it can be
/// cleared even when nothing else qualifies. It's the app's one setting, as "Extract with this" in
/// Settings → AI is, and says so.
fn extracted_by(app: &mut CraftApp, ui: &mut Ui) {
    let choices: Vec<String> = app
        .backends
        .iter()
        .filter(|b| b.enabled && b.kind != product_craft_ai::BackendKind::AgentCli && !app.missing_key.contains(&b.name))
        .map(|b| b.name.clone())
        .collect();
    if !app.settings.deep_mode || !matches!(app.state.make.target, TargetRef::Local { .. }) || (choices.is_empty() && app.extractor.is_none()) {
        return;
    }
    let t = Tokens::get(ui.ctx());
    let none = tr("No separate AI");
    let mut pick = None;
    ui.add_space(theme::space::LG);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Extracted by")).size(theme::BODY).color(t.text_dim));
        let shown = app.extractor.clone().unwrap_or_else(|| none.clone());
        // As wide as its longest choice, and never past the row (`widgets::combo` bounds it).
        let spacing = ui.spacing();
        let chrome = 2.0 * spacing.button_padding.x + spacing.icon_width + spacing.icon_spacing;
        let widest = std::iter::once(&none)
            .chain(&choices)
            .chain(app.extractor.as_ref())
            .map(|s| widgets::label_galley(ui, s, widgets::CONTROL_TEXT, t.text).size().x)
            .fold(0.0_f32, f32::max);
        let width = (widest + chrome).ceil();
        let r = widgets::combo(ui, widgets::dropdown("extracted-by"), width, shown, |ui| {
            if widgets::menu_item(ui, app.extractor.is_none(), none.clone()).on_hover_text(tr("The builder takes what it needs itself.")).clicked() {
                pick = Some(None);
            }
            for name in &choices {
                if widgets::menu_item(ui, app.extractor.as_ref() == Some(name), name).clicked() {
                    pick = Some(Some(name.clone()));
                }
            }
        });
        widgets::named(r.response, "Extracted by");
    });
    ui.add_space(theme::space::XS);
    ui.label(
        RichText::new(tr("After the study, this AI takes the game's own files out for the builder. For everything you make, like Extracts in Settings → AI."))
            .size(theme::SMALL)
            .color(t.text_faint),
    );
    if let Some(p) = pick {
        app.set_role(product_craft_ai::Role::Extractor, p);
    }
}

/// "Just look inside": what to look at, each opening straight away. Nothing is built or run.
fn look(app: &mut CraftApp, ui: &mut Ui, w: f32) {
    let t = Tokens::get(ui.ctx());
    ui.label(theme::heading(tr("What do you want to look inside?"), theme::TITLE));
    ui.add_space(theme::space::SM);
    ui.label(RichText::new(tr("We only read it; nothing runs. Every answer shows how sure we are.")).size(theme::LEAD).color(t.text_dim));
    ui.add_space(theme::space::LG);
    widgets::card(&t).inner_margin(theme::pad::ROOMY).show(ui, |ui| {
        ui.set_width(w - 50.0);
        // Each of these reads the original, which Clean room never does.
        if !app.settings.deep_mode {
            crate::engine_ui::deep_needed(app, ui);
            return;
        }
        let tile = |icon, label, blurb| widgets::Tile { icon, label, blurb, on: false };
        let tiles = [
            tile("app-window", "An app or a file", "See how a program works: what it does, what it talks to, what's inside."),
            tile("globe", "A website", "See how a page is built: its layout, styles, scripts and the requests it makes."),
            tile("package", "A game's files", "See what a game packs, and save its pictures as PNG files."),
        ];
        match widgets::choice_tiles(ui, &tiles, 1, 72.0) {
            Some(0) => app.pick(Pick::OpenFile),
            Some(1) => app.state.modal = Some(crate::state::Modal::Website),
            Some(_) => app.state.screen = crate::state::Screen::GameFiles,
            None => {}
        }
    });
}

/// "1  Where does it go?": a numbered circle and a plain question, already translated. `optional`
/// says it may be left as it is.
fn step_title(ui: &mut Ui, n: u32, text: &str, optional: bool) {
    let t = Tokens::get(ui.ctx());
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
        ui.painter().rect(r, r.width() / 2.0, t.raised, egui::Stroke::new(1.0, t.card_border), egui::StrokeKind::Inside);
        let g = widgets::label_galley(ui, &n.to_string(), theme::SMALL, t.text);
        ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, t.text);
        ui.add_space(theme::space::XS);
        ui.label(theme::heading(text, theme::SECTION));
        if optional {
            ui.label(RichText::new(tr("optional")).size(theme::SMALL).color(t.text_faint));
        }
    });
}

/// A site that shows more to someone signed in: the person signs in to it in a browser window
/// of its own, and studies of the site then see what they see (`web_site_sign_in`). One saved
/// already is said, with a way to forget it (`web_site_sign_out`).
fn sign_in(app: &mut CraftApp, ui: &mut Ui, url: Option<&str>, from_request: bool) {
    let t = Tokens::get(ui.ctx());
    ui.add_space(theme::space::XS);
    widgets::control_row(ui, |ui| {
        icons::show(ui, "key-round", theme::icon::MD, t.icon);
        if let Some(job) = app.signing_in {
            ui.label(RichText::new(tr("Sign in in the browser window that opened, then close it.")).size(theme::SMALL).color(t.text_dim));
            if widgets::link(ui, "Stop waiting").clicked() {
                app.jobs.cancel(job);
            }
        } else if let Some(url) = url {
            // The address isn't in view up here: name the site it's for.
            if from_request {
                let (from, site) = (tr("From your request:"), site_name(&serde_json::json!({ "url": url })));
                ui.label(RichText::new(format!("{from} {site}")).size(theme::SMALL).color(t.text));
            }
            let saved = app.sign_in_saved(url);
            let question =
                tr(if saved { "A sign-in is saved for this site, and studies of it use it." } else { "Does the site show more once you're signed in?" });
            ui.label(RichText::new(question).size(theme::SMALL).color(t.text_dim));
            let hint = tr(if saved {
                "The window opens with the saved sign-in; what you leave when you close it replaces it. To use another account, sign out on the site there first."
            } else {
                "A browser window opens: sign in there yourself, then close it. Product Craft never sees your password. The sign-in is kept on this computer and used when this site is studied."
            });
            let free = app.creating.is_none();
            let busy = tr("Wait until the new project is made.");
            let button = ui.add(widgets::Button::new(widgets::ButtonKind::Secondary, "Sign in to this site").enabled(free));
            let button = if free { button.on_hover_text(hint) } else { button.on_disabled_hover_text(busy.as_str()) };
            if button.clicked() && free {
                app.sign_in_to_site(url);
            }
            if saved {
                let forget = ui.add(widgets::Button::new(widgets::ButtonKind::Secondary, "Forget the saved sign-in").enabled(free));
                let forget =
                    if free { forget.on_hover_text(tr("Studies of this site start signed out again.")) } else { forget.on_disabled_hover_text(busy.as_str()) };
                if forget.clicked() && free {
                    app.forget_site_sign_in(url);
                }
            }
        }
    });
}

/// What to tell the person once a sign-in window has closed, from `web_site_sign_in`'s result,
/// and whether it's a warning.
pub fn sign_in_words(result: &serde_json::Value) -> (String, bool) {
    let check = &result["check"];
    match result["ended"].as_str() {
        Some("timed_out") => (tr("The sign-in window was open too long, so it was closed. What it had saved is kept."), true),
        Some("cancelled") => (tr("Stopped waiting for the sign-in window. What it had saved is kept."), false),
        _ if check["sign_in_page"].as_bool() == Some(true) => {
            (tr("Your sign-in was saved, but the site still asks you to sign in. Sign in again and choose \"remember me\" if the site offers it."), true)
        }
        _ if check["done"].as_bool() != Some(true) => (tr("Your sign-in was saved, but opening the site again to check it didn't work."), true),
        // No password field after the window closed doesn't prove a sign-in (a public page, a
        // passwordless flow): say what happened, not what it may mean.
        _ => (tr("The sign-in window was closed. Studies of this site will use what it saved."), false),
    }
}

/// The site a `web_site_sign_in` call was for, as the person typed it (without `https://`), less
/// any credentials, query or fragment: it's shown in a toast.
pub fn site_name(params: &serde_json::Value) -> String {
    let url = web_common::sanitize_url(params["url"].as_str().unwrap_or_default());
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let host = url.split_once("://").map_or(url, |(_, rest)| rest);
    host.strip_suffix('/').unwrap_or(host).to_string()
}

fn suggestions(app: &mut CraftApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    widgets::control_row(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(theme::space::SM);
        ui.label(RichText::new(tr("Ideas:")).size(theme::BODY).color(t.text_dim));
        for s in SUGGESTIONS {
            if widgets::suggestion(ui, s).clicked() {
                app.state.make.request = tr(s);
            }
        }
    });
}

/// The room [`mode_choice`] takes: the Simple / Advanced switch and its name, measured in the
/// language shown (a longer translation needs more), with the gaps beside each.
fn mode_choice_width(ui: &Ui) -> f32 {
    let t = Tokens::get(ui.ctx());
    let switch = widgets::segmented_width(ui, &["Simple", "Advanced"], theme::ControlSize::Medium);
    let name = widgets::label_galley(ui, &tr("Mode"), theme::SMALL, t.text_dim).size().x;
    switch + name + 2.0 * ui.spacing().item_spacing.x + theme::space::SM
}

/// Simple or Advanced, beside the ways in. Simple mode's title bar leaves the switch out, so
/// someone starting here would never see that Advanced exists. It's the app's one setting
/// (`set_mode`, as in Settings and the title bar). Advanced normally opens on the workbench; from
/// here it stays on this screen (Advanced shows it too), so the draft stays in view.
/// Drawn right to left: the switch, then its name.
fn mode_choice(app: &mut CraftApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let sel = usize::from(app.settings.mode == Mode::Experienced);
    if let Some(i) = widgets::segmented(ui, &["Simple", "Advanced"], sel, theme::ControlSize::Medium) {
        let screen = app.state.screen;
        app.set_mode(if i == 0 { Mode::Beginner } else { Mode::Experienced });
        if screen == Screen::Home {
            app.state.screen = Screen::Home;
        }
    }
    ui.label(RichText::new(tr("Mode")).size(theme::SMALL).color(t.text_dim))
        .on_hover_text(tr("Simple: say what you want and it's handled for you. Advanced: every tool, the evidence and the logs."));
}

/// Time since `ms` in plain words.
pub fn ago(ms: u64) -> String {
    let now = product_craft_engine::inbox::now_ms();
    let s = now.saturating_sub(ms) / 1000;
    match s {
        0..=59 => tr("just now"),
        60..=3599 => crate::i18n::trf("{n} min ago", &[("n", &(s / 60).to_string())]),
        3600..=86_399 => crate::i18n::trf("{n} h ago", &[("n", &(s / 3600).to_string())]),
        86_400..=172_799 => tr("yesterday"),
        _ => crate::i18n::trf("{n} days ago", &[("n", &(s / 86_400).to_string())]),
    }
}

/// A project's status as the app shows it: waiting its turn, interrupted (its run stopped
/// part-way: the app or the computer closed), or the one it saved. (label, text, fill).
pub fn status_shown(app: &CraftApp, ws: &product_craft_engine::workspace::Workspace, t: &Tokens) -> (&'static str, egui::Color32, egui::Color32) {
    let s = ws.manifest.status;
    let (label, look) = if app.asking.contains(&ws.root) {
        ("Needs you", Status::NeedsYou)
    } else if app.runs.position(&ws.root).is_some() {
        ("Waiting", s)
    } else if crate::project::interrupted(app, ws) {
        ("Interrupted", Status::NeedsYou)
    } else {
        (s.label(), s)
    };
    let (fg, bg) = status_colors(t, look);
    (label, fg, bg)
}

pub fn status_colors(t: &Tokens, s: Status) -> (egui::Color32, egui::Color32) {
    match s {
        Status::Ready => (t.success, t.raised),
        Status::NeedsYou => (t.warning, t.raised),
        Status::Stopped | Status::New => (t.text_dim, t.raised),
        _ => (t.accent_ink, t.accent_soft),
    }
}

/// A project's icon: a game (built with a game engine), a website, an app, or something new.
pub fn project_icon(m: &product_craft_engine::workspace::Manifest) -> &'static str {
    if product_craft_engines::game::Builder::from_stack(&m.stack).is_some() {
        return "puzzle";
    }
    match m.target {
        TargetRef::Website { .. } => "globe",
        TargetRef::Local { .. } => "app-window",
        TargetRef::None => "sparkles",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn no_update_installs_while_a_sign_in_window_is_open() {
        let mut app = crate::demo::app(crate::demo::engine(product_craft_engine::Mode::Beginner, true));
        assert!(app.safe_to_install());
        app.signing_in = Some(1);
        assert!(!app.safe_to_install(), "installing closes the app before the sign-in is saved");
        app.signing_in = None;
        assert!(app.safe_to_install(), "and is fine again once it ends");
    }

    #[test]
    fn web_addresses_are_checked_inline() {
        for ok in ["", "example.com", "https://a.b/c?d", "http://localhost:5173", "sub.example.co.uk/page"] {
            assert!(url_problem(ok).is_none(), "{ok}");
        }
        for bad in ["example", "https://", "two words.com", "ftp://x.y", "https://.com", "x."] {
            assert!(url_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_persons_own_files_say_whether_it_is_a_game() {
        use crate::engine_ui::chosen;
        use product_craft_engines::game::Builder;
        let kinds = product_craft_ai::rebuild::KindRegistry::built_in();
        let own = |stack: Option<&str>, request: &str| MakeDraft {
            folder_stack: stack.map(str::to_string),
            existing: Some(ExistingFiles::Edit),
            request: request.into(),
            ..Default::default()
        };
        let godot = own(Some("Godot"), "Fix the jump");
        assert!(is_game(&kinds, &godot), "whatever the request's words say");
        assert_eq!(chosen(&kinds, &godot), Some(Builder::Godot));
        assert!(!is_game(&kinds, &own(Some("Python"), "Fix my game")), "no engine to get for a Python game");
        assert_eq!(chosen(&kinds, &own(Some("Python"), "Fix my game with Godot")), Some(Builder::Godot), "the person's words come first");
        assert!(is_game(&kinds, &own(None, "Fix my game")), "nothing read from the folder: the words decide");
        let start_from = MakeDraft { existing: Some(ExistingFiles::StartFrom), ..own(Some("Python"), "Fix my game") };
        assert!(is_game(&kinds, &start_from), "material to start from doesn't decide");
    }

    #[test]
    fn a_closed_sign_in_window_says_what_was_kept() {
        use serde_json::json;
        let checked = |sign_in_page: bool| json!({"done": true, "sign_in_page": sign_in_page, "error": null});
        let words = |ended: &str, check: serde_json::Value| sign_in_words(&json!({"saved": true, "ended": ended, "check": check}));
        assert_eq!(words("closed", checked(false)), ("The sign-in window was closed. Studies of this site will use what it saved.".to_string(), false));
        let (still_asks, warn) = words("closed", checked(true));
        assert!(warn && still_asks.contains("still asks you to sign in"), "{still_asks}");
        let (unchecked, warn) = words("closed", json!({"done": false, "sign_in_page": null, "error": "the browser closed"}));
        assert!(warn && unchecked.contains("didn't work"), "{unchecked}");
        let (late, warn) = words("timed_out", checked(false));
        assert!(warn && late.contains("open too long"), "{late}");
        let (stopped, warn) = words("cancelled", checked(false));
        assert!(!warn && stopped.starts_with("Stopped waiting"), "{stopped}");
        // A result without a check (an older or a changed tool) isn't taken for a good sign-in.
        assert!(sign_in_words(&json!({"saved": true})).1);
    }

    #[test]
    fn a_sign_in_names_the_site_as_typed() {
        use serde_json::json;
        assert_eq!(site_name(&json!({"url": "https://example.com"})), "example.com");
        assert_eq!(site_name(&json!({"url": "https://example.com/"})), "example.com");
        assert_eq!(site_name(&json!({"url": "http://example.com:8080/app"})), "example.com:8080/app");
        assert_eq!(site_name(&json!({})), "");
        // A toast never shows credentials, a query or a fragment.
        assert_eq!(site_name(&json!({"url": "https://alice:pw@example.com/app?token=abc#k"})), "example.com/app");
        assert_eq!(site_name(&json!({"url": "https://example.com/?token=abc"})), "example.com");
        assert_eq!(site_name(&json!({"url": "https://example.com/@profile"})), "example.com/@profile");
    }

    #[test]
    fn targets_from_the_draft() {
        let mut d = MakeDraft { request: "Please recreate https://example.com/pricing.".into(), ..Default::default() };
        assert_eq!(resolve_target(&d), TargetRef::Website { url: "https://example.com/pricing".into() });
        d.url = "acme.io".into();
        assert_eq!(resolve_target(&d), TargetRef::Website { url: "https://acme.io".into() }, "the typed address wins");
        d.url.clear();
        d.request = "a snake game".into();
        assert_eq!(resolve_target(&d), TargetRef::None);
        assert_eq!(normalize_url("http://x.y"), "http://x.y");
        let own = MakeDraft { existing: Some(ExistingFiles::Edit), request: "Link the footer to https://example.com".into(), ..Default::default() };
        assert_eq!(resolve_target(&own), TargetRef::None, "an address in the request isn't an original");
    }

    fn app() -> CraftApp {
        crate::demo::app(crate::demo::engine(Mode::Beginner, true))
    }

    fn program(name: &str) -> TargetRef {
        TargetRef::Local { path: format!("/nowhere/{name}").into() }
    }

    /// Every original keeps its place, whichever is the main one, and what was looked up for the
    /// last main one goes with it.
    #[test]
    fn originals_are_added_reordered_and_left_out() {
        use product_craft_engines::game::{Builder, Found, Made};
        let mut a = app();
        let names = |a: &CraftApp| originals(&a.state.make).iter().map(TargetRef::label).collect::<Vec<_>>();
        a.state.make.url = "example.com".into();
        add(&mut a, program("notes.exe"), false);
        assert_eq!(names(&a), ["https://example.com", "notes.exe"], "an address typed first comes first");
        assert!(a.state.make.url.is_empty() && !a.state.make.editing_url);
        add(&mut a, program("cave"), true);
        add(&mut a, program("notes.exe"), false);
        assert_eq!(names(&a), ["https://example.com", "notes.exe", "cave"], "the same one isn't added twice");
        make_main(&mut a, 2);
        assert_eq!(names(&a), ["cave", "notes.exe", "https://example.com"]);
        assert!(a.state.make.game && !a.state.make.also[1].game, "each keeps whether it's a game");
        a.state.make.found = Some(Found { engine: Made::Unity, version: None, clue: String::new(), note: None });
        a.state.make.builder = Some(Builder::Godot);
        remove(&mut a, 0);
        assert_eq!(names(&a), ["notes.exe", "https://example.com"], "the next is the main one");
        assert!(!a.state.make.game && a.state.make.found.is_none() && a.state.make.builder.is_none(), "nothing is left of the game");
        remove(&mut a, 1);
        remove(&mut a, 0);
        remove(&mut a, 0);
        assert_eq!(names(&a), Vec::<String>::new());
    }

    /// Start waits for what's missing and says it, and for nothing when something says what to make.
    #[test]
    fn start_says_what_is_missing() {
        let with = |set: fn(&mut CraftApp)| {
            let mut a = app();
            set(&mut a);
            why_not(&a)
        };
        assert!(with(|_| {}).is_some(), "nothing says what to make");
        assert_eq!(with(|a| a.state.make.request = "a notes app".into()), None);
        assert_eq!(with(|a| a.state.make.url = "example.com".into()), None, "a site shows what it is by itself");
        assert_eq!(with(|a| a.state.make.existing = Some(ExistingFiles::Edit)), None, "so do the person's own files");
        assert!(with(|a| (a.state.make.request, a.state.make.url) = ("a notes app".into(), "two words.com".into())).is_some(), "not an address");
        assert!(with(|a| (a.state.make.request, a.state.make.folder_files) = ("a notes app".into(), Some((vec!["a.txt".into()], 1)))).is_some());
        // A program alone: Clean room can't tell what it does, Deep and a look at it running can.
        assert!(with(|a| a.state.make.target = program("notes.exe")).is_some());
        for enough in [
            |a: &mut CraftApp| a.settings.deep_mode = true,
            |a: &mut CraftApp| a.settings.runtime_study = true,
            |a: &mut CraftApp| a.state.make.request = "notes with tags".into(),
            |a: &mut CraftApp| a.state.make.pictures = vec!["shot.png".into()],
            |a: &mut CraftApp| a.state.make.url = "example.com".into(),
        ] {
            let mut a = app();
            a.state.make.target = program("notes.exe");
            enough(&mut a);
            assert_eq!(why_not(&a), None);
        }
    }
}
