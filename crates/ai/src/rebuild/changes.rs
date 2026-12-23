//! What a feature's build changed. The app's files are kept as they were before its first builder
//! turn, in the project's inbox, until the feature is built and its review passed. What they are
//! now is held against that, so a review reads the whole change, however many attempts it took and
//! whether or not the project uses git.

use super::*;
use product_craft_engine::architecture;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Where the files are kept, one record per feature, under the project's inbox.
const BEFORE_DIR: &str = "before";
/// A larger file, or one past this much in all, is known by its size and time alone.
const FILE_BYTES: u64 = 512 * 1024;
const ALL_BYTES: u64 = 32 * 1024 * 1024;
/// Most characters of changes one review is given, and most of one file that isn't code.
const SHOWN: usize = 400_000;
const DATA_SHOWN: usize = 20_000;
/// A changed file of up to this many lines is shown whole; a longer one around its changes.
const WHOLE: usize = 400;
/// Lines shown on each side of a change in a longer file.
const AROUND: usize = 20;
/// Most pairs of equal lines held against each other; two files with more are shown as rewritten.
const MOST_PAIRS: usize = 4_000_000;

/// A file as it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kept {
    Text(String),
    /// Not text, too large to keep, or named only ([`named_only`]).
    Other {
        size: u64,
        modified: u64,
    },
}

type Files = BTreeMap<String, Kept>;

/// What is kept of a feature until it is built and read.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    /// Every AI that worked on it, by its name in Settings: another one has to read it.
    builders: Vec<String>,
    /// The app as it was before the first of them began.
    before: Files,
}

/// What a build changed, as a reviewer reads it.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Changes {
    /// The AIs that worked on it.
    pub builders: Vec<String>,
    /// Every file that changed, from the app's folder.
    pub files: Vec<String>,
    /// Their changes, line by line, numbered.
    pub text: String,
    /// Code there was no room for in `text`: a reading without it isn't a whole one.
    pub no_room: Vec<String>,
}

/// Files a review only names: what a package manager writes, and keys and secrets, which aren't
/// copied and go to no other AI.
fn named_only(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    matches!(ext, "lock" | "lockb" | "pem" | "key" | "p12" | "pfx" | "keystore" | "jks")
        || matches!(name.as_str(), "package-lock.json" | "pnpm-lock.yaml" | "go.sum" | ".npmrc" | ".netrc")
        || name.starts_with(".env")
}

fn path_in(app: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(app.to_path_buf(), |p, part| p.join(part))
}

/// The app's files as they are now.
fn now(ws: &Workspace) -> Files {
    let app = ws.app_dir();
    let mut room = ALL_BYTES;
    let read = |rel: String| {
        let path = path_in(&app, &rel);
        let meta = std::fs::metadata(&path).ok()?;
        let size = meta.len();
        let text = || std::fs::read(&path).ok().and_then(|b| String::from_utf8(b).ok()).filter(|t| !t.contains('\0'));
        let kept = match (size <= FILE_BYTES.min(room) && !named_only(&rel)).then(text).flatten() {
            Some(text) => {
                room -= size.min(room);
                Kept::Text(text)
            }
            None => {
                let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                Kept::Other { size, modified }
            }
        };
        Some((rel, kept))
    };
    architecture::files(ws).into_iter().filter_map(read).collect()
}

fn record_of(ws: &Workspace, slug: &str) -> PathBuf {
    ws.inbox_dir().join(BEFORE_DIR).join(format!("{slug}.json"))
}

fn load(path: &Path) -> Option<Record> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).inspect_err(|e| log::warn!("{} can't be read: {e}", path.display())).ok()
}

fn save(path: &Path, record: &Record) -> Result<(), ToolError> {
    let bytes = serde_json::to_vec(record).map_err(|e| ToolError::internal(e.to_string()))?;
    product_craft_platform::write_atomic(path, &bytes)
}

/// `builder` begins to work on `slug`: the app is kept as it is now. An earlier attempt at the
/// feature kept it already, and that stays, so what the attempts changed together is read.
pub(super) fn start(ws: &Workspace, slug: &str, builder: &str) -> Result<(), ToolError> {
    let path = record_of(ws, slug);
    if path.is_file() { goes_on(ws, slug, builder) } else { save(&path, &Record { builders: vec![builder.to_string()], before: now(ws) }) }
}

/// `builder` goes on with what an earlier run began. What the app was before that is kept, or
/// nobody can tell any more.
pub(super) fn goes_on(ws: &Workspace, slug: &str, builder: &str) -> Result<(), ToolError> {
    let path = record_of(ws, slug);
    match load(&path) {
        Some(mut record) if !record.builders.iter().any(|b| b == builder) => {
            record.builders.push(builder.to_string());
            save(&path, &record)
        }
        _ => Ok(()),
    }
}

/// What changed since [`start`]; `None` when what the app was then isn't kept.
pub(super) fn since_start(ws: &Workspace, slug: &str) -> Option<Changes> {
    let record = load(&record_of(ws, slug))?;
    Some(Changes { builders: record.builders, ..describe(&record.before, &now(ws)) })
}

/// `slug` is built and read. What it changed isn't part of another unfinished feature's change:
/// only what that one's own attempts did is left for its review.
pub(super) fn finish(ws: &Workspace, slug: &str) {
    let own = record_of(ws, slug);
    let Some(Record { before, .. }) = load(&own) else { return };
    let after = now(ws);
    let changed: Vec<&String> = before.keys().chain(after.keys()).filter(|p| before.get(*p) != after.get(*p)).collect::<BTreeSet<_>>().into_iter().collect();
    let others = std::fs::read_dir(ws.inbox_dir().join(BEFORE_DIR)).into_iter().flatten().flatten().map(|e| e.path());
    for path in others.filter(|p| *p != own && p.extension().is_some_and(|x| x == "json")) {
        let Some(mut kept) = load(&path) else { continue };
        for file in &changed {
            if kept.before.get(*file) == before.get(*file) {
                match after.get(*file) {
                    Some(new) => kept.before.insert((*file).clone(), new.clone()),
                    None => kept.before.remove(*file),
                };
            }
        }
        if let Err(e) = save(&path, &kept) {
            log::warn!("{} wasn't brought up to date: {}", path.display(), e.message);
        }
    }
    if let Err(e) = std::fs::remove_file(&own) {
        log::warn!("{} wasn't removed: {e}", own.display());
    }
}

fn describe(before: &Files, after: &Files) -> Changes {
    let mut paths: Vec<&String> = before.keys().chain(after.keys()).filter(|p| before.get(*p) != after.get(*p)).collect::<BTreeSet<_>>().into_iter().collect();
    // Code first: what there's no room for is then the least of it.
    paths.sort_by_key(|p| !architecture::code::is_code(p));
    let mut out = Changes::default();
    for path in paths {
        let code = architecture::code::is_code(path);
        let shown = match (before.get(path), after.get(path)) {
            (_, None) => "removed\n".to_string(),
            (old, Some(Kept::Text(new))) => {
                let (how, old) = match old {
                    None => ("new", ""),
                    Some(Kept::Text(old)) => ("changed", old.as_str()),
                    Some(Kept::Other { .. }) => ("changed: what it was isn't kept", ""),
                };
                let lines = render(&compare(old, new));
                let cut = if code { None } else { lines.char_indices().nth(DATA_SHOWN).map(|(at, _)| at) };
                match cut.and_then(|at| lines.get(..at)) {
                    Some(start) => format!("{how}\n{start}\n… (the rest isn't shown: it isn't code)\n"),
                    None => format!("{how}\n{lines}"),
                }
            }
            (old, Some(Kept::Other { size, .. })) => format!("{}, not shown ({size} bytes)\n", if old.is_none() { "new" } else { "changed" }),
        };
        out.files.push(path.clone());
        if out.text.len() + shown.len() <= SHOWN {
            let _ = writeln!(out.text, "=== {path}: {shown}");
        } else if code {
            out.no_room.push(path.clone());
        } else {
            let _ = writeln!(out.text, "=== {path}: changed, not shown\n");
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Same,
    New,
    Gone,
}

/// `new` against `old`, line by line, in order.
fn compare<'a>(old: &'a str, new: &'a str) -> Vec<(Mark, &'a str)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a.iter().skip(start).rev().zip(b.iter().skip(start).rev()).take_while(|(x, y)| x == y).count();
    let (mid_a, mid_b) = (a.get(start..a.len() - end).unwrap_or_default(), b.get(start..b.len() - end).unwrap_or_default());
    let same = |lines: &[&'a str]| lines.iter().map(|l| (Mark::Same, *l)).collect::<Vec<_>>();
    let mut out = same(b.get(..start).unwrap_or_default());
    let (mut i, mut j) = (0, 0);
    for (x, y) in common(mid_a, mid_b).into_iter().chain([(mid_a.len(), mid_b.len())]) {
        out.extend(mid_a.get(i..x).unwrap_or_default().iter().map(|l| (Mark::Gone, *l)));
        out.extend(mid_b.get(j..y).unwrap_or_default().iter().map(|l| (Mark::New, *l)));
        out.extend(mid_b.get(y).map(|l| (Mark::Same, *l)));
        (i, j) = (x + 1, y + 1);
    }
    out.extend(same(b.get(b.len() - end..).unwrap_or_default()));
    out
}

/// The longest run of lines both have in the same order, as positions in each. It joins the pairs
/// of equal lines, keeping for each length the run that ends earliest in `b`.
fn common(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let mut places: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, line) in b.iter().enumerate() {
        places.entry(line).or_default().push(j);
    }
    if a.iter().filter_map(|l| places.get(l)).map(Vec::len).sum::<usize>() > MOST_PAIRS {
        return Vec::new();
    }
    struct Link {
        at: (usize, usize),
        before: Option<usize>,
    }
    let mut links: Vec<Link> = Vec::new();
    let mut ends: Vec<usize> = Vec::new();
    for (i, line) in a.iter().enumerate() {
        for &j in places.get(line).into_iter().flatten().rev() {
            let length = ends.partition_point(|&l| links.get(l).is_some_and(|l| l.at.1 < j));
            links.push(Link { at: (i, j), before: length.checked_sub(1).and_then(|l| ends.get(l)).copied() });
            match ends.get_mut(length) {
                Some(end) => *end = links.len() - 1,
                None => ends.push(links.len() - 1),
            }
        }
    }
    let mut out = Vec::new();
    let mut next = ends.last().copied();
    while let Some(link) = next.and_then(|l| links.get(l)) {
        out.push(link.at);
        next = link.before;
    }
    out.reverse();
    out
}

/// The lines with their numbers in the file as it is now: `+` new, `-` gone. A long file is shown
/// around what changed, with `…` for what is left out.
fn render(lines: &[(Mark, &str)]) -> String {
    let near = |i: usize| lines.get(i.saturating_sub(AROUND)..(i + AROUND + 1).min(lines.len())).is_some_and(|l| l.iter().any(|(m, _)| *m != Mark::Same));
    let whole = lines.len() <= WHOLE;
    let mut out = String::new();
    let (mut number, mut skipped) = (0, false);
    for (i, (mark, line)) in lines.iter().enumerate() {
        number += usize::from(*mark != Mark::Gone);
        if !whole && !near(i) {
            skipped = true;
            continue;
        }
        if std::mem::take(&mut skipped) {
            out.push_str("…\n");
        }
        let _ = match mark {
            Mark::Same => writeln!(out, "  {number:>5} | {line}"),
            Mark::New => writeln!(out, "+ {number:>5} | {line}"),
            Mark::Gone => writeln!(out, "- {:>5} | {line}", ""),
        };
    }
    if skipped {
        out.push_str("…\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, Workspace) {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Shop", "A shop", TargetRef::None).unwrap();
        std::fs::create_dir_all(ws.app_dir().join("src")).unwrap();
        (d, ws)
    }

    fn write(ws: &Workspace, rel: &str, text: &str) {
        let p = path_in(&ws.app_dir(), rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn shown(old: &str, new: &str) -> String {
        compare(old, new)
            .into_iter()
            .map(|(m, l)| {
                let mark = match m {
                    Mark::Same => ' ',
                    Mark::New => '+',
                    Mark::Gone => '-',
                };
                format!("{mark}{l}\n")
            })
            .collect()
    }

    #[test]
    fn only_the_lines_that_changed_are_marked() {
        assert_eq!(shown("a\nb\nc\nd\n", "a\nx\nc\nd\ne\n"), " a\n-b\n+x\n c\n d\n+e\n");
        assert_eq!(shown("", "a\nb\n"), "+a\n+b\n");
        assert_eq!(shown("a\nb\n", ""), "-a\n-b\n");
        // Lines that repeat and move: both texts are still there, each in its own order.
        let (old, new) = ("a\nb\n\nc\n\nd\nb\n", "b\n\nz\nc\nd\n\nb\na\n");
        let marked = shown(old, new);
        let side = |skip: char| marked.lines().filter(|l| !l.starts_with(skip)).map(|l| format!("{}\n", &l[1..])).collect::<String>();
        assert_eq!((side('+').as_str(), side('-').as_str()), (old, new));
        assert!(marked.contains(" b\n") && marked.contains(" c\n"), "what both have isn't marked: {marked}");
    }

    #[test]
    fn a_long_file_is_shown_around_its_changes_with_its_own_line_numbers() {
        let old: String = (1..=2_000).map(|n| format!("line {n}\n")).collect();
        let new = old.replace("line 1500\n", "line 1500\nadded\n");
        let text = render(&compare(&old, &new));
        assert!(text.contains("+  1501 | added") && text.lines().count() < 100, "{text}");
        assert!(text.starts_with('…') && text.ends_with("…\n"), "{text}");
    }

    #[test]
    fn a_review_reads_the_change_of_every_attempt_and_not_another_features() {
        let (_d, ws) = project();
        write(&ws, "src/a.ts", "one\n");
        write(&ws, "src/b.ts", "one\n");
        start(&ws, "cart", "Claude").unwrap();
        write(&ws, "src/a.ts", "one\ntwo\n");
        // Another feature is built meanwhile, and a second attempt at the first begins.
        start(&ws, "login", "Claude").unwrap();
        write(&ws, "src/login.ts", "login\n");
        assert_eq!(since_start(&ws, "login").unwrap().files, ["src/login.ts"]);
        finish(&ws, "login");
        assert!(since_start(&ws, "login").is_none(), "nothing is kept of a feature that is built");
        start(&ws, "cart", "Codex").unwrap();
        std::fs::remove_file(ws.app_dir().join("src").join("b.ts")).unwrap();
        let cart = since_start(&ws, "cart").unwrap();
        assert_eq!(cart.files, ["src/a.ts", "src/b.ts"], "{}", cart.text);
        assert_eq!(cart.builders, ["Claude", "Codex"], "neither may be the one that reads it");
        assert!(cart.text.contains("+     2 | two") && cart.text.contains("=== src/b.ts: removed"), "{}", cart.text);
    }

    #[test]
    fn keys_and_lock_files_are_named_and_code_without_room_is_said() {
        let (_d, ws) = project();
        start(&ws, "cart", "Claude").unwrap();
        write(&ws, "certs/site.pem", "PRIVATE");
        write(&ws, ".env.local", "TOKEN=PRIVATE");
        write(&ws, "package-lock.json", "{\"locked\": true}");
        write(&ws, "data/cities.json", &"[\"Hà Nội\"],\n".repeat(20_000));
        write(&ws, "src/a.ts", "const a = 1;\n");
        let found = since_start(&ws, "cart").unwrap();
        assert!(!found.text.contains("PRIVATE") && !found.text.contains("locked"), "{}", found.text);
        assert!(found.files.contains(&"certs/site.pem".to_string()) && found.text.contains("const a = 1;"));
        assert!(found.no_room.is_empty() && found.text.contains("it isn't code"));
        for n in 0..3 {
            write(&ws, &format!("src/large{n}.ts"), &"const x = 'a long enough line of code';\n".repeat(5_000));
        }
        let found = since_start(&ws, "cart").unwrap();
        assert!(!found.no_room.is_empty() && found.text.contains("const a = 1;"), "{:?}", found.no_room);
    }
}
