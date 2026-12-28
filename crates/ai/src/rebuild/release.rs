//! Making a release: what people are given ([`product_craft_engine::releases`]). An AI builds it from
//! the features that passed their test in development; a program then looks at what it put in the
//! release's folder. Each feature it holds is then tested on a real device ([`super::tester`]).

use super::kinds::{Check, CheckCx};
use super::*;
use product_craft_engine::releases::{self, Release};
use product_craft_engine::workspace::Claim;

/// Begin a release of `ws`, and what to ask its builder; `besides` is what the person adds.
pub fn begin(ws: &Workspace, besides: Option<&str>) -> Result<(Release, String), ToolError> {
    architecture::must_be_approved(ws)?;
    let release = releases::begin(ws)?;
    let mut asked = request(&release);
    if let Some(more) = besides.map(str::trim).filter(|b| !b.is_empty()) {
        asked.push_str(&format!("\n\nBesides: {more}"));
    }
    Ok((release, asked))
}

/// The release this run makes, by name: the one just begun or stopped half-way, else, when the
/// person tries `again`, the one the last attempt (`before`) failed to make. A run that is
/// `building` features makes none, and one that stopped half-way ends there.
pub(super) fn goes_on(app: &Path, before: Option<&str>, building: bool, again: bool) -> Result<Option<String>, ToolError> {
    if building {
        releases::failed(app, "Another build was started before it ended.")?;
        return Ok(None);
    }
    if let Some(name) = before.filter(|_| again) {
        releases::go_on(app, name)?;
    }
    Ok(releases::making(app).map(|r| r.name))
}

fn request(release: &Release) -> String {
    format!(
        "Make a release of this project: what a person who isn't a developer is given to install or open. Put it in {folder}/{name}/ (empty now), and nothing anywhere else.\n\
         - Build it from the code as it is, in its release configuration: optimised, without debug tools, test data or anything that only runs on a developer's computer. Change code only where the release needs it, inside the approved architecture.\n\
         - Make one for each platform .docs/overview.md names that this computer can build for, and say which it can't build and why. Give each what that platform installs or opens: an installer or a zip for a desktop, an APK for Android phones, the built pages (index.html right in the folder) for a website.\n\
         - Leave out every key, password and .env file, and every file of an original (app/Original/): those are loaded from the person's own copy when it runs. Sign it only with a key the person gave; without one, sign it for testing and say so.\n\
         - Then start or open it from that folder, not from the project, and fix what only fails there: a file it can't find, an address of this computer, a missing permission.\n\
         - Write {folder}/{name}/README.md for the person: how to install and start each file.",
        folder = releases::FILES_DIR,
        name = release.name
    )
}

/// What a program can tell of a release: it's there, and holds nothing that must not be given out.
pub struct ReleaseCheck;

impl Check for ReleaseCheck {
    fn id(&self) -> &'static str {
        "release"
    }

    fn applies(&self, cx: &CheckCx) -> bool {
        releases::making(&cx.ws.app_dir()).is_some()
    }

    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        let Some(release) = releases::making(&cx.ws.app_dir()) else { return Ok(CheckResult::new(self.id(), cx.round, true, "No release is being made.")) };
        let found = releases::contents(cx.ws, &release, cx.stop().token())?;
        let (claims, note) = judge(&release, &found);
        Ok(CheckResult { claims, ..CheckResult::new(self.id(), cx.round, true, note) })
    }
}

fn judge(release: &Release, found: &releases::Contents) -> (Vec<Claim>, String) {
    let folder = format!("{}/{}/", releases::FILES_DIR, release.name);
    let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let given: Vec<&str> = found.files.iter().map(|(p, ..)| p.as_str()).filter(|p| !name(p).starts_with("readme")).collect();
    let secret = |p: &&str| {
        let n = name(p);
        n.starts_with(".env") || [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"].iter().any(|x| n.ends_with(x))
    };
    let secrets: Vec<String> = given.iter().filter(|p| secret(p)).map(|p| (*p).to_string()).collect();
    let mut claims = vec![Claim::new("The release is in its folder", !given.is_empty(), format!("{folder} holds nothing to give a person."))];
    if !given.is_empty() {
        claims.push(Claim::new("No key or .env file is in it", secrets.is_empty(), kinds::works::some_of(&secrets)));
        claims.push(Claim::new("None of the original's own files are in it", found.originals.is_empty(), kinds::works::some_of(&found.originals)));
    }
    let mut note = format!("{} file(s) in {folder}", given.len());
    if found.unread {
        note.push_str(" Some of it was too large or couldn't be opened, so nobody looked at what is in there.");
    }
    (claims, note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_judged_by_what_is_in_its_folder() {
        let release = Release {
            name: "2026-12-23-090000".into(),
            status: releases::ReleaseStatus::Making,
            commit: None,
            features: vec!["cart".into()],
            dir: PathBuf::new(),
            record: PathBuf::new(),
        };
        let failed = |files: &[&str], originals: &[&str]| {
            let found = releases::Contents {
                files: files.iter().map(|f| ((*f).to_string(), 10, String::new())).collect(),
                originals: originals.iter().map(|o| (*o).to_string()).collect(),
                unread: false,
            };
            judge(&release, &found).0.into_iter().filter(|c| !c.passed).map(|c| c.title).collect::<Vec<_>>()
        };
        assert_eq!(failed(&["README.md"], &[]), ["The release is in its folder"], "instructions alone are no release");
        assert_eq!(failed(&["Shop.exe", "data/pack.bin"], &[]), Vec::<String>::new());
        assert_eq!(failed(&["Shop.exe", "resources/.env"], &["rock.png (the original's rock.png)"]).len(), 2);
    }
}
