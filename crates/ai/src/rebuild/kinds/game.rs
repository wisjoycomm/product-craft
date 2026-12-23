//! Games: built with a game engine (or Rust), studied with the game's own folder, and told how
//! to play like the original (mechanics sheet, decompiling in Deep mode, generated assets).

use super::*;
use product_craft_engines::game;

/// Told to a resumed builder when the person turned generated assets off after some were made.
const ASSETS_NOW_OFF: &str =
    "Generated assets are now off for this project: don't make more with assets_image_generate or assets_model_generate. Keep the ones already in app/.";

/// Whether `at` starts a word, where a hyphen joins it to the word before: "(level editor)", but
/// not "low-level" or "multilevel".
fn starts_word(request: &str, at: usize) -> bool {
    request.get(..at).and_then(|s| s.chars().next_back()).is_none_or(|c| !c.is_alphanumeric() && c != '-')
}

/// A number of players as its own words: "2-player", "(four players)", but not "MPEG-2 player",
/// "mp2 player", "12 player" or "two playerctl".
fn says_player_count(request: &str) -> bool {
    let ends_word = |rest: &str| rest.strip_prefix('s').unwrap_or(rest).chars().next().is_none_or(|c| !c.is_alphanumeric());
    ["2", "3", "4", "two", "three", "four"].iter().any(|n| {
        ["-player", " player"].iter().any(|player| {
            let phrase = format!("{n}{player}");
            request.match_indices(&phrase).any(|(at, _)| {
                starts_word(request, at)
                    && request.get(..at).and_then(|before| before.split_whitespace().next_back()) != Some("mpeg")
                    && request.get(at + phrase.len()..).is_some_and(ends_word)
            })
        })
    })
}

/// Read weaker game cues in their own phrase. A later game cue can still win.
fn says_play(request: &str) -> bool {
    let request = request.split_whitespace().collect::<Vec<_>>().join(" ");
    says_player_count(&request)
        || request
            .match_indices("level")
            .any(|(at, _)| starts_word(&request, at) && !matches!(request.get(..at).and_then(|s| s.split_whitespace().next_back()), Some("low" | "high")))
        || ["single player", "single-player", "singleplayer"].iter().any(|phrase| {
            request.match_indices(phrase).any(|(at, _)| {
                let rest = request.get(at + phrase.len()..).unwrap_or_default();
                let subject = rest.strip_prefix(" app for ").or_else(|| rest.strip_prefix(" application for "));
                let medium = subject.and_then(|s| s.split(|c: char| !c.is_alphanumeric()).next());
                starts_word(&request, at)
                    && rest.chars().next().is_none_or(|c| !c.is_alphanumeric())
                    && !matches!(medium, Some("audio" | "video" | "videos" | "music" | "movies" | "films"))
            })
        })
}

pub struct GameKind;

impl GameKind {
    pub const ID: &'static str = "game";
}

impl TargetKind for GameKind {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn words(&self) -> KindWords {
        KindWords {
            button: "Play the game",
            icon: "play",
            ready: "Your game is ready",
            change_hint: "Ask for a change, e.g. \"make it faster\" or \"add a high-score table\"",
        }
    }

    /// A game wins when the stack is a game engine, or when the request says game, gameplay,
    /// player, or the matching word in another language the catalogues translate.
    fn detect(&self, cx: &DetectCx) -> Option<u32> {
        // Built with a game engine (the person picked a game on Make): a game whatever its words
        // say ("Clone <its title> 1:1" never says "game").
        // The Rust default is rewritten to the Bevy stack when the build uses it.
        if game::Builder::from_stack(cx.stack).is_some() || cx.stack == "Bevy" {
            Some(200)
        // Not plain "player": a video or music player is an app (#953).
        } else if says_play(&cx.request)
            || cx.says(&[
                "game",
                "gameplay",
                "steam",
                "multiplayer",
                "multi-player",
                "multi player",
                "游戏",
                "遊戲",
                "玩法",
                " spiel",
                "-spiel",
                "gioco",
                " trò chơi",
                " jogo",
                " oyun ",
                " oyunu ",
                " oyunun ",
                " oyunlar",
                "เกม",
            ])
            || says_game_in_spanish(cx)
            || says_game_in_estonian(cx)
            || original_engine(cx).is_some()
        {
            Some(60)
        } else {
            None
        }
    }

    /// The original's own engine when the target is a game made with one we can build with
    /// (Unreal, Godot), else Unity. Finding it reads the game's files, so only in Deep mode. The
    /// person can still pick another before starting.
    fn default_stack(&self, cx: &DetectCx) -> &'static str {
        game::Builder::for_game(original_engine(cx)).stack()
    }

    /// An engine named in the request ("…in Rust", "with Godot"), as whole words.
    fn named_stack(&self, cx: &DetectCx) -> Option<&'static str> {
        game::Builder::ALL
            .into_iter()
            .find(|b| {
                let n = b.name().to_lowercase();
                let short = n.split(' ').next().unwrap_or(&n).to_string();
                [&n, &short].iter().any(|w| ["in", "with", "using"].iter().any(|p| cx.words.contains(&format!(" {p} {w} "))))
            })
            .map(game::Builder::stack)
    }

    fn studies_folder(&self) -> bool {
        true
    }

    fn goal(&self) -> &'static str {
        "a playable game that plays like the original: the same rules, controls, numbers and feel"
    }

    /// Assemble the game's study, screenshot, self-test and optional generated-asset instructions.
    /// Existing projects keep their own checks; website targets omit native-code study requirements.
    fn brief_sections(&self, cx: &BriefCx) -> Vec<String> {
        let target = &cx.ws.manifest.target;
        if matches!(target, TargetRef::Website { .. }) {
            return vec![screenshot::contract(cx.sees_pictures), self_test::SELF_TEST_CONTRACT.to_string()];
        }
        // Paid, so only when the person turned it on for this project and a key is set up.
        let generated = cx.assets && cx.ws.manifest.generate_assets;
        if cx.ws.manifest.own_project() {
            return generated.then(|| assets_note(cx.ws, cx.image_model)).into_iter().collect();
        }
        let has_target = matches!(target, TargetRef::Local { .. });
        let mut s = vec![game_steps(cx.deep, cx.ghidra, has_target, generated, cx.ws.manifest.likeness, cx.sees_pictures)];
        if generated {
            s.push(assets_note(cx.ws, cx.image_model));
        }
        s.push(screenshot::contract(cx.sees_pictures));
        s.push(self_test::SELF_TEST_CONTRACT.to_string());
        s
    }

    /// The person may have turned generated assets on (or added a key) or off since the brief.
    fn follow_up_sections(&self, cx: &BriefCx) -> Vec<String> {
        if cx.assets && cx.ws.manifest.generate_assets {
            vec![assets_note(cx.ws, cx.image_model)]
        } else if cx.ws.assets().iter().any(|a| !a.file.is_empty()) {
            // A charge for a failed generation is listed with no file: only saved ones are kept.
            vec![ASSETS_NOW_OFF.to_string()]
        } else {
            Vec::new()
        }
    }

    /// Every game must play its core loop; a game of a website has no mechanics sheet (its brief
    /// doesn't ask for one), and only Deep mode on a program brings in the original's files.
    fn checks(&self, ws: &Workspace) -> Vec<Box<dyn Check>> {
        let mut v: Vec<Box<dyn Check>> = vec![Box::new(BuildCheck), Box::new(ScreenshotCheck), Box::new(SelfTestCheck)];
        if !matches!(ws.manifest.target, TargetRef::Website { .. }) {
            v.push(Box::new(MechanicsCheck));
            v.push(Box::new(DeepOnly(CreditsCheck)));
        }
        v
    }
}

/// The game engine the original is made with. Finding it reads its files, so only in Deep mode.
fn original_engine(cx: &DetectCx) -> Option<game::Made> {
    let TargetRef::Local { path } = cx.target else { return None };
    if cx.deep { locate::made_with(path).map(|f| f.engine) } else { None }
}

/// Deep mode with the original's files: the build says which it used (`app/CREDITS.md`) and that
/// it is for private use (`app/README.md` with `PRIVATE_USE_NOTE`), as the brief asks; or, when
/// it used none, `app/CREDITS.md` says so with `NO_ORIGINALS_NOTE`. One that is to be the same as
/// the original keeps them out of git instead, and one with art of its own uses none.
pub struct CreditsCheck;

impl CreditsCheck {
    pub const ID: &'static str = "credits";
}

impl Check for CreditsCheck {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        let (passed, note) = credits(&cx.ws.app_dir(), cx.ws.manifest.likeness);
        Ok(CheckResult::new(self.id(), cx.round, passed, note))
    }
}

/// Spanish for "game" is *juego*, which also names a set: *un juego de herramientas* is a tool set,
/// not a game. Only the game sense counts, so that phrase is excluded and the rest of *juego* is kept.
fn says_game_in_spanish(cx: &DetectCx) -> bool {
    let tool_set = cx.says(&["juego de herramienta"]);
    (cx.says(&[" juego", " juegos"]) && !tool_set) || cx.says(&["jugabilidad", "videojuego"])
}

/// Estonian for "game" is *mäng*: its noun forms end in *mäng* or one of its case endings
/// (*mängu*, *mängus*, *mängud*…), and compounds end the same way (*usumäng*, *lauamäng*). The
/// verb *mängima* ("to play") and its forms begin with *mängi* (*mängiv*, *mängib*), so suffix
/// matching keeps an app that plays music an app.
///
/// When the request names both a game and a website, the head of the main clause is the thing to
/// build. The head is the last cue before the first comma (and before *nimega*, a name); a cue in
/// a complement case marks a source or topic, not the head. So *Tee sellest mängust veebileht* is
/// a website, while *Loo mäng nimega Veebileht* is a game.
fn says_game_in_estonian(cx: &DetectCx) -> bool {
    let words = main_clause_words(cx);
    let game = last_head(&words, is_game_word);
    let site = last_head(&words, is_site_word);
    match (game, site) {
        (Some(g), Some(s)) => g > s,
        (Some(_), None) => true,
        _ => false,
    }
}

/// The words of the request's main clause: before the first comma and before *nimega* (a name).
fn main_clause_words<'a>(cx: &'a DetectCx) -> Vec<&'a str> {
    let before_comma = cx.request.split(',').next().unwrap_or(&cx.request);
    let count = before_comma.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).count();
    let mut words: Vec<&str> = cx.words.split_whitespace().take(count).collect();
    if let Some(at) = words.iter().position(|w| *w == "nimega") {
        words.truncate(at);
    }
    words
}

/// The last word that names the thing (not a complement) is the head of an Estonian noun phrase.
fn last_head(words: &[&str], cue: fn(&str) -> bool) -> Option<usize> {
    words.iter().enumerate().rev().find(|(_, w)| cue(w) && !is_complement_case(w)).map(|(i, _)| i)
}

fn is_game_word(w: &str) -> bool {
    const FORMS: &[&str] = &[
        "mäng",
        "mängu",
        "mängus",
        "mängust",
        "mängule",
        "mängul",
        "mänguga",
        "mängud",
        "mänge",
        "mängude",
        "mängudes",
        "mängudest",
        "mängudele",
        "mängudel",
        "mängudega",
        "mängusid",
        "mänguks",
    ];
    FORMS.iter().any(|f| w.ends_with(f))
}

/// The line of `app/.gitignore` that keeps the original's own files out of git.
const IGNORED: &str = "/Original/";

fn kept_out_of_git(app: &Path) -> bool {
    let lines = std::fs::read_to_string(app.join(".gitignore")).unwrap_or_default();
    lines.lines().any(|l| l.trim().trim_start_matches('/').trim_end_matches(['/', '*']) == ORIGINALS_DIR)
}

/// Before the original's own files are taken out for a product that is to be the same: they stay
/// out of git, whatever the builder does next.
pub(in crate::rebuild) fn keep_out_of_git(app: &Path) -> Result<(), ToolError> {
    let path = app.join(".gitignore");
    let mut lines = match std::fs::read_to_string(&path) {
        Ok(lines) => lines,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(ToolError::io(path.display(), e)),
    };
    if kept_out_of_git(app) {
        return Ok(());
    }
    if !lines.is_empty() && !lines.ends_with('\n') {
        lines.push('\n');
    }
    lines.push_str(IGNORED);
    lines.push('\n');
    product_craft_platform::write_atomic(&path, lines.as_bytes())
}

/// Whether `app/` credits the original's files and says they're private, with the note.
fn credits(app: &Path, likeness: Option<Likeness>) -> (bool, String) {
    // Whitespace collapsed, so a wrapped line still counts.
    let read = |name: &str| std::fs::read_to_string(app.join(name)).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    // Files the extraction step took out of the game are in the build, whatever CREDITS.md says.
    let extracted = std::fs::read_dir(app.join(ORIGINALS_DIR)).is_ok_and(|mut d| d.next().is_some());
    if !extracted && read("CREDITS.md").contains(NO_ORIGINALS_NOTE) {
        return (true, "app/CREDITS.md says the build uses none of the original's files.".into());
    }
    if likeness == Some(Likeness::OwnArt) {
        let out = if extracted { "Delete app/Original/, use none of the original game's own files" } else { "Use none of the original game's own files" };
        return (false, format!("The person wants art of its own. {out}, then write this line in app/CREDITS.md, as written: \"{NO_ORIGINALS_NOTE}\""));
    }
    let same = likeness == Some(Likeness::Same);
    let mut add = Vec::new();
    if same && extracted && !kept_out_of_git(app) {
        add.push(format!("add the line {IGNORED} to app/.gitignore, so they're never committed"));
    }
    if !same && !read("README.md").contains(PRIVATE_USE_NOTE) {
        add.push(format!("start app/README.md with this line, as written: \"{PRIVATE_USE_NOTE}\""));
    }
    if read("CREDITS.md").is_empty() {
        add.push("list every original file you used in app/CREDITS.md, with its path in the game's folder".to_string());
    }
    if add.is_empty() && same {
        (true, "app/CREDITS.md lists the original's files, and app/Original/ stays out of git.".into())
    } else if add.is_empty() {
        (true, "app/README.md says the build is for private use and app/CREDITS.md lists the original's files.".into())
    } else if extracted {
        (false, format!("The original game's files are in app/Original/, so {}.", add.join(", and ")))
    } else {
        (
            false,
            format!(
                "If this build uses any of the original game's own files, {}. If it uses none, write this line in app/CREDITS.md instead, as written: \"{NO_ORIGINALS_NOTE}\"",
                add.join(", and ")
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game picked with nothing said about it is known for one by its files, and is made with its
    /// own engine; that opens it, so not in Clean room.
    #[test]
    fn a_game_is_known_by_its_files_when_they_may_be_read() {
        let d = tempfile::tempdir().unwrap();
        let apk = d.path().join("Cave Run.apk");
        std::fs::write(&apk, product_craft_testkit::electron::zip_stored(&[("lib/arm64-v8a/libgodot_android.so", b"")])).unwrap();
        // Another game beside it says nothing about this one.
        std::fs::write(d.path().join("UnityPlayer.dll"), "").unwrap();
        let picked = TargetRef::Local { path: apk };
        let chosen = |deep| KindRegistry::built_in().choose("Make my own version of this app", &picked, deep).map(|(kind, stack)| (kind.id(), stack));
        assert_eq!(chosen(true), Some((GameKind::ID, "Godot")));
        assert!(chosen(false).is_some_and(|(kind, _)| kind != GameKind::ID), "{:?}", chosen(false));
    }

    #[test]
    fn the_originals_files_need_credits_and_the_private_use_note() {
        let d = tempfile::tempdir().unwrap();
        let (ok, note) = credits(d.path(), None);
        assert!(!ok && note.contains("app/README.md with this line") && note.contains(PRIVATE_USE_NOTE) && note.contains("app/CREDITS.md"), "{note}");
        // The note wrapped over lines under a heading counts; a README without it doesn't.
        std::fs::write(
            d.path().join("README.md"),
            format!(
                "# Game

{}

How to play…",
                PRIVATE_USE_NOTE.replacen(
                    ", for", ",
for", 1
                )
            ),
        )
        .unwrap();
        std::fs::write(
            d.path().join("CREDITS.md"),
            " 
",
        )
        .unwrap();
        let (ok, note) = credits(d.path(), None);
        assert!(!ok && !note.contains("README") && note.contains("CREDITS.md"), "an empty CREDITS.md fails: {note}");
        std::fs::write(d.path().join("CREDITS.md"), "- Content/Rock.uasset from Game/Content/Paks").unwrap();
        assert!(credits(d.path(), None).0);
        std::fs::write(
            d.path().join("README.md"),
            "# Game
A private copy.",
        )
        .unwrap();
        assert!(!credits(d.path(), None).0, "the note must be there as written");
    }

    /// #2266: a build that uses none of the original's files says so instead of claiming it does,
    /// unless files extracted from the game are in it.
    #[test]
    fn a_build_without_the_originals_files_says_so_instead() {
        let d = tempfile::tempdir().unwrap();
        let (ok, note) = credits(d.path(), None);
        assert!(!ok && note.contains(NO_ORIGINALS_NOTE), "the way out is offered: {note}");
        std::fs::write(d.path().join("CREDITS.md"), format!("# Credits\n\n{NO_ORIGINALS_NOTE}\n")).unwrap();
        let (ok, note) = credits(d.path(), None);
        assert!(ok && !note.contains("README"), "{note}");
        std::fs::create_dir_all(d.path().join("Original")).unwrap();
        std::fs::write(d.path().join("Original/MANIFEST.md"), "- Rock.png").unwrap();
        let (ok, note) = credits(d.path(), None);
        assert!(!ok && note.contains(PRIVATE_USE_NOTE) && !note.contains(NO_ORIGINALS_NOTE), "extracted files are in the build: {note}");
    }

    /// A product that is to be the same loads the original's files from a folder git never sees; one
    /// with art of its own has none of them.
    #[test]
    fn the_originals_files_stay_out_of_git_or_out_altogether_by_what_the_person_chose() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path();
        std::fs::create_dir_all(app.join("Original")).unwrap();
        std::fs::write(app.join("Original/Rock.png"), "their rock").unwrap();
        std::fs::write(app.join("CREDITS.md"), "- Original/Rock.png from Game/Content/Paks").unwrap();
        std::fs::write(app.join(".gitignore"), "target/").unwrap();
        let (ok, note) = credits(app, Some(Likeness::Same));
        assert!(!ok && note.contains(".gitignore") && !note.contains("README"), "{note}");
        for _ in 0..2 {
            keep_out_of_git(app).unwrap();
        }
        assert_eq!(std::fs::read_to_string(app.join(".gitignore")).unwrap(), "target/\n/Original/\n", "added once, after what was there");
        assert!(credits(app, Some(Likeness::Same)).0);

        let (ok, note) = credits(app, Some(Likeness::OwnArt));
        assert!(!ok && note.contains("Delete app/Original/") && note.contains(NO_ORIGINALS_NOTE), "{note}");
        std::fs::remove_dir_all(app.join("Original")).unwrap();
        assert!(!credits(app, Some(Likeness::OwnArt)).0, "it still has to say so");
        std::fs::write(app.join("CREDITS.md"), NO_ORIGINALS_NOTE).unwrap();
        assert!(credits(app, Some(Likeness::OwnArt)).0);
    }
}
