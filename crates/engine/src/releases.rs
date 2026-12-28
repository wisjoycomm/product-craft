//! A project's releases: what people are given, made from the features that passed their test in
//! development, then tested on a real device. What only works where it's built isn't a product yet.
//!
//! A release is a folder, `releases/<name>/` in the app's folder, which its builder fills and git
//! leaves out, and a record that goes with the project, `.docs/releases/<name>.md`:
//!
//! ```text
//! ---
//! release: 2026-12-23-140500
//! status: ready               # making · ready · failed
//! commit: a1b2c3d
//! features: web-chat, export  # what it holds
//! ---
//! # Release 2026-12-23-140500
//! …its files, each with its size and SHA-256…
//! ```
//!
//! Each feature's spec says which release its last build is in (`release:`) and how its test on a
//! real device ended (`last_release_test:`); building it again takes both away.

use crate::features::{self, Feature, FeatureStatus};
use crate::outputs;
use crate::target::hash_file_capped;
use crate::tool::CancelToken;
use crate::tools::artifact_tools::{WalkOptions, inventory_path, walk_dir};
use crate::workspace::{TargetRef, Workspace};
use product_craft_analysis::js_inventory::{InvLimits, Inventory};
use product_craft_evidence::{ErrorCode, ToolError};
use product_craft_platform::write_atomic;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Where the records are, under the app's folder.
pub const RECORDS_DIR: &str = ".docs/releases";
/// Where the files are, under the app's folder.
pub const FILES_DIR: &str = "releases";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseStatus {
    /// Its build started and hasn't ended yet.
    Making,
    /// It's in its folder, checked.
    Ready,
    /// Its build ended without one: its record says why.
    Failed,
}

impl ReleaseStatus {
    fn word(self) -> &'static str {
        match self {
            Self::Making => "making",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Release {
    /// When it was begun (UTC), which names its folder and its record.
    pub name: String,
    pub status: ReleaseStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The features it holds, by slug.
    pub features: Vec<String>,
    /// The folder with its files.
    pub dir: PathBuf,
    pub record: PathBuf,
}

impl Release {
    /// It holds `feature` as it is now: built since, it's another one.
    pub fn holds(&self, feature: &Feature) -> bool {
        feature.status.tested() && feature.release.as_ref() == Some(&self.name)
    }

    /// The website in it: at its top, or in a folder of its own beside what other platforms get.
    pub fn site(&self) -> Option<PathBuf> {
        let mut inside: Vec<PathBuf> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        inside.sort();
        std::iter::once(&self.dir).chain(&inside).find_map(|d| outputs::site_dir(d))
    }

    /// The program in it that starts here as it is. An installer isn't one: the person runs that.
    pub fn program(&self) -> Option<PathBuf> {
        outputs::packaged_program(&self.dir).filter(|p| !outputs::is_installer(p))
    }
}

/// What is in a release's folder.
#[derive(Debug)]
pub struct Contents {
    /// Each file: its path in the folder, size and SHA-256.
    pub files: Vec<(String, u64, String)>,
    /// The files that are the original's own, archives looked into: "ours (the original's theirs)".
    pub originals: Vec<String>,
    /// Something in it couldn't be read or was too large to.
    pub unread: bool,
}

/// The project's releases, the newest first.
pub fn list(app: &Path) -> Vec<Release> {
    let records = RECORDS_DIR.split('/').fold(app.to_path_buf(), |p, part| p.join(part));
    let files = std::fs::read_dir(records).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<Release> = files.filter(|p| p.extension().is_some_and(|x| x == "md")).filter_map(|p| read(app, p)).collect();
    all.sort_by(|a, b| b.name.cmp(&a.name));
    all
}

/// The release being made.
pub fn making(app: &Path) -> Option<Release> {
    list(app).into_iter().find(|r| r.status == ReleaseStatus::Making)
}

/// The newest release that was made.
pub fn latest(app: &Path) -> Option<Release> {
    list(app).into_iter().find(|r| r.status == ReleaseStatus::Ready)
}

/// The newest release that was made, for what needs one.
pub fn latest_or_why(app: &Path) -> Result<Release, ToolError> {
    latest(app).ok_or_else(|| {
        ToolError::new(ErrorCode::NotFound, "This project has no release yet.")
            .with_remediation("Make one first (project_release_make): it takes the features that passed their test in development.")
    })
}

fn read(app: &Path, record: PathBuf) -> Option<Release> {
    let text = std::fs::read_to_string(&record).ok()?.replace("\r\n", "\n");
    let head = text.strip_prefix("---\n")?.split_once("\n---\n")?.0;
    let value = |key: &str| head.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string());
    // The record's own name, which can't lead out of the folder as a written one could.
    let name = record.file_stem()?.to_str()?.to_string();
    Some(Release {
        status: match value("status")?.as_str() {
            "making" => ReleaseStatus::Making,
            "ready" => ReleaseStatus::Ready,
            _ => ReleaseStatus::Failed,
        },
        commit: value("commit").filter(|c| !c.is_empty()),
        features: value("features").unwrap_or_default().split(',').map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect(),
        dir: app.join(FILES_DIR).join(&name),
        name,
        record,
    })
}

fn write(release: &Release, body: &str) -> Result<(), ToolError> {
    let commit = release.commit.as_ref().map(|c| format!("commit: {c}\n")).unwrap_or_default();
    let (name, status, features) = (&release.name, release.status.word(), release.features.join(", "));
    let text = format!("---\nrelease: {name}\nstatus: {status}\n{commit}features: {features}\n---\n# Release {name}\n\n{}\n", body.trim());
    write_atomic(&release.record, text.as_bytes())
}

/// Begin a release of the features that passed their test in development: an empty folder for its
/// builder to fill, and its record. Refused while the code holds a feature that didn't pass: people
/// would get that one too.
pub fn begin(ws: &Workspace) -> Result<Release, ToolError> {
    let app = ws.app_dir();
    let (tested, others): (Vec<_>, Vec<_>) = features::list(&app).into_iter().partition(|f| f.status.tested());
    let unproven = |s| matches!(s, FeatureStatus::Building | FeatureStatus::Blocked | FeatureStatus::Built | FeatureStatus::Failing);
    let in_the_way: Vec<String> = others.into_iter().filter(|f| unproven(f.status)).map(|f| f.title).collect();
    if !in_the_way.is_empty() {
        return Err(ToolError::new(ErrorCode::BadInput, format!("What was built of these didn't pass its test yet: {}.", in_the_way.join(", ")))
            .with_remediation(
                "People would get them as they are. Test or build each again, or try it yourself and say that it works. Then make the release.",
            ));
    }
    if tested.is_empty() {
        return Err(ToolError::new(ErrorCode::BadInput, "No feature is ready to be released yet.")
            .with_remediation("A release holds the features that passed their test in development: build one, then test it."));
    }
    // One that never ended (the computer stopped) doesn't stay in the making.
    failed(&app, "Another release was begun before this one ended.")?;
    let (_, date, time) = crate::journal::now_utc();
    let now = format!("{date}-{}", time.replace(':', ""));
    let all = app.join(FILES_DIR);
    let mut name = now.clone();
    let mut n = 1;
    while all.join(&name).exists() {
        n += 1;
        name = format!("{now}-{n}");
    }
    if !all.exists() {
        std::fs::create_dir_all(&all).map_err(|e| ToolError::io(all.display(), e))?;
        // The folder keeps itself out of git, whatever the project's own rules are, and out of
        // what Godot takes for a project's own files.
        write_atomic(&all.join(".gitignore"), b"*\n")?;
        write_atomic(&all.join(".gdignore"), b"")?;
    }
    let dir = all.join(&name);
    std::fs::create_dir_all(&dir).map_err(|e| ToolError::io(dir.display(), e))?;
    let record = RECORDS_DIR.split('/').fold(app.clone(), |p, part| p.join(part)).join(format!("{name}.md"));
    let release = Release {
        name,
        status: ReleaseStatus::Making,
        commit: features::head_commit(&app),
        features: tested.into_iter().map(|f| f.slug).collect(),
        dir,
        record,
    };
    write(&release, "It's being made.")?;
    Ok(release)
}

/// Take back `release`, just begun, whose build couldn't start.
pub fn forget(release: &Release) {
    // Only an empty folder can be removed this way.
    if let Err(e) = std::fs::remove_dir(&release.dir).and_then(|()| std::fs::remove_file(&release.record)) {
        log::warn!("The release {} that wasn't begun is still there: {e}", release.name);
    }
}

/// The release being made is ready: its record lists its files, and each feature it holds waits
/// for its test on a real device.
pub fn finish(ws: &Workspace, cancel: &CancelToken) -> Result<Option<Release>, ToolError> {
    let app = ws.app_dir();
    let Some(mut release) = making(&app) else { return Ok(None) };
    let files = contents(ws, &release, cancel)?.files;
    let rows: String = files.iter().map(|(path, size, sha)| format!("| {} | {size} | {sha} |\n", path.replace('|', "/"))).collect();
    release.status = ReleaseStatus::Ready;
    write(&release, &format!("Its files are in `{FILES_DIR}/{}/`.\n\n| File | Bytes | SHA-256 |\n|---|---|---|\n{rows}", release.name))?;
    features::released(&app, &release.features, &release.name)?;
    Ok(Some(release))
}

/// The release being made, if any, ended without one: `why` goes in its record.
pub fn failed(app: &Path, why: &str) -> Result<(), ToolError> {
    let Some(mut release) = making(app) else { return Ok(()) };
    release.status = ReleaseStatus::Failed;
    write(&release, &format!("It wasn't made. {why}"))
}

/// Go on with the release `name`, whose last attempt failed.
pub fn go_on(app: &Path, name: &str) -> Result<(), ToolError> {
    let Some(mut release) = list(app).into_iter().find(|r| r.name == name && r.status == ReleaseStatus::Failed) else { return Ok(()) };
    release.status = ReleaseStatus::Making;
    write(&release, "It's being made.")
}

/// What `release`'s folder holds, held against the originals' own files.
pub fn contents(ws: &Workspace, release: &Release, cancel: &CancelToken) -> Result<Contents, ToolError> {
    if !release.dir.is_dir() {
        return Ok(Contents { files: Vec::new(), originals: Vec::new(), unread: false });
    }
    let (ours, _) = inventory_path(&release.dir, InvLimits::default(), cancel)?;
    let theirs = original_files(ws, &ours, cancel)?;
    let entries = || ours.entries.iter().filter_map(|e| Some((e, e.sha256.as_ref()?)));
    Ok(Contents {
        files: entries().filter(|(e, _)| !e.path.contains("!/")).map(|(e, sha)| (e.path.clone(), e.size, sha.clone())).collect(),
        originals: entries().filter_map(|(e, sha)| theirs.get(sha).map(|of| format!("{} (the original's {of})", e.path))).collect(),
        unread: ours.truncated || ours.entries.iter().any(|e| e.kind == "unread"),
    })
}

/// Files smaller than this say nothing about whose they are.
const TOO_SMALL: u64 = 64;

/// What is a product's own art or data, not the runtime two products can share. Fonts are left out:
/// both may use the same free one.
const ART: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "tga", "dds", "psd", "svg", "wav", "mp3", "ogg", "flac", "m4a", "mid", "mp4", "webm", "mov", "fbx", "gltf",
    "glb", "blend", "pak", "ucas", "bundle", "assets", "resource", "ress", "wad", "pck",
];

/// The originals' own files that could be among `ours`, by SHA-256: all that were taken out of an
/// original into `Original/`, and the art of one the person has on this computer.
fn original_files(ws: &Workspace, ours: &Inventory, cancel: &CancelToken) -> Result<HashMap<String, String>, ToolError> {
    let art = |path: &str| Path::new(path).extension().and_then(|x| x.to_str()).is_some_and(|x| ART.contains(&x.to_ascii_lowercase().as_str()));
    let mut theirs = HashMap::new();
    let mut add = |found: Inventory, all: bool| {
        for e in found.entries.into_iter().filter(|e| e.size >= TOO_SMALL && (all || art(&e.path))) {
            if let Some(sha) = e.sha256 {
                theirs.entry(sha).or_insert(e.path);
            }
        }
    };
    let taken_out = ws.app_dir().join("Original");
    if taken_out.is_dir() {
        add(inventory_path(&taken_out, InvLimits::default(), cancel)?.0, true);
    }
    let here = || ws.manifest.originals().filter_map(|o| if let TargetRef::Local { path } = o { Some(path) } else { None });
    // A package or an archive is looked into. One that can't be read tells nothing.
    for file in here().filter(|p| p.is_file()) {
        if let Ok((found, _)) = inventory_path(file, InvLimits::default(), cancel) {
            add(found, false);
        }
    }
    // A game's folder can hold a hundred gigabytes: only a file as large as one of ours is read.
    let sizes: HashSet<u64> = ours.entries.iter().map(|e| e.size).filter(|s| *s >= TOO_SMALL).collect();
    let everything = WalkOptions { max_files: 500_000, max_depth: 64, skip_dir: &|_| false, gitignore: false, include_hidden: true };
    for dir in here().filter(|p| p.is_dir()) {
        for f in walk_dir(dir, &everything, cancel)?.files.into_iter().filter(|f| sizes.contains(&f.size) && art(&f.rel)) {
            if let Ok(sha) = hash_file_capped(&f.abs, f.size) {
                theirs.entry(sha).or_insert(f.rel);
            }
        }
    }
    Ok(theirs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::TestVerdict;

    fn shop(original: TargetRef) -> (tempfile::TempDir, Workspace) {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Shop", "a shop", original).unwrap();
        (d, ws)
    }

    fn put(dir: &Path, file: &str, bytes: &[u8]) {
        let path = file.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn cart(ws: &Workspace) -> Feature {
        features::find(&ws.app_dir(), "cart").unwrap()
    }

    /// A release with one file in it, made.
    fn made(ws: &Workspace) -> Release {
        put(&begin(ws).unwrap().dir, "shop.txt", b"the shop");
        finish(ws, &CancelToken::default()).unwrap().unwrap()
    }

    #[test]
    fn a_feature_is_released_once_it_passes_on_a_device_in_the_release_that_holds_it() {
        let (_d, ws) = shop(TargetRef::None);
        let app = ws.app_dir();
        let draft = features::add(&app, "Cart", None).unwrap();
        features::add(&app, "Later", None).unwrap();
        assert!(begin(&ws).is_err(), "nothing passed its test in development");
        features::set_status(&draft, FeatureStatus::Done, false).unwrap();
        let chat = features::set_status(&features::add(&app, "Chat", None).unwrap(), FeatureStatus::Failing, false).unwrap();
        assert!(begin(&ws).is_err_and(|e| e.message.contains("Chat")), "people would get the failing one too");
        features::set_status(&chat, FeatureStatus::Approved, false).unwrap();
        let on_device = |v| features::record_release_test(&cart(&ws), v, "passed on a phone");
        assert!(on_device(TestVerdict::Passed).is_err(), "no release holds it");

        let first = made(&ws);
        assert_eq!((first.features.as_slice(), latest(&app)), (["cart".to_string()].as_slice(), Some(first.clone())));
        assert!(std::fs::read_to_string(&first.record).unwrap().contains("shop.txt"));
        assert_eq!((cart(&ws).status, cart(&ws).release), (FeatureStatus::Done, Some(first.name)), "a release alone doesn't test it");
        assert_eq!(on_device(TestVerdict::Passed).unwrap().status, FeatureStatus::Released);

        // Another release is other files: it's tested again.
        let second = made(&ws);
        assert_eq!((cart(&ws).status, cart(&ws).release), (FeatureStatus::Done, Some(second.name)));
        assert_eq!(on_device(TestVerdict::Failed).unwrap().status, FeatureStatus::Failing, "a bug on the device is a bug");
        // The release doesn't hold what is built after it.
        features::set_status(&cart(&ws), FeatureStatus::Building, false).unwrap();
        features::record_build(&app, true, "Ready").unwrap();
        features::record_test(&cart(&ws), TestVerdict::Passed, "3 of 3").unwrap();
        assert!(on_device(TestVerdict::Passed).is_err());
    }

    #[test]
    fn a_release_opens_as_people_get_it_but_no_installer_is_started() {
        let (_d, ws) = shop(TargetRef::None);
        features::set_status(&features::add(&ws.app_dir(), "Cart", None).unwrap(), FeatureStatus::Done, false).unwrap();
        let release = begin(&ws).unwrap();
        let program = |name: &str| {
            let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
            put(&release.dir, &file, b"a program");
            #[cfg(unix)]
            std::fs::set_permissions(release.dir.join(&file), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            release.dir.join(file)
        };
        let shop = program("Shop");
        assert_eq!(release.program(), Some(shop));
        std::fs::remove_file(release.program().unwrap()).unwrap();
        program("Shop-Setup");
        assert_eq!((release.program(), release.site()), (None, None));
        put(&release.dir, "web/index.html", b"<html>");
        assert_eq!(release.site(), Some(release.dir.join("web")));
    }

    #[test]
    fn a_release_that_fails_says_why_and_the_same_one_can_go_on() {
        let (_d, ws) = shop(TargetRef::None);
        let app = ws.app_dir();
        features::set_status(&features::add(&app, "Cart", None).unwrap(), FeatureStatus::Done, false).unwrap();
        let begun = begin(&ws).unwrap();
        failed(&app, "No signing key.").unwrap();
        assert!(making(&app).is_none() && latest(&app).is_none() && std::fs::read_to_string(&begun.record).unwrap().contains("No signing key."));
        go_on(&app, &begun.name).unwrap();
        assert_eq!(making(&app).map(|r| r.dir), Some(begun.dir));
    }

    #[test]
    fn the_originals_own_files_are_found_in_a_release_packed_or_not() {
        let theirs = tempfile::tempdir().unwrap();
        let (rock, engine, saved, ours) = ([1u8; 200], [2u8; 300], [3u8; 400], [4u8; 200]);
        put(theirs.path(), "data/rock.png", &rock);
        put(theirs.path(), "engine.dll", &engine);
        let (_d, ws) = shop(TargetRef::Local { path: theirs.path().to_path_buf() });
        put(&ws.app_dir(), "Original/level.dat", &saved);
        features::set_status(&features::add(&ws.app_dir(), "Cart", None).unwrap(), FeatureStatus::Done, false).unwrap();
        let release = begin(&ws).unwrap();
        put(&release.dir, "engine.dll", &engine);
        put(&release.dir, "our-rock.png", &ours);
        let clean = contents(&ws, &release, &CancelToken::default()).unwrap();
        assert_eq!((clean.files.len(), clean.originals), (2, vec![]), "two games can share an engine");
        put(&release.dir, "shop.apk", &product_craft_testkit::electron::zip_stored(&[("assets/a.png", &rock), ("assets/b", &saved)]));
        let mut found = contents(&ws, &release, &CancelToken::default()).unwrap().originals;
        found.sort();
        assert!(found.len() == 2 && found[0].contains("a.png") && found[0].contains("rock.png") && found[1].contains("level.dat"), "{found:?}");
    }
}
