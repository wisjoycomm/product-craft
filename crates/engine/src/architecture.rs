//! A project's architecture: `.docs/architecture.md` in the app's folder. The person approves it
//! before any feature is built, and every build is then held to it, whichever AI does the work.
//!
//! It is free text, with two lists a program can check the code against:
//!
//! ```text
//! ## Parts
//! - src/ui/: screens and components. Uses: src/domain/
//! - src/domain/: the rules, no reading or writing. Uses: nothing
//! - src/data/: calls the API and keeps data. Uses: src/domain/
//!
//! ## Libraries
//! - react: the interface
//! - @radix-ui/*: dialogs and menus
//! ```
//!
//! A part is a folder with everything below it (the most specific part counts) or one file; `./` is
//! the files directly in the app's folder. `Uses: everything` is for what ties the parts together,
//! such as a start file.
//!
//! What the person approved is kept in the project file ([`ArchitectureApproval`]) by the text's
//! digest, so a later change, whoever makes it, has to be approved again. A build that needs
//! something outside it writes what to add, and why, to `.docs/architecture-changes/<feature>.md` and
//! stops there. The person's answer goes into the architecture, or back to the build.

use crate::features::{self, Feature, FeatureStatus};
use crate::workspace::{ArchitectureApproval, OWN_NAMES, Workspace, inside, really_inside};
use product_craft_analysis::js_app::dir_of;
use product_craft_evidence::{ErrorCode, ToolError};
use product_craft_platform::write_atomic;
use schemars::JsonSchema;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

pub mod code;

/// Where the architecture is, under the app's folder.
pub const FILE: &str = ".docs/architecture.md";
/// Where builds ask for changes to it, one file per feature, under the app's folder.
pub const CHANGES_DIR: &str = ".docs/architecture-changes";
/// The approved text, kept in the project's inbox (which a build can't change), so what changed
/// since can be shown and the approved one put back.
const APPROVED_COPY: &str = "architecture-approved.md";
/// Most places the code may already depart from an architecture that is being approved. Past this
/// it describes another project.
const MAX_KNOWN: usize = 2_000;

/// Where a project's architecture stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArchitectureStatus {
    /// There is no `.docs/architecture.md` yet.
    #[default]
    Missing,
    /// It waits for the person's approval.
    NeedsApproval,
    /// The person approved it as it is now.
    Approved,
    /// It isn't the one the person approved: it changed afterwards, or is gone.
    Changed,
}

/// Which parts a part's code may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Uses {
    Everything,
    /// These parts; none means it uses no other part.
    Only(Vec<String>),
}

impl Uses {
    /// "src/domain/ and src/data/", "no other part".
    fn words(&self) -> String {
        match self {
            Uses::Everything => "everything".to_string(),
            Uses::Only(parts) => match parts.split_last() {
                None => "no other part".to_string(),
                Some((one, [])) => format!("only {one}"),
                Some((last, rest)) => format!("only {} and {last}", rest.join(", ")),
            },
        }
    }
}

/// A folder or file of the project, what it holds, and what it may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Part {
    /// From the app's folder with `/`; `./` is the files directly in it.
    pub path: String,
    pub what: String,
    pub uses: Uses,
}

impl Part {
    /// Its line, as the list has it.
    pub fn line(&self) -> String {
        let uses = match &self.uses {
            Uses::Everything => "everything".to_string(),
            Uses::Only(parts) if parts.is_empty() => "nothing".to_string(),
            Uses::Only(parts) => parts.join(", "),
        };
        format!("{}: {}. Uses: {uses}", self.path, self.what)
    }

    fn covers(&self, path: &str) -> bool {
        match plain(&self.path) {
            "." => !path.contains('/'),
            p => path == p || path.strip_prefix(p).is_some_and(|r| r.starts_with('/')),
        }
    }
}

/// A library the product may ship with, and what for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Library {
    /// The package's name; one ending in `*` is every package that starts so.
    pub name: String,
    pub what: String,
}

impl Library {
    /// Its line, as the list has it.
    pub fn line(&self) -> String {
        if self.what.is_empty() { self.name.clone() } else { format!("{}: {}", self.name, self.what) }
    }
}

/// The architecture's lists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct Architecture {
    pub parts: Vec<Part>,
    pub libraries: Vec<Library>,
    /// What can't be checked as it is written, in plain words. Nothing is approved while there is any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

impl Architecture {
    /// The part `path` belongs to: the most specific one that covers it.
    pub fn part_of(&self, path: &str) -> Option<&Part> {
        self.parts.iter().filter(|p| p.covers(path)).max_by_key(|p| plain(&p.path).len())
    }

    fn allows(&self, from: &Part, to: &Part) -> bool {
        from.path == to.path
            || match &from.uses {
                Uses::Everything => true,
                Uses::Only(parts) => parts.iter().any(|p| plain(p) == plain(&to.path)),
            }
    }

    fn lists(&self, library: &str) -> bool {
        // Python and Rust write one name with `-`, `_` or `.`.
        let same = |s: &str| s.to_lowercase().replace(['_', '.'], "-");
        let name = same(library);
        self.libraries.iter().any(|l| match l.name.strip_suffix('*') {
            Some(start) => name.starts_with(&same(start)),
            None => name == same(&l.name),
        })
    }
}

/// A part's path without a folder's last `/`, to compare with.
fn plain(path: &str) -> &str {
    path.trim_end_matches('/')
}

fn path_in(app: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(app.to_path_buf(), |p, part| p.join(part))
}

// ---------------------------------------------------------------------------------------------
// Reading the lists

/// One `- …` line of a section, with the lines it runs on to.
struct Item {
    lines: Range<usize>,
    text: String,
}

struct Section {
    items: Vec<Item>,
    /// Where another item goes.
    end: usize,
}

/// The section headed `name`, its items in order. Code blocks and the bullets below an item (which
/// say more about it) aren't items.
fn section(lines: &[&str], name: &str) -> Option<Section> {
    let mut found: Option<(usize, Section)> = None;
    let mut fenced = false;
    let mut indent = None;
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let level = line.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&level) && line.get(level..).is_some_and(|t| t.starts_with(' ')) {
            match &found {
                Some((own, _)) if level <= *own => break,
                Some(_) => {}
                None => {
                    let title = line.trim_matches('#').trim().trim_end_matches(':');
                    if title.eq_ignore_ascii_case(name) {
                        found = Some((level, Section { items: Vec::new(), end: i + 1 }));
                    }
                }
            }
            continue;
        }
        let Some((_, section)) = &mut found else { continue };
        let depth = raw.len() - raw.trim_start().len();
        let item = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        if let Some(text) = item.filter(|_| depth <= *indent.get_or_insert(depth)) {
            section.items.push(Item { lines: i..i + 1, text: text.trim().to_string() });
            section.end = i + 1;
        } else if let Some(last) = section.items.last_mut().filter(|l| !line.is_empty() && l.lines.end == i && depth > 0) {
            last.lines.end = i + 1;
            section.end = i + 1;
            if item.is_none() {
                last.text = format!("{} {line}", last.text);
            }
        }
    }
    found.map(|(_, s)| s)
}

/// The name an item starts with and what its `:` introduces.
fn named(item: &str) -> Option<(String, &str)> {
    let at = item.match_indices(':').map(|(i, _)| i).find(|i| item.get(i + 1..).is_some_and(|r| r.is_empty() || r.starts_with([' ', '*'])))?;
    let name = item.get(..at)?.trim();
    let name = name.strip_prefix("**").unwrap_or(name);
    let name = name.strip_suffix("**").unwrap_or(name).trim();
    let rest = item.get(at + 1..)?;
    (!name.is_empty()).then(|| (name.to_string(), rest.strip_prefix("**").unwrap_or(rest).trim()))
}

/// A path as the lists keep it: from the app's folder, `/` between names. `Err` says what is wrong with it.
fn clean_path(raw: &str) -> Result<String, String> {
    let quoted = raw.trim().starts_with('`');
    let path = raw.trim().trim_matches('`').trim().replace('\\', "/");
    let path = path.strip_suffix("**").or_else(|| path.strip_suffix('*')).unwrap_or(&path).to_string();
    if matches!(path.as_str(), "." | "./" | "/") {
        return Ok("./".to_string());
    }
    let path = path.strip_prefix("./").unwrap_or(&path);
    if path.is_empty() {
        Err("a line names no folder".to_string())
    } else if path.starts_with('/') || path.contains(':') || path.split('/').any(|p| p == "..") {
        Err(format!("`{path}` isn't a path from the app's folder"))
    } else if path.contains(['*', '?', ',']) {
        Err(format!("`{path}` is more than one path: give each folder a line of its own"))
    } else if !quoted && path.contains(char::is_whitespace) {
        Err(format!("`{path}` isn't a folder: write `- <folder>: <what it holds>. Uses: <parts>`, the folder in backticks if its name has a space"))
    } else {
        Ok(path.to_string())
    }
}

/// Words for "none" in a list.
fn nothing(word: &str) -> bool {
    matches!(word.trim().trim_end_matches('.').to_ascii_lowercase().as_str(), "nothing" | "none" | "-" | "no other part")
}

fn read_part(item: &str) -> Result<Part, String> {
    let Some((name, rest)) = named(item) else {
        return Err(format!("`{item}` isn't a part: write `- <folder>: <what it holds>. Uses: <parts>`"));
    };
    let path = clean_path(&name)?;
    let Some(at) = rest.to_ascii_lowercase().rfind("uses:") else {
        return Err(format!("{path} doesn't say what it may use: end its line with `Uses: ` and the parts, `nothing` or `everything`"));
    };
    let (what, uses) = (rest.get(..at).unwrap_or_default(), rest.get(at + "uses:".len()..).unwrap_or_default());
    let what = what.trim().trim_end_matches(['.', ',', ';', '(', '-', '—', '–']).trim().to_string();
    let list = uses.trim().trim_matches('*').trim().trim_end_matches(['.', ')']).replace(" and ", ", ");
    let names: Vec<&str> = list.split([',', ';']).map(|n| n.split('(').next().unwrap_or_default().trim()).filter(|n| !n.is_empty()).collect();
    let uses = match names.as_slice() {
        [] => return Err(format!("{path} doesn't say what it may use after `Uses:`")),
        [one] if nothing(one) => Uses::Only(Vec::new()),
        [one] if one.eq_ignore_ascii_case("everything") => Uses::Everything,
        many => Uses::Only(many.iter().map(|n| clean_path(n)).collect::<Result<_, _>>()?),
    };
    Ok(Part { path, what, uses })
}

/// The libraries one line names (`react, react-dom: the interface`).
fn read_library(item: &str) -> Result<Vec<Library>, String> {
    let (names, what) = named(item).unwrap_or_else(|| (item.to_string(), ""));
    let names: Vec<String> = names.split(',').map(|n| n.trim().trim_matches('`').trim().to_string()).filter(|n| !n.is_empty()).collect();
    if names.is_empty() || names.iter().any(|n| n.contains(char::is_whitespace)) {
        return Err(format!("`{item}` isn't a library: write `- <package name>: <what for>`"));
    }
    Ok(names.into_iter().map(|name| Library { name, what: what.to_string() }).collect())
}

/// Read the lists out of an architecture's text. What can't be read is in its `problems`.
pub fn parse(text: &str) -> Architecture {
    let lines: Vec<&str> = text.lines().collect();
    let mut a = Architecture::default();
    match section(&lines, "Parts") {
        Some(s) if !s.items.is_empty() => {
            for item in &s.items {
                match read_part(&item.text) {
                    Ok(p) if a.parts.iter().any(|o| plain(&o.path) == plain(&p.path)) => a.problems.push(format!("{} is there twice", p.path)),
                    Ok(p) => a.parts.push(p),
                    Err(e) => a.problems.push(e),
                }
            }
        }
        _ => a.problems.push("it lists no parts: under `## Parts`, one line per folder, as `- src/ui/: what it holds. Uses: src/domain/`".to_string()),
    }
    match section(&lines, "Libraries") {
        Some(s) => {
            for item in s.items.iter().filter(|i| !nothing(&i.text)) {
                match read_library(&item.text) {
                    Ok(l) => a.libraries.extend(l),
                    Err(e) => a.problems.push(e),
                }
            }
        }
        None => a.problems.push("it has no `## Libraries` list: one line per package the product ships with, or `- none`".to_string()),
    }
    for p in &a.parts {
        let Uses::Only(uses) = &p.uses else { continue };
        for u in uses.iter().filter(|u| !a.parts.iter().any(|o| plain(&o.path) == plain(u))) {
            a.problems.push(format!("{} uses {u}, which isn't one of the parts", p.path));
        }
    }
    a
}

// ---------------------------------------------------------------------------------------------
// The code, held against it

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DepartureKind {
    /// A source file in no part.
    NoPart,
    /// A library that isn't listed.
    Library,
    /// A part using one it may not.
    Uses,
}

/// Something the code does that the architecture doesn't allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Departure {
    pub kind: DepartureKind,
    /// The same from build to build, so one the person accepted is known again.
    pub key: String,
    /// In plain words, with the file and line.
    pub text: String,
}

/// How the code stands against an architecture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Held {
    /// What it doesn't allow and the person hasn't accepted.
    pub departures: Vec<Departure>,
    /// Those the code already had when the person approved it, still there.
    pub accepted: Vec<Departure>,
    /// Source files looked at.
    pub files: usize,
    /// Code whose uses no program read: "C# (14 files)".
    pub uses_not_read: Vec<String>,
    /// Manifests whose libraries no program read: "go.mod".
    pub libraries_not_read: Vec<String>,
}

impl Held {
    /// What a person or an AI has to look at instead, in plain words.
    pub fn not_read(&self) -> Vec<String> {
        let libraries = self.libraries_not_read.iter().map(|m| format!("the libraries in {m}"));
        self.uses_not_read.iter().cloned().chain(libraries).collect()
    }
}

fn departures(a: &Architecture, code: &code::Code) -> Vec<Departure> {
    let mut out = Vec::new();
    let mut homeless: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for f in code.files.iter().filter(|f| a.part_of(f).is_none()) {
        homeless.entry(dir_of(f)).or_default().push(f);
    }
    for (dir, files) in homeless {
        let mut no_part = |key: String, text: String| out.push(Departure { kind: DepartureKind::NoPart, key, text });
        match files.as_slice() {
            // The app's own folder isn't one place: each file in it answers for itself.
            files if dir.is_empty() => files.iter().for_each(|f| no_part(format!("{f} is in no part"), format!("{f} is in no part"))),
            [one] => no_part(format!("{dir}/ is in no part"), format!("{one} is in no part")),
            [first, rest @ ..] => no_part(format!("{dir}/ is in no part"), format!("{first} and {} more in {dir}/ are in no part", rest.len())),
            [] => {}
        }
    }
    // Once each, however many files do it.
    let mut seen = BTreeSet::new();
    for l in code.libraries.iter().filter(|l| !a.lists(&l.name)) {
        let key = format!("{} isn't listed", l.name);
        if seen.insert(key.clone()) {
            out.push(Departure { kind: DepartureKind::Library, key, text: format!("{} asks for {}, which isn't one of the libraries", l.manifest, l.name) });
        }
    }
    for u in &code.uses {
        let (Some(from), Some(to)) = (a.part_of(&u.from), a.part_of(&u.to)) else { continue };
        let key = format!("{} uses {}", u.from, to.path);
        if !a.allows(from, to) && seen.insert(key.clone()) {
            let text = format!("{}:{} uses {}, but {} may use {}", u.from, u.line, u.to, from.path, from.uses.words());
            out.push(Departure { kind: DepartureKind::Uses, key, text });
        }
    }
    out
}

/// The files of the project's own, from the app's folder: what a build may change, without `docs/`,
/// what a build makes again and what `.gitignore` names.
pub fn files(ws: &Workspace) -> Vec<String> {
    code::files(&ws.app_dir(), &|name| ours(ws, name))
}

/// An entry of the app's folder that is Product Craft's own record, when the two are one folder.
fn ours(ws: &Workspace, name: &str) -> bool {
    ws.manifest.app_in_root && OWN_NAMES.contains(&name)
}

fn hold(ws: &Workspace, a: &Architecture, known: &[String]) -> Held {
    let code = code::read(&ws.app_dir(), &|name| ours(ws, name));
    let (accepted, new) = departures(a, &code).into_iter().partition(|d| known.contains(&d.key));
    let mut uses_not_read = code.other_languages;
    if code.cut {
        uses_not_read.push(format!("the source files after the first {}", code.files.len()));
    }
    Held { departures: new, accepted, files: code.files.len(), uses_not_read, libraries_not_read: code.other_manifests }
}

/// How the code stands against the architecture the person approved; none when they approved none
/// or its text can't be found any more.
pub fn held(ws: &Workspace) -> Option<Held> {
    let approval = ws.manifest.architecture.as_ref()?;
    Some(hold(ws, &parse(&approved_text(ws)?), &approval.known))
}

// ---------------------------------------------------------------------------------------------
// Approving

/// Where the architecture is, in the app's folder.
pub fn path(app: &Path) -> PathBuf {
    path_in(app, FILE)
}

/// The architecture as it is now; none when there is none (or it's empty).
pub fn text(app: &Path) -> Option<String> {
    let bytes = std::fs::read(path_in(app, FILE)).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned()).filter(|t| !t.trim().is_empty())
}

/// What tells one text of the architecture from another. Line endings and spaces at the end of a
/// line don't count: an editor or git may change them on its own.
pub fn digest(text: &str) -> String {
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().map(str::trim_end).collect();
    hex::encode(Sha256::digest(lines.join("\n").trim_end().as_bytes()))
}

pub fn status(ws: &Workspace) -> ArchitectureStatus {
    match (text(&ws.app_dir()), &ws.manifest.architecture) {
        (Some(t), Some(a)) if digest(&t) == a.digest => ArchitectureStatus::Approved,
        (_, Some(_)) => ArchitectureStatus::Changed,
        (Some(_), None) => ArchitectureStatus::NeedsApproval,
        (None, None) => ArchitectureStatus::Missing,
    }
}

/// The text the person approved: the file while it's still that, else the copy kept of it.
pub fn approved_text(ws: &Workspace) -> Option<String> {
    let approval = ws.manifest.architecture.as_ref()?;
    let copy = || std::fs::read_to_string(ws.inbox_dir().join(APPROVED_COPY)).ok();
    text(&ws.app_dir()).filter(|t| digest(t) == approval.digest).or_else(|| copy().filter(|t| digest(t) == approval.digest))
}

/// `p` is the architecture the person approved: a build asks for a change to it, it doesn't make one.
pub fn is_approved_file(ws: &Workspace, p: &Path) -> bool {
    ws.manifest.architecture.is_some() && is_file(&path_in(&ws.app_dir(), FILE), p)
}

/// The feature whose approved spec `p` is. A build is tested against its cases, so it can't write them.
pub fn approved_spec(ws: &Workspace, p: &Path) -> Option<Feature> {
    if p.extension().is_none_or(|x| !x.eq_ignore_ascii_case("md")) {
        return None;
    }
    features::list(&ws.app_dir()).into_iter().find(|f| f.status.agreed() && (is_file(&f.path, p) || is_file(&f.path.with_extension(""), p)))
}

/// The agreed feature that is compared with the picture `p`, or with those in the folder `p` is in: a
/// build is held to them, so it can't write them.
pub fn compared_with(ws: &Workspace, p: &Path) -> Option<Feature> {
    let app = ws.app_dir();
    let shows = |i: &features::RefImage| is_file(&features::doc_path(&app, &i.path), p);
    features::list(&app).into_iter().find(|f| f.status.agreed() && f.images.iter().any(shows))
}

/// `p` names `file`, also through a link or in another case.
fn is_file(file: &Path, p: &Path) -> bool {
    inside(file, p) || really_inside(file, p)
}

/// How the architecture is written; every AI that writes one is told it.
pub const HOW_TO_WRITE: &str = ".docs/architecture.md says how the project is put together. The person approves it, and every AI that builds here then has to stay inside it. Write it so that someone who doesn't code understands why it is this way. A program holds the code to two lists in it, so write these two exactly like this, their headings in English:

## Parts
- src/ui/: screens and components. Uses: src/domain/
- src/domain/: the rules, no reading or writing. Uses: nothing
- src/main.ts: starts the app. Uses: everything

## Libraries
- react, react-dom: the interface

Parts has one line for each folder (or single file) that holds code: its path from the project folder, what it holds, and after `Uses:` the other parts its code may use, `nothing`, or `everything` for the one that ties the rest together. The most specific part counts, and `./` is the files directly in the project folder. Every code file has to be in a part, except tests and tools' own configuration. Libraries has every package the product ships with, by the name it's installed under, and what for (`- none` when there is none); what only builds or tests it isn't listed. Keep both lists as short as the product allows: few parts with one job each, and no library that a few lines of code would replace. Then, in free text: its data and which part owns it, how the parts talk to each other, the conventions (names, errors, tests), and under `## Decisions` each choice that was open, with its reason.";

/// Most folders [`as_built`] lists: a larger project is shown at the depth that has fewer.
const MAX_FOLDERS: usize = 80;

/// The code as it is now, folder by folder: how much each holds, what it uses and how often, and
/// the libraries it ships with. Whoever writes the architecture starts from it. `None` while there is no code.
pub fn as_built(ws: &Workspace) -> Option<String> {
    let code = code::read(&ws.app_dir(), &|name| ours(ws, name));
    if code.files.is_empty() {
        return None;
    }
    let folder = |path: &str, depth: usize| {
        let whole = if path.rsplit('/').next().is_some_and(|name| name.contains('.')) { dir_of(path) } else { path };
        whole.split('/').take(depth).collect::<Vec<_>>().join("/") + "/"
    };
    let few = |depth: &usize| code.files.iter().map(|f| folder(f, *depth)).collect::<BTreeSet<_>>().len() <= MAX_FOLDERS;
    let depth = (2..=8).rev().find(few).unwrap_or(1);
    let mut folders: BTreeMap<String, (usize, BTreeMap<String, usize>)> = BTreeMap::new();
    for f in &code.files {
        folders.entry(folder(f, depth)).or_default().0 += 1;
    }
    for u in &code.uses {
        let (from, to) = (folder(&u.from, depth), folder(&u.to, depth));
        if from != to {
            *folders.entry(from).or_default().1.entry(to).or_default() += 1;
        }
    }
    // The app's own folder, as the lists name it.
    let name = |f: &str| if f == "/" { "./".to_string() } else { f.to_string() };
    let mut out = String::from("The code as it is now, read by a program (tests left out; the number after a folder is how often it's used):\n");
    for (f, (files, uses)) in &folders {
        let uses: Vec<String> = uses.iter().map(|(to, n)| format!("{} ({n})", name(to))).collect();
        let uses = if uses.is_empty() { "no other folder".to_string() } else { uses.join(", ") };
        out.push_str(&format!("\n- {} has {files} file(s) and uses {uses}", name(f)));
    }
    let libraries: BTreeSet<&str> = code.libraries.iter().map(|l| l.name.as_str()).collect();
    if !libraries.is_empty() {
        out.push_str(&format!("\n\nIt ships with: {}.", libraries.into_iter().collect::<Vec<_>>().join(", ")));
    }
    let unread: Vec<String> = code.other_languages.into_iter().chain(code.other_manifests).collect();
    if !unread.is_empty() {
        out.push_str(&format!("\n\nNo program reads what these use, so look yourself: {}.", unread.join(", ")));
    }
    Some(out)
}

/// How a build asks for a change to an approved architecture; every builder is told it.
pub fn how_to_ask(feature: Option<&str>) -> String {
    format!(
        "When the work can't be done inside it, don't work around it and don't change {FILE}: write {CHANGES_DIR}/{}.md with a title (`# …`), why it's needed, and under `## Parts` and `## Libraries` only the lines to add or to replace, written as {FILE} writes them. Then leave the app working and inside the architecture as it is, and end your turn: the person answers, and the work goes on from there.",
        feature.unwrap_or("<feature>")
    )
}

fn no_architecture() -> ToolError {
    ToolError::new(ErrorCode::NotFound, format!("This project has no {FILE} yet."))
        .with_remediation("Have it written with project_study (architecture: true), or write it yourself.")
}

/// Refuse to build a feature before the person approved how the project is put together.
pub fn must_be_approved(ws: &Workspace) -> Result<(), ToolError> {
    let (why, next) = match status(ws) {
        ArchitectureStatus::Approved => return Ok(()),
        ArchitectureStatus::Missing => (
            "This project has no architecture yet, so each AI would decide it on its own.",
            "Have it written with project_study (architecture: true), then approve it.",
        ),
        ArchitectureStatus::NeedsApproval => (
            "The project's architecture waits for the person's approval.",
            "Read .docs/architecture.md (project_architecture_show), then approve it with project_architecture_approve. Only the person approves it.",
        ),
        ArchitectureStatus::Changed => (
            ".docs/architecture.md isn't the one the person approved.",
            "See what changed with project_architecture_show, then approve it again, or put the approved one back with project_architecture_restore.",
        ),
    };
    Err(ToolError::invalid(why).with_remediation(next))
}

/// Refuse to build anything in a project whose docs come first ([`Manifest::docs_first`]) before the
/// person approved one of its specs and how it's put together. Every run asks here as it starts.
///
/// [`Manifest::docs_first`]: crate::workspace::Manifest::docs_first
pub fn docs_come_first(ws: &Workspace) -> Result<(), ToolError> {
    if !ws.manifest.docs_first {
        return Ok(());
    }
    if !features::list(&ws.app_dir()).iter().any(|f| f.status.agreed()) {
        return Err(ToolError::invalid("This project's docs come first: nothing is built before one of its specs is approved.").with_remediation(
            "Study it (project_study), read its specs, then approve them (project_feature_approve, or project_features_approve_all). Only the person approves them.",
        ));
    }
    must_be_approved(ws)
}

/// Refuse to build `feature` before the person agreed to all it rests on: its spec, how the project
/// is put together, and a change to that it asked for. Every way to start a build asks here.
pub fn may_build(ws: &Workspace, feature: &Feature) -> Result<(), ToolError> {
    if !feature.status.agreed() {
        return Err(ToolError::invalid(format!("{}'s spec isn't approved yet.", feature.title))
            .with_remediation("Read it and approve it (project_feature_approve), or study it again."));
    }
    must_be_approved(ws)?;
    if waiting(&ws.app_dir()).iter().any(|p| p.feature == feature.slug) {
        return Err(ToolError::invalid(format!("{} waits for an answer: it needs a change to the architecture.", feature.title)).with_remediation(
            "Read what it asks for (project_architecture_show), then accept or refuse it with project_architecture_answer. Only the person answers.",
        ));
    }
    Ok(())
}

/// Bring the approved text along when a project is copied: the project file has only its digest.
pub(crate) fn copy_approved(from: &Workspace, to: &Workspace) -> Result<(), ToolError> {
    match approved_text(from) {
        Some(text) => write_atomic(&to.inbox_dir().join(APPROVED_COPY), text.as_bytes()),
        None => Ok(()),
    }
}

fn keep(ws: &mut Workspace, text: &str, known: Vec<String>) -> Result<(), ToolError> {
    let (_, date, _) = crate::journal::now_utc();
    // The copy first: it counts only while the project file has its digest.
    write_atomic(&ws.inbox_dir().join(APPROVED_COPY), text.as_bytes())?;
    ws.set_person(|m| m.architecture = Some(ArchitectureApproval { digest: digest(text), date, known }))
}

/// The person approves the architecture as it is now. `read` is the digest of the text they read
/// (from [`overview`]): one that changed since is refused, so nobody approves what they didn't see.
/// What the code already does outside it is accepted with it, and only what's new will stop a build.
pub fn approve(ws: &mut Workspace, read: Option<&str>) -> Result<(), ToolError> {
    let text = text(&ws.app_dir()).ok_or_else(no_architecture)?;
    if read.is_some_and(|d| d != digest(&text)) {
        return Err(ToolError::invalid(format!("{FILE} changed after you read it.")).with_remediation("Read it again, then approve it."));
    }
    let a = parse(&text);
    if !a.problems.is_empty() {
        return Err(ToolError::invalid(format!("{FILE} can't be checked as it's written: {}.", a.problems.join("; ")))
            .with_remediation("Have it put right with project_study (architecture: true), or edit those lines yourself."));
    }
    let found = hold(ws, &a, &[]).departures;
    if found.len() > MAX_KNOWN {
        return Err(ToolError::new(
            ErrorCode::OverLimit,
            format!("The code departs from {FILE} in {} places, so it doesn't describe this project.", found.len()),
        )
        .with_remediation("Have it written again from the code with project_study (architecture: true)."));
    }
    keep(ws, &text, found.into_iter().map(|d| d.key).collect())
}

/// Put the approved architecture back in place of a changed one.
pub fn restore(ws: &Workspace) -> Result<(), ToolError> {
    let text = approved_text(ws).ok_or_else(|| {
        ToolError::new(ErrorCode::NotFound, "No approved architecture is kept for this project.").with_remediation("Approve the one that is there instead.")
    })?;
    write_atomic(&path_in(&ws.app_dir(), FILE), text.as_bytes())
}

/// The lines `new` lost (`- `) and gained (`+ `) since `old`, in order.
fn changed_lines(old: &str, new: &str) -> Vec<String> {
    let lines = |t: &str| t.lines().map(|l| l.trim_end().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
    let (old, new) = (lines(old), lines(new));
    let gone = old.iter().filter(|l| !new.contains(l)).map(|l| format!("- {l}"));
    let added = new.iter().filter(|l| !old.contains(l)).map(|l| format!("+ {l}"));
    gone.chain(added).collect()
}

/// Where a project's architecture stands and what it says, without looking at the code.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct Standing {
    pub status: ArchitectureStatus,
    pub path: PathBuf,
    /// Names this text: pass it when approving, so a change made meanwhile isn't approved unseen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The day the person last approved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on: Option<String>,
    #[serde(flatten)]
    pub architecture: Architecture,
    /// Lines gone (`- `) and new (`+ `) since the person approved it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// Changes builds asked for.
    pub proposals: Vec<Proposal>,
}

/// Everything a person needs to decide on it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Overview {
    #[serde(flatten)]
    pub standing: Standing,
    /// What the code does that it doesn't allow. Approving it accepts these as they are.
    pub departures: Vec<Departure>,
    /// Those accepted when it was approved, still there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accepted: Vec<Departure>,
    /// What no program checks here ("C# (14 files)"): the review reads it instead.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_read: Vec<String>,
}

pub fn standing(ws: &Workspace) -> Standing {
    let app = ws.app_dir();
    let text = text(&app);
    let status = status(ws);
    let changed = match (status, approved_text(ws)) {
        (ArchitectureStatus::Changed, Some(old)) => changed_lines(&old, text.as_deref().unwrap_or_default()),
        _ => Vec::new(),
    };
    Standing {
        status,
        path: path(&app),
        digest: text.as_deref().map(digest),
        approved_on: ws.manifest.architecture.as_ref().map(|a| a.date.clone()),
        architecture: text.as_deref().map(parse).unwrap_or_default(),
        changed,
        proposals: proposals(&app),
    }
}

/// [`standing`] with the code held against it, which takes seconds in a large project.
pub fn overview(ws: &Workspace) -> Overview {
    let standing = standing(ws);
    let known = ws.manifest.architecture.as_ref().map_or(&[][..], |a| a.known.as_slice());
    let held = if standing.digest.is_some() { hold(ws, &standing.architecture, known) } else { Held::default() };
    Overview { not_read: held.not_read(), departures: held.departures, accepted: held.accepted, standing }
}

// ---------------------------------------------------------------------------------------------
// Changes builds ask for

/// A change to the architecture that a build asks for.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Proposal {
    /// The feature that needs it (its slug), or the file's name when it's for none.
    pub feature: String,
    pub title: String,
    /// Why, in the builder's words.
    pub why: String,
    /// Parts to add, or to put in place of the one with the same path.
    pub parts: Vec<Part>,
    pub libraries: Vec<Library>,
    /// What can't be read in it, in plain words: it can't be accepted while there is any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// Why the person said no; none while it waits for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    pub path: PathBuf,
    /// Its text, without the front matter.
    #[serde(skip)]
    pub body: String,
}

/// Every change asked for, by file name; the refused ones too ([`waiting`] leaves them out).
pub fn proposals(app: &Path) -> Vec<Proposal> {
    let Ok(entries) = std::fs::read_dir(path_in(app, CHANGES_DIR)) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md") && p.is_file()).collect();
    paths.sort();
    paths.into_iter().filter_map(read_proposal).collect()
}

/// The changes that wait for the person's answer.
pub fn waiting(app: &Path) -> Vec<Proposal> {
    proposals(app).into_iter().filter(|p| p.refused.is_none()).collect()
}

fn read_proposal(path: PathBuf) -> Option<Proposal> {
    let bytes = std::fs::read(&path).inspect_err(|e| log::warn!("{} skipped: {e}", path.display())).ok()?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let (mut feature, mut refused, mut body) = (None, None, text.as_str());
    if let Some((head, rest)) = text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n")) {
        for (key, value) in head.lines().filter_map(|l| l.split_once(':')) {
            let value = Some(value.trim().to_string()).filter(|v| !v.is_empty());
            match key.trim() {
                "feature" => feature = value,
                "refused" => refused = value,
                _ => {}
            }
        }
        body = rest;
    }
    let feature = feature.map(|f| features::slug(&f)).or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or_default();
    let lines: Vec<&str> = body.lines().collect();
    let title = lines.iter().find_map(|l| l.strip_prefix("# ")).map_or_else(|| feature.clone(), |t| t.trim().to_string());
    let list = |name: &str| ["Parts", "Libraries"].iter().any(|l| l.eq_ignore_ascii_case(name.trim_matches('#').trim().trim_end_matches(':')));
    let why: Vec<&str> = lines.iter().take_while(|l| !(l.starts_with('#') && list(l))).filter(|l| !l.starts_with('#')).map(|l| l.trim()).collect();
    let (mut parts, mut libraries, mut problems) = (Vec::new(), Vec::new(), Vec::new());
    for item in section(&lines, "Parts").map(|s| s.items).unwrap_or_default() {
        match read_part(&item.text) {
            Ok(p) => parts.push(p),
            Err(e) => problems.push(e),
        }
    }
    for item in section(&lines, "Libraries").map(|s| s.items).unwrap_or_default().iter().filter(|i| !nothing(&i.text)) {
        match read_library(&item.text) {
            Ok(l) => libraries.extend(l),
            Err(e) => problems.push(e),
        }
    }
    if parts.is_empty() && libraries.is_empty() && problems.is_empty() {
        problems.push("it names no part and no library to add: list them under `## Parts` and `## Libraries`".to_string());
    }
    let body = body.to_string();
    Some(Proposal { feature, title, why: why.join("\n").trim().to_string(), parts, libraries, problems, refused, body, path })
}

fn write_proposal(p: &Proposal, refused: Option<&str>) -> Result<(), ToolError> {
    let refused = refused.map(|r| format!("refused: {r}\n")).unwrap_or_default();
    write_atomic(&p.path, format!("---\nfeature: {}\n{refused}---\n{}", p.feature, p.body).as_bytes())
}

/// The changes that wait now and weren't there, word for word, in `before`.
pub fn asked_since(app: &Path, before: &[Proposal]) -> Vec<Proposal> {
    waiting(app).into_iter().filter(|p| !before.iter().any(|b| b.path == p.path && b.body == p.body && b.refused.is_none())).collect()
}

/// The feature being built stops here, until the person answers `asked`.
pub fn block(app: &Path, asked: &[Proposal]) -> Result<Vec<Feature>, ToolError> {
    let building: Vec<Feature> = features::list(app).into_iter().filter(|f| f.status == FeatureStatus::Building).collect();
    if let [only] = building.as_slice() {
        // Whatever the builder named its file, the answer goes to the feature that asked.
        for p in asked.iter().filter(|p| p.feature != only.slug) {
            write_proposal(&Proposal { feature: only.slug.clone(), ..p.clone() }, None)?;
        }
    }
    features::record_blocked(app, "it needs a change to the architecture")
}

/// The person's answer to a change.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Answered {
    pub proposal: Proposal,
    pub accepted: bool,
    /// Where the architecture stands now.
    pub status: ArchitectureStatus,
    /// The feature that waited for it, which can be built again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<Feature>,
}

/// `text` with the change's lines in its lists and the decision noted.
fn merged(text: &str, change: &str, decision: &str) -> String {
    let mut lines: Vec<String> = text.trim_end().lines().map(|l| l.trim_end().to_string()).collect();
    let change: Vec<&str> = change.lines().collect();
    for heading in ["Parts", "Libraries"] {
        for item in section(&change, heading).map(|s| s.items).unwrap_or_default().iter().filter(|i| !nothing(&i.text)) {
            put(&mut lines, heading, &item.text);
        }
    }
    put(&mut lines, "Decisions", decision);
    lines.join("\n") + "\n"
}

/// Put `item` under `heading`: in place of the line for the same thing, else as the last one.
fn put(lines: &mut Vec<String>, heading: &str, item: &str) {
    let line = format!("- {item}");
    let view: Vec<&str> = lines.iter().map(String::as_str).collect();
    let Some(s) = section(&view, heading) else {
        lines.extend([String::new(), format!("## {heading}"), line]);
        return;
    };
    let name = |t: &str| named(t).map(|(n, _)| clean_path(&n).map_or(n, |p| plain(&p).to_string()));
    let same = s.items.iter().find(|i| nothing(&i.text) || (heading != "Decisions" && name(&i.text).is_some() && name(&i.text) == name(item)));
    match same.map(|i| i.lines.clone()) {
        Some(range) => {
            lines.splice(range, [line]);
        }
        None => lines.insert(s.end, line),
    }
}

/// Answer a change a build asked for. Accepted, it goes into the architecture, which stays approved
/// if it was; refused, its file keeps the reason for the next build to read. The feature that
/// waited can be built again either way.
pub fn answer(ws: &mut Workspace, name: &str, accept: bool, reason: Option<&str>) -> Result<Answered, ToolError> {
    let app = ws.app_dir();
    let slug = features::slug(name);
    let all = proposals(&app);
    let asked = |p: &&Proposal| p.feature == name || p.feature == slug;
    let proposal = all.iter().filter(asked).find(|p| p.refused.is_none()).or_else(|| all.iter().find(asked)).cloned().ok_or_else(|| {
        ToolError::new(ErrorCode::NotFound, format!("No change to the architecture is asked for by {name:?}."))
            .with_remediation("project_architecture_show lists the ones that wait.")
    })?;
    let reason = reason.map(|r| r.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|r| !r.is_empty());
    if accept {
        accept_change(ws, &app, &proposal, reason.as_deref())?;
    } else {
        write_proposal(&proposal, Some(reason.as_deref().unwrap_or("no reason given")))?;
    }
    let feature = unblock(&app, &proposal.feature)?;
    Ok(Answered { proposal, accepted: accept, status: status(ws), feature })
}

fn accept_change(ws: &mut Workspace, app: &Path, p: &Proposal, reason: Option<&str>) -> Result<(), ToolError> {
    let unreadable = |problems: &[String]| {
        ToolError::invalid(format!("This change can't be put into {FILE} as it's written: {}.", problems.join("; ")))
            .with_remediation("Refuse it and say what to write instead, or edit it yourself.")
    };
    if !p.problems.is_empty() {
        return Err(unreadable(&p.problems));
    }
    let old = text(app).ok_or_else(no_architecture)?;
    let was_approved = status(ws) == ArchitectureStatus::Approved;
    let (_, date, _) = crate::journal::now_utc();
    let why = p.why.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = why.chars().take(300).collect();
    let mut decision = format!("{date}: {}, for {}. {short}{}", p.title.trim_end_matches('.'), p.feature, if short.len() < why.len() { "…" } else { "" });
    if let Some(r) = reason {
        decision = format!("{} Accepted: {r}", decision.trim_end());
    }
    let new = merged(&old, &p.body, decision.trim_end());
    let after = parse(&new);
    // Problems the text had before aren't this change's.
    let before = parse(&old).problems;
    let caused: Vec<String> = after.problems.into_iter().filter(|e| !before.contains(e)).collect();
    if !caused.is_empty() {
        return Err(unreadable(&caused));
    }
    write_atomic(&path_in(app, FILE), new.as_bytes())?;
    if was_approved {
        // What was accepted before stays so; the code of the build that asked isn't, unseen.
        let known = ws.manifest.architecture.as_ref().map(|a| a.known.clone()).unwrap_or_default();
        keep(ws, &new, known)?;
    }
    std::fs::remove_file(&p.path).map_err(|e| ToolError::io(p.path.display(), e))
}

/// Let the feature that waited go on, once nothing it asked for waits any more: next in line while
/// others are being built, else approved.
fn unblock(app: &Path, slug: &str) -> Result<Option<Feature>, ToolError> {
    let all = features::list(app);
    let Some(f) = all.iter().find(|f| f.slug == slug && f.status == FeatureStatus::Blocked) else { return Ok(None) };
    if waiting(app).iter().any(|p| p.feature == slug) {
        return Ok(None);
    }
    let in_line = all.iter().any(|f| matches!(f.status, FeatureStatus::Queued | FeatureStatus::Building));
    features::set_status(f, if in_line { FeatureStatus::Queued } else { FeatureStatus::Approved }, false).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::TargetRef;

    const TEXT: &str = "# How it's built\n\nIntro, with an example:\n\n```\n## Parts\n- not/this/: an example. Uses: nothing\n```\n\n## Parts\n- src/main.ts: starts the app. Uses: everything\n- **src/ui/**: screens and\n  components. Uses: `src/domain/`\n  - Cart.tsx: the cart\n- src/domain/: the rules. Uses: nothing\n- `src/data/`: calls the API. Uses: src/domain/\n\nMore words.\n\n## Libraries\n- react, react-dom: the interface\n- @radix-ui/*: dialogs\n";

    fn project() -> (tempfile::TempDir, Workspace) {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Shop", "a shop", TargetRef::None).unwrap();
        (d, ws)
    }

    fn write(ws: &Workspace, path: &str, text: &str) {
        write_atomic(&path_in(&ws.app_dir(), path), text.as_bytes()).unwrap();
    }

    fn texts(d: &[Departure]) -> Vec<&str> {
        d.iter().map(|d| d.text.as_str()).collect()
    }

    #[test]
    fn what_is_written_from_is_the_code_folder_by_folder() {
        let (_d, ws) = project();
        assert!(as_built(&ws).is_none(), "there's no code yet");
        write(&ws, "package.json", r#"{"name":"shop","dependencies":{"react":"19"}}"#);
        write(&ws, "main.ts", "import './src/ui/Cart';\n");
        for page in ["Cart", "List"] {
            write(&ws, &format!("src/ui/{page}.tsx"), "import React from 'react';\nimport { sum } from '../domain/sum';\n");
        }
        write(&ws, "src/domain/sum.ts", "export const sum = 1;\n");
        let told = as_built(&ws).unwrap();
        for line in [
            "- ./ has 1 file(s) and uses src/ui/ (1)",
            "- src/ui/ has 2 file(s) and uses src/domain/ (2)",
            "- src/domain/ has 1 file(s) and uses no other folder",
            "It ships with: react.",
        ] {
            assert!(told.contains(line), "{line} isn't in:\n{told}");
        }
        // A large project is told by its larger folders.
        for n in 0..120 {
            write(&ws, &format!("src/feature{}/page{n}/index.ts", n % 3), "export {};\n");
        }
        let told = as_built(&ws).unwrap();
        assert!(told.contains("- src/feature1/ has 40 file(s)") && told.lines().count() < MAX_FOLDERS, "{told}");
    }

    #[test]
    fn the_lists_are_read_and_the_most_specific_part_counts() {
        let a = parse(TEXT);
        assert_eq!(a.problems, Vec::<String>::new());
        let ui = a.part_of("src/ui/cart/Cart.tsx").unwrap();
        assert_eq!((ui.path.as_str(), ui.what.as_str(), &ui.uses), ("src/ui/", "screens and components", &Uses::Only(vec!["src/domain/".into()])));
        assert_eq!(a.part_of("src/main.ts").unwrap().uses, Uses::Everything);
        assert!(a.part_of("src/uikit/a.ts").is_none() && a.part_of("not/this/a.ts").is_none());
        assert!(a.lists("react-dom") && a.lists("@radix-ui/react-dialog") && !a.lists("lodash"));
        let nested = parse("## Parts\n- ./: start. Uses: src/, src/ui/\n- src/: all. Uses: nothing\n- src/ui/: screens. Uses: nothing\n## Libraries\n- none\n");
        assert_eq!(nested.problems, Vec::<String>::new());
        assert_eq!(["main.py", "src/a.py", "src/ui/b.py"].map(|f| nested.part_of(f).unwrap().path.as_str()), ["./", "src/", "src/ui/"]);
    }

    #[test]
    fn a_feature_is_built_only_when_all_it_rests_on_is_agreed() {
        let (_d, mut ws) = project();
        let app = ws.app_dir();
        let draft = features::add(&app, "Cart", None).unwrap();
        write(&ws, FILE, TEXT);
        approve(&mut ws, None).unwrap();
        assert!(may_build(&ws, &draft).is_err(), "its spec isn't approved");
        let cart = features::set_status(&draft, FeatureStatus::Approved, false).unwrap();
        may_build(&ws, &cart).unwrap();
        write(&ws, ".docs/architecture-changes/cart.md", "# Store\n\n## Libraries\n- zustand: state\n");
        assert!(may_build(&ws, &cart).is_err(), "it asked for a change nobody answered");
        std::fs::remove_file(path_in(&app, ".docs/architecture-changes/cart.md")).unwrap();
        write(&ws, FILE, &TEXT.replace("the rules", "some rules"));
        assert!(may_build(&ws, &cart).is_err(), "the architecture changed since");
        // A copy is held to the same text, also when the file in it isn't that text.
        let copy = Workspace::open(&ws.duplicate("Shop two").unwrap().root).unwrap();
        assert_eq!((status(&copy), approved_text(&copy)), (ArchitectureStatus::Changed, approved_text(&ws)));
        assert!(approved_text(&copy).is_some());
    }

    #[test]
    fn a_project_whose_docs_come_first_waits_for_a_spec_and_its_architecture() {
        let (_d, mut ws) = project();
        docs_come_first(&ws).unwrap();
        ws.set_person(|m| m.docs_first = true).unwrap();
        assert!(docs_come_first(&ws).is_err(), "nothing is written");
        write(&ws, FILE, TEXT);
        approve(&mut ws, None).unwrap();
        let cart = features::add(&ws.app_dir(), "Cart", None).unwrap();
        assert!(docs_come_first(&ws).is_err(), "no spec is approved");
        features::set_status(&cart, FeatureStatus::Approved, false).unwrap();
        docs_come_first(&ws).unwrap();
        write(&ws, FILE, &TEXT.replace("the rules", "some rules"));
        assert!(docs_come_first(&ws).is_err(), "the architecture changed since");
    }

    #[test]
    fn a_line_that_cannot_be_checked_is_said_so() {
        let wrong = |text: &str| parse(text).problems.join("; ");
        assert!(wrong("# Words only\n").contains("lists no parts"));
        assert!(wrong("## Parts\n- src/: all. Uses: nothing\n").contains("no `## Libraries`"));
        for (line, why) in [
            ("src/ui/: screens", "doesn't say what it may use"),
            ("The screens: in src/ui. Uses: nothing", "isn't a folder"),
            ("../other/: more. Uses: nothing", "isn't a path from the app's folder"),
            ("src/ui/: screens. Uses: src/domian/", "which isn't one of the parts"),
            ("src/ui/, src/kit/: screens. Uses: nothing", "more than one path"),
        ] {
            let found = wrong(&format!("## Parts\n- {line}\n## Libraries\n"));
            assert!(found.contains(why), "{line}: {found}");
        }
    }

    #[test]
    fn a_change_after_approval_needs_approving_again_and_can_be_put_back() {
        let (_d, mut ws) = project();
        assert_eq!(status(&ws), ArchitectureStatus::Missing);
        assert!(must_be_approved(&ws).is_err() && approve(&mut ws, None).is_err(), "nothing to approve");
        write(&ws, FILE, TEXT);
        assert_eq!(status(&ws), ArchitectureStatus::NeedsApproval);
        let seen = standing(&ws).digest.unwrap();
        write(&ws, FILE, &TEXT.replace("the rules", "the shop's rules"));
        assert!(approve(&mut ws, Some(&seen)).is_err(), "not the text that was read");
        approve(&mut ws, None).unwrap();
        // A line ending isn't a change.
        write(&ws, FILE, &text(&ws.app_dir()).unwrap().replace('\n', "\r\n"));
        assert!(must_be_approved(&Workspace::open(&ws.root).unwrap()).is_ok());
        write(&ws, FILE, &text(&ws.app_dir()).unwrap().replace("- @radix-ui/*: dialogs", "- lodash: helpers"));
        let ws = Workspace::open(&ws.root).unwrap();
        assert_eq!((status(&ws), standing(&ws).changed), (ArchitectureStatus::Changed, vec!["- - @radix-ui/*: dialogs".into(), "+ - lodash: helpers".into()]));
        assert!(must_be_approved(&ws).is_err());
        restore(&ws).unwrap();
        assert_eq!(status(&ws), ArchitectureStatus::Approved);
    }

    #[test]
    fn what_the_code_did_before_is_accepted_and_what_is_new_is_not() {
        let (_d, mut ws) = project();
        write(&ws, FILE, TEXT);
        write(&ws, "src/data/api.ts", "export const load = 1;");
        write(&ws, "src/ui/Old.tsx", "import '../data/api';");
        approve(&mut ws, None).unwrap();
        assert_eq!(texts(&held(&ws).unwrap().accepted), ["src/ui/Old.tsx:1 uses src/data/api.ts, but src/ui/ may use only src/domain/"]);
        write(&ws, "src/ui/Old.tsx", "\n\nimport '../data/api';");
        assert!(held(&ws).unwrap().departures.is_empty(), "the same one, further down");
        write(&ws, "src/main.ts", "import './ui/New'; import './data/api';");
        write(&ws, "src/ui/New.tsx", "import '../data/api';\nimport '../domain/price';");
        write(&ws, "src/domain/price.ts", "import '../data/api';");
        write(&ws, "src/hooks/a.ts", "");
        write(&ws, "src/hooks/b.ts", "");
        write(&ws, "tool.ts", "");
        write(&ws, "package.json", r#"{"dependencies":{"react":"19","moment":"2"}}"#);
        let found = held(&ws).unwrap();
        assert_eq!(
            texts(&found.departures),
            [
                "tool.ts is in no part",
                "src/hooks/a.ts and 1 more in src/hooks/ are in no part",
                "package.json asks for moment, which isn't one of the libraries",
                "src/domain/price.ts:1 uses src/data/api.ts, but src/domain/ may use no other part",
                "src/ui/New.tsx:1 uses src/data/api.ts, but src/ui/ may use only src/domain/",
            ]
        );
    }

    #[test]
    fn an_accepted_change_goes_into_the_lists_and_the_feature_goes_on() {
        let (_d, mut ws) = project();
        let app = ws.app_dir();
        write(&ws, FILE, TEXT);
        approve(&mut ws, None).unwrap();
        for title in ["Cart", "Search"] {
            features::set_status(&features::add(&app, title, None).unwrap(), FeatureStatus::Approved, false).unwrap();
        }
        features::set_status(&features::find(&app, "cart").unwrap(), FeatureStatus::Building, false).unwrap();
        let before = waiting(&app);
        write(
            &ws,
            ".docs/architecture-changes/offline.md",
            "# Keep the cart offline\n\nThe cart must survive a restart\nwithout a network.\n\n## Parts\n- src/cache/: keeps answers. Uses: nothing\n- src/data/: calls the API. Uses: src/domain/, src/cache/\n\n## Libraries\n- idb-keyval: a store in the browser\n",
        );
        let asked = asked_since(&app, &before);
        assert_eq!(block(&app, &asked).unwrap()[0].status, FeatureStatus::Blocked);
        assert_eq!(waiting(&app)[0].feature, "cart", "it's the cart's, whatever the file is called");
        let done = answer(&mut ws, "Cart", true, None).unwrap();
        assert_eq!((done.status, done.feature.unwrap().status), (ArchitectureStatus::Approved, FeatureStatus::Approved));
        let now = text(&app).unwrap();
        assert!(now.contains("- src/data/: calls the API. Uses: src/domain/, src/cache/\n- src/cache/: keeps answers. Uses: nothing\n\nMore words."), "{now}");
        assert!(
            now.contains("- idb-keyval: a store in the browser\n")
                && now.contains("Keep the cart offline, for cart. The cart must survive a restart without a network.")
        );
        assert_eq!((now.matches("src/data/").count(), parse(&now).problems), (1, Vec::new()));
        assert!(proposals(&app).is_empty());
    }

    #[test]
    fn a_refused_change_keeps_the_reason_and_asking_again_waits_again() {
        let (_d, mut ws) = project();
        let app = ws.app_dir();
        write(&ws, FILE, TEXT);
        approve(&mut ws, None).unwrap();
        for title in ["Cart", "Search"] {
            features::set_status(&features::add(&app, title, None).unwrap(), FeatureStatus::Queued, false).unwrap();
        }
        features::set_status(&features::find(&app, "cart").unwrap(), FeatureStatus::Building, false).unwrap();
        let change = "## Libraries\n- moment: dates\n";
        write(&ws, ".docs/architecture-changes/cart.md", change);
        let asked = waiting(&app);
        block(&app, &asked).unwrap();
        assert!(answer(&mut ws, "search", false, None).is_err(), "that one asked for nothing");
        let done = answer(&mut ws, "cart", false, Some("Use Intl,\nno library")).unwrap();
        assert_eq!(done.feature.unwrap().status, FeatureStatus::Queued, "next in line, as Search waits for its turn");
        assert_eq!(proposals(&app)[0].refused.as_deref(), Some("Use Intl, no library"));
        assert!(waiting(&app).is_empty() && status(&ws) == ArchitectureStatus::Approved);
        let before = waiting(&app);
        write(&ws, ".docs/architecture-changes/cart.md", change);
        assert_eq!(asked_since(&app, &before).len(), 1, "the same words asked again still ask");
    }

    #[test]
    fn a_change_that_breaks_the_lists_is_not_merged() {
        let (_d, mut ws) = project();
        write(&ws, FILE, TEXT);
        approve(&mut ws, None).unwrap();
        for change in ["# Only words\n\nPlease.\n", "## Parts\n- src/cache/: keeps answers. Uses: src/gone/\n", "## Parts\n- src/cache/: keeps answers\n"] {
            write(&ws, ".docs/architecture-changes/cart.md", change);
            assert!(answer(&mut ws, "cart", true, None).is_err(), "{change}");
        }
        assert_eq!((status(&ws), text(&ws.app_dir()).unwrap().as_str()), (ArchitectureStatus::Approved, TEXT));
    }
}
