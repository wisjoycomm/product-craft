//! Study: look at what the project takes after before the first build (capture a website, triage a
//! program or an Android app, start Ghidra's analysis in Deep mode) and write the notes the builder
//! reads: the original it recreates into capture/, each other one into capture/others/.

use super::*;
use product_craft_engine::tools::site_api;
use product_craft_engine::workspace::suggest_name;

/// What was seen of the other originals, in the capture folder: one folder each.
const OTHERS_DIR: &str = "others";

/// Everything `ws` takes after, each with the folder that holds what was seen of it: the original
/// it recreates first.
pub(super) fn seen_in(ws: &Workspace) -> Vec<(TargetRef, PathBuf)> {
    let (m, capture) = (&ws.manifest, ws.capture_dir());
    let main = (m.target != TargetRef::None).then(|| (m.target.clone(), capture.clone()));
    let others = m.other_originals.iter().enumerate().map(|(i, original)| {
        let name = product_craft_engine::features::slug(&suggest_name("", original));
        (original.clone(), capture.join(OTHERS_DIR).join(format!("{}-{name}", i + 1)))
    });
    main.into_iter().chain(others).collect()
}

/// What it takes after besides its target, each with its folder.
pub(super) fn others_in(ws: &Workspace) -> Vec<(TargetRef, PathBuf)> {
    seen_in(ws).split_off(usize::from(ws.manifest.target != TargetRef::None))
}

/// How the list of the other originals starts in capture/README.md.
const OTHERS_LIST: &str = "\n## What it also takes after\n";

/// Whether `dir` has notes on its original: it was looked at, or couldn't be.
fn tried(dir: &Path) -> bool {
    dir.join("README.md").is_file()
}

/// Where what was seen of the other originals is, for capture/README.md; empty with none.
pub(super) fn others_section(ws: &Workspace) -> String {
    let line = |(original, dir): (TargetRef, PathBuf)| format!("- {}: what was seen of it is in {}/README.md\n", original.full_name(), from_project(ws, &dir));
    let others: String = others_in(ws).into_iter().filter(|(_, dir)| tried(dir)).map(line).collect();
    if others.is_empty() { others } else { format!("{OTHERS_LIST}\n{others}") }
}

/// Put that list at the end of capture/README.md, in place of an earlier one. A project nothing was
/// looked at for has no such file, and gets none.
fn list_others(ws: &Workspace) -> Result<(), ToolError> {
    let readme = ws.capture_dir().join("README.md");
    let notes = match std::fs::read_to_string(&readme) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        read => read.map_err(|e| ToolError::io(readme.display(), e))?,
    };
    let mut rest = notes.clone();
    if let Some(from) = rest.find(OTHERS_LIST) {
        let list = from + OTHERS_LIST.len();
        // What was added after it stays: Ghidra's part, when the first build waited for it.
        let to = rest[list..].find("\n## ").map_or(rest.len(), |i| list + i);
        rest.replace_range(from..to, "");
    }
    let listed = format!("{}\n{}", rest.trim_end(), others_section(ws));
    if listed.trim_end() == notes.trim_end() {
        return Ok(());
    }
    product_craft_engine::project::write_atomic(&readme, listed.as_bytes())
}

/// After a change of what it takes after: what was seen of one left out goes, and the others' is
/// kept under their new places in the list. `before` is what [`others_in`] gave until then.
pub(super) fn keep_what_was_seen(ws: &Workspace, before: &[(TargetRef, PathBuf)]) -> Result<(), ToolError> {
    let now = others_in(ws);
    for (original, dir) in before {
        match now.iter().find(|(o, _)| o == original) {
            None => remove_tree(dir)?,
            Some((_, place)) if place != dir && dir.is_dir() => {
                remove_tree(place)?;
                std::fs::rename(dir, place).map_err(|e| ToolError::io(dir.display(), e))?;
            }
            Some(_) => {}
        }
    }
    list_others(ws)
}

/// Something was added to what it takes after since it was last looked at.
pub(super) fn something_new(ws: &Workspace) -> bool {
    others_in(ws).iter().any(|(_, dir)| !tried(dir))
}

/// How the notes on an original that couldn't be looked at start, before its name.
const NOT_SEEN: &str = "# Nothing was seen of ";
/// What the notes on an Android app say when its package couldn't be read: nothing was seen of it either.
const UNREAD: &str = "Its package couldn't be read: ";

/// Whether `dir` has notes that say so.
fn unread(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("README.md")).is_ok_and(|notes| notes.contains(UNREAD))
}

/// Whether `dir` has notes on an original that was looked at.
fn seen(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("README.md")).is_ok_and(|notes| !notes.starts_with(NOT_SEEN)) && !unread(dir)
}

/// What the project takes after, each with the notes on what was seen of it; none when it wasn't
/// looked at yet, or couldn't be.
pub fn notes_on_originals(ws: &Workspace) -> Vec<(TargetRef, Option<PathBuf>)> {
    seen_in(ws).into_iter().map(|(original, dir)| (original, seen(&dir).then(|| dir.join("README.md")))).collect()
}

/// Look at what `ws` takes after and wasn't seen yet in this mode, for a caller that waits for it:
/// what a run does before its first build, with no builder and nothing built. The hub's engine is
/// one of its own ([`Engine::for_a_tool`]), in the mode to look in; `say` gets each step.
pub(super) fn look(hub: &AiHub, ws: &mut Workspace, stop: &CancelToken, say: &dyn Fn(&str)) -> Result<(), ToolError> {
    let deep = !hub.engine.session().clean_room();
    if capture_in_mode(ws, deep) && seen_in(ws).iter().all(|(_, dir)| seen(dir)) || !ws.manifest.has_originals() {
        return Ok(());
    }
    let new: Vec<_> = seen_in(ws).into_iter().filter(|(_, dir)| !capture_in_mode(ws, deep) || !seen(dir)).collect();
    let kind = kind_of(&KindRegistry::built_in(), ws, deep)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let feed = Arc::new(Mutex::new(feed::FeedLog::open(ws)));
    let worker = Worker { stop: stop.clone(), only_looks: true, ..Worker::new(hub, ws, tx, feed.clone()) };
    worker.attach(ws)?;
    let looked_at = &mut *ws;
    let done = std::thread::scope(|s| {
        let ws = looked_at;
        let looking = s.spawn(move || {
            let mut worker = worker;
            if !capture_in_mode(ws, deep) {
                return worker.study(ws, kind.as_ref(), deep);
            }
            let (main, capture) = (ws.manifest.target.clone(), ws.capture_dir());
            if main != TargetRef::None && unread(&capture) {
                worker.look_at(ws, kind.as_ref(), &main, &capture, deep)?;
            }
            worker.look_at_the_others(ws, kind.as_ref(), deep)
        });
        // It ends with the worker, which holds the other end.
        for e in rx {
            if let RunEvent::Step { text, .. } = e {
                say(&text);
            }
        }
        looking.join().unwrap_or_else(|_| Err(ToolError::internal("Looking at the original hit a bug and stopped.")))
    });
    feed.lock().unwrap_or_else(PoisonError::into_inner).keep();
    done?;
    if deep {
        try_out(hub, ws, &new, stop, say)?;
    }
    Ok(())
}

/// Have an AI use each of these, where one can: a website, or an Android app an emulator that is on
/// has. One that can't be tried is said, and the study goes on with what was seen.
fn try_out(hub: &AiHub, ws: &Workspace, originals: &[(TargetRef, PathBuf)], stop: &CancelToken, say: &dyn Fn(&str)) -> Result<(), ToolError> {
    let can = |o: &TargetRef| matches!(o, TargetRef::Website { .. }) || o.local().is_some_and(is_android_app);
    let Some(driver) = tester::Driver::pick(&hub.config(), &hub.keys, ws, None) else { return Ok(()) };
    let player = play::Player { engine: &hub.engine, ws, stop, say, device: None };
    for (original, dir) in originals.iter().filter(|(o, dir)| can(o) && seen(dir)) {
        let told = match player.play(original, dir, play::By::Ai(&driver)) {
            Ok(p) => format!("Tried out {}: {} screen(s), {} thing(s) asked of its server.", p.original, p.screens, p.operations),
            Err(e) if e.code == ErrorCode::Cancelled => return Err(e),
            Err(e) => format!("{} wasn't tried out: {}", original.full_name(), e.message),
        };
        say(&told);
        product_craft_engine::feed::append(ws, product_craft_engine::feed::FeedItem::Step { step: Step::Study, text: told })?;
    }
    Ok(())
}

/// What was learned of an original besides its notes: each file that is there, and what it has.
pub(super) fn also_seen(dir: &Path) -> Vec<(PathBuf, &'static str)> {
    [
        ("played/README.md", "what each screen and flow does, from using it"),
        ("api.json", "the API its own server was seen to have: the form of each request and answer"),
        ("played/api.json", "more of that API, from using it"),
        ("data/README.md", "what it stores: tables, columns, keys and types, with a sample of the values beside it"),
        ("played/data/README.md", "what it stores in the browser, with a sample of the values beside it"),
    ]
    .into_iter()
    .map(|(file, what)| (file.split('/').fold(dir.to_path_buf(), |p, part| p.join(part)), what))
    .filter(|(file, _)| file.is_file())
    .collect()
}

/// Whether the app is compared with what `capture` holds: only the original it recreates, so only
/// its pages are watched for what changes by itself.
fn compared(ws: &Workspace, capture: &Path) -> bool {
    capture == ws.capture_dir()
}

/// `dir` as the notes name it: from the project's folder, with `/`.
pub(super) fn from_project(ws: &Workspace, dir: &Path) -> String {
    dir.strip_prefix(&ws.root).unwrap_or(dir).display().to_string().replace('\\', "/")
}

/// An Electron program is the Chromium and Node runtime, and analysing that takes hours: the app's
/// own logic is the JavaScript in `resources/app.asar` beside it, which the study maps (#947).
pub(super) fn is_electron_runtime(program: &Path) -> bool {
    program.parent().is_some_and(|dir| dir.join("resources/app.asar").is_file())
}

/// Whether runtime study may start the program: only one this computer can start. A Windows `.exe`
/// found in a game's folder on Linux or macOS is studied ([`studies_as_program`]), never started.
pub(super) fn may_start(program: &Path) -> bool {
    program.is_file() && is_program(program)
}

/// The program a later run reopens for its builder: the one the study looked at, in Deep mode on a
/// local target, when it is still there. None otherwise (Clean room never opens the original).
pub(super) fn program_to_reopen(target: &TargetRef, kind: &dyn TargetKind, deep: bool) -> Option<PathBuf> {
    // Clean room is decided first: locating the program reads the original's folder.
    if !deep {
        return None;
    }
    let TargetRef::Local { path } = target else { return None };
    let program = locate(path, kind.studies_folder()).0;
    program.exists().then_some(program)
}

/// The builder's tools run on another computer: a coding agent over SSH starts its own tool
/// server there. An API builder over SSH (a tunnelled model) still calls tools in this process.
pub(super) fn tools_run_remotely(over_ssh: bool, api_loop: bool) -> bool {
    over_ssh && !api_loop
}

impl Worker {
    /// A run after the first skips the study, so its session has nothing open and the builder's
    /// first `native_*` calls said "Nothing is open yet" (#1421). Open what the study looked at, so
    /// the builder's tool server gets it. A failure only says why: the builder can still open it.
    /// `remote`: the builder's tools run on another computer ([`tools_run_remotely`]), whose tool
    /// server isn't handed this computer's targets, so opening (and hashing) it here helps nothing.
    /// `deep`: this run's mode, the same read that decided its capture is usable.
    pub(super) fn reopen_target(&mut self, ws: &mut Workspace, kind: &dyn TargetKind, remote: bool, deep: bool) -> Result<(), ToolError> {
        if remote {
            return Ok(());
        }
        // Nothing to look for when something is open already.
        if !self.engine.session().shared_targets().is_empty() {
            return Ok(());
        }
        let Some(program) = program_to_reopen(&ws.manifest.target, kind, deep) else { return Ok(()) };
        if let Err(e) = self.call("core_target_open", json!({"path": program.display().to_string()})) {
            if e.code == ErrorCode::Cancelled {
                return Err(e);
            }
            self.step(ws, Step::Build, Status::Building, &format!("Couldn't open {} again for the builder: {}", program.display(), e.message))?;
        }
        Ok(())
    }

    /// Look at everything the project takes after, before the first build. `deep` is this run's
    /// mode, fixed at its start: the notes and the capture's recorded mode both come from it.
    pub(super) fn study(&mut self, ws: &mut Workspace, kind: &dyn TargetKind, deep: bool) -> Result<(), ToolError> {
        // The capture about to be written belongs to this run's mode. Clear the old record first:
        // a study that fails partway must not leave a capture a later run trusts.
        ws.manifest.capture_deep = None;
        ws.save()?;
        let capture = ws.capture_dir();
        if !deep {
            remove_deep_only(&capture)?;
        }
        // The others are looked at again in this mode, and may not be the same ones.
        remove_tree(&capture.join(OTHERS_DIR))?;
        self.look_at(ws, kind, &ws.manifest.target.clone(), &capture, deep)?;
        self.look_at_the_others(ws, kind, deep)?;
        ws.manifest.capture_deep = Some(deep);
        ws.save()?;
        Ok(())
    }

    /// Look at what the project takes after besides its target, unless it was seen already, and
    /// list each at the end of capture/README.md. One that can't be looked at is said in the feed
    /// and in its own notes: the project still has the rest to go on.
    pub(super) fn look_at_the_others(&mut self, ws: &mut Workspace, kind: &dyn TargetKind, deep: bool) -> Result<(), ToolError> {
        for (original, dir) in others_in(ws) {
            if seen(&dir) {
                continue;
            }
            std::fs::create_dir_all(&dir).map_err(|e| ToolError::io(dir.display(), e))?;
            let name = original.full_name();
            match self.look_at(ws, kind, &original, &dir, deep) {
                Err(e) if e.code != ErrorCode::Cancelled => {
                    self.step(ws, Step::Study, Status::Inspecting, &format!("Couldn't look at {name}: {} Going on with the rest.", e.message))?;
                    let why = format!("{NOT_SEEN}{name}\n\nIt couldn't be looked at: {}\n", e.message);
                    product_craft_engine::project::write_atomic(&dir.join("README.md"), why.as_bytes())?;
                }
                done => done?,
            }
        }
        list_others(ws)
    }

    /// Look at one original into `capture`.
    fn look_at(&mut self, ws: &mut Workspace, kind: &dyn TargetKind, original: &TargetRef, capture: &Path, deep: bool) -> Result<(), ToolError> {
        match original.clone() {
            TargetRef::Website { url } => {
                self.step(ws, Step::Study, Status::Inspecting, &format!("Opening {url} in a private browser…"))?;
                self.call("web_site_open", json!({"url": url}))?;
                self.step(ws, Step::Study, Status::Inspecting, "Photographing the page and reading its layout…")?;
                if capture.exists() {
                    crate::fsio::present(std::fs::remove_dir_all(capture), "Removing the capture folder");
                }
                // The widths the check compares at, so every picture has its pair.
                let widths = self.engine.session().settings.build.widths();
                let noise = compared(ws, capture);
                self.call("web_site_capture", json!({"output_directory": capture.display().to_string(), "widths": widths, "noise_pass": noise}))?;
                // Menus, pop-ups and tabs, one at a time, on a computer and on a phone (where a menu
                // button often replaces the navigation); a page without them (or a failure) is fine.
                self.step(ws, Step::Study, Status::Inspecting, "Opening its menus, pop-ups and tabs…")?;
                let mut views = vec![(kinds::website::STATES_DIR.to_string(), widths.first().copied().unwrap_or(1440))];
                views.extend(kinds::website::phone_width(&widths).map(|w| (kinds::website::phone_states_dir(w), w)));
                for (dir, width) in views {
                    let states = capture.join(dir);
                    // What a version is compared with is opened again in each: fewer, so there's room
                    // for the ones a build adds.
                    let most = if noise { 4 } else { 8 };
                    let params = json!({"output_directory": states.display().to_string(), "width": width, "max_states": most});
                    if let Err(e) = self.call("web_page_states_capture", params) {
                        self.step(ws, Step::Study, Status::Inspecting, &format!("Couldn't open its menus and pop-ups at {width} px: {}", e.message))?;
                    }
                }
                self.capture_routes(ws, &url, capture, &widths)?;
                let besides = kinds::website::found_besides(capture)?;
                if !besides.is_empty() {
                    let readme = capture.join("README.md");
                    let notes = std::fs::read_to_string(&readme).map_err(|e| ToolError::io(readme.display(), e))?;
                    product_craft_engine::project::write_atomic(&readme, format!("{}\n{besides}", notes.trim_end()).as_bytes())?;
                }
                if deep {
                    self.how_it_works(ws, &url, capture)?;
                }
            }
            TargetRef::Local { path } if !deep => self.study_from_outside(ws, &path, capture)?,
            TargetRef::Local { path } if is_android_app(&path) => self.study_android_app(ws, &path, capture)?,
            TargetRef::Local { path } => {
                self.step(ws, Step::Study, Status::Inspecting, "Looking inside it (nothing is run)…")?;
                let (program, folder) = locate(&path, kind.studies_folder());
                let mut notes = format!("# What we found in {}\n\n", path.display());
                if program != path {
                    notes.push_str(&format!("{} starts {}, so that's what we looked at.\n\n", path.display(), program.display()));
                }
                match self.call("core_target_triage", json!({"path": program.display().to_string()})) {
                    Ok(out) => notes.push_str(&describe(&out)),
                    Err(e) => notes.push_str(&format!("A first look failed: {}\n", e.message)),
                }
                if !program.is_file() && deep {
                    self.step(
                        ws,
                        Step::Study,
                        Status::Inspecting,
                        "Couldn't find the program to decompile, so Ghidra can't be used. Pick the game's or app's main folder or its program.",
                    )?;
                    notes.push_str(&format!("{GHIDRA}No program was found in {}, so Ghidra couldn't be used.\n", path.display()));
                }
                if !self.only_looks {
                    notes.push_str(&self.wait_for_ghidra(ws, &program)?);
                }
                if let Some(f) = folder {
                    self.step(ws, Step::Study, Status::Inspecting, "Listing its maps, pictures, models and sounds…")?;
                    if let Some(found) = game::detect(&f) {
                        notes.push_str(&format!("\n## Made with {}\n\nThe giveaway: {}.", found.label(), found.clue));
                        if let Some(n) = &found.note {
                            notes.push_str(&format!(" {n}"));
                        }
                        notes.push('\n');
                    }
                    notes.push_str(&inventory(&f));
                }
                // A program's app.asar or package.json sits beside it, so look in its folder too.
                let js_root = if program.is_file() { program.parent().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf) } else { None };
                let packaged = |root: &Path| root.join("resources/app.asar").exists() || root.join("package.json").exists();
                let js_input =
                    if path.extension().is_some_and(|e| e == "asar") || packaged(&path) { Some(path.clone()) } else { js_root.filter(|r| packaged(r)) };
                if let Some(input) = js_input
                    && let Ok(out) = self.call("js_app_map", json!({"input_path": input.display().to_string(), "limit": 50}))
                {
                    notes.push_str("\n## JavaScript application\n\n");
                    notes.push_str(&describe(&out));
                }
                std::fs::create_dir_all(capture).map_err(|e| ToolError::io(capture.display(), e))?;
                let runtime = self.engine.session().settings.runtime_study;
                let mut console = false;
                if runtime && may_start(&program) && kinds::runs::is_console(&program) {
                    // A console program draws no window: run it with each input instead.
                    self.step(ws, Step::Study, Status::Inspecting, "Running it with a few inputs to see what it prints…")?;
                    if let Some(section) = self.capture_runs(&program, capture)? {
                        notes.push_str(&section);
                        console = true;
                    }
                }
                if !console && runtime && may_start(&program) {
                    notes.push_str(&self.picture_window(ws, &program, capture)?);
                }
                product_craft_engine::project::write_atomic(&capture.join("README.md"), notes.as_bytes())?;
            }
            TargetRef::None => {
                std::fs::create_dir_all(capture).map_err(|e| ToolError::io(capture.display(), e))?;
                let alone = if ws.manifest.other_originals.is_empty() { "Build from the request alone." } else { "It recreates nothing in particular." };
                product_craft_engine::project::write_atomic(&capture.join("README.md"), format!("# No target\n\n{alone}\n").as_bytes())?;
            }
        }
        Ok(())
    }

    /// Have Ghidra analyse `program` when it can be used, and wait for it, so the builder decompiles
    /// with it straight away. What the notes say of it; empty when it can't be used.
    fn wait_for_ghidra(&mut self, ws: &mut Workspace, program: &Path) -> Result<String, ToolError> {
        let Some(done) = self.prepare_ghidra(program, &ws.root) else { return Ok(String::new()) };
        let started = std::time::Instant::now();
        // One line: the app's progress card shows how long it has been going.
        self.step(ws, Step::Study, Status::Inspecting, "Ghidra is analysing the program (only the first time; a big game takes a while)…")?;
        let result = loop {
            match done.recv_timeout(Duration::from_secs(30)) {
                Ok(r) => break r,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => self.stop.check()?,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Err("the analysis stopped unexpectedly".into()),
            }
        };
        Ok(match result {
            Ok(()) => {
                format!(
                    "{GHIDRA}Deep mode: Ghidra has analysed {} ({} min), so decompiling it is quick.\n",
                    program.display(),
                    started.elapsed().as_secs() / 60
                )
            }
            Err(e) => format!("{GHIDRA}Ghidra couldn't analyse {} ({e}), so decompiling uses the built-in decompiler.\n", program.display()),
        })
    }

    /// A study without a build left Ghidra's analysis to the first build, which needs it: this one.
    pub(super) fn analyse_what_was_looked_at(&mut self, ws: &mut Workspace, kind: &dyn TargetKind, deep: bool) -> Result<(), ToolError> {
        let Some(program) = program_to_reopen(&ws.manifest.target, kind, deep) else { return Ok(()) };
        let readme = ws.capture_dir().join("README.md");
        let Ok(notes) = std::fs::read_to_string(&readme) else { return Ok(()) };
        if notes.contains(GHIDRA) {
            return Ok(());
        }
        let found = self.wait_for_ghidra(ws, &program)?;
        if found.is_empty() {
            return Ok(());
        }
        product_craft_engine::project::write_atomic(&readme, format!("{}\n{found}", notes.trim_end()).as_bytes())
    }

    /// Deep mode on an Android app: what its package says of its screens, the words on them, what it
    /// asks for and what it's made with, into README.md. Nothing is installed or run.
    fn study_android_app(&mut self, ws: &mut Workspace, path: &Path, capture: &Path) -> Result<(), ToolError> {
        self.step(ws, Step::Study, Status::Inspecting, "Reading the app's package (nothing is installed or run)…")?;
        let app = path.display().to_string();
        let package = self.call("android_package_show", json!({"path": app, "include_manifest_xml": false}));
        let words = self.call("android_resources_read", json!({"path": app, "locale": "default", "type_name": "string", "limit": 1}));
        let made = self.call("android_app_graph_build", json!({"path": app}));
        std::fs::create_dir_all(capture).map_err(|e| ToolError::io(capture.display(), e))?;
        product_craft_engine::project::write_atomic(&capture.join("README.md"), android_notes(path, &package, &words, &made).as_bytes())?;
        // What it stored on an emulator it was used on says how its data is made.
        self.step(ws, Step::Study, Status::Inspecting, "Looking for what it stored on an emulator…")?;
        let told = match play::read_app_data(&self.engine, ws, path, capture, &self.stop) {
            Ok(Some(data)) => format!("What it stored on the emulator is in {data}/README.md."),
            Ok(None) => "No emulator that is on has it installed, so what it stores wasn't read.".to_string(),
            Err(e) if e.code == ErrorCode::Cancelled => return Err(e),
            Err(e) => format!("What it stored on the emulator couldn't be read: {}", e.message),
        };
        self.step(ws, Step::Study, Status::Inspecting, &told)
    }

    /// Deep mode: how the site works, not only how it looks, into how-it-works.md: what its
    /// JavaScript is made of (with readable sources where its maps allow) and ten seconds of what the
    /// start page does (requests, console, WebSocket messages). A part that fails is said, not fatal.
    pub(super) fn how_it_works(&mut self, ws: &mut Workspace, url: &str, capture: &Path) -> Result<(), ToolError> {
        let shown = from_project(ws, capture);
        self.step(ws, Step::Study, Status::Inspecting, "Reading its JavaScript and watching what it does…")?;
        // The routes left the browser on another page; these look at the start page.
        if let Err(e) = self.call("web_site_open", json!({"url": url})) {
            log_reopen_failure(url, &e);
        }
        let mut notes = String::from("# How it works\n\nDeep mode: what the site's JavaScript is made of and what its start page did while we watched.\n");
        let looks = [
            ("Its JavaScript", "web_page_js_analyze", json!({"load_source_maps": true})),
            ("Ten seconds of it", "web_page_watch", json!({"watch_ms": 10_000, "with_websocket_outlines": true})),
        ];
        for (title, tool, params) in looks {
            notes.push_str(&format!("\n## {title}\n\n"));
            notes.push_str(&match self.call(tool, params) {
                Ok(out) => describe(&out),
                Err(e) => format!("{tool} didn't work: {}\n", e.message),
            });
        }
        // A recording of the site's traffic, page by page (a page's answers are gone once it's left), with the answers it gave, so a rebuilt front end
        // can be given a stand-in backend (#1838). The run already watches it; this keeps the bodies
        // within their own cap, with declared secrets and credential headers redacted as
        // everywhere else. Request bodies are kept too, so two operations sent to one endpoint (a
        // GraphQL POST, say) can be told apart when the stand-in answers them. A failure is said in
        // the notes, not fatal to the study.
        let recorded = self.call("web_walkthrough_record", recording_params(url));
        match recorded {
            Ok(ToolOutput::Evidence(evidence)) => {
                let kept = |e: &product_craft_evidence::Evidence| e.result.pointer("/network/requests").and_then(Value::as_array).cloned().unwrap_or_default();
                let mut requests = kept(&evidence);
                for page in kinds::website::routes_in(capture) {
                    self.step(ws, Step::Study, Status::Inspecting, &format!("Recording what {} asks its server…", page.path))?;
                    match self.call("web_walkthrough_record", recording_params(&page.url)) {
                        // Its own files are the start page's over again: only what it asked for.
                        Ok(ToolOutput::Evidence(e)) => requests.extend(kept(&e).into_iter().filter(site_api::is_call)),
                        Ok(_) => {}
                        Err(e) if e.code == ErrorCode::Cancelled => return Err(e),
                        Err(e) => notes.push_str(&format!("\nThe traffic of {} couldn't be recorded: {}\n", page.path, e.message)),
                    }
                }
                match site_api::write_api(&requests, url, &capture.join(API)) {
                    Ok((calls, different)) => notes.push_str(&format!(
                        "\n## Its API\n\nOver its pages, and with each menu and tab opened, it asked its own server {calls} time(s) for {different} different thing(s). {shown}/{API} has the form of each request and answer, and names the other hosts it called.\n"
                    )),
                    Err(e) => notes.push_str(&format!("\n## Its API\n\nIt couldn't be worked out: {}\n", e.message)),
                }
                let file = capture.join(RECORDING);
                match product_craft_engine::tools::browser_tools::write_recording(&requests, &file) {
                    Ok(()) => notes.push_str(&format!(
                        "\n## A recording of its traffic\n\n{shown}/{RECORDING} holds {} request(s) and the answers the site gave while we watched: a stand-in backend built from it (web_standin_build) answers your front end the way the original did.\n",
                        requests.len()
                    )),
                    Err(e) => notes.push_str(&format!("\n## A recording of its traffic\n\nWriting it didn't work: {}\n", e.message)),
                }
            }
            Ok(_) => notes.push_str(&format!("\n## A recording of its traffic\n\nNothing was recorded, so there's no recording in {shown}/{RECORDING}.\n")),
            Err(e) => notes.push_str(&format!(
                "\n## A recording of its traffic\n\nRecording it didn't work ({}), so there's no recording in {shown}/{RECORDING}.\n",
                e.message
            )),
        }
        let data = capture.join("data");
        remove_tree(&data)?;
        if let Err(e) = self.call("web_saved_data_read", json!({"output_directory": data.display().to_string()})) {
            notes.push_str(&format!("\n## What it stores in the browser\n\nReading it didn't work: {}\n", e.message));
        }
        product_craft_engine::project::write_atomic(&capture.join(HOW_IT_WORKS), notes.as_bytes())
    }

    /// Clean room: nothing inside the original is read (no files, folder or code). When Settings
    /// allows running it and the person picked the program itself, it is started once and its
    /// window pictured, as anyone could see it.
    fn study_from_outside(&mut self, ws: &mut Workspace, path: &Path, capture: &Path) -> Result<(), ToolError> {
        self.step(ws, Step::Study, Status::Inspecting, "Clean room: nothing inside it is read…")?;
        std::fs::create_dir_all(capture).map_err(|e| ToolError::io(capture.display(), e))?;
        let mut notes = format!(
            "# Clean room\n\nNothing inside {} was read: its files, its folder and its code stay closed, and the tools that look inside are off. Build from the person's request and description and the pictures in reference/, and ask them with core_person_ask when something isn't clear.\n",
            path.display()
        );
        let runtime = self.engine.session().settings.runtime_study;
        if runtime && may_start(path) {
            notes.push_str(&self.picture_window(ws, path, capture)?);
        }
        product_craft_engine::project::write_atomic(&capture.join("README.md"), notes.as_bytes())
    }

    /// Runtime study (Settings): start the program once and picture its window into `capture`, for
    /// the notes.
    fn picture_window(&mut self, ws: &mut Workspace, program: &Path, capture: &Path) -> Result<String, ToolError> {
        self.step(ws, Step::Study, Status::Inspecting, "Starting it for a moment to picture its window…")?;
        let shot = capture.join("window.png");
        let tree = capture.join("ui-tree.json");
        let params =
            json!({"program": program.display().to_string(), "wait_secs": 15, "output": shot.display().to_string(), "ui_tree": tree.display().to_string()});
        let shown = from_project(ws, capture);
        let picture = format!("{shown}/window.png is a picture of its window 15 seconds after it started: match its layout, colours and proportions.\n");
        let mut notes = String::from("\n## How it looks running\n\n");
        notes.push_str(&match self.call("native_window_capture", params) {
            Ok(_) if tree.is_file() => format!(
                "{picture}{shown}/ui-tree.json lists the controls in its windows at that moment, in order (role, title, identifier, value, position and size in pixels): use it for the names, order and placement of its menus, buttons and fields.\n"
            ),
            Ok(_) => picture,
            Err(e) => format!("Starting it for a picture didn't work ({}), so there's no picture of it running.\n", e.message),
        });
        Ok(notes)
    }

    /// The site's other pages (up to `build.max_pages` same-site pages: links from the start
    /// page, then links from those pages while there's room), each captured into routes/<name>/ in
    /// `capture` and listed in its routes.json. A page that can't be captured is left out; it never
    /// stops the study.
    fn capture_routes(&mut self, ws: &mut Workspace, start: &str, capture: &Path, widths: &[u32]) -> Result<(), ToolError> {
        let read = |dir: &Path| {
            let path = dir.join("capture.json");
            crate::fsio::present(std::fs::read(&path), "Reading a capture file").and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        };
        let found = read(capture).unwrap_or(Value::Null);
        let max = self.engine.session().settings.build.max_pages.min(kinds::website::MAX_ROUTES);
        let picked = kinds::website::pick_routes(&found, start, max);
        let mut kept = self.capture_pages(ws, &picked, capture, widths)?;
        // One level deeper: pages linked from the ones just captured, while there's room.
        if kept.len() < max && !kept.is_empty() {
            let captures: Vec<Value> = kept.iter().filter_map(|r| read(&capture.join("routes").join(&r.slug))).collect();
            let deeper = kinds::website::pick_deeper_routes(&captures, start, &kept, max - kept.len());
            kept.extend(self.capture_pages(ws, &deeper, capture, widths)?);
        }
        if !kept.is_empty() {
            let json = serde_json::to_vec_pretty(&kept).map_err(|e| ToolError::internal(e.to_string()))?;
            product_craft_engine::project::write_atomic(&capture.join(kinds::website::ROUTES_FILE), &json)?;
        }
        Ok(())
    }

    /// Capture each page into routes/<slug>/ in `capture`; returns the ones that worked.
    fn capture_pages(
        &mut self,
        ws: &mut Workspace,
        picked: &[kinds::website::Route],
        capture: &Path,
        widths: &[u32],
    ) -> Result<Vec<kinds::website::Route>, ToolError> {
        let (mut kept, noise) = (Vec::new(), compared(ws, capture));
        if !picked.is_empty() {
            // web_site_capture creates its own folder, inside one that exists.
            std::fs::create_dir_all(capture.join("routes")).map_err(|e| ToolError::io(capture.display(), e))?;
        }
        for (i, r) in picked.iter().enumerate() {
            self.step(ws, Step::Study, Status::Inspecting, &format!("Photographing more pages ({} of {}): {}…", i + 1, picked.len(), r.path))?;
            let dir = capture.join("routes").join(&r.slug);
            let got = self.call("web_site_open", json!({"url": r.url})).and_then(|_| {
                self.call(
                    "web_site_capture",
                    json!({"output_directory": dir.display().to_string(), "include_html": false, "widths": widths, "noise_pass": noise}),
                )
            });
            match got {
                Ok(_) => kept.push(r.clone()),
                // Said in the feed, not hidden: the page is left out and the study goes on.
                Err(e) => self.step(ws, Step::Study, Status::Inspecting, &format!("Couldn't photograph {}: {}", r.path, e.message))?,
            }
        }
        Ok(kept)
    }

    /// Deep mode with Ghidra installed: run Ghidra's one-time analysis of `program` on its own
    /// thread; the receiver gets its result. The builder's tools share the analysis (waiting for it
    /// rather than starting another), and it carries on if the person pauses, so nothing is lost.
    /// It stops once `project` is deleted or the person stops it, and isn't started for a project
    /// it was stopped for until a new request (#948).
    pub(super) fn prepare_ghidra(&self, program: &Path, project: &Path) -> Option<Receiver<Result<(), String>>> {
        // A folder (nothing in it recognised as the program) isn't something Ghidra can open.
        if !program.is_file() || is_electron_runtime(program) || is_android_app(program) || product_craft_engine::tools::deep::stopped(project) {
            return None;
        }
        let settings = {
            let s = self.engine.session();
            if s.clean_room() || s.settings.ghidra_launcher().is_none() {
                return None;
            }
            s.settings.clone()
        };
        let program = program.to_path_buf();
        let project = project.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        let (feed, events, wake) = (self.feed.clone(), self.tx.clone(), self.wake.clone());
        std::thread::Builder::new()
            .name("ghidra-prepare".into())
            .spawn(move || {
                let result = std::fs::read(&program).map_err(|e| e.to_string()).and_then(|bytes| {
                    let sha = product_craft_evidence::sha256_hex(&bytes);
                    // Said in the feed (once per change), so a wait for an earlier analysis shows.
                    let last = Mutex::new(String::new());
                    let said = |m: &str| {
                        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
                        if *last != m {
                            *last = m.to_string();
                            emit_event(&feed, &events, &wake, RunEvent::Step { step: Step::Study, text: m.to_string() });
                        }
                    };
                    product_craft_engine::tools::deep::prepare(&settings, &bytes, &sha, &project, &said)
                });
                if let Err(e) = &result {
                    log::warn!("Ghidra's analysis of {} failed: {e}", program.display());
                }
                let _ = tx.send(result);
            })
            .ok()?;
        Some(rx)
    }
}

/// How the notes' part on Ghidra starts.
const GHIDRA: &str = "\n## Ghidra\n\n";
/// Deep mode's notes on how a website works, in capture/.
pub(super) const HOW_IT_WORKS: &str = "how-it-works.md";
/// The start page's traffic as a HAR recording, so `web_standin_build` can replay its answers.
pub(super) const RECORDING: &str = "original.har";
/// The form of what a website asks its own server ([`site_api::write_api`]).
const API: &str = "api.json";

/// The walkthrough that records one page of a website, exactly as `web_walkthrough_record` takes
/// it: open it, then its menus and tabs (the actions are told apart by their `kind`, not by an
/// object around them), and the bodies a stand-in answers from. Kept here so a test can read it as `WalkthroughParams`.
pub(super) fn recording_params(url: &str) -> serde_json::Value {
    json!({
        "actions": [{"kind": "goto", "url": url, "wait_ms": 5_000}, {"kind": "look_around"}],
        "action_timeout_ms": 60_000,
        "keep_going": true,
        "capture_network": true,
        "keep_bodies": {"response_body": true, "request_body": true},
        "timeout_secs": 120,
    })
}

/// The rendered HTML a Deep website capture keeps; a Clean room capture records only what a
/// visitor sees.
const PAGE_HTML: &str = "page.html";

/// Remove what only a Deep study writes before a Clean room study replaces the capture: its
/// builder must not find what only Deep mode may see. A missing file is fine; any other failure
/// stops the study rather than leave it behind.
fn remove_deep_only(capture: &Path) -> Result<(), ToolError> {
    for file in [HOW_IT_WORKS, PAGE_HTML, RECORDING, API] {
        let path = capture.join(file);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ToolError::io(path.display(), e)),
        }
    }
    for dir in [kinds::runs::RUNS_DIR, "data", "played"] {
        remove_tree(&capture.join(dir))?;
    }
    Ok(())
}

/// Remove a folder of an earlier study's; one that isn't there is fine.
pub(super) fn remove_tree(dir: &Path) -> Result<(), ToolError> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ToolError::io(dir.display(), e)),
        _ => Ok(()),
    }
}

/// The libraries whose words are in most apps' resources, by how their names start: they say
/// nothing about this one.
const LIBRARY_WORDS: &[&str] = &[
    "abc_",
    "androidx_",
    "appbar_",
    "bottomsheet_",
    "character_counter_",
    "common_google_",
    "exo_",
    "fallback_menu_",
    "m3_",
    "material_",
    "mtrl_",
    "path_password_",
    "status_bar_",
];
/// Most of an app's words the notes list.
const MOST_WORDS: usize = 400;

/// What an Android app's package says, for the builder and the writer of the specs: each tool's
/// answer in plain lines, and what couldn't be read said as such.
fn android_notes(app: &Path, package: &Result<ToolOutput, ToolError>, words: &Result<ToolOutput, ToolError>, made: &Result<ToolOutput, ToolError>) -> String {
    let result = |out: &Result<ToolOutput, ToolError>| match out {
        Ok(ToolOutput::Evidence(e)) => e.result.clone(),
        _ => Value::Null,
    };
    let texts = |v: &Value| v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
    let bullets = |s: &mut String, items: Vec<String>| {
        for i in items {
            s.push_str(&format!("- {i}\n"));
        }
    };
    let mut s = format!("# What we found in {}\n\n", app.display());
    let (found, resources, graph) = (result(package), result(words), result(made));
    let manifest = &found["manifest"];
    let words = resources["strings"]["default"].as_object().cloned().unwrap_or_default();
    // A name the package keeps as a reference is looked up among its words.
    let label = words.get("app_name").and_then(Value::as_str).unwrap_or_default();
    match package {
        Ok(_) => {
            let known = |k: &str| manifest[k].as_str().unwrap_or("not said");
            s.push_str(&format!(
                "An Android app{}: {} {}, for Android API {} and later. Nothing was installed or run.\n",
                if label.is_empty() { String::new() } else { format!(" called \"{label}\"") },
                found["package"].as_str().unwrap_or("not said"),
                known("version_name"),
                known("min_sdk"),
            ));
        }
        Err(e) => s.push_str(&format!("{UNREAD}{}\n", e.message)),
    }
    let parts = |kind: &str| -> Vec<String> {
        let all = manifest["components"].as_array().into_iter().flatten().filter(|c| c["kind"].as_str() == Some(kind));
        let opens = |c: &Value| -> Vec<String> {
            let filters = c["intent_filters"].as_array().into_iter().flatten();
            filters.flat_map(|f| ["actions", "categories", "data"].iter().flat_map(|k| texts(&f[*k])).collect::<Vec<_>>()).collect()
        };
        all.map(|c| {
            let name = c["name"].as_str().unwrap_or_default();
            let how = opens(c);
            let first = how.iter().any(|h| h.ends_with(".LAUNCHER"));
            let others: Vec<&str> =
                how.iter().map(String::as_str).filter(|h| !h.ends_with(".LAUNCHER") && !h.ends_with(".action.MAIN") && !h.ends_with(".DEFAULT")).collect();
            let first = if first { " (it opens first)" } else { "" };
            if others.is_empty() { format!("{name}{first}") } else { format!("{name}{first}, also opened by {}", others.join(", ")) }
        })
        .collect()
    };
    let sections = [
        ("Its screens", "Each is an activity. An app may draw many screens inside one: its words below, and its code, tell more.", parts("activity")),
        ("What it does in the background", "", [parts("service"), parts("receiver")].concat()),
        ("What it asks the phone for", "", texts(&manifest["uses_permissions"])),
        ("What it's made with", "", texts(&graph["runtimes"])),
    ];
    for (title, about, items) in sections {
        if items.is_empty() {
            continue;
        }
        s.push_str(&format!("\n## {title}\n\n{}", if about.is_empty() { String::new() } else { format!("{about}\n\n") }));
        bullets(&mut s, items);
    }
    let own: Vec<String> = words
        .iter()
        .filter(|(k, _)| !LIBRARY_WORDS.iter().any(|l| k.starts_with(l)))
        .filter_map(|(k, v)| v.as_str().filter(|v| !v.trim().is_empty()).map(|v| format!("{k}: {}", v.replace('\n', " "))))
        .collect();
    if own.is_empty() {
        let why = if resources.is_null() { "they couldn't be read" } else { "it keeps none where Android apps usually do" };
        s.push_str(&format!("\n## The words on its screens\n\nNone: {why}.\n"));
    } else {
        let total = own.len();
        s.push_str(&format!(
            "\n## The words on its screens\n\nBy the names the app gives them{}:\n\n",
            if total > MOST_WORDS { format!(", the first {MOST_WORDS} of {total}") } else { String::new() }
        ));
        bullets(&mut s, own.into_iter().take(MOST_WORDS).collect());
    }
    s.push_str("\n## Looking further\n\nDeep mode: android_resources_read reads its layouts, colours and the rest of its words, android_classes_find, android_class_show and android_method_show its code. How its screens look isn't in here: ask the person for screenshots when reference/ has none.\n");
    s
}

/// A short text view of a tool result for the study notes.
pub(super) fn describe(out: &ToolOutput) -> String {
    match out {
        ToolOutput::Evidence(e) => {
            let body = serde_json::to_string_pretty(&e.result).unwrap_or_default();
            format!("{}\n\nEvidence {}.\n\n```json\n{}\n```\n", e.summary, e.id, body.chars().take(20_000).collect::<String>())
        }
        ToolOutput::Value(v) => format!("```json\n{}\n```\n", serde_json::to_string_pretty(v).unwrap_or_default().chars().take(20_000).collect::<String>()),
    }
}

/// Say that the site could not be opened again, naming it without any credential in its address.
pub(super) fn log_reopen_failure(url: &str, e: &ToolError) {
    // Only the error's code: its text can repeat a local path or a credential.
    log::warn!("Opening {} again failed: {:?}", crate::detect::shown_address(url), e.code);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks from inside a tool, as `project_study` does: the caller holds its session's lock while
    /// what looks needs one.
    fn look_in(ws: &mut Workspace, deep: bool) -> Vec<String> {
        let mut s = product_craft_engine::testing::session();
        s.settings.deep_mode = deep;
        // Neither a program is started nor a browser opened.
        s.settings.runtime_study = false;
        let engine = Arc::new(Engine::new(s));
        let held = engine.session();
        let hub = AiHub::new(engine.for_a_tool(held.for_a_run()));
        let said = Mutex::new(Vec::new());
        look(&hub, ws, &CancelToken::default(), &|s| said.lock().unwrap().push(s.to_string())).unwrap();
        said.into_inner().unwrap()
    }

    /// An Android app is read as one in Deep mode, and stays closed in Clean room. What was seen in
    /// a mode isn't looked at again in it, and an original that can't be opened stops nothing.
    #[test]
    fn what_a_project_takes_after_is_looked_at_once_in_each_mode() {
        let d = tempfile::tempdir().unwrap();
        let apk = d.path().join("notes.apk");
        std::fs::write(&apk, product_craft_testkit::android::notes_apk()).unwrap();
        let mut ws = Workspace::create(d.path(), "Notes", "Like this one", TargetRef::Local { path: apk }).unwrap();
        // No browser is started for an address no browser opens.
        ws.set_person(|m| m.other_originals = vec![TargetRef::Website { url: "ftp://old.test/".into() }]).unwrap();
        let readme = |ws: &Workspace, dir: &str| std::fs::read_to_string(ws.capture_dir().join(dir).join("README.md")).unwrap();
        let (_, other) = others_in(&ws).remove(0);
        let other = other.strip_prefix(ws.capture_dir()).unwrap().display().to_string();

        let said = look_in(&mut ws, true).join("\n");
        let notes = readme(&ws, "");
        for seen in ["called \"Notes\"", "MainActivity (it opens first)", "android.permission.CAMERA", "Hello"] {
            assert!(notes.contains(seen), "{seen}: {notes}");
        }
        assert!(notes.contains(&format!("capture/{}/README.md", other.replace('\\', "/"))), "{notes}");
        assert!(said.contains("Couldn't look at ftp://old.test/"), "{said}");
        assert!(readme(&ws, &other).starts_with(NOT_SEEN));

        // The app was seen, so only the one that wasn't is tried again.
        let said = look_in(&mut ws, true).join("\n");
        assert!(said.contains("Couldn't look at ftp://old.test/") && !said.contains("the app's package"), "{said}");
        ws.set_person(|m| m.other_originals.clear()).unwrap();
        assert!(look_in(&mut ws, true).is_empty());

        // Notes that only say the package couldn't be read don't keep it from being read later.
        std::fs::write(ws.capture_dir().join("README.md"), format!("# What we found\n\n{UNREAD}too big\n")).unwrap();
        assert!(notes_on_originals(&ws)[0].1.is_none());
        look_in(&mut ws, true);
        assert!(readme(&ws, "").contains("MainActivity"));

        // Clean room: looked at again, and nothing the first look read is left.
        assert!(!look_in(&mut ws, false).is_empty());
        let notes = readme(&ws, "");
        assert!(notes.starts_with("# Clean room") && !notes.contains("MainActivity") && !notes.contains("Hello"), "{notes}");
        assert_eq!(ws.manifest.capture_deep, Some(false));
    }
}
