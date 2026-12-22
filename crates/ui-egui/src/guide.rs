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
            "Study: the AI reads the project and writes its docs, with one spec per feature.",
            "Approve: you read each spec and say it's right. Nothing is built from a spec you haven't approved.",
            "Build: one feature at a time, or all of them in turn.",
            "Test: each built feature is checked against its spec, with a report.",
        ],
    ),
    (
        "Start a project",
        "New project has three doors.",
        &[
            "Make my own version: recreate a website, an app or a game, or start from nothing.",
            "Work on my project: pick the folder of something you already have. This is where Study, specs and Build all are.",
            "Just look inside: ask how something works. It only answers; nothing is built.",
        ],
    ),
    (
        "Study and approve",
        "For a project of your own.",
        &[
            "Press \"Study the project\". It writes files under docs/ and changes no code.",
            "Open the Docs tab to read them, and the Features tab to see one row per feature.",
            "Press Approve on a feature, or \"Approve all\".",
            "To change a spec, open it in the Docs tab and study that feature again.",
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
            "A failed feature doesn't hold back the rest. Two failures in a row stop the queue.",
            "\"Stop the queue\" lets the build at work finish and starts no more.",
        ],
    ),
    (
        "Test",
        "A build alone doesn't make a feature done.",
        &[
            "A build that ends ready runs the feature's test by itself; Test runs it again.",
            "Done means every acceptance case and picture was checked and passed.",
            "The report and its evidence are saved in docs/tests/runs/.",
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
            "Clean room: nothing inside the original is read. Attach screenshots so it can look right.",
            "Deep: its code and files are read, for your private use.",
        ],
    ),
    (
        "Designs",
        "Pictures of your layouts for builds to be compared with.",
        &[
            "Put a FigCraft design file in the project's docs/design folder.",
            "\"Export design\" then appears in the Features tab and saves each screen as a picture.",
            "Product Craft doesn't draw the design for you yet: make it in FigCraft.",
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
