//! Study: one AI writes a project's docs (an overview, its architecture and one spec per feature)
//! and another reviews them, a few rounds, until the person approves. They go by the project's
//! code, by what was seen of what it takes after, which is looked at first ([`study::look`]), and
//! by what the person asked for: whichever of these there is.
//!
//! Both AIs only read: they answer with text, and this module writes what they return, only
//! under `.docs/`, so a study never changes the project's code. A spec or an architecture the person
//! approved is never written over; studying that one alone opens it again.
//!
//! ```text
//! look ─► map ─► write ─► review ─► write ─► review … (until no blocking points, or `rounds`)
//!                                                  └─► specs wait for the person's approval
//! ```

pub mod draw;

use super::question::{Kept, Opens, Reader, Way, add_turn, only_reads, way};
use super::*;
use product_craft_engine::architecture::{self, ArchitectureStatus, DepartureKind};
use product_craft_engine::features::{self, FeatureStatus, RefKind};
use product_craft_engine::tools::site_api;
use product_craft_engine::workspace::{Likeness, Step, StudyAsked};
use serde::Serialize;
use std::fmt::Write as _;

/// Longest one writer or reviewer turn may take: it reads the whole project.
const TURN: Duration = Duration::from_secs(20 * 60);
/// Where each review round is kept, under the app folder.
pub const REVIEWS_DIR: &str = ".docs/reviews";
/// Most characters of one file an AI that opens no file is given, and of the docs together.
const INLINE: usize = 60_000;
const DOCS_INLINE: usize = 150_000;
/// Most answers one round of writing takes: a big product's docs don't fit in one.
const PARTS: usize = 12;

/// How a returned file looks, and the front matter of a spec.
const FILES: &str = "Don't create, change or delete any file and don't run anything: return the files you write as text, each exactly like this:

=== FILE: .docs/overview.md
<the whole file>
=== END";
const FRONT_MATTER: &str = "---
feature: <title>
status: draft
review_rounds: 0
area: <frontend, backend or infra: the kind of work it mostly is>
priority: <1 core: the product doesn't work without it; 2 important; 3 can come later>
---";
/// A coding agent cuts an answer that gets too long, so a big product's docs come in parts.
const IN_PARTS: &str = "Keep one answer under about 8,000 words. Where that doesn't hold all of it, write the overview, which names every feature, the architecture and the core features' specs first, whole, and leave the rest: you're asked for it next. To drop a spec you wrote earlier, return it with nothing between its two lines. End with one line, exactly: LEFT: <the titles of the features whose spec is still to write, separated by ;>, or LEFT: none";
const REFERENCE_IMAGES: &str = "A feature with screens has a section headed exactly \"## Reference images\": one line per picture its screens are compared with, as `- <path from the project folder> (<kind>): <screen or state>`. The kind is original (a screen of the original it copies: ours must look the same), layout (our own layout, such as a FigCraft render in .docs/design: ours must match its places and sizes) or art (our final art: it replaces the layout of the same screen). Where a feature has many screens (a game's), give the folder that holds their pictures on one line instead, each picture named by its screen. Look for them in .docs/references, .docs/design, capture and reference. List only files and folders that are there; a screen with no picture goes under open points, asking the person for one (a screenshot of the original, or a layout). Each screen's acceptance cases compare ours with its picture.";
/// What a spec says of the server side and of what is kept.
const ART_AND_MOTION: &str = "A feature with screens also has an art file of its own, .docs/art/<slug>.md, never a section of the spec, and looked at as closely as its rules. It lists each picture, icon, model, effect, font and sound it needs (where it shows, its size and its states, and whether the project has it or it has to be made), and each animation and transition (what starts it, what moves, changes or fades, in what order, for how long and how it eases; a time judged from pictures is marked as estimated). What couldn't be seen, as movement from still pictures often can't, goes under open points in that file with what to record. Change that file only when something it lists changes. Its cases go in a case file of their own (visuals.md), one for each thing that can be seen.";

const SERVER: &str = "A feature that needs a server has a section headed exactly \"## API\": one bullet per operation as `- GET /api/orders/{id}: what it does` (GET, POST, PUT, PATCH or DELETE), and indented under it who may call it, what is sent and what comes back (each field with its type, and which may be missing), the rules the server itself enforces, and each error with its status and when it happens. A feature that keeps anything has a section headed exactly \"## Data\": each table or store, whether it is on the server or on the device, its fields with their types, keys, links to others and limits, and what happens to it when the person comes back, signs out or is offline. The server is ours and is really built: nothing in it is a recorded or made-up answer, and whatever could be cheated with (prices, balances, results, who may see what) is decided there. .docs/architecture.md has a place for the server and its database when a spec has an API section. Where nothing needs a server, say so in the overview instead.";
/// The same, for what was learned of an original's server.
const SERVER_SEEN: &str = " Where api.json or data/ is listed below, it is what the original's server and storage were seen to have: base both sections on it and cite the file. For each operation in its \"operations\" list, name it as it's written there in the spec that covers it, beside ours when ours differs, or in the overview when the product leaves it out. What was never seen (what only happens on their server) is our own design, and marked as that.";
/// For art of our own: what a picture of the original is for.
const OWN_ART: &str =
    " The person wants art of our own, so a picture of what it takes after is listed as layout, never as original: ours keeps its places and sizes.";

/// The same for the person's own project: its screens are laid out as they already are.
const OWN_LAYOUT: &str = " The project keeps a look of its own, so a picture of what it takes after shows what a feature does: say so where you name it, and never list it as a reference image.";

/// For a project with code of its own.
const AS_IT_IS: &str = "Write the parts that are there as the code is now, not as they could be. What the new features need has its place in the same two lists: a line for each part and library still to come, marked as planned, and the uses of it added to the parts that will need it, so that the person approves them now and no build has to stop and ask. Where a few files go against the way the rest goes, leave that use out of the line and name it under `## Decisions` as something to put right: approving accepts what the code already does, and new code has to keep to the lines.";

/// Who studies, and what the person asked of it.
pub struct StudyPlan<'a> {
    /// The AI that writes the docs.
    pub writer: &'a crate::BackendEntry,
    /// The AI that reviews them (it may be the same).
    pub reviewer: &'a crate::BackendEntry,
    pub logs: Option<PathBuf>,
    /// Most write-and-review rounds, 1 to 5.
    pub rounds: u32,
    /// The person's notes on the docs, ahead of the reviewer's.
    pub notes: Option<String>,
    /// Study only this feature's spec (its slug or title); the other docs are context. An
    /// approved spec studied again waits for approval again.
    pub feature: Option<String>,
    /// Write only the architecture. One the person approved is written again only when this asks
    /// for it, and then waits for approval again.
    pub architecture: bool,
    /// The coding agents that take over when the writer or reviewer can't go on
    /// ([`super::workers::standby`]).
    pub standby: Vec<crate::BackendEntry>,
    /// The person's language, for docs that neither the project nor its request gives one.
    pub language: Option<String>,
}

/// What a study did.
#[derive(Debug, Clone, Serialize)]
pub struct StudyOutcome {
    /// Docs written, relative to the app folder.
    pub written: Vec<PathBuf>,
    /// The review of each round.
    pub reviews: Vec<PathBuf>,
    /// Blocking points the last review left; None when it didn't say.
    pub blocking_left: Option<u32>,
    /// The features, now waiting for the person's approval (or approved before).
    pub features: Vec<features::Feature>,
    pub architecture: ArchitectureStatus,
    pub cost_usd: Option<f64>,
}

/// What both AIs go by.
struct Source<'a> {
    ws: &'a Workspace,
    /// Deep mode: the originals' own files may be read too.
    deep: bool,
    /// The code as it is now, when there is any.
    code: Option<String>,
    language: Option<&'a str>,
}

impl Source<'_> {
    /// The writer's task.
    fn to_write(&self, way: Way<'_>) -> String {
        let m = &self.ws.manifest;
        let (code, originals) = (self.code.is_some(), m.has_originals());
        let mut s = String::from(match (code, originals) {
            (true, false) => "You're writing the documentation of a project the person is already building, in Product Craft's study step.",
            (true, true) => {
                "You're writing the documentation of a project the person is already building, which takes after something there is already, in Product Craft's study step."
            }
            (false, true) => "You're writing the plan of a product that takes after something there is already (the original), in Product Craft's study step.",
            (false, false) => "You're writing the plan of a product the person wants made, in Product Craft's study step.",
        });
        s.push_str(&match way.opens {
            Opens::Nothing => " Everything known about it is below: don't try to open or read any file.".to_string(),
            _ if code => format!(" Read its code with your tools ({}).", way.tools),
            _ => format!(" Read what there is to go by with your tools ({}).", way.tools),
        });
        let _ = write!(s, " {FILES}\n\nWrite:\n- .docs/overview.md: what the product does, for whom, ");
        s.push_str(if code { "how and where it runs, and its parts." } else { "how and where it is to run, its screens and how a person moves between them." });
        s.push_str("\n- .docs/architecture.md: ");
        s.push_str(if code {
            "how the project is put together, as described at the end."
        } else {
            "how it will be put together, as described at the end, with a place for every feature."
        });
        if originals {
            s.push_str(" It's our own: say nothing about how the original is built inside.");
        }
        s.push_str("\n- .docs/specs/<slug>.md, one per feature ");
        s.push_str(match (code, originals) {
            (true, false) => "the code already has or the person asked for.",
            (true, true) => "the code already has, what it takes after was seen to do, or the person asked for, the core ones first.",
            (false, true) => "it is to have, the core ones first: all that what it takes after was seen to do, and what the person asked for. Where two of those do the same thing differently, follow the first of them and say so under open points.",
            (false, false) => "the person asked for, and each one those can't work without, the core ones first.",
        });
        let _ = write!(s, " Start each with this front matter:\n{FRONT_MATTER}\nthen sections for what it does, its source (");
        s.push_str(match (code, originals) {
            (true, false) => "the files and lines it lives in",
            (true, true) => "the files and lines it lives in, and what shows it of what it takes after, by its path in capture/ or reference/",
            (false, true) => "what shows it, by its path in capture/ or reference/, or the person's own words",
            (false, false) => "the person's own words",
        });
        s.push_str("), fidelity (");
        s.push_str(match (originals, m.likeness) {
            (false, _) => "ours, unless the person said it copies something",
            (true, Some(Likeness::Same)) => "the same as the original in what it does and how it looks: name the rules, numbers, timings and looks that have to be the same",
            (true, Some(Likeness::OwnArt)) if m.own_project() => "what it does the same way as what it takes after, by the same rules, numbers and timings, each named, and what stays this project's own: its layout, look, words and art",
            (true, Some(Likeness::OwnArt)) => "the same behaviour and layout as the original, with pictures, models and sounds of our own: name the rules, numbers and timings that have to be the same, and the art that has to be made",
            (true, None) => "how near to the original it has to be, by what the person asked for",
        });
        let _ = write!(
            s,
            "), reference images, and open points.\n\nIts acceptance cases (steps, expected result, how it's checked) go apart from the spec, in .docs/specs/<slug>/cases.md, or in several files of that folder by group when there are many (buttons.md, rules.md, errors.md). One numbered line a case, in whatever language the spec is written; every list line in those files is taken as a case, so write nothing else as a list there, and a feature with no case file is never tested. Write them in detail, each one thing to do and one result to see: every button and control (what pressing it does, and when it can't be pressed), every rule and number (at its limit and just past it), every way it is refused or goes wrong, an empty and a full list, and pressing twice in a row. Each case stands on its own (never \"as above\"): a tester may be given only a few of them. Every case file and heading is tested, so change the case files a feature already has rather than writing new ones beside them, and take cases a spec still has under its own heading out of it.\n\n{REFERENCE_IMAGES}\n\n{ART_AND_MOTION}\n\n{SERVER}{}",
            if originals { SERVER_SEEN } else { "" }
        );
        if m.own_art() {
            s.push_str(if m.own_project() { OWN_LAYOUT } else { OWN_ART });
        }
        s.push_str("\n\nWrite in depth: ");
        s.push_str(if code {
            "a reader who has never seen the code should understand what each part does, why, and how it fits the whole."
        } else if originals {
            "whoever builds from these docs never sees the original, so each rule, state, text, number and timing that can be told from what was seen is written down."
        } else {
            "whoever builds from these docs has nothing else to go by. Where the person left something open, choose what a good product of this kind does and put the choice under open points."
        });
        if originals {
            s.push_str(" Name each page, menu, pop-up, tab and picture that was seen, by its path, in the spec that covers it. One the product leaves out is named in the overview, with the reason.");
        }
        if way.research {
            s.push_str(" Where the product depends on outside rules (laws, platform policies, how a platform ranks content), research them on the web and cite each source by its URL.");
        }
        s.push_str(" Rules: ");
        s.push_str(match (code, originals) {
            (true, false) => "back every claim with the file and line it comes from (`path:line`, the whole path from the project's folder, never shortened), or the URL. What you can't confirm goes under open points, never guessed.",
            (true, true) => "back every claim about the code with the file and line it comes from, and every claim about what it takes after with what shows it: `path:line`, the whole path from the project's folder, never shortened. What nothing shows goes under open points as a question, never guessed, and a number you estimate is marked as estimated.",
            (false, true) => "back every claim about what it takes after with what shows it, by its path. What nothing shows goes under open points as a question, never guessed, and a number you estimate is marked as estimated.",
            (false, false) => "what you chose yourself is never passed off as what the person asked for.",
        });
        let _ = write!(
            s,
            " Write in {}. Return a file only when you write or change it, and keep what's already right in it. Paths are relative to ",
            self.write_in()
        );
        s.push_str(if m.app_in_root {
            "the project folder"
        } else {
            "the product's own folder, app/ in the project folder (.docs/overview.md is app/.docs/overview.md there),"
        });
        let _ = write!(s, " and stay under .docs/. {IN_PARTS}");
        s
    }

    /// The reviewer's task.
    fn to_review(&self, way: Way<'_>) -> String {
        let (code, originals) = (self.code.is_some(), self.ws.manifest.has_originals());
        let against = match (code, originals) {
            (true, false) => "the code",
            (true, true) => "the code and what was seen of what it takes after",
            (false, true) => "what was seen of the original and what the person asked for",
            (false, false) => "what the person asked for",
        };
        let mut s =
            format!("You're reviewing the draft documentation of a project, in Product Craft's study step, as a critic who checks it against {against}. ");
        s.push_str(&match way.opens {
            Opens::Nothing => "The docs and everything there is to check them against are below: don't try to open or read any file.".to_string(),
            _ if code => format!("Read the docs and the code with your tools ({}).", way.tools),
            _ => format!("Read the docs and what they go by with your tools ({}).", way.tools),
        });
        s.push_str(" Don't create, change or delete any file and don't run anything. For each problem give: where it is (file and section), what's wrong or missing, the evidence (");
        s.push_str(match (code, originals) {
            (true, false) => "file and line in the code",
            (true, true) => "file and line in the code, or what shows it in capture/ or reference/",
            (false, true) => "what shows it in capture/ or reference/, or the person's words",
            (false, false) => "the person's words",
        });
        s.push_str("), and a fix you propose. Group them under three headings: Blocking (a wrong claim, a missing feature, an acceptance case that can't be checked, a feature that needs a server or keeps something without an API or Data section that says enough to build it, a reference image whose file isn't there or a screen not compared with its picture, an architecture that ");
        s.push_str(if code { "isn't what the code does or has no place for a feature" } else { "has no place for a feature" });
        if originals {
            s.push_str(", a page, menu, pop-up, tab, screen, rule, server operation or stored thing that was seen and that no doc has, something nothing shows and nobody asked for that isn't under open points");
        }
        if !code && !originals {
            s.push_str(", something the person asked for that no spec has");
        }
        s.push_str("), Should fix, and Needs the person (a decision only they can make, or a picture only they can give: a screen with no reference image). Judge .docs/architecture.md as the person's own architect would: each part has one job, the uses go one way, nothing is there that no feature needs");
        if code {
            s.push_str(", and what the code does against it is named as something to put right");
        }
        s.push_str(". Write in the language the docs are written in. Start with a title line (# and the title): what stands before it is dropped. End with one line, exactly: BLOCKING: <number of blocking points>");
        s
    }

    /// The person's words; none when they typed nothing and what they picked said it for them.
    fn asked(&self) -> Option<&str> {
        let m = &self.ws.manifest;
        let request = m.request.trim();
        let unspoken = project::unspoken_request(&m.target, &m.other_originals, m.app_in_root || !m.start_files.is_empty());
        (!request.is_empty() && unspoken != Some(request)).then_some(request)
    }

    fn write_in(&self) -> String {
        let known = "the language the project's own docs, README and user-facing text are written in";
        match (self.asked(), self.language) {
            (Some(_), _) if self.code.is_some() => known.to_string(),
            (Some(_), _) => "the language of what the person asked for".to_string(),
            (None, Some(language)) => format!("{known}; where there are none yet, in the person's language ({language})"),
            (None, None) => format!("{known}; where there are none yet, in English"),
        }
    }

    /// What there is to go by besides the code: what the person asked for, what was seen of what
    /// the project takes after, and the pictures they gave. An AI that opens no file gets it all
    /// here, with the docs as they are now.
    fn material(&self, way: Way<'_>) -> String {
        let ws = self.ws;
        let mut s = String::new();
        if let Some(asked) = self.asked() {
            let _ = write!(s, "\n\n# What the person asked for\n\n{asked}");
        }
        let originals = study::seen_in(ws);
        if !originals.is_empty() {
            s.push_str("\n\n# What it takes after\n");
            for (original, dir) in &originals {
                let _ = write!(s, "\n- {}: what was seen of it is in {}/, README.md first", original.full_name(), study::from_project(ws, dir));
                for (file, what) in study::also_seen(dir) {
                    let _ = write!(s, "\n  - {}: {what}", study::from_project(ws, &file));
                }
            }
            let pages = kinds::website::routes(ws).unwrap_or_default();
            if !pages.is_empty() {
                let list: Vec<String> = pages.iter().map(|r| format!("{} (capture/routes/{}/)", r.path, r.slug)).collect();
                let _ = write!(s, "\n\nThe first one's other pages, each photographed at every width: {}.", list.join(", "));
            }
            let opened = kinds::website::pictured_states(ws).unwrap_or_default();
            if !opened.is_empty() {
                let _ = write!(
                    s,
                    "\n\nIts menus, pop-ups and tabs, each photographed open: {}.",
                    opened.iter().map(|o| format!("capture/{o}")).collect::<Vec<_>>().join(", ")
                );
            }
        }
        let pictures: Vec<String> = ws.references().iter().filter_map(|p| p.file_name()).map(|n| format!("reference/{}", n.to_string_lossy())).collect();
        if !pictures.is_empty() {
            let _ = write!(s, "\n\nThe pictures the person gave of what they expect: {}.", pictures.join(", "));
        }
        let local: Vec<String> = ws.manifest.originals().filter_map(TargetRef::local).map(|p| p.display().to_string()).collect();
        let look =
            if way.sees { "Look at every picture named here before you write." } else { "The pictures can't be opened here: a spec names each by its path." };
        match way.opens {
            Opens::Nothing => {
                if !s.is_empty() {
                    let _ = write!(s, "\n\n{look}");
                }
                for (original, dir) in &originals {
                    let _ = write!(s, "\n\n# What was seen of {}\n\n{}", original.full_name(), inline(&dir.join("README.md")));
                    for (file, what) in study::also_seen(dir) {
                        let _ = write!(s, "\n\n## {} ({what})\n\n{}", study::from_project(ws, &file), inline(&file));
                    }
                }
                let docs = docs_inline(&ws.app_dir());
                if !docs.is_empty() {
                    let _ = write!(s, "\n\n# The docs as they are now{docs}");
                }
            }
            Opens::Project(_) => {
                s.push_str("\n\nThis is a clean room: what the product takes after stays closed. Open, list and search nothing outside this folder");
                if !local.is_empty() {
                    let _ = write!(s, ", and nothing of {} wherever it is", local.join(" or "));
                }
                let _ = write!(s, ": an answer from an AI that opened any of it can't be used. {look}");
            }
            Opens::Anything if !originals.is_empty() => {
                let _ = write!(s, "\n\n{look}");
                if !local.is_empty() {
                    let _ = write!(
                        s,
                        " This is Deep mode, so you may read {} too: its settings, scripts and levels have the real numbers, and each is backed by its file there, as `<path from that folder>:<line>`. Its code isn't ours to copy: say what it does in your own words.",
                        local.join(" and ")
                    );
                }
            }
            Opens::Anything if !pictures.is_empty() => {
                let _ = write!(s, " {look}");
            }
            Opens::Anything => {}
        }
        s
    }

    /// How an architecture is written, what the project is built with, and what its code is now.
    fn architecture(&self) -> String {
        let ws = self.ws;
        let mut s = format!("# How .docs/architecture.md is written\n\n{}", architecture::HOW_TO_WRITE);
        let stack = Some(ws.manifest.stack.clone()).filter(|s| !s.is_empty());
        let stack = stack.or_else(|| project::first_stack(&KindRegistry::built_in(), ws, self.deep).map(str::to_string));
        if let Some(stack) = stack {
            let _ = write!(s, "\n\nWhat the project is built with: {stack}.");
        }
        match &self.code {
            Some(code) => {
                let _ = write!(s, " {AS_IT_IS}\n\n{code}");
            }
            None => s.push_str(" There is no code yet: list the parts and libraries that the features need, all of them, so no build has to stop and ask."),
        }
        s
    }
}

impl StudyOutcome {
    fn new(ws: &Workspace, cost_usd: Option<f64>) -> StudyOutcome {
        StudyOutcome { written: Vec::new(), reviews: Vec::new(), blocking_left: None, features: Vec::new(), architecture: architecture::status(ws), cost_usd }
    }

    fn add_cost(&mut self, cost: Option<f64>) {
        if let Some(c) = cost {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + c);
        }
    }
}

/// The docs the person approved, which a study leaves alone unless it is asked for that one.
fn approved_docs(ws: &Workspace, plan: &StudyPlan<'_>) -> Vec<String> {
    let specs = features::list(&ws.app_dir()).into_iter().filter(|f| f.status.agreed()).map(|f| format!(".docs/specs/{}.md", f.slug));
    let architecture = (ws.manifest.architecture.is_some() && !plan.architecture).then(|| architecture::FILE.to_string());
    architecture.into_iter().chain(specs).collect()
}

/// A file's text for an AI that opens none, cut where it gets too long, and said.
fn inline(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    cut(text.trim(), INLINE)
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most).and_then(|(at, _)| text.get(..at)) {
        Some(start) => format!("{start}\n… (cut here: the rest is too long to give you)"),
        None => text.to_string(),
    }
}

/// The overview, the architecture and the specs, for an AI that opens no file.
fn docs_inline(app: &Path) -> String {
    let specs = features::list(app).into_iter().flat_map(|f| {
        let cases = features::case_files(&f).into_iter().filter_map(|c| Some(format!(".docs/specs/{}/{}", f.slug, c.file_name()?.to_str()?)));
        let art = features::art_file(&f).map(|_| format!(".docs/art/{}.md", f.slug));
        std::iter::once(format!(".docs/specs/{}.md", f.slug)).chain(cases.collect::<Vec<_>>()).chain(art)
    });
    let mut out = String::new();
    for rel in [".docs/overview.md", architecture::FILE].map(String::from).into_iter().chain(specs) {
        if let Ok(text) = std::fs::read_to_string(rel_path(app, &rel)) {
            let _ = write!(out, "\n\n## {rel}\n\n{}", text.trim());
        }
    }
    cut(&out, DOCS_INLINE)
}

/// An architecture whose lists a program can't read couldn't be approved: its writer puts it right
/// at once. What that cost.
fn put_architecture_right(
    hub: &AiHub,
    plan: &StudyPlan<'_>,
    ws: &Workspace,
    written: &[PathBuf],
    cancel: &CancelToken,
    report: &dyn Fn(&str),
) -> Result<Option<f64>, ToolError> {
    let text = architecture::text(&ws.app_dir()).filter(|_| written.iter().any(|w| w == Path::new(architecture::FILE))).unwrap_or_default();
    let problems = if text.is_empty() { Vec::new() } else { architecture::parse(&text).problems };
    if problems.is_empty() {
        return Ok(None);
    }
    report("Putting the architecture's lists right");
    let prompt = format!(
        "A program can't read the lists in {file}, so the person can't approve it yet. Put right only what these need, and return the whole file as text, exactly like this. Don't create, change or run anything.\n\n=== FILE: {file}\n<the whole file>\n=== END\n\nWhat it can't read:\n- {}\n\n{}\n\nThe file now:\n\n{text}",
        problems.join("\n- "),
        architecture::HOW_TO_WRITE,
        file = architecture::FILE
    );
    let (answer, cost) = turn(hub, (plan.writer, None), plan, ws, &|_| prompt.clone(), cancel, report)?;
    if let Some((_, new)) = returned_files(&answer).into_iter().find(|(rel, _)| rel == architecture::FILE) {
        product_craft_platform::write_atomic(&rel_path(&ws.app_dir(), architecture::FILE), new.as_bytes())?;
    }
    Ok(cost)
}

/// What a program finds wrong with the architecture as it is written: lines it can't read, code and
/// libraries it leaves out; and what the code does against it, which may be the code's fault.
fn architecture_faults(ws: &Workspace) -> (Vec<String>, Vec<String>) {
    let now = architecture::overview(ws);
    let (against, missing): (Vec<_>, Vec<_>) = now.departures.into_iter().partition(|d| d.kind == DepartureKind::Uses);
    let texts = |d: Vec<architecture::Departure>| d.into_iter().map(|d| format!("{}: {}", architecture::FILE, d.text));
    (now.standing.architecture.problems.into_iter().map(|p| format!("{}: {p}", architecture::FILE)).chain(texts(missing)).collect(), texts(against).collect())
}

/// The project's parts and what's in its docs, in Markdown: what both AIs start from.
pub fn project_map(app: &Path) -> String {
    let mut s = String::from("# Project map\n\n## Parts\n\n");
    let root = stacks::toolchain_in(app);
    let parts: Vec<(PathBuf, &stacks::Toolchain)> = match root {
        Some(t) => vec![(app.to_path_buf(), t)],
        None => stacks::parts_in(app),
    };
    if parts.is_empty() {
        s.push_str("- No part Product Craft knows how to build or test.\n");
    }
    for (dir, t) in &parts {
        let name = if dir == app { "./".to_string() } else { format!("{}/", dir.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()) };
        let _ = writeln!(s, "- `{name}`: {} (build `{}`, test `{}`)", t.name, t.build.join(" "), t.test.join(" "));
    }
    s.push_str("\n## Docs\n\n");
    let docs = docs_in(app);
    if docs.is_empty() {
        s.push_str("- None yet.\n");
    }
    for d in &docs {
        let _ = writeln!(s, "- `{}`", d.display().to_string().replace('\\', "/"));
    }
    s.push_str("\n## Features\n\n");
    let all = features::list(app);
    if all.is_empty() {
        s.push_str("- None yet.\n");
    }
    for f in &all {
        let _ = writeln!(s, "- {} (`{}`): {:?}", f.title, f.slug, f.status);
    }
    let designs = std::fs::read_dir(app.join(".docs").join("design"))
        .map(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "figcraft")).count())
        .unwrap_or(0);
    let _ = writeln!(s, "\n## Design\n\n- {designs} FigCraft file(s) in .docs/design/.");
    s
}

/// Markdown files under `.docs/` (two levels), relative to `app`, sorted.
fn docs_in(app: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![app.join(".docs")];
    for _ in 0..3 {
        let mut next = Vec::new();
        for dir in std::mem::take(&mut dirs) {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten().take(500) {
                let p = e.path();
                if p.is_dir() {
                    next.push(p);
                } else if p.extension().is_some_and(|x| x == "md")
                    && let Ok(rel) = p.strip_prefix(app)
                {
                    out.push(rel.to_path_buf());
                }
            }
        }
        dirs = next;
    }
    out.sort();
    out
}

/// The files a writer returned, as (path under the app folder, text), whether it named them from
/// there or from the project folder. Anything outside `.docs/`, not Markdown, climbing out with
/// `..`, or under the reviews folder is dropped.
pub fn returned_files(answer: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = answer.replace("\r\n", "\n");
    while let Some(start) = rest.find("=== FILE: ") {
        let after = &rest[start + "=== FILE: ".len()..];
        let Some((path, body)) = after.find('\n').map(|at| after.split_at(at)) else { break };
        // One it forgot to end goes to the end of the answer, less its last word on what is left.
        let (text, tail) = body.split_once("\n=== END").unwrap_or((body.rsplit_once("\nLEFT:").map_or(body, |(text, _)| text), ""));
        let text = text.strip_prefix('\n').unwrap_or(text);
        let path = path.trim().trim_matches('`').replace('\\', "/");
        let path = path.strip_prefix("app/").unwrap_or(&path).to_string();
        let safe = path.starts_with(".docs/")
            && path.ends_with(".md")
            && !path.split('/').any(|p| p == ".." || p.is_empty())
            && !path.starts_with(&format!("{REVIEWS_DIR}/"));
        if safe {
            out.push((path, format!("{}\n", text.trim_end())));
        }
        rest = tail.to_string();
    }
    out
}

/// The features a writer says it still has to write, on its answer's last `LEFT: …` line.
fn still_to_write(answer: &str) -> Vec<String> {
    let last = answer.rsplit("=== END").next().unwrap_or_default();
    let said = last.lines().rev().find_map(|l| l.trim().trim_matches(['*', '`']).strip_prefix("LEFT:"));
    let titles = said.into_iter().flat_map(|s| s.split(';')).map(|t| t.trim().trim_end_matches('.').trim_matches(['*', '`']).trim());
    titles.filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("none")).map(str::to_string).collect()
}

/// The review in an `answer`: what an agent says while it still looks around comes before its title.
pub(super) fn from_its_title(answer: &str) -> &str {
    let before: usize = answer.split_inclusive('\n').take_while(|l| !l.starts_with("# ")).map(str::len).sum();
    answer.get(before..).filter(|review| !review.is_empty()).unwrap_or(answer)
}

/// The number on the review's last `BLOCKING: n` line.
pub fn blocking(review: &str) -> Option<u32> {
    review.lines().rev().find_map(|l| l.trim().trim_matches('*').strip_prefix("BLOCKING:").and_then(|n| n.trim().trim_matches('*').parse().ok()))
}

fn rel_path(app: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(app.to_path_buf(), |p, part| p.join(part))
}

/// One read-only turn by `entry`, or by the first of the plan's standby that can take it: an AI that can't
/// be held to reading is passed over, and one that can't go on (signed out, out of credit, its
/// allowance used up) hands the turn to the next, saying so through `report`. `prompt` is written
/// for how the AI that takes it reads. What the turn used is added to the project's usage. With a
/// [`Kept`] session beside `entry`, whoever answered last goes on in it.
fn turn(
    hub: &AiHub,
    (entry, mut kept): (&crate::BackendEntry, Option<&mut Kept>),
    plan: &StudyPlan<'_>,
    ws: &Workspace,
    prompt: &dyn Fn(Way<'_>) -> String,
    cancel: &CancelToken,
    report: &dyn Fn(&str),
) -> Result<(String, Option<f64>), ToolError> {
    let (deep, mut settings) = {
        let session = hub.engine.session();
        (!session.clean_room(), session.settings.clone())
    };
    settings.deep_mode = deep;
    let mut tried: Vec<&str> = Vec::new();
    let mut last = None;
    for e in std::iter::once(entry).chain(&plan.standby) {
        if tried.contains(&e.config.name.as_str()) {
            continue;
        }
        tried.push(&e.config.name);
        if !only_reads(&e.config) {
            continue;
        }
        if e.config.name != entry.config.name {
            report(&format!("{} studies instead of {}.", e.config.name, entry.config.name));
        }
        // Never in the builder's session, and in the project's folder, where what was seen of the
        // originals is too. The error says whether another AI may manage what this one couldn't.
        let way = way(ws, e, deep);
        let reader = Reader { ws, entry: e, keys: &hub.keys, settings: &settings, logs: plan.logs.clone(), dir: ws.root.clone(), way };
        match reader.ask(&prompt(way), kept.as_deref_mut(), cancel, TURN) {
            Ok((text, used)) => {
                add_turn(ws, used.as_ref());
                return Ok((text, used.and_then(|u| if let AgentEvent::TurnDone { cost_usd, .. } = u { cost_usd } else { None })));
            }
            Err((error, true)) if !cancel.is_cancelled() => {
                report(&format!("{} couldn't go on: {}", e.config.name, error.message));
                last = Some(error);
            }
            Err((error, _)) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| {
        ToolError::new(
            ErrorCode::FeatureMissing,
            format!("{} can't be held to reading only, so it can't study a project, and no other coding agent can here.", entry.config.name),
        )
        .with_remediation(
            "In Settings → AI, add Claude Code (Detect finds it on this computer) or choose an AI with an API key for the planning, then study again.",
        )
    }))
}

fn note(ws: &mut Workspace, status: Status, text: &str) -> Result<(), ToolError> {
    // Said first: a conversation nothing was saved in yet is made up from the project, its status too,
    // and would say this twice.
    let said = product_craft_engine::feed::append(ws, product_craft_engine::feed::FeedItem::Step { step: Step::Study, text: text.to_string() });
    ws.set_status(status, text)?;
    said
}

/// Study `ws` (see [`study_once`]) in the mode of the hub's engine, which is one of its own
/// ([`Engine::for_a_tool`]); a failure leaves the project waiting for the person, not looking busy.
pub fn study(hub: &AiHub, plan: &StudyPlan<'_>, ws: &mut Workspace, cancel: &CancelToken, report: &dyn Fn(&str)) -> Result<StudyOutcome, ToolError> {
    // Two AIs and a few rounds take a while: the computer stays awake until it ends.
    let _awake = product_craft_platform::keep_awake();
    ws.manifest.study = Some(StudyAsked { notes: plan.notes.clone(), feature: plan.feature.clone(), architecture: plan.architecture });
    ws.save()?;
    let r = study_once(hub, plan, ws, cancel, report);
    ws.manifest.study = None;
    let _ = match &r {
        Ok(_) => ws.save(),
        Err(e) => note(ws, Status::NeedsYou, &format!("The study stopped: {}", e.for_people())),
    };
    r
}

/// Study `ws`: look at what it takes after, map it, write and review its docs for up to `rounds`
/// rounds, and leave its specs waiting for the person. `writer` and `reviewer` are the AIs that
/// write and review.
fn study_once(hub: &AiHub, plan: &StudyPlan<'_>, ws: &mut Workspace, cancel: &CancelToken, report: &dyn Fn(&str)) -> Result<StudyOutcome, ToolError> {
    let StudyPlan { writer, reviewer, rounds, notes, feature, architecture: only_architecture, .. } = plan;
    let app = ws.app_dir();
    std::fs::create_dir_all(&app).map_err(|e| ToolError::io(app.display(), e))?;
    study::look(hub, ws, cancel, report)?;
    let deep = !hub.engine.session().clean_room();
    let only = match feature.as_deref() {
        Some(name) => {
            let f = features::find(&app, name)?;
            Some(if f.status.agreed() { features::set_status(&f, FeatureStatus::Draft, false)? } else { f })
        }
        None => None,
    };
    let only_path = match &only {
        Some(f) => Some(format!(".docs/specs/{}.md", f.slug)),
        None => only_architecture.then(|| architecture::FILE.to_string()),
    };
    let scope = match (&only, &only_path) {
        (Some(f), Some(path)) => {
            format!("\n\nStudy only the feature \"{}\": return {path}, its case files and its art file alone; the other docs are context, leave them.", f.title)
        }
        (_, Some(path)) => format!("\n\nWrite only {path}: return it alone; the other docs are context, leave them."),
        _ => String::new(),
    };
    let review_scope = match &only_path {
        Some(p) => format!("\n\nReview only {p} and, for a spec, its case and art files; read the other docs only for context."),
        None => String::new(),
    };
    // The reviews of one doc are kept apart from the whole project's.
    let prefix = match &only {
        Some(f) => format!("{}-round-", f.slug),
        None if *only_architecture => "architecture-round-".to_string(),
        None => "round-".to_string(),
    };
    note(ws, Status::Inspecting, "Mapping the project…")?;
    let map = project_map(&app);
    // What was seen of an original is in that file instead.
    if ws.manifest.target == TargetRef::None {
        let capture = ws.capture_dir();
        std::fs::create_dir_all(&capture).map_err(|e| ToolError::io(capture.display(), e))?;
        product_craft_platform::write_atomic(&capture.join("README.md"), format!("{map}{}", study::others_section(ws)).as_bytes())?;
    }
    let code = architecture::as_built(ws);
    let mut out = StudyOutcome::new(ws, None);
    // The writer goes on where it was: it has read the project. The reviewer reads it afresh each
    // round, so that it doesn't only look for what it said before.
    let mut kept: Kept = None;
    let rounds = (*rounds).clamp(1, 5);
    // Reviews are numbered on from an earlier study's, so none is written over.
    let first = std::fs::read_dir(rel_path(&app, REVIEWS_DIR))
        .map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&prefix)).count() as u32)
        .unwrap_or(0);
    // What an earlier study's last review found, and nobody put right since, comes first in this one.
    let mut review = std::fs::read_to_string(rel_path(&app, &format!("{REVIEWS_DIR}/{prefix}{first}.md"))).unwrap_or_default();
    if blocking(&review) == Some(0) {
        review.clear();
    }
    let inbox_notes = super::notes::notes_dir(&ws.inbox_dir());
    let mut asked: Vec<String> = notes.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(String::from).into_iter().collect();
    let mut done = 0;
    for round in 1..=rounds {
        note(ws, Status::Inspecting, &format!("Writing the docs (round {round} of up to {rounds})…"))?;
        report(&format!("Writing the docs, round {round}"));
        let approved = approved_docs(ws, plan);
        let mut now = String::new();
        if !approved.is_empty() {
            let _ = write!(now, "\n\nThe person approved these, leave them as they are: {}.", approved.join(", "));
        }
        // What the person wrote, in the call or in the box while it worked: read at this step.
        asked.extend(super::notes::claim(&inbox_notes));
        if !asked.is_empty() {
            let _ = write!(now, "\n\n# The person's notes on the docs\n\nFollow them; they come before the reviewer's:\n- {}", asked.join("\n- "));
        }
        if !review.is_empty() {
            let _ = write!(
                now,
                "\n\n# The reviewer's notes on your last draft\n\nFix every blocking point that is still there and what you agree should be fixed; list what needs the person under open points:\n\n{review}"
            );
        }
        let mut left = Vec::new();
        for part in 0..PARTS {
            let map = if part == 0 { map.clone() } else { project_map(&app) };
            let rest = if left.is_empty() {
                String::new()
            } else {
                note(ws, Status::Inspecting, &format!("Writing the docs, {} feature(s) left…", left.len()))?;
                report(&format!("Writing the docs, {} feature(s) left", left.len()));
                format!(
                    "\n\n# What is left to write\n\nThe docs written so far are in place. Return the specs of these features now, and one of the others only where it has to change: {}.",
                    left.join("; ")
                )
            };
            let source = Source { ws, deep, code: code.clone(), language: plan.language.as_deref() };
            let prompt = |way: Way<'_>| format!("{}{scope}\n\n{}\n\n{map}{}{now}{rest}", source.to_write(way), source.architecture(), source.material(way));
            let (answer, cost) = turn(hub, (writer, Some(&mut kept)), plan, ws, &prompt, cancel, report)?;
            out.add_cost(cost);
            let before = left;
            let wrote = take_docs(ws, &answer, &approved, only_path.as_deref(), &mut out)?;
            left = if only_path.is_some() { Vec::new() } else { still_to_write(&answer) };
            // Asked for the same again, it would only say the same again.
            if left.is_empty() || !wrote || left == before {
                break;
            }
        }
        if out.written.is_empty() {
            return Err(ToolError::new(ErrorCode::ProgramFailed, "The AI answered without writing any doc.").with_remediation("Study the project again."));
        }
        note(ws, Status::Inspecting, &format!("Reviewing the docs (round {round})…"))?;
        report(&format!("Reviewing, round {round}"));
        // What can be checked without a model is checked here, every round: each cited file and
        // line is there, each listed picture is there. The reviewer gets the result to judge.
        let mut broken = checked(ws, &out.written, deep);
        if only_path.is_none() {
            broken.extend(left_out(ws));
            broken.extend(left.iter().map(|title| format!("the feature \"{title}\" has no spec yet")));
        }
        let mut against = Vec::new();
        if out.written.iter().any(|w| w == Path::new(architecture::FILE)) {
            let (faults, uses) = architecture_faults(ws);
            broken.extend(faults);
            against = uses;
        }
        let mut facts = if broken.is_empty() {
            "Product Craft checked every file:line citation, listed picture and page of the original in the docs: all are there.".to_string()
        } else {
            format!(
                "Product Craft checked the docs mechanically and found these broken; each is a blocking point unless you show it isn't:\n- {}",
                broken.join("\n- ")
            )
        };
        if !against.is_empty() {
            let shown = against.iter().take(60).cloned().collect::<Vec<_>>().join("\n- ");
            let _ = write!(
                facts,
                "\n\nThe code goes against the architecture's lines in {} place(s). For each, is the line wrong (blocking), or the code (then the doc has to name it as something to put right)?\n- {shown}",
                against.len()
            );
        }
        let map = project_map(&app);
        let source = Source { ws, deep, code: code.clone(), language: None };
        let prompt = |way: Way<'_>| format!("{}{review_scope}\n\n{facts}\n\n{map}{}", source.to_review(way), source.material(way));
        let (text, cost) = turn(hub, (reviewer, None), plan, ws, &prompt, cancel, report)?;
        out.add_cost(cost);
        let text = from_its_title(&text).to_string();
        let rel = format!("{REVIEWS_DIR}/{prefix}{}.md", first + round);
        let text = if broken.is_empty() { text } else { format!("{}\n\n## Checked by Product Craft\n\n- {}\n", text.trim_end(), broken.join("\n- ")) };
        product_craft_platform::write_atomic(&rel_path(&app, &rel), format!("{}\n", text.trim_end()).as_bytes())?;
        out.reviews.push(PathBuf::from(rel));
        // A broken citation keeps the round from passing, whatever the reviewer counted.
        out.blocking_left = blocking(&text).map(|n| n.max(broken.len() as u32)).or((!broken.is_empty()).then_some(broken.len() as u32));
        review = text;
        done = first + round;
        if out.blocking_left == Some(0) {
            break;
        }
    }
    out.add_cost(put_architecture_right(hub, plan, ws, &out.written, cancel, report)?);
    // ponytail: counts one review per study, however many rounds ran; count each round when the
    // feature page shows them.
    let studied = |f: &&features::Feature| only.as_ref().map_or(!*only_architecture, |o| o.slug == f.slug);
    for f in features::list(&app).iter().filter(|f| !f.status.agreed()).filter(studied) {
        features::set_status(f, FeatureStatus::NeedsApproval, done > 0)?;
    }
    out.features = features::list(&app);
    out.architecture = architecture::status(ws);
    let waiting = out.features.iter().filter(|f| f.status == FeatureStatus::NeedsApproval).count();
    let left = match out.blocking_left {
        Some(0) => "no blocking points left".to_string(),
        Some(n) => format!("{n} blocking point(s) left, see {REVIEWS_DIR}/{prefix}{done}.md"),
        None => format!("the last review didn't count its blocking points, see {REVIEWS_DIR}/{prefix}{done}.md"),
    };
    let cost = out.cost_usd.map(|c| format!(" The study cost ${c:.2}.")).unwrap_or_default();
    let waits = match out.architecture {
        _ if *only_architecture => "the architecture waits for your approval".to_string(),
        ArchitectureStatus::Approved | ArchitectureStatus::Missing => format!("{waiting} feature spec(s) wait for your approval"),
        _ => format!("the architecture and {waiting} feature spec(s) wait for your approval"),
    };
    // What nobody looked inside can only be told or shown.
    let closed = if !deep && ws.manifest.originals().any(|o| o.local().is_some()) {
        " This is Clean room, so nothing inside what it takes after was read: what's missing you can write in the box, show in pictures, or have read by turning on Deep mode and studying again."
    } else {
        ""
    };
    note(ws, Status::NeedsYou, &format!("The docs are ready for you: {waits}; {left}.{closed}{cost}"))?;
    Ok(out)
}

/// The spec a doc is part of: a case file `.docs/specs/<slug>/x.md` and the art file
/// `.docs/art/<slug>.md` go with `.docs/specs/<slug>.md`.
fn spec_of(rel: &str) -> String {
    if let Some(art) = rel.strip_prefix(".docs/art/") {
        return format!(".docs/specs/{art}");
    }
    match rel.strip_prefix(".docs/specs/").and_then(|r| r.split_once('/')) {
        Some((slug, _)) => format!(".docs/specs/{slug}.md"),
        None => rel.to_string(),
    }
}

/// Write what the writer returned, leaving what the person approved, and what this study isn't
/// about, as it is. Whether it wrote anything.
fn take_docs(ws: &Workspace, answer: &str, approved: &[String], only: Option<&str>, out: &mut StudyOutcome) -> Result<bool, ToolError> {
    let app = ws.app_dir();
    let mut wrote = false;
    for (rel, text) in returned_files(answer) {
        let of = spec_of(&rel);
        if approved.contains(&of) || only.is_some_and(|p| p != of) {
            continue;
        }
        let path = rel_path(&app, &rel);
        let spec = rel.starts_with(".docs/specs/");
        // Returned empty: dropped, when it is this study's own draft.
        if text.trim().is_empty() {
            if spec && let Some(at) = out.written.iter().position(|w| w == Path::new(&rel)) {
                std::fs::remove_file(&path).map_err(|e| ToolError::io(path.display(), e))?;
                out.written.remove(at);
                wrote = true;
            }
            continue;
        }
        // The person's choice of who builds a feature, and how soon, outlives its spec being
        // written again.
        let before = (of == rel).then(|| features::read(&path).ok()).flatten();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| ToolError::io(dir.display(), e))?;
        }
        product_craft_platform::write_atomic(&path, text.as_bytes())?;
        wrote = true;
        if spec && let (Some(old), Ok(mut f)) = (before, features::read(&path)) {
            if let Some(b) = old.builder {
                f = features::set_builder(&f, Some(&b))?;
            }
            features::set_priority(&f, old.priority)?;
        }
        if !out.written.iter().any(|w| w == Path::new(&rel)) {
            out.written.push(PathBuf::from(rel));
        }
    }
    Ok(wrote)
}

/// What's broken in the docs `written` (paths from the app folder): a cited `file:line` (or
/// `file:a-b`) whose file or line isn't there, a spec's listed picture that isn't there, and one of
/// the original listed as what our own art, or the person's own project, has to look like.
fn checked(ws: &Workspace, written: &[PathBuf], deep: bool) -> Vec<String> {
    let app = ws.app_dir();
    let own_art = ws.manifest.own_art();
    let mut broken = Vec::new();
    for doc in written {
        let rel = doc.display().to_string().replace('\\', "/");
        let Ok(text) = std::fs::read_to_string(rel_path(&app, &rel)) else { continue };
        for (file, line) in citations(&text) {
            match cited(ws, &file, deep).map(|t| t.lines().count()) {
                None => broken.push(format!("{rel} cites {file}:{line}, a file that isn't there")),
                Some(n) if line > n => broken.push(format!("{rel} cites {file}:{line}, past its last line ({n})")),
                _ => {}
            }
        }
        if rel.starts_with(".docs/specs/")
            && let Ok(f) = features::read(&rel_path(&app, &rel))
        {
            broken.extend(f.images.iter().filter(|i| !i.exists).map(|i| format!("{rel} lists the picture {}, which isn't there", i.path)));
            for i in f.images.iter().filter(|_| own_art) {
                let seen = i.path.starts_with("capture/");
                if seen && ws.manifest.own_project() {
                    broken.push(format!(
                        "{rel} lists {} as a reference image, but the project keeps its own layout and look: name it where the spec says what the feature does",
                        i.path
                    ));
                } else if i.kind == RefKind::Original && (seen || i.path.starts_with("reference/")) {
                    broken.push(format!("{rel} lists {} as original, but the person wants art of our own: it is a layout", i.path));
                }
            }
        }
    }
    broken.dedup();
    broken
}

/// The text of a file a doc cites: from the app's folder, of what was seen of the originals, or,
/// in Deep mode, one of an original's own, by its path from the original's folder or its full one.
fn cited(ws: &Workspace, file: &str, deep: bool) -> Option<String> {
    let path = Path::new(file);
    if file.contains("..") || (path.is_absolute() && !deep) {
        return None;
    }
    let read = |p: PathBuf| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    if path.is_absolute() {
        return read(path.to_path_buf());
    }
    let theirs = || {
        let folders = ws.manifest.originals().filter_map(TargetRef::local).filter_map(|o| if o.is_dir() { Some(o) } else { o.parent() });
        folders.filter(|_| deep).find_map(|folder| read(rel_path(folder, file)))
    };
    read(features::doc_path(&ws.app_dir(), file)).or_else(theirs)
}

/// The pages of the original that no doc names, by their path or by the folder of their pictures,
/// and what the originals' servers were seen to be asked that none names.
fn left_out(ws: &Workspace) -> Vec<String> {
    let app = ws.app_dir();
    let specs = features::list(&app).into_iter().map(|f| f.path);
    let docs: String = specs.chain([rel_path(&app, ".docs/overview.md")]).filter_map(|p| std::fs::read_to_string(p).ok()).collect();
    // `/about` isn't named by `/about-us`.
    let named = |what: &str| docs.split(what).skip(1).any(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_'));
    let mut out: Vec<String> = kinds::website::routes(ws)
        .unwrap_or_default()
        .iter()
        .filter(|r| !named(r.path.trim_end_matches('/')) && !named(&format!("routes/{}", r.slug)))
        .map(|r| format!("no doc names the original's page {} (capture/routes/{}/)", r.path, r.slug))
        .collect();
    for (_, dir) in study::seen_in(ws) {
        for file in ["api.json", "played/api.json"] {
            let at = rel_path(&dir, file);
            let left = site_api::operations(&at).into_iter().filter(|o| !named(o));
            // Enough for one round; the rest comes in the next.
            out.extend(left.take(40).map(|o| format!("no doc names {o}, which the original's server has ({})", study::from_project(ws, &at))));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The `path:line` and `path:first-last` citations in `text` (the last line for a range). A path
/// has a `.` in its file name, and spaces only where all of it is between backquotes; web
/// addresses aren't citations.
fn citations(text: &str) -> Vec<(String, usize)> {
    fn one(word: &str) -> Option<(String, usize)> {
        let (path, lines) = word.trim_end_matches(['.', ':']).rsplit_once(':')?;
        let line = lines.rsplit('-').next()?.parse().ok().filter(|l| *l > 0)?;
        let name = path.rsplit(['/', '\\']).next()?;
        (!path.contains("://") && name.contains('.')).then(|| (path.trim_start_matches("./").replace('\\', "/"), line))
    }
    let mut out = Vec::new();
    for (i, span) in text.split('`').enumerate() {
        match one(span).filter(|_| i % 2 == 1 && !span.contains('\n')) {
            Some(whole) => out.push(whole),
            None => out.extend(span.split(|c: char| c.is_whitespace() || "()[]<>,;\"'".contains(c)).filter_map(one)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cited_lines_and_pictures_that_are_not_there_are_found() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("web/server")).unwrap();
        std::fs::write(d.path().join("web/server/chat.ts"), "a\nb\nc\n").unwrap();
        let ws = Workspace::create_at(d.path(), "Chat", "A chat", TargetRef::None, Some(product_craft_engine::workspace::ExistingFiles::Edit)).unwrap();
        let f = features::add(d.path(), "Chat", None).unwrap();
        let body = "\nSee `web/server/chat.ts:2`, (web/server/chat.ts:1-3), web/server/chat.ts:9 and gone.ts:1.\nhttps://example.com:443 and 10:30 aren't citations.\n\n## Reference images\n- .docs/design/chat/ (layout): chat\n";
        std::fs::write(&f.path, std::fs::read_to_string(&f.path).unwrap() + body).unwrap();
        let broken = checked(&ws, &[PathBuf::from(".docs/specs/chat.md")], false);
        assert_eq!(broken.len(), 3, "{broken:?}");
        assert!(broken[0].contains("chat.ts:9, past its last line (3)") && broken[1].contains("gone.ts:1, a file that isn't there"), "{broken:?}");
        assert!(broken[2].contains(".docs/design/chat/"), "{broken:?}");
    }

    /// Where a stand-in agent run as a child of a test keeps its messages and answers.
    const STAND_IN: &str = "PRODUCT_CRAFT_TEST_STUDY_AGENT";

    /// Not a test on its own: the stand-in agent. It keeps the arguments it was started with and the
    /// message it was sent, and gives the next answer it was told to.
    #[test]
    fn stand_in_agent() {
        let Some(dir) = std::env::var_os(STAND_IN).map(PathBuf::from) else { return };
        let mut asked = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut asked).unwrap();
        let n = (0..).find(|n| !dir.join(format!("asked-{n}")).exists()).unwrap();
        let args = std::env::var_os(format!("{STAND_IN}_ARGS")).unwrap();
        std::fs::write(dir.join(format!("asked-{n}")), format!("{}\n{asked}", args.to_string_lossy())).unwrap();
        std::fs::copy(dir.join(format!("answer-{n}")), dir.join("reply")).unwrap();
    }

    /// A coding agent that gives `answers` (each the lines Claude Code would print), one a message.
    pub(super) fn agent(dir: &Path, name: &str, answers: &[String]) -> crate::BackendEntry {
        let home = dir.join(name);
        std::fs::create_dir_all(&home).unwrap();
        for (n, answer) in answers.iter().enumerate() {
            std::fs::write(home.join(format!("answer-{n}")), answer).unwrap();
        }
        let exe = std::env::current_exe().unwrap().display().to_string();
        let child = "rebuild::docs_study::tests::stand_in_agent";
        let program = home.join(if cfg!(windows) { "claude.cmd" } else { "claude" });
        let script = if cfg!(windows) {
            format!(
                "@echo off\r\nset \"{STAND_IN}=%~dp0.\"\r\nset \"{STAND_IN}_ARGS=%*\"\r\n\"{}\" --exact --test-threads=1 {child} >nul\r\ntype \"%~dp0reply\"\r\n",
                exe.replace('%', "%%")
            )
        } else {
            format!(
                "#!/bin/sh\nd=$(cd \"$(dirname \"$0\")\" && pwd)\n{STAND_IN}=\"$d\" {STAND_IN}_ARGS=\"$*\" \"{exe}\" --exact --test-threads=1 {child} >/dev/null\ncat \"$d/reply\"\n"
            )
        };
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        crate::BackendEntry {
            config: crate::BackendConfig {
                name: name.into(),
                kind: BackendKind::AgentCli,
                model: "claude-code".into(),
                base_url: None,
                ssh_host: None,
                enabled: true,
            },
            options: crate::BackendOptions { command: Some(program.display().to_string()), ..Default::default() },
        }
    }

    /// What Claude Code prints for an answer of `text`, after the calls in `opened`.
    pub(super) fn says(text: &str, opened: &[&Path]) -> String {
        let mut lines = Vec::new();
        for (n, path) in opened.iter().enumerate() {
            lines.push(
                json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": n.to_string(), "name": "Read", "input": {"file_path": path}}]}}),
            );
            lines.push(json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": n.to_string(), "content": "what it holds"}]}}));
        }
        lines.push(json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}));
        lines.push(json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 1, "session_id": "s", "total_cost_usd": 0.5}));
        lines.iter().map(|l| format!("{l}\n")).collect()
    }

    pub(super) fn files(all: &[(&str, &str)]) -> String {
        all.iter().map(|(path, text)| format!("=== FILE: {path}\n{text}\n=== END\n")).collect()
    }

    /// Each message it was sent, after the arguments it was started with.
    pub(super) fn asked(entry: &crate::BackendEntry) -> Vec<String> {
        let home = Path::new(entry.options.command.as_deref().unwrap()).parent().unwrap().to_path_buf();
        (0..).map_while(|n| std::fs::read_to_string(home.join(format!("asked-{n}"))).ok()).collect()
    }

    /// Which of its messages went on in the session of an earlier one.
    fn went_on(entry: &crate::BackendEntry) -> Vec<bool> {
        asked(entry).iter().map(|a| a.contains("--resume")).collect()
    }

    pub(super) fn plan<'a>(writer: &'a crate::BackendEntry, reviewer: &'a crate::BackendEntry) -> StudyPlan<'a> {
        StudyPlan { writer, reviewer, logs: None, rounds: 3, notes: None, feature: None, architecture: false, standby: Vec::new(), language: None }
    }

    pub(super) fn hub(dir: &Path, deep: bool) -> AiHub {
        let mut s = product_craft_engine::testing::session();
        s.settings.deep_mode = deep;
        AiHub::with_stores(Arc::new(Engine::new(s)), dir.join("settings.toml"), crate::KeyStore::file_only(dir.join("keys.toml")))
    }

    const OVERVIEW: &str = "# Shop\nSells tea.";
    const PLANNED: &str = "# How it is put together\n\n## Parts\n- src/ui/: screens. Uses: nothing\n\n## Libraries\n- none";
    const CART: &str = "---\nfeature: Cart\nstatus: draft\nreview_rounds: 0\n---\n\n# Cart";
    const ORDERS: &str = "---\nfeature: Orders\nstatus: draft\nreview_rounds: 0\n---\n\n# Orders";

    /// The whole of a study from outside: what it takes after is looked at first, the docs come in
    /// parts, the reviewer's notes go back to the writer, and it ends with the person.
    #[test]
    fn a_product_that_takes_after_something_is_looked_at_written_reviewed_and_left_to_the_person() {
        let d = tempfile::tempdir().unwrap();
        let (app, old) = (d.path().join("Tea Shop.exe"), d.path().join("Old Shop.exe"));
        for closed in [&app, &old] {
            std::fs::write(closed, "closed").unwrap();
        }
        let mut ws = Workspace::create(d.path(), "Tea", "Make my own version of this app", TargetRef::Local { path: app.clone() }).unwrap();
        ws.set_person(|m| {
            m.other_originals = vec![TargetRef::Local { path: old.clone() }];
            m.likeness = Some(Likeness::OwnArt);
        })
        .unwrap();
        let first = files(&[(".docs/overview.md", OVERVIEW), ("app/.docs/architecture.md", PLANNED), (".docs/specs/cart.md", CART)]);
        let writer = agent(
            d.path(),
            "Writer",
            &[
                says(&format!("{first}LEFT: Orders"), &[]),
                says(&format!("{}LEFT: none", files(&[(".docs/specs/orders.md", ORDERS)])), &[]),
                says(&files(&[(".docs/specs/cart.md", &format!("{CART}\nIt adds up."))]), &[]),
            ],
        );
        let reviewer = agent(d.path(), "Reviewer", &[says("## Blocking\n- cart.md says nothing.\n\nBLOCKING: 1", &[]), says("BLOCKING: 0", &[])]);
        let plan = StudyPlan { logs: Some(d.path().join("logs")), ..plan(&writer, &reviewer) };
        let out = study(&hub(d.path(), false), &plan, &mut ws, &CancelToken::default(), &|_| ()).unwrap();

        assert_eq!((out.blocking_left, out.reviews.len(), out.features.len()), (Some(0), 2, 2), "{out:?}");
        assert!(out.features.iter().all(|f| f.status == FeatureStatus::NeedsApproval));
        assert_eq!(out.architecture, ArchitectureStatus::NeedsApproval);
        assert_eq!((ws.manifest.status, ws.manifest.capture_deep), (Status::NeedsYou, Some(false)));
        assert!(ws.manifest.note.contains("docs are ready") && ws.manifest.note.contains("Deep mode"), "it says nothing inside was read: {}", ws.manifest.note);
        assert!(std::fs::read_to_string(ws.app_dir().join(".docs/specs/cart.md")).unwrap().contains("It adds up."));

        let (wrote, reviewed) = (asked(&writer), asked(&reviewer));
        assert_eq!((wrote.len(), reviewed.len()), (3, 2));
        for prompt in &wrote {
            assert!(prompt.contains("clean room") && prompt.contains("Tea Shop.exe") && prompt.contains("Old Shop.exe"), "{prompt}");
            assert!(prompt.contains("capture/README.md") || prompt.contains("capture/, README.md first"), "{prompt}");
            assert!(prompt.contains("listed as layout, never as original") && prompt.contains("There is no code yet"), "{prompt}");
        }
        assert!(!wrote[0].contains("What is left to write") && wrote[1].contains("change: Orders."), "{}", wrote[1]);
        assert!(wrote[2].contains("cart.md says nothing."), "{}", wrote[2]);
        // The writer goes on in its own session, which reports what it cost so far; the reviewer reads afresh.
        assert_eq!((went_on(&writer), went_on(&reviewer)), (vec![false, true, true], vec![false, false]));
        assert!(!wrote.iter().any(|a| a.contains("--no-session-persistence") || a.contains("--fork-session")), "{}", wrote[1]);
        assert!(reviewed.iter().all(|a| a.contains("--no-session-persistence")), "{}", reviewed[1]);
        assert_eq!(out.cost_usd, Some(1.5), "one writer's session and two reviews");
        let looked = |rel: &str| std::fs::read_to_string(ws.capture_dir().join(rel)).unwrap();
        assert!(looked("README.md").contains("Clean room") && looked("README.md").contains("capture/others/1-old-shop"), "{}", looked("README.md"));
        assert!(looked("others/1-old-shop/README.md").contains("Clean room"));
    }

    /// An AI that opened what Clean room keeps closed isn't believed: another one writes instead, and
    /// is the one that goes on in its session.
    #[test]
    fn an_answer_from_an_ai_that_opened_the_original_is_not_used() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("Tea Shop.exe");
        std::fs::write(&app, "closed").unwrap();
        let mut ws = Workspace::create(d.path(), "Tea", "A tea shop", TargetRef::Local { path: app.clone() }).unwrap();
        let stolen = says(&files(&[(".docs/specs/stolen.md", CART)]), &[&app]);
        let writer = agent(d.path(), "Writer", &[stolen.clone(), stolen]);
        let own = ws.capture_dir().join("README.md");
        let first = files(&[(".docs/architecture.md", PLANNED), (".docs/specs/cart.md", CART)]);
        let rest = files(&[(".docs/specs/orders.md", ORDERS)]);
        let standby = agent(d.path(), "Standby", &[says(&format!("{first}LEFT: Orders"), &[&own]), says(&rest, &[])]);
        let reviewer = agent(d.path(), "Reviewer", &[says("BLOCKING: 0", &[])]);
        let said = Mutex::new(Vec::new());
        let plan = StudyPlan { standby: vec![standby], ..plan(&writer, &reviewer) };
        let out = study(&hub(d.path(), false), &plan, &mut ws, &CancelToken::default(), &|s| said.lock().unwrap().push(s.to_string())).unwrap();
        assert_eq!(out.features.iter().map(|f| f.slug.as_str()).collect::<Vec<_>>(), ["cart", "orders"]);
        let said = said.lock().unwrap().join("\n");
        assert!(said.contains("Writer couldn't go on: It opened something") && said.contains("Standby studies instead"), "{said}");
        assert_eq!((went_on(&writer), went_on(&plan.standby[0])), (vec![false, false], vec![false, true]));
    }

    /// A session that is full, or that read in Deep mode when this is Clean room, isn't gone on with:
    /// a new one is given the task.
    #[test]
    fn a_session_that_cant_be_gone_on_with_is_started_over() {
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Tea", "A tea shop", TargetRef::None).unwrap();
        let first = files(&[(".docs/architecture.md", PLANNED), (".docs/specs/cart.md", CART)]);
        let full = json!({"type": "result", "subtype": "success", "is_error": true, "num_turns": 1, "session_id": "s", "result": "Prompt is too long"});
        let rest = says(&files(&[(".docs/specs/orders.md", ORDERS)]), &[]);
        let writer = agent(d.path(), "Writer", &[says(&format!("{first}LEFT: Orders"), &[]), format!("{full}\n"), rest]);
        let reviewer = agent(d.path(), "Reviewer", &[says("BLOCKING: 0", &[]), says("Fine.", &[])]);
        let hub = hub(d.path(), false);
        let out = study(&hub, &plan(&writer, &reviewer), &mut ws, &CancelToken::default(), &|_| ()).unwrap();
        assert_eq!((out.features.len(), went_on(&writer)), (2, vec![false, true, false]), "{out:?}");

        let settings = hub.engine.session().settings.clone();
        let reader =
            Reader { ws: &ws, entry: &reviewer, keys: &hub.keys, settings: &settings, logs: None, dir: ws.root.clone(), way: way(&ws, &reviewer, false) };
        let mut kept: Kept = Some(("Reviewer".into(), true, "deep".into()));
        reader.ask("Is it?", Some(&mut kept), &CancelToken::default(), TURN).unwrap();
        assert_eq!((went_on(&reviewer), kept), (vec![false, false], Some(("Reviewer".into(), false, "s".into()))));
    }

    /// A study that was cut off, or ran out of rounds, leaves what its last review found to the next.
    #[test]
    fn a_study_starts_from_what_the_last_review_left() {
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Tea", "A tea shop", TargetRef::None).unwrap();
        let docs = says(&files(&[(".docs/architecture.md", PLANNED), (".docs/specs/cart.md", CART)]), &[]);
        let writer = agent(d.path(), "Writer", &[docs.clone(), docs.clone(), docs]);
        let reviewer = agent(d.path(), "Reviewer", &[says("cart.md says nothing.\n\nBLOCKING: 1", &[]), says("BLOCKING: 0", &[]), says("BLOCKING: 0", &[])]);
        let (hub, plan) = (hub(d.path(), false), StudyPlan { rounds: 1, ..plan(&writer, &reviewer) });
        for _ in 0..3 {
            study(&hub, &plan, &mut ws, &CancelToken::default(), &|_| ()).unwrap();
        }
        let told: Vec<bool> = asked(&writer).iter().map(|a| a.contains("cart.md says nothing.")).collect();
        assert_eq!(told, [false, true, false]);
    }

    /// What a call returned may be too long to show: Claude Code puts it in a file of its session
    /// and reads that. Another session's file may hold anything, so it stays closed.
    #[test]
    fn an_ai_may_read_again_what_its_own_calls_returned() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("apps").join("Tea Shop.exe");
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(&app, "closed").unwrap();
        let (home, reviewer) = (d.path().join("claude"), agent(d.path(), "Reviewer", &[says("BLOCKING: 0", &[]), says("BLOCKING: 0", &[])]));
        let kept = |session: &str| {
            let dir = home.join("projects").join("tea").join(session).join("tool-results");
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("toolu_1.txt");
            std::fs::write(&file, "src/main.rs:1: fn main").unwrap();
            file
        };
        let docs = files(&[(".docs/architecture.md", PLANNED), (".docs/specs/cart.md", CART)]);
        for (session, allowed) in [("own", true), ("another", false)] {
            let mut ws = Workspace::create(d.path(), session, "A tea shop", TargetRef::Local { path: app.clone() }).unwrap();
            let named = json!({"type": "system", "subtype": "init", "session_id": "own"});
            let mut writer = agent(d.path(), &format!("Writer {session}"), &[format!("{named}\n{}", says(&docs, &[&kept(session)]))]);
            writer.options.config_dir = Some(home.display().to_string());
            let out = study(&hub(d.path(), false), &plan(&writer, &reviewer), &mut ws, &CancelToken::default(), &|_| ());
            assert_eq!(out.is_ok(), allowed, "{session}: {out:?}");
        }
    }

    /// With no coding agent, an AI on an API key writes and reviews the docs: with tools that only
    /// read, its cost counted as billed, and nothing sent that could pass the project's limit.
    #[test]
    fn an_ai_on_a_key_studies_within_the_projects_limit() {
        let d = tempfile::tempdir().unwrap();
        let used = json!({"choices": [], "usage": {"prompt_tokens": 1000, "completion_tokens": 1000}});
        let reads = json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "build_file_read", "arguments": "{\"path\": \"capture/README.md\"}"}}]}, "finish_reason": "tool_calls"}]});
        let says = |text: &str| json!({"choices": [{"delta": {"content": text}, "finish_reason": "stop"}]});
        let docs = files(&[(".docs/architecture.md", PLANNED), (".docs/specs/cart.md", CART)]);
        let answers = [reads, says(&docs), says("BLOCKING: 0")].map(|a| (200, "text/event-stream", crate::tests::chat_sse(&[a, used.clone()])));
        let (url, seen) = crate::tests::mock(answers.to_vec());

        let hub = hub(d.path(), false);
        hub.keys.set("GPT", "sk-test").unwrap();
        let mut cfg = hub.config();
        cfg.prices
            .insert("m".into(), crate::config::Price { input_per_mtok: 1.0, output_per_mtok: 1.0, cache_read_per_mtok: None, cache_write_per_mtok: None });
        hub.engine.session().settings.ai = cfg.to_table().unwrap();
        let entry = crate::BackendEntry {
            config: crate::BackendConfig {
                name: "GPT".into(),
                kind: BackendKind::Openai,
                model: "m".into(),
                base_url: Some(url),
                ssh_host: None,
                enabled: true,
            },
            options: Default::default(),
        };
        let mut ws = Workspace::create(d.path(), "Tea", "A tea shop", TargetRef::Local { path: d.path().join("Tea Shop.exe") }).unwrap();
        ws.set_person(|m| m.build_budget_usd = Some(5.0)).unwrap();
        // What it was asked for is in the project while it goes on, and gone once it ends, well or not.
        let root = ws.root.clone();
        let asked = || Workspace::open(&root).unwrap().manifest.study;
        let go = |ws: &mut Workspace| {
            let plan = StudyPlan { notes: Some("Shorter".into()), ..plan(&entry, &entry) };
            let r = study(&hub, &plan, ws, &CancelToken::default(), &|_| assert_eq!(asked().unwrap().notes.as_deref(), Some("Shorter")));
            assert_eq!(asked(), None);
            r
        };
        let out = go(&mut ws).unwrap();
        assert_eq!(out.features.iter().map(|f| f.slug.as_str()).collect::<Vec<_>>(), ["cart"]);
        let billed = |ws: &Workspace| ProjectUsage::read(&ws.root).known().unwrap().api_billed_usd;
        let cost = billed(&ws);
        assert!(cost > 0.0 && out.cost_usd == Some(cost), "{cost} {out:?}");
        let sent = seen.lock().unwrap().iter().map(|s| s.body.to_string()).collect::<Vec<_>>();
        assert!(sent[0].contains("The pictures can't be opened here") && sent[0].contains("build_files_search"), "{}", sent[0]);
        assert!(!sent[0].contains("build_file_write") && !sent[0].contains("build_command_run"), "{}", sent[0]);
        assert!(sent[1].contains("Clean room"), "it read what was seen of the original: {}", sent[1]);

        ws.set_person(|m| m.build_budget_usd = Some(cost + 0.01)).unwrap();
        let stopped = go(&mut ws).unwrap_err();
        assert!(stopped.code == ErrorCode::OverLimit && stopped.message.starts_with("The AI stopped"), "{stopped:?}");
        assert_eq!((seen.lock().unwrap().len(), billed(&ws)), (3, cost), "nothing more was sent");
    }

    /// What each AI is told follows from what there is to go by, and from what it may open.
    #[test]
    fn the_task_fits_what_there_is_to_go_by() {
        let d = tempfile::tempdir().unwrap();
        let site = || TargetRef::Website { url: "https://tea.test".into() };
        let ws = |name: &str, request: &str, target| Workspace::create(d.path(), name, request, target).unwrap();
        let on = |ws: &Workspace, code: bool, opens: Opens<'_>, deep: bool| {
            let source = Source { ws, deep, code: code.then(|| "src/ has 3 file(s)".to_string()), language: Some("vi") };
            let way = Way { opens, tools: "Read", sees: true, research: deep };
            [source.to_write(way) + &source.architecture() + &source.material(way), source.to_review(way)]
        };
        let idea = ws("Idea", "A tea shop", TargetRef::None);
        let [write, review] = on(&idea, false, Opens::Anything, false);
        assert!(write.contains("the person wants made") && write.contains("A tea shop") && write.contains("There is no code yet"), "{write}");
        assert!(
            !write.contains("the original was")
                && !write.contains("capture/ or reference/")
                && review.contains("something the person asked for that no spec has")
        );

        let [write, review] = on(&idea, true, Opens::Anything, false);
        assert!(write.contains("already building") && write.contains("the files and lines it lives in") && write.contains("src/ has 3 file(s)"), "{write}");
        assert!(review.contains("isn't what the code does"));

        // Nothing typed: the request that stands in for it isn't passed off as the person's words.
        let copy = ws("Copy", "Recreate this website", site());
        std::fs::create_dir_all(copy.capture_dir()).unwrap();
        std::fs::write(copy.capture_dir().join("README.md"), "It has a green header.").unwrap();
        let [write, review] = on(&copy, false, Opens::Nothing, false);
        assert!(!write.contains("Recreate this website") && write.contains("(vi)") && write.contains("https://tea.test"), "{write}");
        assert!(write.contains("don't try to open or read any file") && write.contains("It has a green header."), "{write}");
        assert!(review.contains("a page, menu, pop-up, tab, screen, rule, server operation or stored thing that was seen and that no doc has"));
        assert!(!on(&copy, false, Opens::Project(&copy), false)[0].contains("It has a green header."), "it reads that itself");

        // The person's own project takes over what something else does, and keeps its own screens.
        let folder = d.path().join("mine");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("main.rs"), "fn main() {}\n").unwrap();
        let mut mine = Workspace::create_at(&folder, "Mine", "Tidy it", TargetRef::None, Some(product_craft_engine::workspace::ExistingFiles::Edit)).unwrap();
        mine.manifest.other_originals = vec![site()];
        mine.manifest.likeness = Some(Likeness::OwnArt);
        let [write, _] = on(&mine, true, Opens::Anything, false);
        assert!(write.contains("what stays this project's own") && !write.contains("behaviour and layout as the original"), "{write}");
        assert!(write.contains("https://tea.test") && write.contains("what it takes after was seen to do"), "{write}");
        let shot = "capture/others/1-tea-test/screenshot-1440.png";
        let spec = format!("{CART}\n\n## Reference images\n- {shot} (layout): the cart");
        product_craft_platform::write_atomic(&rel_path(&folder, ".docs/specs/cart.md"), spec.as_bytes()).unwrap();
        product_craft_platform::write_atomic(&rel_path(&folder, shot), b"png").unwrap();
        let broken = checked(&mine, &[PathBuf::from(".docs/specs/cart.md")], false);
        assert!(broken.len() == 1 && broken[0].contains("its own layout and look"), "{broken:?}");

        let app = d.path().join("Tea Shop");
        let deep = ws("Deep", "Like this", TargetRef::Local { path: app.clone() });
        let [write, _] = on(&deep, false, Opens::Anything, true);
        assert!(write.contains(&format!("you may read {} too", app.display())) && write.contains("Its code isn't ours to copy"), "{write}");
    }

    /// Cited by a path with spaces, or by its path in the original's folder, a file is found; what
    /// is inside an original is no source in Clean room. A page of the original no doc names is said.
    #[test]
    fn what_backs_a_claim_is_found_and_a_page_left_out_is_said() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("Program Files").join("Cave Game");
        std::fs::create_dir_all(game.join("Config")).unwrap();
        std::fs::write(game.join("Config/Player Speed.ini"), "walk=4\n").unwrap();
        let ws = Workspace::create(d.path(), "Caves", "Like this", TargetRef::Local { path: game.clone() }).unwrap();
        let (own, full) = ("Config/Player Speed.ini", game.join("Config").join("Player Speed.ini"));
        let spec = format!("{CART}\nWalks at 4 (`{own}:1`, `{}:1`), past the end `{own}:9`.", full.display());
        product_craft_platform::write_atomic(&rel_path(&ws.app_dir(), ".docs/specs/cart.md"), spec.as_bytes()).unwrap();
        let written = [PathBuf::from(".docs/specs/cart.md")];
        let deep = checked(&ws, &written, true);
        assert!(deep.len() == 1 && deep[0].contains("past its last line (1)"), "{deep:?}");
        assert_eq!(checked(&ws, &written, false).len(), 3);

        std::fs::create_dir_all(ws.capture_dir()).unwrap();
        let routes = json!([{"path": "/about", "slug": "about", "url": "u"}, {"path": "/tea/green", "slug": "tea-green", "url": "u"}]);
        std::fs::write(ws.capture_dir().join(kinds::website::ROUTES_FILE), routes.to_string()).unwrap();
        let overview = rel_path(&ws.app_dir(), ".docs/overview.md");
        std::fs::write(&overview, "Pages: /about-us, and capture/routes/tea-green/.").unwrap();
        let left = left_out(&ws);
        assert!(left.len() == 1 && left[0].contains("page /about "), "{left:?}");

        // So is what its server was seen to be asked; the study's own try of it too.
        std::fs::create_dir_all(ws.capture_dir().join("played")).unwrap();
        for (file, operations) in [("api.json", json!(["GET /api/cart", "POST /api/cart"])), ("played/api.json", json!(["GET /api/orders/{n}"]))] {
            std::fs::write(rel_path(&ws.capture_dir(), file), json!({"operations": operations}).to_string()).unwrap();
        }
        std::fs::write(&overview, "Pages: /about, /tea/green. Left out: GET /api/cart.").unwrap();
        let left = left_out(&ws);
        assert!(left.len() == 2 && left[0].contains("GET /api/orders/{n}") && left[1].contains("POST /api/cart"), "{left:?}");
        let source = Source { ws: &ws, deep: true, code: None, language: None };
        let given = source.material(Way { opens: Opens::Nothing, tools: "", sees: false, research: false });
        assert!(given.contains("capture/played/api.json") && given.contains("/api/orders/{n}"), "an AI that opens no file is given it: {given}");
    }

    /// The rest of a long answer is asked for by name, and an empty doc takes back the writer's own
    /// draft, never a spec it didn't write.
    #[test]
    fn a_writer_says_what_is_left_and_takes_back_only_its_own_draft() {
        assert_eq!(still_to_write("=== END\nLEFT: Cart; **Orders**.\n"), ["Cart", "Orders"]);
        assert!(still_to_write("LEFT: Cart\n=== END\n**LEFT: none**").is_empty() && still_to_write("Done.").is_empty());
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        features::add(&ws.app_dir(), "Mine", None).unwrap();
        let mut out = StudyOutcome::new(&ws, None);
        assert!(take_docs(&ws, &files(&[(".docs/specs/cart.md", CART), (".docs/specs/orders.md", ORDERS)]), &[], None, &mut out).unwrap());
        let answer = "=== FILE: .docs/specs/cart.md\n=== END\n=== FILE: .docs/specs/mine.md\n=== END\n=== FILE: .docs/overview.md\n# Shop\nLEFT: none";
        assert!(take_docs(&ws, answer, &[], None, &mut out).unwrap());
        assert_eq!(features::list(&ws.app_dir()).iter().map(|f| f.slug.clone()).collect::<Vec<_>>(), ["mine", "orders"]);
        assert_eq!(std::fs::read_to_string(rel_path(&ws.app_dir(), ".docs/overview.md")).unwrap(), "# Shop\n");
        // A case file goes with its spec: written with it, left alone when the person approved it.
        let cases = files(&[(".docs/specs/orders/cases.md", "1. It lists them.")]);
        assert!(!take_docs(&ws, &cases, &[".docs/specs/orders.md".into()], None, &mut out).unwrap());
        assert!(take_docs(&ws, &cases, &[], Some(".docs/specs/orders.md"), &mut out).unwrap());
        assert_eq!(std::fs::read_to_string(rel_path(&ws.app_dir(), ".docs/specs/orders/cases.md")).unwrap(), "1. It lists them.\n");
        assert!(take_docs(&ws, &files(&[(".docs/art/orders.md", "- a row icon")]), &[], Some(".docs/specs/orders.md"), &mut out).unwrap());
        assert!(!take_docs(&ws, &files(&[(".docs/art/cart.md", "- x")]), &[], Some(".docs/specs/orders.md"), &mut out).unwrap());
    }

    /// An approved architecture is left alone, and what it leaves out of the code is found by a
    /// program; a use against its lines may be the code's fault, so it's the reviewer's to judge.
    #[test]
    fn an_architecture_is_checked_and_an_approved_one_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        let app = ws.app_dir();
        let facts = |ws: &Workspace| Source { ws, deep: false, code: architecture::as_built(ws), language: None }.architecture();
        assert!(facts(&ws).contains("There is no code yet"));
        let write = |rel: &str, text: &str| product_craft_platform::write_atomic(&rel_path(&app, rel), text.as_bytes()).unwrap();
        write("src/ui/cart.ts", "import '../domain/sum';\n");
        write("src/domain/sum.ts", "import '../ui/cart';\n");
        write("src/data/api.ts", "export {};\n");
        write(architecture::FILE, "## Parts\n- src/ui/: screens. Uses: src/domain/\n- src/domain/: rules. Uses: nothing\n- src/x\n\n## Libraries\n- none\n");
        assert!(facts(&ws).contains("src/ui/ has 1 file(s)"));
        let (faults, against) = architecture_faults(&ws);
        assert!(faults.len() == 2 && faults.iter().any(|f| f.contains("src/x")) && faults.iter().any(|f| f.contains("src/data/api.ts")), "{faults:?}");
        assert!(against.len() == 1 && against[0].contains("src/domain/sum.ts:1"), "{against:?}");
        write(architecture::FILE, "## Parts\n- src/: all. Uses: nothing\n\n## Libraries\n- none\n");
        architecture::approve(&mut ws, None).unwrap();
        let entry = crate::BackendEntry {
            config: crate::BackendConfig {
                name: "Claude".into(),
                kind: BackendKind::AgentCli,
                model: "claude-code".into(),
                base_url: None,
                ssh_host: None,
                enabled: true,
            },
            options: Default::default(),
        };
        let mut plan = plan(&entry, &entry);
        assert_eq!(approved_docs(&ws, &plan), [architecture::FILE]);
        plan.architecture = true;
        assert!(approved_docs(&ws, &plan).is_empty(), "asked for by name, it is written again");
    }

    #[test]
    fn only_markdown_under_docs_is_taken_from_a_writers_answer() {
        let answer = "Here they are.\n=== FILE: .docs/overview.md\n# Tổng quan\nText\n=== END\n=== FILE: web/server/app.ts\nhack\n=== END\n=== FILE: .docs/../AGENTS.md\nx\n=== END\n=== FILE: .docs/reviews/round-1.md\nfake\n=== END\r\n=== FILE: `.docs/specs/chat.md`\r\n---\r\nfeature: Chat\r\n---\r\n=== END\n";
        let files = returned_files(answer);
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, [".docs/overview.md", ".docs/specs/chat.md"]);
        assert_eq!(files[0].1, "# Tổng quan\nText\n");
    }

    #[test]
    fn the_last_blocking_line_counts() {
        assert_eq!(blocking("## Blocking\n- BLOCKING: 9 is mentioned\n\nBLOCKING: 2\n"), Some(2));
        assert_eq!(blocking("**BLOCKING: 0**"), Some(0));
        assert_eq!(blocking("no count"), None);
        // An agent's remarks while it looks around aren't the review; one with no title is kept whole.
        let mut said = crate::rebuild::question::Said::default();
        let used = |name: &str| AgentEvent::ToolStarted { call_id: "1".into(), tool: name.into(), input: serde_json::Value::Null };
        for e in [AgentEvent::TextDelta { text: "Now the code.".into() }, used("Read"), AgentEvent::TextDelta { text: "# Review\n\n".into() }] {
            said.hear(&e);
        }
        said.hear(&AgentEvent::TextDelta { text: "Fine.\nBLOCKING: 0".into() });
        assert_eq!(from_its_title(&said.text), "# Review\n\nFine.\nBLOCKING: 0");
        assert_eq!(from_its_title("## Blocking\n- one"), "## Blocking\n- one");
    }

    #[test]
    fn the_map_names_the_parts_and_what_the_docs_hold() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("web")).unwrap();
        std::fs::write(d.path().join("web").join("package.json"), "{}").unwrap();
        features::add(d.path(), "Chat", None).unwrap();
        let map = project_map(d.path());
        assert!(map.contains("`web/`: Node.js") && map.contains(".docs/specs/chat.md") && map.contains("Chat (`chat`)"), "{map}");
    }
}
