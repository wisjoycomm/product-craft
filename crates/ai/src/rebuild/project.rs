//! Starting a project: what it takes after and how near to it, the request, the folder, the stack
//! the person asked for, the asset budget from settings and whether assets may be generated. Shared
//! by the app, the CLI's `rebuild` and the `project_create` and `rebuild_start` tools.

use super::*;
use product_craft_engine::Settings;
use product_craft_engine::workspace::{ExistingFiles, Likeness, Manifest, suggest_name};

/// Where a new project goes.
#[derive(Debug, Clone, Copy, Default)]
pub enum Place<'a> {
    /// A new folder in the projects folder from settings.
    #[default]
    Projects,
    /// A new folder inside this one.
    In(&'a Path),
    /// This folder itself ([`Workspace::create_at`]), with what its files are if it has any.
    At(&'a Path, Option<ExistingFiles>),
}

/// A stack picked by name for `--build-with` / `build_with` (an engine id or a stack's full name).
/// An engine id is its game default, except that a request about `target` asking for a console
/// program or an app gets that stack of the same toolchain: `rust` makes them "Rust (console)" and
/// "Rust + egui (eframe)" (#2920). A request that names no kind keeps the game default.
pub fn build_with(name: &str, request: &str, target: &TargetRef) -> Result<&'static stacks::Stack, ToolError> {
    let stack = stacks::resolve(name).ok_or_else(|| {
        let known = stacks::catalogue().iter().map(|s| s.engine.clone().unwrap_or_else(|| s.name.clone())).collect::<Vec<_>>().join(", ");
        ToolError::invalid(format!("Unknown build-with {name:?}.")).with_remediation(format!("Use one of: {known}."))
    })?;
    if stack.name.eq_ignore_ascii_case(name.trim()) {
        return Ok(stack);
    }
    let Some((kind, chosen)) = KindRegistry::built_in().choose(request, target, false) else { return Ok(stack) };
    // The app kind is also the fallback for a request that names no kind, so it needs the word.
    let says_app = kind.id() == "app" && [" app ", " apps ", " application ", " desktop "].iter().any(|w| stacks::words(request).contains(w));
    let asked = stacks::get(chosen).filter(|s| stacks::is_console(&s.name) || says_app);
    // Unity, Unreal and Godot list no toolchain, so an empty list never matches.
    Ok(asked.filter(|s| !stack.toolchains.is_empty() && s.toolchains == stack.toolchains).unwrap_or(stack))
}

/// The stack a project starts with. One edited in place keeps what its files are built with,
/// unless its request names another; any other goes by its request and target.
pub(super) fn first_stack(kinds: &KindRegistry, ws: &Workspace, deep: bool) -> Option<&'static str> {
    let m = &ws.manifest;
    let own = m.app_in_root && kinds.named(&m.request, &m.target).is_none();
    let found = own.then(|| stack_of(&ws.app_dir())).flatten();
    found.or_else(|| kinds.choose(&m.request, &m.target, deep).map(|(_, stack)| stack))
}

/// What the person's own files in `dir` are built with; none when nothing there says. A repository
/// whose projects sit in folders below its root keeps to what's there, rather than taking a
/// request's default stack (which once added a Rust app beside a web one).
pub fn stack_of(dir: &Path) -> Option<&'static str> {
    let parts = || (!stacks::parts_in(dir).is_empty()).then_some(stacks::BUILDERS_CHOICE);
    stacks::found_in(dir).map(|s| s.name.as_str()).or_else(parts)
}

/// Whether `folder` already holds a project (its `craft.json` is there).
pub fn has_project(folder: &Path) -> bool {
    folder.join(product_craft_engine::workspace::MANIFEST).is_file()
}

/// What a run says after opening a folder: a request typed for one that already held a project
/// is a follow-up, not a new project's request.
pub fn attached_request(attached: bool, request: &str) -> Option<String> {
    attached.then(|| request.to_string())
}

/// What a created project starts with: its stack, the asset budget and build spending limit from
/// settings, whether its pictures and models may be generated, and its builder. They go into the
/// project's first save ([`Workspace::create_with`]), so a project on disk never lacks them. A
/// folder that already held a project is opened instead and keeps what the person set there.
pub struct NewProjectFields<'a> {
    /// What else it takes after ([`split_originals`]), and how near to all of it it is to be.
    pub other_originals: Vec<TargetRef>,
    pub likeness: Option<Likeness>,
    pub stack: Option<&'a str>,
    pub budget: f64,
    pub build_budget: Option<f64>,
    pub generate_assets: bool,
    pub builder: Option<&'a str>,
    /// Its docs come before anything is built ([`Manifest::docs_first`]).
    pub docs_first: bool,
}

impl NewProjectFields<'_> {
    pub fn fill(&self, m: &mut Manifest) {
        if let Some(name) = self.stack {
            m.stack = name.to_string();
        }
        m.asset_budget_usd = self.budget;
        m.build_budget_usd = self.build_budget;
        m.generate_assets = self.generate_assets;
        m.builder = self.builder.map(str::to_string);
        m.other_originals.clone_from(&self.other_originals);
        // Only what takes after something can be near to it.
        m.likeness = self.likeness.filter(|_| m.originals().next().is_some());
        m.docs_first = self.docs_first;
        // Its first build names the limits it will use first (R5.3).
        m.limits_to_tell = Some(product_craft_engine::workspace::LimitsToTell::New);
    }
}

/// What a new project is made from.
#[derive(Debug, Clone, Default)]
pub struct NewProject<'a> {
    /// What it takes after, the main one first ([`typed_originals`]).
    pub originals: Vec<TargetRef>,
    /// How near to those it is to be.
    pub likeness: Option<Likeness>,
    /// What to make, in the person's words. It may be left out when there's something to go on:
    /// an original, or files of theirs.
    pub request: &'a str,
    pub place: Place<'a>,
    /// The stack the person picked ([`build_with`]).
    pub build_with: Option<&'a str>,
    /// The person lets the builder generate pictures and 3D models.
    pub generate_assets: bool,
    pub builder: Option<&'a str>,
    /// Its docs are written and approved before anything is built.
    pub docs_first: bool,
}

/// What a project takes after, as typed: web addresses and absolute paths (`-`: nothing).
pub fn typed_originals<'a>(typed: impl IntoIterator<Item = &'a str>) -> Result<Vec<TargetRef>, ToolError> {
    let read = |typed: &str| match TargetRef::parse(typed) {
        TargetRef::None => Err(ToolError::invalid(format!("{typed:?} is neither a web address nor an existing absolute path"))
            .with_remediation("Pass https://… for a website, a full path for a program, or - for none.")),
        original => Ok(original),
    };
    typed.into_iter().map(str::trim).filter(|o| *o != "-").map(read).collect()
}

/// The original a project recreates, and what else it takes after. The person's own project,
/// edited in place, recreates nothing: it is checked as what it is, whatever it takes after.
pub fn split_originals(mut all: Vec<TargetRef>, existing: Option<ExistingFiles>) -> (TargetRef, Vec<TargetRef>) {
    all.retain(|t| *t != TargetRef::None);
    if existing == Some(ExistingFiles::Edit) || all.is_empty() {
        return (TargetRef::None, all);
    }
    (all.remove(0), all)
}

/// A change of what a project takes after, once it's made ([`change_originals`]).
#[derive(Debug, Clone, Default)]
pub struct OriginalsChange {
    pub add: Vec<TargetRef>,
    pub leave_out: Vec<TargetRef>,
    /// How near to all of them it is to be; none: as it was. The person's own project has a look
    /// already, and keeps it unless they say otherwise.
    pub likeness: Option<Likeness>,
}

/// Change what `ws` takes after besides what it recreates. That one stays: what was built is
/// compared with it, and a project that recreates nothing goes on being checked by its own build
/// and tests. The next study, or build, looks at what was added.
pub fn change_originals(ws: &mut Workspace, change: &OriginalsChange) -> Result<(), ToolError> {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let own = [real(&ws.root), real(&ws.app_dir())];
    for path in change.add.iter().filter_map(TargetRef::local) {
        if !path.exists() {
            return Err(gone(path));
        }
        if own.contains(&real(path)) {
            return Err(ToolError::invalid(format!("{} is this project itself.", path.display())).with_remediation("Pick something else for it to take after."));
        }
    }
    let before = study::others_in(ws);
    ws.try_set_person(|m| {
        if let Some(main) = change.leave_out.iter().find(|o| o.same_as(&m.target)) {
            return Err(ToolError::invalid(format!(
                "This project recreates {}, and its versions are compared with it, so that can't be left out.",
                main.full_name()
            ))
            .with_remediation("Make a new project for something else."));
        }
        m.other_originals.retain(|o| !change.leave_out.iter().any(|out| out.same_as(o)));
        for original in change.add.iter().filter(|o| **o != TargetRef::None) {
            if !m.originals().any(|known| known.same_as(original)) {
                m.other_originals.push(original.clone());
            }
        }
        if change.likeness.is_some() && !m.has_originals() {
            return Err(ToolError::invalid("This project takes after nothing, so there is nothing for it to be near to.")
                .with_remediation("Add what it should be like too."));
        }
        let usual = m.own_project().then_some(Likeness::OwnArt);
        m.likeness = change.likeness.or(m.likeness).or(usual).filter(|_| m.has_originals());
        Ok(())
    })?;
    study::keep_what_was_seen(ws, &before)
}

fn gone(path: &Path) -> ToolError {
    ToolError::invalid(format!("{} isn't there any more.", path.display())).with_remediation("Pick it again where it is now.")
}

/// What a project is asked for when the person typed nothing: what they picked says it. None when
/// that says nothing either.
pub fn unspoken_request(target: &TargetRef, others: &[TargetRef], files: bool) -> Option<&'static str> {
    match target {
        TargetRef::Website { .. } => Some("Recreate this website"),
        TargetRef::Local { .. } => Some("Make my own version of this app"),
        TargetRef::None if files || !others.is_empty() => Some("Write this project's docs and plan its features"),
        TargetRef::None => None,
    }
}

/// Make the project `new` describes, with the asset budget and spending limit from settings.
pub fn new_project(settings: &Settings, new: &NewProject<'_>) -> Result<Workspace, ToolError> {
    if let Some(path) = new.originals.iter().filter_map(TargetRef::local).find(|p| !p.exists()) {
        return Err(gone(path));
    }
    let existing = if let Place::At(_, existing) = &new.place { *existing } else { None };
    let (target, others) = split_originals(new.originals.clone(), existing);
    let request = match new.request.trim() {
        "" => unspoken_request(&target, &others, existing.is_some()).ok_or_else(|| ToolError::invalid("Say what to make, or what it takes after."))?,
        said => said,
    };
    let stack = new.build_with.map(|name| self::build_with(name, request, &target)).transpose()?;
    // The person's own project keeps its folder's name, and so does one in a folder they picked
    // when nothing else says what it is; anything else is named for what's made.
    let folder = if let Place::At(folder, _) = &new.place { folder.file_name() } else { None };
    let unnamed = existing == Some(ExistingFiles::Edit) || (target == TargetRef::None && new.request.trim().is_empty());
    let name = folder.filter(|_| unnamed).map_or_else(|| suggest_name(request, &target), |n| n.to_string_lossy().into_owned());
    // A folder that already holds a project is attached, not recreated: its saved stack and the
    // fields the person owns stay as they are.
    let attached = matches!(&new.place, Place::At(folder, _) if has_project(folder));
    let fields = NewProjectFields {
        other_originals: others,
        likeness: new.likeness,
        stack: stack.map(|s| s.name.as_str()),
        budget: settings.assets.budget(),
        build_budget: settings.build.spending_limit(),
        generate_assets: new.generate_assets,
        builder: new.builder,
        docs_first: new.docs_first,
    };
    let fill = |m: &mut Manifest| fields.fill(m);
    Ok(match new.place {
        Place::Projects => Workspace::create_with(&settings.projects_dir(), &name, request, target, fill)?,
        Place::In(dir) => Workspace::create_with(dir, &name, request, target, fill)?,
        Place::At(folder, _) if attached => Workspace::open(folder)?,
        Place::At(folder, existing) => Workspace::create_at_with(folder, &name, request, target, existing, fill)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first thing it takes after is what it recreates, the rest go with it, and with nothing
    /// typed what was picked says what is asked for. The person's own files, edited in place,
    /// recreate nothing, whatever they take after.
    #[test]
    fn a_project_takes_after_all_that_was_picked() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("Cave Game");
        std::fs::create_dir_all(&game).unwrap();
        let path = game.display().to_string();
        let settings = product_craft_engine::testing::session().settings;
        let originals = typed_originals(["https://tea.test", "-", path.as_str()]).unwrap();
        let site = TargetRef::parse("https://tea.test");
        let new = NewProject { originals: originals.clone(), likeness: Some(Likeness::OwnArt), place: Place::In(d.path()), ..Default::default() };
        let m = new_project(&settings, &new).unwrap().manifest;
        assert_eq!((&m.target, m.other_originals.as_slice()), (&site, &[TargetRef::Local { path: game }][..]));
        assert!(m.own_art() && m.request.contains("website"), "{}", m.request);

        let mine = d.path().join("mine");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("index.html"), "<p>Mine</p>").unwrap();
        let place = Place::At(&mine, Some(ExistingFiles::Edit));
        let m = new_project(&settings, &NewProject { originals, place, ..Default::default() }).unwrap().manifest;
        assert_eq!((&m.target, m.originals().count(), m.name.as_str()), (&TargetRef::None, 2, "mine"));
        assert!(m.request.contains("docs"), "{}", m.request);
    }

    /// A project made earlier takes after more, or less, without becoming another kind of project:
    /// what was seen of the others is kept under their new places, and only that.
    #[test]
    fn what_a_project_takes_after_can_change() {
        let d = tempfile::tempdir().unwrap();
        let mine = d.path().join("mine");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("index.html"), "<p>Mine</p>").unwrap();
        let mut ws = Workspace::create_at(&mine, "Mine", "Tidy it", TargetRef::None, Some(ExistingFiles::Edit)).unwrap();
        let site = |name: &str| TargetRef::Website { url: format!("https://{name}.test") };
        let change = |add: &[TargetRef], leave_out: &[TargetRef], likeness| OriginalsChange { add: add.to_vec(), leave_out: leave_out.to_vec(), likeness };
        assert!(change_originals(&mut ws, &change(&[], &[], Some(Likeness::Same))).is_err(), "there's nothing for it to be near to");

        change_originals(&mut ws, &change(&[site("tea"), site("cake")], &[], None)).unwrap();
        let again = TargetRef::Website { url: "https://tea.test/".into() };
        change_originals(&mut ws, &change(&[again, site("jam")], &[], None)).unwrap();
        let m = Workspace::open(&mine).unwrap().manifest;
        assert_eq!(m.other_originals, [site("tea"), site("cake"), site("jam")]);
        assert!(m.own_project() && m.own_art() && m.request == "Tidy it", "{m:?}");
        for not in [mine.clone(), d.path().join("gone.exe")] {
            assert!(change_originals(&mut ws, &change(&[TargetRef::Local { path: not }], &[], None)).is_err());
        }

        // Two of them were looked at; Ghidra's part was added to the notes later.
        let seen = |ws: &Workspace| {
            study::others_in(ws).into_iter().map(|(o, dir)| (o.label(), std::fs::read_to_string(dir.join("README.md")).ok())).collect::<Vec<_>>()
        };
        for (original, dir) in study::others_in(&ws).iter().take(2) {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("README.md"), original.label()).unwrap();
        }
        let readme = ws.capture_dir().join("README.md");
        std::fs::write(&readme, format!("# No target\n{}\n## Ghidra\n\nDone.\n", study::others_section(&ws))).unwrap();
        change_originals(&mut ws, &change(&[], &[site("tea")], None)).unwrap();
        assert_eq!(seen(&ws), [("https://cake.test".to_string(), Some("https://cake.test".to_string())), ("https://jam.test".to_string(), None)]);
        assert_eq!(std::fs::read_dir(ws.capture_dir().join("others")).unwrap().count(), 1, "nothing is left of the one left out");
        let notes = std::fs::read_to_string(&readme).unwrap();
        assert!(notes.contains("Done.") && notes.contains("cake") && !notes.contains("tea") && !notes.contains("jam"), "{notes}");

        // With nothing left it is near to nothing, and what a project recreates always stays.
        change_originals(&mut ws, &change(&[], &[site("cake"), site("jam")], None)).unwrap();
        assert!(!ws.manifest.has_originals() && ws.manifest.likeness.is_none());
        let mut copy = Workspace::create(d.path(), "Shop", "Like this one", site("tea")).unwrap();
        assert!(change_originals(&mut copy, &change(&[site("jam")], &[site("tea")], None)).is_err());
        assert_eq!(Workspace::open(&copy.root).unwrap().manifest.originals().count(), 1);
    }

    /// Nothing to go on, or something that can't be found, makes no project.
    #[test]
    fn a_project_needs_something_to_go_on() {
        let d = tempfile::tempdir().unwrap();
        let settings = product_craft_engine::testing::session().settings;
        let make = |originals: Vec<TargetRef>, request| {
            new_project(&settings, &NewProject { originals, request, likeness: Some(Likeness::Same), place: Place::In(d.path()), ..Default::default() })
        };
        assert!(typed_originals(["https://tea.test", "gone.exe"]).is_err());
        assert!(make(vec![], " ").is_err() && make(typed_originals(["-"]).unwrap(), "").is_err());
        assert!(make(vec![TargetRef::Local { path: d.path().join("gone.exe") }], "Like this").is_err(), "it was picked, then deleted");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        assert_eq!(make(vec![], "A tea shop").unwrap().manifest.likeness, None, "there is nothing for it to be near to");
    }
}
