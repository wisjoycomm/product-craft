//! What a project's code does, to hold against its architecture: its source files, the libraries
//! it ships with, and which file uses which. JavaScript and TypeScript are read with the parser the
//! rest of the app uses, Rust and Python by their `use` and `import` lines with comments and
//! strings taken out first. A file in another language is still counted and placed, and said not to
//! have been read ([`Code::other_languages`]): it is never taken to be right.
//!
//! Left out: what a build makes again, what `.gitignore` names, `docs/`, tests (they reach into
//! every part), and the files a tool needs where it is (`vite.config.ts`, `build.rs`).

use product_craft_analysis::js_app::{dir_of, is_script, join_rel, package_name};
use product_craft_analysis::js_source::Ignore;
use product_craft_formats::jsonc;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Most source files read; a project with more says so ([`Code::cut`]).
const MAX_FILES: usize = 20_000;
/// A larger source file is data or generated: it is placed, not read.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 40;
/// Most files read at once: each JavaScript one takes a parser thread of its own.
const READERS: usize = 8;

/// One file using another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Use {
    /// The file that uses, from the app's folder with `/`.
    pub from: String,
    pub line: u32,
    /// The file (or folder) used, from the app's folder.
    pub to: String,
}

/// A library a manifest asks for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Library {
    pub name: String,
    /// The manifest that asks for it (`package.json`).
    pub manifest: String,
}

/// What the code does, as far as it could be read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Code {
    /// Source files from the app's folder, sorted; tests and tools' own files aside.
    pub files: Vec<String>,
    /// Libraries the product ships with; the ones only its tests and tools need are left out.
    pub libraries: Vec<Library>,
    pub uses: Vec<Use>,
    /// Languages whose uses weren't read, in plain words: "C# (14 files)".
    pub other_languages: Vec<String>,
    /// Manifests whose libraries weren't read: "go.mod".
    pub other_manifests: Vec<String>,
    /// There were more source files than are read.
    pub cut: bool,
}

/// Read the code in `app`. `skip` names the entries of the app's own folder to leave out (Product
/// Craft's records, when the app is the project folder itself).
pub fn read(app: &Path, skip: &dyn Fn(&str) -> bool) -> Code {
    let tree = walk(app, skip);
    let world = World::new(app, &tree);
    let mut uses = read_uses(app, &tree, &world);
    uses.sort();
    uses.dedup();
    let libraries = world.libraries;
    let mut other: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &tree.source {
        if let Some(Language::Other(name)) = language(f) {
            *other.entry(name).or_default() += 1;
        }
    }
    let other_languages = other.iter().map(|(name, n)| format!("{name} ({n} file{})", if *n == 1 { "" } else { "s" })).collect();
    let other_manifests = tree.unread_manifests.iter().cloned().collect();
    Code { files: tree.source, libraries, uses, other_languages, other_manifests, cut: tree.cut }
}

/// Every file of the project's own in `app`, sorted: tests, markup and pictures too. `skip` is as
/// for [`read`].
pub fn files(app: &Path, skip: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut all: Vec<String> = walk(app, skip).files.into_values().collect();
    all.sort();
    all
}

// ---------------------------------------------------------------------------------------------
// Files

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    Script,
    /// A component file: markup with scripts in it (Vue, Svelte, Astro).
    Component,
    Rust,
    Python,
    Other(&'static str),
}

fn extension(path: &str) -> String {
    path.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// The programming language of a file; none for markup, styles, pictures, data and the like.
fn language(path: &str) -> Option<Language> {
    if is_script(path) {
        return Some(Language::Script);
    }
    Some(match extension(path).as_str() {
        "vue" | "svelte" | "astro" => Language::Component,
        "rs" => Language::Rust,
        "py" => Language::Python,
        "cs" => Language::Other("C#"),
        "go" => Language::Other("Go"),
        "java" => Language::Other("Java"),
        "kt" | "kts" => Language::Other("Kotlin"),
        "swift" => Language::Other("Swift"),
        "dart" => Language::Other("Dart"),
        "rb" => Language::Other("Ruby"),
        "php" => Language::Other("PHP"),
        "c" | "h" => Language::Other("C"),
        "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => Language::Other("C++"),
        "m" | "mm" => Language::Other("Objective-C"),
        "gd" => Language::Other("GDScript"),
        "lua" => Language::Other("Lua"),
        "scala" => Language::Other("Scala"),
        "ex" | "exs" => Language::Other("Elixir"),
        "fs" => Language::Other("F#"),
        "vb" => Language::Other("Visual Basic"),
        "zig" => Language::Other("Zig"),
        "sol" => Language::Other("Solidity"),
        _ => return None,
    })
}

/// A file whose lines decide what the product does, so a review can't leave part of it out: code,
/// and the pages, styles, queries and scripts beside it. Data and what a tool made aren't.
pub fn is_code(path: &str) -> bool {
    let others = ["html", "htm", "css", "scss", "less", "sql", "sh", "ps1", "bat", "cmd"];
    !path.to_ascii_lowercase().ends_with(".min.js") && (language(path).is_some() || others.contains(&extension(path).as_str()))
}

/// A file a tool needs where it is, not part of how the code is organised.
fn tools_own(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains(".config.")
        || lower.ends_with(".min.js")
        || lower.ends_with(".gradle.kts")
        || matches!(lower.as_str(), "build.rs" | "setup.py" | "conftest.py" | "noxfile.py" | "manage.py" | "gulpfile.js" | "gruntfile.js" | "package.swift")
}

/// A test, or something only tests use: it reaches into every part, so it isn't held to the uses.
fn is_test(path: &str) -> bool {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let name = name.to_ascii_lowercase();
    let stem = name.split('.').next().unwrap_or_default();
    dir.split('/').any(|d| matches!(d.to_ascii_lowercase().as_str(), "tests" | "test" | "__tests__" | "__mocks__" | "e2e" | "spec" | "benches"))
        || name.contains(".test.")
        || name.contains(".spec.")
        || name.contains(".stories.")
        || stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem == "tests"
}

#[derive(Default)]
struct Tree {
    /// Every file by its path in lower case (Windows finds one written in any case): its real path.
    files: HashMap<String, String>,
    dirs: HashSet<String>,
    source: Vec<String>,
    manifests: Vec<String>,
    unread_manifests: BTreeSet<String>,
    cut: bool,
}

impl Tree {
    /// The file at `path`, written in any case.
    fn find(&self, path: &str) -> Option<String> {
        self.files.get(&path.to_lowercase()).cloned()
    }

    /// The file at `path`, written as it is: Rust and Python tell `Menu` from `menu`.
    fn exactly(&self, path: &str) -> Option<String> {
        self.find(path).filter(|p| p == path)
    }
}

/// A folder a build makes, beside what it is made from.
fn built(dir: &Path, top: bool, name: &str) -> bool {
    match name {
        "dist" | "out" | "coverage" => top || dir.join("package.json").is_file(),
        "build" => top || ["package.json", "build.gradle", "build.gradle.kts"].iter().any(|m| dir.join(m).is_file()),
        _ => dir.join(name).join("pyvenv.cfg").is_file(),
    }
}

fn walk(app: &Path, skip: &dyn Fn(&str) -> bool) -> Tree {
    let mut tree = Tree::default();
    let mut ignore = Ignore::default();
    let mut todo: Vec<(PathBuf, String, usize)> = vec![(app.to_path_buf(), String::new(), 0)];
    while let Some((dir, rel, depth)) = todo.pop() {
        if let Ok(rules) = std::fs::read_to_string(dir.join(".gitignore")) {
            ignore.add_file(&rel, &rules);
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let top = rel.is_empty();
        for e in entries.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            let path = if top { name.clone() } else { format!("{rel}/{name}") };
            if kind.is_symlink() || name.starts_with('.') || (top && skip(&name)) || ignore.is_ignored(&path, kind.is_dir()) {
                continue;
            }
            if kind.is_dir() {
                if depth < MAX_DEPTH && !(top && name == "docs") && !crate::workspace::rebuilt(&e.path()) && !built(&dir, top, &name) {
                    tree.dirs.insert(path.clone());
                    todo.push((e.path(), path, depth + 1));
                }
                continue;
            }
            tree.files.insert(path.to_lowercase(), path.clone());
            match manifest(&path, &name) {
                Some(true) => tree.manifests.push(path.clone()),
                Some(false) => {
                    tree.unread_manifests.insert(path.clone());
                }
                None => {}
            }
            if language(&name).is_some() && !tools_own(&name) && !is_test(&path) {
                if tree.source.len() < MAX_FILES { tree.source.push(path) } else { tree.cut = true }
            }
        }
    }
    tree.source.sort();
    tree.manifests.sort();
    tree
}

/// Whether a file lists libraries or path names, and whether it's one that is read.
fn manifest(path: &str, name: &str) -> Option<bool> {
    let read = matches!(name, "package.json" | "Cargo.toml" | "pyproject.toml" | "Pipfile" | "composer.json" | "jsconfig.json")
        || path.ends_with("Packages/manifest.json")
        || (name.starts_with("tsconfig") && name.ends_with(".json"))
        || requirements(name);
    let unread =
        matches!(name, "go.mod" | "pom.xml" | "build.gradle" | "build.gradle.kts" | "Gemfile" | "pubspec.yaml" | "Package.swift" | "mix.exs" | "Podfile")
            || name.ends_with(".csproj");
    if read { Some(true) } else { unread.then_some(false) }
}

fn requirements(name: &str) -> bool {
    name.starts_with("requirements") && name.ends_with(".txt")
}

// ---------------------------------------------------------------------------------------------
// Libraries and names

/// Another name for a folder of the project's own (`@/*` for `src/*`), where it holds.
struct Alias {
    /// The folder whose files may use it.
    scope: String,
    pattern: String,
    targets: Vec<String>,
}

struct Crate {
    /// As code names it, with `_`.
    name: String,
    dir: String,
}

/// What names in the code stand for.
struct World<'a> {
    tree: &'a Tree,
    aliases: Vec<Alias>,
    /// The project's own packages: name, folder.
    packages: Vec<(String, String)>,
    /// Folders with a package.json, the deepest first.
    package_dirs: Vec<String>,
    crates: Vec<Crate>,
    libraries: Vec<Library>,
}

/// `path` is `dir` or inside it, both from the app's folder (`""` is that folder).
fn within(dir: &str, path: &str) -> bool {
    dir.is_empty() || path == dir || path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

fn joined(dir: &str, rest: &str) -> String {
    match (dir.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_string(),
        (_, true) => dir.to_string(),
        _ => format!("{dir}/{rest}"),
    }
}

impl<'a> World<'a> {
    fn new(app: &Path, tree: &'a Tree) -> World<'a> {
        let mut w = World { tree, aliases: Vec::new(), packages: Vec::new(), package_dirs: Vec::new(), crates: Vec::new(), libraries: Vec::new() };
        let mut wanted: BTreeSet<Library> = BTreeSet::new();
        for m in &tree.manifests {
            let Ok(text) = std::fs::read_to_string(m.split('/').fold(app.to_path_buf(), |p, part| p.join(part))) else { continue };
            let (dir, name) = (dir_of(m).to_string(), m.rsplit('/').next().unwrap_or(m));
            let libraries = match name {
                "package.json" => w.package_json(&dir, &text),
                "composer.json" | "manifest.json" => json_libraries(&text),
                "Cargo.toml" => w.cargo_toml(&dir, &text),
                "pyproject.toml" | "Pipfile" => python_libraries(&text),
                n if requirements(n) => requirement_lines(n, &text),
                _ => {
                    w.path_names(&dir, &text);
                    Vec::new()
                }
            };
            wanted.extend(libraries.into_iter().map(|name| Library { name, manifest: m.clone() }));
        }
        // The project's own packages and crates are its parts, not libraries.
        w.libraries = wanted
            .into_iter()
            .filter(|l| !w.packages.iter().any(|(n, _)| *n == l.name) && !w.crates.iter().any(|c| c.name == l.name.replace('-', "_")))
            .collect();
        // The deepest folder speaks first.
        w.aliases.sort_by_key(|a| std::cmp::Reverse(a.scope.len()));
        w.package_dirs.sort_by_key(|d| std::cmp::Reverse(d.len()));
        w.crates.sort_by_key(|c| std::cmp::Reverse(c.dir.len()));
        w
    }

    fn package_json(&mut self, dir: &str, text: &str) -> Vec<String> {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return Vec::new() };
        self.package_dirs.push(dir.to_string());
        if let Some(name) = v.get("name").and_then(Value::as_str) {
            self.packages.push((name.to_string(), dir.to_string()));
        }
        for (pattern, to) in v.get("imports").and_then(Value::as_object).into_iter().flatten() {
            let mut targets = Vec::new();
            strings_in(to, &mut targets);
            self.alias(dir, dir, pattern, &targets);
        }
        ["dependencies", "optionalDependencies", "peerDependencies"]
            .iter()
            .filter_map(|k| v.get(k)?.as_object())
            .flatten()
            .filter(|(name, from)| {
                let from = from.as_str().unwrap_or_default();
                !name.starts_with("@types/") && !["workspace:", "file:", "link:", "portal:"].iter().any(|p| from.starts_with(p))
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The names a tsconfig.json or jsconfig.json gives to folders (`paths`, `baseUrl`).
    fn path_names(&mut self, dir: &str, text: &str) {
        let Ok(v) = jsonc::parse(text, false).map(|d| d.to_value()) else { return };
        let Some(options) = v.get("compilerOptions") else { return };
        let base_url = options.get("baseUrl").and_then(Value::as_str);
        let Some(base) = join_rel(dir, base_url.unwrap_or(".")) else { return };
        for (pattern, to) in options.get("paths").and_then(Value::as_object).into_iter().flatten() {
            let mut targets = Vec::new();
            strings_in(to, &mut targets);
            self.alias(dir, &base, pattern, &targets);
        }
        if base_url.is_some() {
            self.alias(dir, &base, "*", &["*".to_string()]);
        }
    }

    fn alias(&mut self, scope: &str, base: &str, pattern: &str, targets: &[String]) {
        let targets: Vec<String> = targets.iter().filter_map(|t| join_rel(base, t)).collect();
        if !targets.is_empty() {
            self.aliases.push(Alias { scope: scope.to_string(), pattern: pattern.to_string(), targets });
        }
    }

    fn cargo_toml(&mut self, dir: &str, text: &str) -> Vec<String> {
        let Ok(v) = text.parse::<toml::Table>() else { return Vec::new() };
        let table = |t: &toml::Table, k: &str| t.get(k).and_then(toml::Value::as_table).cloned();
        if let Some(package) = table(&v, "package") {
            let lib = table(&v, "lib").and_then(|l| l.get("name")?.as_str().map(str::to_string));
            if let Some(name) = lib.or_else(|| package.get("name")?.as_str().map(str::to_string)) {
                self.crates.push(Crate { name: name.replace('-', "_"), dir: dir.to_string() });
            }
        }
        let mut lists: Vec<toml::Table> = table(&v, "dependencies").into_iter().collect();
        lists.extend(table(&v, "workspace").and_then(|w| table(&w, "dependencies")));
        for (_, t) in table(&v, "target").into_iter().flatten() {
            lists.extend(t.as_table().and_then(|t| table(t, "dependencies")));
        }
        lists
            .iter()
            .flatten()
            // `workspace = true` is asked for, with where it comes from, in the workspace's own list.
            .filter(|(_, d)| d.get("path").is_none() && d.get("workspace").is_none())
            .map(|(key, d)| d.get("package").and_then(toml::Value::as_str).unwrap_or(key).to_string())
            .collect()
    }

    // --- JavaScript and TypeScript

    /// The file an import path without its extension, or of a folder, means.
    fn script_at(&self, base: &str) -> Option<String> {
        const EXTENSIONS: [&str; 11] = ["ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs", "vue", "svelte", "astro"];
        let found = |p: String| self.tree.find(&p);
        found(base.to_string())
            .or_else(|| EXTENSIONS.iter().find_map(|e| found(format!("{base}.{e}"))))
            // TypeScript names the file it becomes: `./cart.js` for cart.ts.
            .or_else(|| {
                let (stem, e) = base.rsplit_once('.')?;
                let e = match e {
                    "js" => ["ts", "tsx"].as_slice(),
                    "jsx" => &["tsx"],
                    "mjs" => &["mts"],
                    "cjs" => &["cts"],
                    _ => return None,
                };
                e.iter().find_map(|e| found(format!("{stem}.{e}")))
            })
            .or_else(|| EXTENSIONS.iter().find_map(|e| found(joined(base, &format!("index.{e}")))))
    }

    /// The project's own file that `file` means by `spec`; none for a library.
    fn script_target(&self, file: &str, spec: &str) -> Option<String> {
        let spec = spec.split('?').next().unwrap_or(spec);
        if spec.starts_with('.') {
            let base = join_rel(dir_of(file), spec)?;
            return Some(self.script_at(&base).unwrap_or(base));
        }
        let package = self.package_dirs.iter().find(|d| within(d, file)).cloned().unwrap_or_default();
        if let Some(rest) = spec.strip_prefix('/') {
            return self.script_at(&joined(&package, rest));
        }
        let named = self.aliases.iter().filter(|a| within(&a.scope, file)).find_map(|a| a.targets_of(spec).iter().find_map(|t| self.script_at(t)));
        if named.is_some() {
            return named;
        }
        let name = package_name(spec);
        if let Some((_, dir)) = self.packages.iter().find(|(n, _)| *n == name) {
            let rest = spec.strip_prefix(name.as_str()).unwrap_or_default().trim_start_matches('/');
            return ["", "src"].iter().find_map(|under| self.script_at(&joined(&joined(dir, under), rest))).or_else(|| Some(joined(dir, "package.json")));
        }
        // What build tools are most often told these mean, when no tsconfig says it.
        let rest = spec.strip_prefix("@/").or_else(|| spec.strip_prefix("~/"))?;
        ["src", ""].iter().find_map(|under| self.script_at(&joined(&joined(&package, under), rest)))
    }

    fn script_uses(&self, file: &str, text: &str) -> Vec<Use> {
        let facts = product_craft_js::analyze(file, text, &product_craft_js::Limits::default()).facts;
        facts
            .imports
            .iter()
            .filter(|i| i.literal)
            .filter_map(|i| Some(Use { from: file.to_string(), line: i.line, to: self.script_target(file, &i.specifier)? }))
            .collect()
    }

    // --- Rust

    /// The file of the module `path` under the crate folder `root`.
    fn rust_module(&self, root: &str, path: &[String]) -> Option<String> {
        let base = joined(root, &path.join("/"));
        self.tree.exactly(&format!("{base}.rs")).or_else(|| self.tree.exactly(&format!("{base}/mod.rs")))
    }

    /// The file an item's path leads to: its module's, or the crate's first file.
    fn rust_item(&self, root: &str, path: &[String]) -> Option<String> {
        (1..=path.len())
            .rev()
            .find_map(|n| self.rust_module(root, path.get(..n)?))
            .or_else(|| ["lib.rs", "main.rs"].iter().find_map(|n| self.tree.exactly(&joined(root, n))))
    }

    /// Where the crate `file` belongs to keeps its modules, and `file`'s own module path in it.
    fn rust_place(&self, file: &str) -> (String, Vec<String>) {
        let dir = self.crates.iter().find(|c| within(&c.dir, file)).map(|c| c.dir.clone()).unwrap_or_default();
        let rest = file.strip_prefix(dir.as_str()).unwrap_or(file).trim_start_matches('/');
        let mut names: Vec<String> = rest.trim_end_matches(".rs").split('/').map(String::from).collect();
        let mut root = dir;
        let mut under = |names: &mut Vec<String>| {
            let first = names.remove(0);
            root = joined(&root, &first);
        };
        let first = names.first().map(String::as_str).unwrap_or_default();
        if names.len() > 1 && matches!(first, "src" | "examples") {
            let binary = first == "examples" || (first == "src" && names.get(1).is_some_and(|n| n == "bin"));
            under(&mut names);
            if binary && names.len() > 1 && names.first().is_some_and(|n| n == "bin") {
                under(&mut names);
            }
            if binary {
                // Each one is a program of its own: a file, or a folder with a main.rs.
                if names.len() > 1 {
                    under(&mut names);
                } else {
                    names.clear();
                }
            }
        }
        if names.last().is_some_and(|n| n == "mod" || (names.len() == 1 && (n == "lib" || n == "main"))) {
            names.pop();
        }
        (root, names)
    }

    fn rust_uses(&self, file: &str, text: &str) -> Vec<Use> {
        let (root, own) = self.rust_place(file);
        let mut out = Vec::new();
        for (line, inline, path) in rust_paths(&blank_rust(text)) {
            let mut here = own.clone();
            here.extend(inline);
            let mut names = path.as_slice();
            let mut at = match names.first().map(String::as_str) {
                Some("crate") => Some((root.clone(), Vec::new())),
                Some("self") => Some((root.clone(), here.clone())),
                Some("super") => {
                    here.pop();
                    while names.get(1).is_some_and(|n| n == "super") {
                        names = names.get(1..).unwrap_or_default();
                        here.pop();
                    }
                    Some((root.clone(), here.clone()))
                }
                Some(first) => {
                    let other = self.crates.iter().find(|c| c.name == first).map(|c| (joined(&c.dir, "src"), Vec::new()));
                    // A module declared here can be named without `self::`.
                    let child: Vec<String> = here.iter().cloned().chain([first.to_string()]).collect();
                    other.or_else(|| self.rust_module(&root, &child).map(|_| (root.clone(), child)))
                }
                None => None,
            };
            if let Some((_, module)) = &mut at {
                module.extend(names.iter().skip(1).cloned());
            }
            let Some((root, module)) = at else { continue };
            if let Some(to) = self.rust_item(&root, &module).filter(|to| to != file) {
                out.push(Use { from: file.to_string(), line, to });
            }
        }
        out
    }

    // --- Python

    fn python_module(&self, root: &str, path: &[&str]) -> Option<String> {
        (1..=path.len()).rev().find_map(|n| {
            let base = joined(root, &path.get(..n)?.join("/"));
            self.tree
                .exactly(&format!("{base}.py"))
                .or_else(|| self.tree.exactly(&format!("{base}/__init__.py")))
                .or_else(|| (n == path.len() && self.tree.dirs.contains(&base)).then_some(base))
        })
    }

    fn python_uses(&self, file: &str, text: &str) -> Vec<Use> {
        let mut out = Vec::new();
        for (line, up, module) in python_imports(&blank_python(text)) {
            let path: Vec<&str> = module.split('.').filter(|p| !p.is_empty()).collect();
            let to = if up > 0 {
                let mut dir = dir_of(file);
                for _ in 1..up {
                    dir = dir_of(dir);
                }
                self.python_module(dir, &path).or_else(|| self.tree.exactly(&joined(dir, "__init__.py")))
            } else if path.first().is_some_and(|first| STANDARD_PYTHON.contains(first)) {
                None
            } else {
                // From the script's own folder up, as Python finds them, then src/.
                let mut roots = vec![dir_of(file)];
                while let Some(dir) = roots.last().copied().filter(|d| !d.is_empty()) {
                    roots.push(dir_of(dir));
                }
                roots.push("src");
                roots.iter().find_map(|root| self.python_module(root, &path))
            };
            if let Some(to) = to.filter(|to| to != file) {
                out.push(Use { from: file.to_string(), line, to });
            }
        }
        out
    }
}

impl Alias {
    /// The paths `spec` stands for, when it is this alias.
    fn targets_of(&self, spec: &str) -> Vec<String> {
        let filled = match self.pattern.split_once('*') {
            None => (self.pattern == spec).then_some(""),
            Some((before, after)) => spec.strip_prefix(before).and_then(|s| s.strip_suffix(after)),
        };
        filled.map(|rest| self.targets.iter().map(|t| t.replacen('*', rest, 1)).collect()).unwrap_or_default()
    }
}

/// Every text in a value (`["./src/*"]`, `{"default": "./src/*.js"}`).
fn strings_in(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|v| strings_in(v, out)),
        Value::Object(o) => o.values().for_each(|v| strings_in(v, out)),
        _ => {}
    }
}

/// The libraries of composer.json (`require`) and Unity's Packages/manifest.json (`dependencies`).
fn json_libraries(text: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    ["require", "dependencies"]
        .iter()
        .filter_map(|k| v.get(k)?.as_object())
        .flatten()
        .map(|(name, _)| name.clone())
        // The language itself, its extensions, and the parts of Unity every project has.
        .filter(|n| n != "php" && !n.starts_with("ext-") && !n.starts_with("com.unity.modules."))
        .collect()
}

/// The package a Python requirement names (`Flask[async]>=3; python_version>"3.9"`).
fn requirement(line: &str) -> Option<String> {
    let line = line.trim();
    let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c))).unwrap_or(line.len());
    line.get(..end).filter(|n| n.starts_with(|c: char| c.is_ascii_alphanumeric())).map(str::to_string)
}

fn requirement_lines(name: &str, text: &str) -> Vec<String> {
    if ["dev", "test", "lint", "docs"].iter().any(|w| name.contains(w)) {
        return Vec::new();
    }
    text.lines().filter(|l| !l.contains("://")).filter_map(requirement).collect()
}

fn python_libraries(text: &str) -> Vec<String> {
    let Ok(v) = text.parse::<toml::Table>() else { return Vec::new() };
    let keys = |t: Option<&toml::Value>| t.and_then(toml::Value::as_table).map(|t| t.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    if let Some(list) = v.get("project").and_then(|p| p.get("dependencies")?.as_array()) {
        out.extend(list.iter().filter_map(toml::Value::as_str).filter_map(requirement));
    }
    out.extend(keys(v.get("tool").and_then(|t| t.get("poetry")?.get("dependencies"))));
    out.extend(keys(v.get("packages")));
    out.retain(|n| n != "python");
    out
}

// ---------------------------------------------------------------------------------------------
// Uses

fn read_uses(app: &Path, tree: &Tree, world: &World<'_>) -> Vec<Use> {
    let next = AtomicUsize::new(0);
    let one = |file: &String| -> Vec<Use> {
        let path = file.split('/').fold(app.to_path_buf(), |p, part| p.join(part));
        if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_BYTES) {
            return Vec::new();
        }
        let Ok(bytes) = std::fs::read(&path) else { return Vec::new() };
        let text = String::from_utf8_lossy(&bytes);
        match language(file) {
            Some(Language::Script) => world.script_uses(file, &text),
            Some(Language::Component) => world.script_uses(file, &only_scripts(&text)),
            Some(Language::Rust) => world.rust_uses(file, &text),
            Some(Language::Python) => world.python_uses(file, &text),
            _ => Vec::new(),
        }
    };
    let readers = std::thread::available_parallelism().map_or(1, |n| n.get().min(READERS));
    std::thread::scope(|s| {
        let readers: Vec<_> = (0..readers)
            .map(|_| {
                s.spawn(|| {
                    let mut found = Vec::new();
                    while let Some(file) = tree.source.get(next.fetch_add(1, Ordering::Relaxed)) {
                        found.extend(one(file));
                    }
                    found
                })
            })
            .collect();
        readers.into_iter().filter_map(|r| r.join().ok()).flatten().collect()
    })
}

/// A component file with all but its scripts blanked, so each line keeps its number.
fn only_scripts(text: &str) -> String {
    let mut keep: Vec<(usize, usize)> = Vec::new();
    // Astro runs what stands between the first two `---` lines.
    if let Some(rest) = text.strip_prefix("---")
        && let Some(end) = rest.find("\n---")
    {
        keep.push((3, 3 + end));
    }
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(tag) = lower.get(from..).and_then(|t| t.find("<script")).map(|i| from + i) {
        let Some(start) = lower.get(tag..).and_then(|t| t.find('>')).map(|i| tag + i + 1) else { break };
        let end = lower.get(start..).and_then(|t| t.find("</script")).map_or(text.len(), |i| start + i);
        keep.push((start, end));
        from = end;
    }
    text.char_indices().map(|(i, c)| if c == '\n' || keep.iter().any(|(a, b)| (*a..*b).contains(&i)) { c } else { ' ' }).collect()
}

/// Rust source with its comments, strings and characters blanked, line for line.
fn blank_rust(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let blank = |out: &mut String, from: usize, to: usize| out.extend(c.iter().take(to).skip(from).map(|c| if *c == '\n' { '\n' } else { ' ' }));
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    while i < c.len() {
        let word_before = i > 0 && (at(i - 1).is_alphanumeric() || at(i - 1) == '_');
        let end = match at(i) {
            '/' if at(i + 1) == '/' => (i..c.len()).find(|&j| at(j) == '\n').unwrap_or(c.len()),
            '/' if at(i + 1) == '*' => {
                let (mut depth, mut j) = (1, i + 2);
                while j < c.len() && depth > 0 {
                    match (at(j), at(j + 1)) {
                        ('/', '*') => (depth, j) = (depth + 1, j + 2),
                        ('*', '/') => (depth, j) = (depth - 1, j + 2),
                        _ => j += 1,
                    }
                }
                j.min(c.len())
            }
            'r' if !word_before && matches!(at(i + 1), '"' | '#') => {
                let hashes = (i + 1..c.len()).take_while(|&j| at(j) == '#').count();
                if at(i + 1 + hashes) != '"' {
                    // `r#type`, a name.
                    i + 1
                } else {
                    let body = i + 2 + hashes;
                    (body..c.len()).find(|&j| at(j) == '"' && (1..=hashes).all(|h| at(j + h) == '#')).map_or(c.len(), |j| j + 1 + hashes)
                }
            }
            '"' => end_of_string(&c, i, '"'),
            '\'' if at(i + 1) == '\\' => end_of_string(&c, i, '\''),
            '\'' if at(i + 2) == '\'' => i + 3,
            _ => i,
        };
        if end > i + 1 || (end > i && at(i) != 'r') {
            blank(&mut out, i, end);
            i = end;
        } else {
            out.push(at(i));
            i += 1;
        }
    }
    out
}

/// Just past the string that starts at `from` with `quote`.
fn end_of_string(c: &[char], from: usize, quote: char) -> usize {
    let mut j = from + 1;
    while let Some(ch) = c.get(j) {
        match ch {
            '\\' => j += 2,
            ch if *ch == quote => return j + 1,
            _ => j += 1,
        }
    }
    c.len()
}

/// The paths in blanked Rust source: the line, the inline modules around it, and the path's names.
/// What only tests use (`#[cfg(test)]` on a module, a function or a `use`) is left out.
fn rust_paths(text: &str) -> Vec<(u32, Vec<String>, Vec<String>)> {
    /// A `{ … }` that matters: an inline module, or what only tests build.
    struct Scope {
        module: Option<String>,
        depth: u32,
        tests: bool,
    }
    let c: Vec<char> = text.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let named = |ch: char| ch.is_alphanumeric() || ch == '_';
    let word_at = |i: usize| -> (String, usize) {
        let end = (i..c.len()).find(|&j| !named(at(j))).unwrap_or(c.len());
        (c.iter().take(end).skip(i).collect(), end)
    };
    let after_space = |i: usize| (i..c.len()).find(|&j| !at(j).is_whitespace()).unwrap_or(c.len());
    let newlines = |from: usize, to: usize| u32::try_from((from..to).filter(|&j| at(j) == '\n').count()).unwrap_or(0);
    let mut out = Vec::new();
    let (mut i, mut line, mut depth, mut for_tests) = (0usize, 1u32, 0u32, false);
    let mut scopes: Vec<Scope> = Vec::new();
    while i < c.len() {
        let ch = at(i);
        let mut next = i + 1;
        if named(ch) {
            let (word, end) = word_at(i);
            next = end;
            let tests = for_tests || scopes.iter().any(|s| s.tests);
            let inside: Vec<String> = scopes.iter().filter_map(|s| s.module.clone()).collect();
            if word == "mod" {
                let (name, end) = word_at(after_space(end));
                let open = after_space(end);
                if at(open) == '{' {
                    depth += 1;
                    scopes.push(Scope { module: Some(name), depth, tests: std::mem::take(&mut for_tests) });
                    next = open + 1;
                }
            } else if word == "use" {
                next = (end..c.len()).find(|&j| at(j) == ';').unwrap_or(c.len());
                if !tests {
                    let tree: Vec<char> = c.iter().take(next).skip(end).copied().collect();
                    out.extend(use_tree(&tree).into_iter().map(|(offset, path)| (line + newlines(end, end + offset), inside.clone(), path)));
                }
            } else {
                let mut path = vec![word];
                while at(next) == ':' && at(next + 1) == ':' && named(at(next + 2)) {
                    let (word, end) = word_at(next + 2);
                    path.push(word);
                    next = end;
                }
                if path.len() > 1 && !tests {
                    out.push((line, inside, path));
                }
            }
        } else if ch == '#' && at(i + 1) == '[' {
            next = (i..c.len()).find(|&j| at(j) == ']').unwrap_or(c.len());
            let attribute: String = c.iter().take(next).skip(i).filter(|c| !c.is_whitespace()).collect();
            for_tests |= attribute.contains("cfg(test)") || attribute.contains("cfg(all(test");
        } else if ch == '{' {
            depth += 1;
            if std::mem::take(&mut for_tests) {
                scopes.push(Scope { module: None, depth, tests: true });
            }
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
            scopes.retain(|s| s.depth <= depth);
            for_tests = false;
        } else if matches!(ch, ';' | ',') {
            for_tests = false;
        }
        line += newlines(i, next);
        i = next;
    }
    out
}

/// The paths a `use` tree names (`crate::{a::{X, Y}, b as c}`), each with where it starts.
fn use_tree(c: &[char]) -> Vec<(usize, Vec<String>)> {
    let mut out = Vec::new();
    let mut prefix: Vec<String> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let (mut names, mut start): (Vec<String>, Option<usize>) = (Vec::new(), None);
    let mut i = 0;
    let mut skip_name = false;
    let mut flush = |prefix: &[String], names: &mut Vec<String>, start: &mut Option<usize>| {
        if !names.is_empty() {
            out.push((start.unwrap_or(0), prefix.iter().chain(names.iter()).cloned().collect()));
        }
        names.clear();
        *start = None;
    };
    while let Some(ch) = c.get(i) {
        if ch.is_alphanumeric() || *ch == '_' {
            let end = (i..c.len()).find(|&j| c.get(j).is_none_or(|c| !(c.is_alphanumeric() || *c == '_'))).unwrap_or(c.len());
            let word: String = c.iter().take(end).skip(i).collect();
            if word == "as" {
                skip_name = true;
            } else if !std::mem::take(&mut skip_name) {
                start.get_or_insert(i);
                names.push(word);
            }
            i = end;
            continue;
        }
        match ch {
            '{' => {
                open.push(prefix.len());
                prefix.append(&mut names);
                start = None;
            }
            ',' => flush(&prefix, &mut names, &mut start),
            '}' => {
                flush(&prefix, &mut names, &mut start);
                prefix.truncate(open.pop().unwrap_or(0));
            }
            _ => {}
        }
        i += 1;
    }
    flush(&prefix, &mut names, &mut start);
    out
}

/// Python source with its comments and strings blanked, line for line.
fn blank_python(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < c.len() {
        let end = match at(i) {
            '#' => (i..c.len()).find(|&j| at(j) == '\n').unwrap_or(c.len()),
            q @ ('"' | '\'') if at(i + 1) == q && at(i + 2) == q => {
                let mut j = i + 3;
                while j < c.len() && !(at(j) == q && at(j + 1) == q && at(j + 2) == q) {
                    j += if at(j) == '\\' { 2 } else { 1 };
                }
                (j + 3).min(c.len())
            }
            q @ ('"' | '\'') => {
                // An unclosed one ends with its line.
                let line = (i..c.len()).find(|&j| at(j) == '\n' && at(j - 1) != '\\').unwrap_or(c.len());
                end_of_string(&c, i, q).min(line)
            }
            _ => i,
        };
        if end > i {
            out.extend(c.iter().take(end).skip(i).map(|c| if *c == '\n' { '\n' } else { ' ' }));
            i = end;
        } else {
            out.push(at(i));
            i += 1;
        }
    }
    out
}

/// The imports in blanked Python source: the line, how many dots lead, and the module (with each
/// imported name, which may be a module of its own).
fn python_imports(text: &str) -> Vec<(u32, usize, String)> {
    let mut out = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((n, first)) = lines.next() {
        let head = first.trim_start();
        if !(head.starts_with("import ") || head.starts_with("from ")) {
            continue;
        }
        let mut statement = first.trim().to_string();
        while (statement.ends_with('\\') || statement.matches('(').count() > statement.matches(')').count())
            && let Some((_, more)) = lines.next()
        {
            statement = format!("{} {}", statement.trim_end_matches('\\'), more.trim());
        }
        let line = u32::try_from(n + 1).unwrap_or(u32::MAX);
        // `;` may put another statement on the line; the first is the import.
        let statement = statement.split(';').next().unwrap_or_default();
        let names = |list: &str| -> Vec<String> {
            list.split(',')
                .filter_map(|n| n.trim_matches(|c: char| c.is_whitespace() || "()".contains(c)).split_whitespace().next().map(String::from))
                .collect()
        };
        if let Some(list) = statement.strip_prefix("import ") {
            out.extend(names(list).into_iter().map(|m| (line, 0, m)));
        } else if let Some((module, list)) = statement.strip_prefix("from ").and_then(|s| s.split_once(" import ")) {
            let module = module.trim();
            let dots = module.chars().take_while(|c| *c == '.').count();
            let module = module.trim_start_matches('.').trim();
            for name in names(list) {
                out.push((line, dots, if name == "*" { module.to_string() } else { format!("{module}.{name}") }));
            }
        }
    }
    out
}

/// Python's own modules, which a project's folder of the same name doesn't replace.
const STANDARD_PYTHON: &[&str] = &[
    "__future__",
    "__main__",
    "abc",
    "argparse",
    "array",
    "ast",
    "asyncio",
    "base64",
    "bisect",
    "builtins",
    "bz2",
    "calendar",
    "cmd",
    "code",
    "codecs",
    "collections",
    "colorsys",
    "concurrent",
    "configparser",
    "contextlib",
    "copy",
    "csv",
    "ctypes",
    "curses",
    "dataclasses",
    "datetime",
    "dbm",
    "decimal",
    "difflib",
    "dis",
    "email",
    "enum",
    "errno",
    "faulthandler",
    "filecmp",
    "fileinput",
    "fnmatch",
    "fractions",
    "ftplib",
    "functools",
    "gc",
    "getopt",
    "getpass",
    "gettext",
    "glob",
    "graphlib",
    "gzip",
    "hashlib",
    "heapq",
    "hmac",
    "html",
    "http",
    "imaplib",
    "importlib",
    "inspect",
    "io",
    "ipaddress",
    "itertools",
    "json",
    "keyword",
    "linecache",
    "locale",
    "logging",
    "lzma",
    "mailbox",
    "marshal",
    "math",
    "mimetypes",
    "mmap",
    "multiprocessing",
    "netrc",
    "numbers",
    "operator",
    "os",
    "pathlib",
    "pdb",
    "pickle",
    "pkgutil",
    "platform",
    "plistlib",
    "poplib",
    "posixpath",
    "pprint",
    "profile",
    "pstats",
    "queue",
    "random",
    "re",
    "readline",
    "reprlib",
    "resource",
    "sched",
    "secrets",
    "select",
    "selectors",
    "shelve",
    "shlex",
    "shutil",
    "signal",
    "site",
    "smtplib",
    "socket",
    "socketserver",
    "sqlite3",
    "ssl",
    "stat",
    "statistics",
    "string",
    "struct",
    "subprocess",
    "symtable",
    "sys",
    "sysconfig",
    "tarfile",
    "tempfile",
    "textwrap",
    "threading",
    "time",
    "timeit",
    "tkinter",
    "token",
    "tokenize",
    "tomllib",
    "trace",
    "traceback",
    "tracemalloc",
    "turtle",
    "types",
    "typing",
    "unicodedata",
    "unittest",
    "urllib",
    "uuid",
    "venv",
    "warnings",
    "wave",
    "weakref",
    "webbrowser",
    "winreg",
    "wsgiref",
    "xml",
    "xmlrpc",
    "zipapp",
    "zipfile",
    "zipimport",
    "zlib",
    "zoneinfo",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let p = d.path().join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        d
    }

    fn uses(code: &Code) -> Vec<String> {
        code.uses.iter().map(|u| format!("{}:{} {}", u.from, u.line, u.to)).collect()
    }

    #[test]
    fn scripts_are_followed_through_folders_other_names_and_packages() {
        let d = project(&[
            ("package.json", r#"{"name":"shop","dependencies":{"react":"19","@shop/ui":"workspace:*"},"devDependencies":{"vite":"7"}}"#),
            ("tsconfig.json", "{\n // our names\n \"compilerOptions\": {\"paths\": {\"@data/*\": [\"./src/data/*\"]}},\n}"),
            ("packages/ui/package.json", r#"{"name":"@shop/ui","dependencies":{"clsx":"2"}}"#),
            ("packages/ui/src/index.ts", "export const Button = 1;"),
            (
                "src/ui/Cart.tsx",
                "import { useState } from 'react';\n// import x from '../data/fake'\nimport { load } from '@data/api';\nimport { Button } from '@shop/ui';\nexport const C = () => import('../domain');\n",
            ),
            (
                "src/ui/Page.vue",
                "<template>\n  <Cart />\n</template>\n<script setup lang=\"ts\">\nimport Cart from './Cart';\nimport '@/data/api';\n</script>\n",
            ),
            ("src/data/api.ts", "import { price } from '../domain/index.js';\nexport const load = price;"),
            ("src/domain/index.ts", "export const price = 1;"),
            ("src/ui/Cart.test.tsx", "import '../data/api';"),
            ("vite.config.ts", "import './src/data/api';"),
        ]);
        let code = read(d.path(), &|_| false);
        assert_eq!(
            uses(&code),
            [
                "src/data/api.ts:1 src/domain/index.ts",
                "src/ui/Cart.tsx:3 src/data/api.ts",
                "src/ui/Cart.tsx:4 packages/ui/src/index.ts",
                "src/ui/Cart.tsx:5 src/domain/index.ts",
                "src/ui/Page.vue:5 src/ui/Cart.tsx",
                "src/ui/Page.vue:6 src/data/api.ts",
            ],
            "a test, a tool's file and a comment use nothing"
        );
        let libraries: Vec<&str> = code.libraries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(libraries, ["clsx", "react"], "ours and the tools aside");
    }

    #[test]
    fn rust_paths_are_followed_from_use_lines_and_inline_and_tests_are_left_out() {
        let d = project(&[
            (
                "Cargo.toml",
                "[package]\nname = \"game\"\n[dependencies]\nserde = \"1\"\nrules = { path = \"crates/rules\" }\n[dev-dependencies]\ntempfile = \"3\"\n",
            ),
            ("crates/rules/Cargo.toml", "[package]\nname = \"rules\"\n"),
            ("crates/rules/src/lib.rs", "pub mod dice;\n"),
            ("crates/rules/src/dice.rs", "pub fn roll() {}\n"),
            ("src/main.rs", "mod data;\nmod ui;\nfn main() {\n    ui::menu::show();\n}\n"),
            ("src/data/mod.rs", "pub mod save;\n"),
            ("src/data/save.rs", "pub struct Save;\n"),
            ("src/ui/mod.rs", "pub mod menu;\n"),
            (
                "src/ui/menu.rs",
                "//! use crate::data::Old;\nuse crate::{\n    data::save::Save,\n    ui,\n};\npub fn show() {\n    let s = \"crate::data::x\";\n    let c = 'a';\n    rules::dice::roll();\n}\nmod inner {\n    use super::show;\n}\n#[cfg(test)]\nmod tests {\n    use crate::data::save::Save;\n}\n#[cfg(test)]\nfn fake() {\n    crate::data::save::Save;\n}\nfn last() {\n    Menu::new();\n    super::super::data::save::new();\n}\n",
            ),
        ]);
        let code = read(d.path(), &|_| false);
        assert_eq!(
            uses(&code),
            [
                "src/main.rs:4 src/ui/menu.rs",
                "src/ui/menu.rs:3 src/data/save.rs",
                "src/ui/menu.rs:4 src/ui/mod.rs",
                "src/ui/menu.rs:9 crates/rules/src/dice.rs",
                "src/ui/menu.rs:24 src/data/save.rs"
            ]
        );
        assert_eq!(code.libraries.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["serde"]);
    }

    #[test]
    fn python_imports_are_followed_and_its_own_modules_are_not_ours() {
        let d = project(&[
            (
                "pyproject.toml",
                "[project]\nname = \"shop\"\ndependencies = [\"fastapi[all]>=0.1\", \"SQLAlchemy ; python_version > '3'\"]\n[dependency-groups]\ndev = [\"ruff\"]\n",
            ),
            (
                "backend/app/main.py",
                "import logging\nfrom app.core import config\nfrom .data import (\n    store,\n)\ntext = '''\nimport app.core.secret\n'''\n",
            ),
            ("backend/app/core/config.py", "x = 1\n"),
            ("backend/app/core/secret.py", "x = 1\n"),
            ("backend/app/data/store.py", "from ..core.config import x  # from ..main import y\n"),
            ("backend/app/logging/__init__.py", ""),
        ]);
        let code = read(d.path(), &|_| false);
        assert_eq!(
            uses(&code),
            [
                "backend/app/data/store.py:1 backend/app/core/config.py",
                "backend/app/main.py:2 backend/app/core/config.py",
                "backend/app/main.py:3 backend/app/data/store.py",
            ]
        );
        assert_eq!(code.libraries.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["SQLAlchemy", "fastapi"]);
    }

    #[test]
    fn what_a_build_makes_is_left_out_and_what_cannot_be_read_is_said() {
        let d = project(&[
            (".gitignore", "generated/\n"),
            ("generated/a.ts", ""),
            ("dist/app.js", ""),
            ("node_modules/x/index.js", ""),
            ("docs/example.ts", ""),
            ("inbox/tool.py", ""),
            ("Assets/Scripts/Player.cs", "using UnityEngine;"),
            ("Assets/Scripts/Enemy.cs", ""),
            ("Packages/manifest.json", r#"{"dependencies":{"com.unity.modules.ui":"1","com.unity.cinemachine":"3"}}"#),
            ("index.html", ""),
            ("server/go.mod", "module x"),
        ]);
        let code = read(d.path(), &|name| name == "inbox");
        assert_eq!(code.files, ["Assets/Scripts/Enemy.cs", "Assets/Scripts/Player.cs"]);
        assert_eq!((code.other_languages, code.other_manifests), (vec!["C# (2 files)".to_string()], vec!["server/go.mod".to_string()]));
        assert_eq!(code.libraries.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["com.unity.cinemachine"]);
    }
}
