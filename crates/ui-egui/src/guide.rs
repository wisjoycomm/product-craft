//! The guide: what each part of the app does and what to press, one topic at a time. It opens from
//! the sidebar and the Help menu, in both modes. The first-look walkthroughs ([`TUTORIALS`]) are its
//! last topics.

use crate::home::TUTORIALS;
use crate::i18n::tr;
use crate::state::Modal;
use crate::theme::{self, Tokens};
use crate::{CraftApp, widgets};
use egui::{RichText, Ui};

/// A topic: its name, one line on what it's for, and what to do, in order.
type Topic = (&'static str, &'static str, &'static [&'static str]);

static TOPICS: &[Topic] = &[
    (
        "The whole flow",
        "Every project goes the same way, and you decide at each step.",
        &[
            "Study: the AI looks at the project and at what it should be like, and writes its docs, with one spec per feature.",
            "Approve: you read each spec and say it's right. Nothing is built from a spec you haven't approved.",
            "The architecture is yours to approve too: how the project is put together, for every AI that builds in it.",
            "Build: one feature at a time, or all of them in turn.",
            "Test: each built feature is checked against its spec, with a report.",
            "Release: what people get is made from the features that passed, then tried on a real device.",
        ],
    ),
    (
        "Start a project",
        "One screen for every project: \"Make something\" under New project.",
        &[
            "Pick the folder it goes in: a new one, or one you already have. A project you already have is studied where it is.",
            "Add what it should be like: websites, programs, phone apps or a game's folder. Add several, or none for an idea of your own. The first is the main one, which your version is compared with.",
            "Choose how near it should be: The same, or My own art (the same behaviour, with pictures, models and sounds of your own).",
            "Choose how closely the original may be looked at: Clean room or Deep.",
            "Press Start. The study comes first: it writes the docs and the specs you approve.",
            "\"Just look inside\" is for asking how something works. It only answers; nothing is built.",
        ],
    ),
    (
        "Study and approve",
        "Every project starts with its docs.",
        &[
            "Start runs the study by itself; \"Study the project\" runs it again. It writes files under .docs/ and changes no code.",
            "To have a project you're working on take after a website, an app or a game, press \"What should it be like?\" beside it. The next study plans what it does and yours doesn't.",
            "Open the Docs tab to read them, and the Features tab to see one row per feature.",
            "Press Approve on a feature, or \"Approve all\".",
            "To change a spec, open it in the Docs tab and study that feature again.",
        ],
    ),
    (
        "Architecture",
        "How the project is put together, decided once, by you.",
        &[
            "The study writes .docs/architecture.md: the project's parts, what each may use, and its libraries. Read it in the Docs tab and press Approve. No feature is built before that.",
            "Every build is then held to it, whichever AI does the work: a program checks the code after each build.",
            "When a feature needs something outside it, only that build stops and asks you. Accept or refuse it on the card that appears; the other features go on.",
            "If it changes after you approved it, you approve it again or put the approved one back.",
        ],
    ),
    (
        "Features and priority",
        "Core features are built first.",
        &[
            "The study gives each feature a priority: Core, Important or Later.",
            "Change it in the Features tab whenever you disagree.",
            "You can also add a feature of your own at the top of that tab.",
        ],
    ),
    (
        "Build and Build all",
        "Each build keeps to its feature's approved spec.",
        &[
            "Build: builds one feature.",
            "Build all: queues every approved feature, core first, and builds them one at a time.",
            "Another AI than the builder then reads what the build changed, and what it finds is fixed before the feature counts as built.",
            "A failed feature doesn't hold back the rest. Two failures in a row stop the queue.",
            "\"Stop the queue\" lets the build at work finish and starts no more.",
        ],
    ),
    (
        "Test",
        "A build alone doesn't make a feature done.",
        &[
            "A build that ends ready runs the feature's test by itself; Test runs it again.",
            "\"Tested in development\" means every acceptance case and picture was checked and passed.",
            "Tried it yourself? Press \"I tried it\" and say how it went. What went wrong is told to whoever builds it again.",
            "The report and its evidence are saved in .docs/tests/runs/.",
        ],
    ),
    (
        "Release",
        "What people get, made from the features that passed their test.",
        &[
            "Press \"Make a release\". It's there once nothing built still has to pass its test: people would get that too.",
            "The files go in the project's releases folder, and .docs/releases lists them. Nothing is uploaded or published.",
            "\"Test the release\" has an AI open it as people get it. On a phone, try it yourself and press \"I tried it\".",
            "\"Tested on a real device\" means the feature passed there. Built again, it has to pass again.",
        ],
    ),
    (
        "Messages and questions",
        "What the box under the conversation does.",
        &[
            "Once a spec is approved, a message asks the builder for a change.",
            "Before that, a message is saved as a note for the docs, and the reply says what to press.",
            "Turn on the ask-only switch, or start with /btw, to get an answer without building.",
        ],
    ),
    (
        "Copying an original",
        "Clean room or Deep decides how closely it may be looked at.",
        &[
            "Clean room: nothing inside the original is read. Say what it does, or attach screenshots so it can look right.",
            "Deep: its code and files are read, for your private use.",
            "The same, in Deep: its own art is loaded from your copy when yours runs. It's never saved with your project or put in a release.",
            "My own art: pictures, models and sounds are made for it, or free to use.",
        ],
    ),
    (
        "Designs",
        "See each screen before it's built.",
        &[
            "\"Draw the screens\" in the Features tab has an AI draw the screens your specs name. It needs FigCraft, and Claude Code or an AI with an API key.",
            "\"Open the design\" shows them in FigCraft: a page for each feature, and a Flow page with arrows that show which screen leads where. That page is made anew each time an AI draws. The best time to look is before you approve.",
            "Change what you like there and save it. Then press \"Export design\" on the feature, so its build is compared with your version.",
            "To have one drawn again, open its spec in the Docs tab and press \"Draw its screens\". Its earlier page is kept. Close the design in FigCraft first, or saving it there undoes the new drawing.",
            "A design of your own works too: save it in the project's .docs/design folder, with one page per feature, named after it, and one frame per screen.",
        ],
    ),
    (
        "Simple and Advanced",
        "The same projects, shown two ways.",
        &[
            "Simple, the default: say what you want and it's handled for you.",
            "Advanced: adds the Workbench, with every tool, the evidence and the logs.",
            "Switching keeps your projects in the sidebar and the one you have open.",
        ],
    ),
];

/// Every topic's name, the walkthroughs after the guide's own.
fn titles() -> impl Iterator<Item = &'static str> {
    TOPICS.iter().map(|t| t.0).chain(TUTORIALS.iter().map(|t| t.1))
}

/// Topic `i`; past the end, the first.
fn topic(i: usize) -> (&'static str, &'static str, &'static [&'static str]) {
    let walkthroughs = TUTORIALS.iter().map(|t| (t.1, t.2, t.3));
    TOPICS.iter().copied().chain(walkthroughs).nth(i).unwrap_or(TOPICS[0])
}

/// The guide's dialog, on topic `page`.
pub fn modal(app: &mut CraftApp, ui: &mut Ui, page: usize, close: &mut bool) {
    let t = Tokens::get(ui.ctx());
    ui.label(theme::heading(tr("Guide"), theme::SECTION));
    ui.add_space(theme::space::SM);
    ui.horizontal_wrapped(|ui| {
        for (i, title) in titles().enumerate() {
            if ui.selectable_label(i == page, tr(title)).clicked() {
                app.state.modal = Some(Modal::Guide(i));
            }
        }
    });
    ui.separator();
    let (title, blurb, steps) = topic(page);
    ui.label(RichText::new(tr(title)).font(theme::semibold(theme::BODY)));
    ui.label(RichText::new(tr(blurb)).color(t.text_dim));
    ui.add_space(theme::space::SM);
    for (n, step) in (1..).zip(steps) {
        ui.add(egui::Label::new(format!("{n}. {}", tr(step))).wrap());
        ui.add_space(theme::space::XS);
    }
    ui.add_space(theme::space::MD);
    if widgets::primary(ui, "Close").clicked() {
        *close = true;
    }
}
