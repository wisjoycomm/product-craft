//! Draw: an AI draws the screens of a project's features, FigCraft puts them in the project's
//! design ([`design`]), and that design's pictures are what each build is then compared with. Like
//! a study's AIs it only reads and answers with text: here one SVG per screen, and which screen
//! leads where. What a program can see is wrong with a drawing goes back to it once.

use super::*;
use product_craft_engine::design::{self, Link, Screen};

const RULES: &str = "- Give every SVG a width, height and viewBox in the size of the device the product is for: a phone 390 × 844, a tablet 1024 × 1366, a desktop window 1280 × 800, a game 1280 × 720, or what the docs say. The same size for every screen.
- Use only rect, circle, ellipse, line, polygon, path, text, tspan, g and linearGradient, with plain attributes: no style sheet, script, picture, filter, foreignObject or web address.
- What a person presses, reads or sees as one thing goes in a g of its own, its words and the shape behind them together, with its name in words as the id: \"Cart button\", \"Score\".
- One text element per line of words, placed by its baseline (no dominant-baseline), font-family Inter, font-size in px. A line takes about 0.55 × its font size per character: give it that room inside its shape, or make it shorter. Words never lie over other words.
- Real words and believable content in the product's language. Where a picture goes, draw a plain shape with a short name of what it shows.
- Colours, text sizes, distances and parts (bars, buttons, cards) are the same on every screen, and text stands out from what is behind it by at least 4.5:1.";

/// What an AI answers for a feature that has nothing to draw.
const NO_SCREENS: &str = "NO SCREENS";

/// What was drawn for one feature.
#[derive(Debug, Clone, Serialize)]
pub struct DrawnFeature {
    pub feature: String,
    /// The pictures in `.docs/design/<feature>/`.
    pub screens: Vec<String>,
    /// What is still wrong with them, for the person to put right in FigCraft or have drawn again.
    pub wrong: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Drawing {
    pub file: Option<PathBuf>,
    pub drawn: Vec<DrawnFeature>,
    /// Features the AI says have no screen of their own.
    pub without: Vec<String>,
    /// Ways from one screen to another that couldn't be drawn, and why.
    pub lost: Vec<String>,
    pub cost_usd: Option<f64>,
}

/// Draw the screens of the plan's feature, or of every feature that has no pictures yet. A failure
/// leaves the project waiting for the person, with what was drawn before it in place.
pub fn draw(hub: &AiHub, plan: &StudyPlan<'_>, ws: &mut Workspace, cli: &Path, cancel: &CancelToken, report: &dyn Fn(&str)) -> Result<Drawing, ToolError> {
    let _awake = product_craft_platform::keep_awake();
    let r = draw_each(hub, plan, ws, cli, cancel, report);
    let said = match &r {
        Err(e) => format!("Drawing stopped: {}", e.for_people()),
        Ok(d) if d.drawn.is_empty() => "No feature has a screen to draw.".to_string(),
        Ok(d) => {
            let screens: usize = d.drawn.iter().map(|f| f.screens.len()).sum();
            let wrong: Vec<&str> = d.drawn.iter().flat_map(|f| &f.wrong).chain(&d.lost).map(String::as_str).collect();
            let look = if wrong.is_empty() { String::new() } else { format!(" Look at these first:\n- {}", wrong.join("\n- ")) };
            format!(
                "{screens} screen(s) of {} feature(s) are drawn, as pictures in {}/ and in a design you can change in FigCraft. Its Flow page shows which screen leads where. After changing it, press Export design.{look}",
                d.drawn.len(),
                design::DIR
            )
        }
    };
    let told = note(ws, Status::NeedsYou, &said);
    let drawing = r?;
    told.map(|()| drawing)
}

fn draw_each(hub: &AiHub, plan: &StudyPlan<'_>, ws: &mut Workspace, cli: &Path, cancel: &CancelToken, report: &dyn Fn(&str)) -> Result<Drawing, ToolError> {
    let app = ws.app_dir();
    let wanted = match plan.feature.as_deref() {
        Some(name) => vec![features::find(&app, name)?],
        None => design::undrawn(&app),
    };
    if wanted.is_empty() {
        return Err(ToolError::invalid("Every feature has its pictures already.").with_remediation("Name a feature to have its screens drawn again."));
    }
    let mut out = Drawing { file: None, drawn: Vec::new(), without: Vec::new(), lost: Vec::new(), cost_usd: None };
    // Kept as it is meanwhile: a drawing cut short isn't a build to carry on with.
    let now = ws.manifest.status;
    for f in &wanted {
        note(ws, now, &format!("Drawing the screens of {}…", f.title))?;
        report(&format!("Drawing {}", f.title));
        let mut screens: Vec<Screen> = Vec::new();
        let mut leads: Vec<Link> = Vec::new();
        let mut wrong = Vec::new();
        // The drawing, and once more what the check found.
        for _ in 0..2 {
            let again = again(&screens, &wrong);
            let prompt = |way: Way<'_>| format!("{}{again}{}", task(ws, f, plan.notes.as_deref(), way), source(ws, hub, plan).material(way));
            let (answer, cost) = turn(hub, (plan.writer, None), plan, ws, &prompt, cancel, report)?;
            out.cost_usd = cost.map_or(out.cost_usd, |c| Some(out.cost_usd.unwrap_or(0.0) + c));
            let drawn = Drawn::read(&answer, &f.title);
            if let Some(look) = drawn.look.filter(|_| !look_file(&app).exists()) {
                product_craft_platform::write_atomic(&look_file(&app), look.as_bytes())?;
            }
            for s in drawn.screens {
                match screens.iter_mut().find(|o| o.name == s.name) {
                    Some(old) => *old = s,
                    None => screens.push(s),
                }
            }
            if !drawn.leads.is_empty() {
                leads = drawn.leads;
            }
            if screens.is_empty() {
                if !answer.contains(NO_SCREENS) {
                    return Err(ToolError::new(ErrorCode::ProgramFailed, format!("The AI's answer had no drawing of {} in it.", f.title))
                        .with_remediation("Draw the screens again, or choose another AI for frontend work in Settings → AI."));
                }
                break;
            }
            wrong = design::check(cli, &app, &screens)?;
            wrong.extend(not_on_it(&screens, &leads, &f.title));
            if wrong.is_empty() {
                break;
            }
        }
        if screens.is_empty() {
            design::has_no_screen(&app, f)?;
            out.without.push(f.title.clone());
            continue;
        }
        let made = design::draw(cli, &app, f, &screens, leads)?;
        let exported = design::export(cli, &app, f, &made.file, &f.title, None)?;
        out.file = Some(made.file);
        // Of the whole flow each time: a screen drawn later may be the one that was missing.
        out.lost = made.lost;
        out.drawn.push(DrawnFeature { feature: f.slug.clone(), screens: exported.files, wrong });
    }
    Ok(out)
}

fn source<'a>(ws: &'a Workspace, hub: &AiHub, plan: &'a StudyPlan<'_>) -> Source<'a> {
    Source { ws, deep: !hub.engine.session().clean_room(), code: None, language: plan.language.as_deref() }
}

/// The look every screen keeps to, written with the first ones.
fn look_file(app: &Path) -> PathBuf {
    app.join(".docs").join("design").join("style.md")
}

fn task(ws: &Workspace, f: &features::Feature, notes: Option<&str>, way: Way<'_>) -> String {
    let app = ws.app_dir();
    let (title, slug) = (&f.title, &f.slug);
    let mut s = format!(
        "You're drawing the screens of one feature, \"{title}\", of a person's product: what is where, how big, in which words. The person looks at the drawing before anything is built, and each build is then compared with it. Only read: don't create or change any file and don't run anything. Answer with text.

Draw every screen, and every state of one that looks different, that its spec (.docs/specs/{slug}.md) names; other features' screens are drawn on their own. A screen the project already has stays as its code makes it, except where the spec says otherwise. Return each exactly like this, the file named by the screen in the spec's own words:

=== FILE: .docs/design/{slug}/<Screen>.svg
<the whole SVG>
=== END

{RULES}

Then say where each thing that is pressed on these screens leads, one line each, exactly like this, with the g's id:

=== FLOW
- <Screen>: <id> -> <Screen>
- <Screen>: <id> -> <another feature's title> / <its screen>
=== END

If this feature has no screen of its own, answer with one line: {NO_SCREENS}"
    );
    match inline(&look_file(&app)) {
        look if look.trim().is_empty() => s.push_str("\n\nThese are the first screens drawn, so also return .docs/design/style.md the same way: the colours, text sizes, distances and parts they use, with their numbers. Every screen drawn later keeps to it."),
        look => {
            let _ = write!(s, "\n\n# The look every screen keeps to\n\n{look}");
        }
    }
    let flow = inline(&rel_path(&app, design::FLOW));
    if !flow.trim().is_empty() {
        let _ = write!(s, "\n\n# The screens drawn so far\n\n{flow}");
    }
    if let Some(n) = notes.map(str::trim).filter(|n| !n.is_empty()) {
        let _ = write!(s, "\n\n# What the person says about it\n\nThis comes before everything else here:\n{n}");
    }
    if !matches!(way.opens, Opens::Nothing) {
        let _ = write!(s, "\n\nRead {} first, then .docs/overview.md and .docs/architecture.md beside it.", study::from_project(ws, &f.path));
    }
    s
}

/// What a second answer has to put right, with the drawings it is about: each turn starts afresh.
fn again(screens: &[Screen], wrong: &[String]) -> String {
    if wrong.is_empty() {
        return String::new();
    }
    let named = |s: &&Screen| wrong.iter().any(|w| w.starts_with(&format!("{}:", s.name)));
    let drawn: String = screens.iter().filter(named).map(|s| format!("\n\n{}.svg:\n{}", s.name, s.svg)).collect();
    format!(
        "\n\n# What is wrong with your last drawing\n\nIt was laid out, and this was found. Return each screen named here again, whole, and leave the others out:\n- {}{drawn}",
        wrong.join("\n- ")
    )
}

/// The ways out of this feature's screens that start from something not drawn there.
fn not_on_it(screens: &[Screen], leads: &[Link], title: &str) -> Vec<String> {
    let on = |s: &Screen, id: &str| ['"', '\''].iter().any(|q| s.svg.contains(&format!("id={q}{id}{q}")));
    let lost = leads.iter().filter(|l| l.feature == title);
    lost.filter_map(|l| match screens.iter().find(|s| s.name == l.screen) {
        Some(s) if on(s, &l.pressed) => None,
        Some(s) => Some(format!("{}: the flow presses \"{}\", and nothing on it has that id", s.name, l.pressed)),
        None => Some(format!("{}: the flow names it, and it isn't drawn", l.screen)),
    })
    .collect()
}

/// An answer's drawings.
struct Drawn {
    screens: Vec<Screen>,
    leads: Vec<Link>,
    /// `style.md`, when it wrote one.
    look: Option<String>,
}

impl Drawn {
    fn read(answer: &str, title: &str) -> Drawn {
        let text = answer.replace("\r\n", "\n");
        let mut out = Drawn { screens: Vec::new(), leads: Vec::new(), look: None };
        for block in text.split("=== FILE: ").skip(1) {
            let (path, body) = block.split_once('\n').unwrap_or((block, ""));
            let body = body.split("\n=== END").next().unwrap_or_default();
            let path = path.trim().trim_matches('`').replace('\\', "/");
            let name = path.rsplit('/').next().unwrap_or_default();
            if name == "style.md" {
                out.look = Some(format!("{}\n", body.trim())).filter(|t| t.len() > 1);
            } else if let Some(name) = name.strip_suffix(".svg").map(file_name).filter(|n| !n.is_empty())
                && let Some(from) = body.find("<svg")
            {
                // Not what stands around it: a code fence, or a line about it.
                let svg = body.get(from..).unwrap_or_default();
                let svg = svg.rfind("</svg>").and_then(|end| svg.get(..end + "</svg>".len())).unwrap_or(svg);
                out.screens.push(Screen { name, svg: svg.to_string() });
            }
        }
        let flow = text.split("=== FLOW").nth(1).and_then(|f| f.split("=== END").next()).unwrap_or_default();
        out.leads = flow.lines().filter_map(|l| design::link(title, l.trim().strip_prefix("- ")?)).collect();
        out
    }
}

/// A screen's name as a file and a FigCraft layer can both have it.
fn file_name(name: &str) -> String {
    let kept: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches('.').chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{agent, asked, files, hub, plan, says};
    use super::*;

    #[test]
    fn an_answer_gives_the_drawings_the_look_and_the_ways_out() {
        let answer = "Here they are.\n=== FILE: .docs/design/cart/Empty cart.svg\n```svg\n<svg width=\"9\"><g id=\"Back\"/></svg>\n```\n=== END\n=== FILE: .docs/design/style.md\n# Look\n=== END\n=== FILE: .docs/design/cart/A: b?.svg\n<svg/>\n=== END\n=== FLOW\n- Empty cart: Back -> Menu / Teas\n- Empty cart: Pay -> A b\n- Gone: x -> A b\n=== END";
        let d = Drawn::read(answer, "Cart");
        assert_eq!(d.look.as_deref(), Some("# Look\n"));
        assert_eq!(d.screens.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Empty cart", "A b"]);
        assert_eq!(d.screens[0].svg, "<svg width=\"9\"><g id=\"Back\"/></svg>");
        assert_eq!((d.leads[0].to_feature.as_str(), d.leads[1].to_feature.as_str()), ("Menu", "Cart"));
        let wrong = not_on_it(&d.screens, &d.leads, "Cart");
        assert!(wrong.len() == 2 && wrong[0].contains("\"Pay\"") && wrong[1].starts_with("Gone:"), "{wrong:?}");
        // Asked again, it gets back the drawing it has to put right, and only that one.
        let more = again(&d.screens, &wrong);
        assert!(more.contains("Empty cart.svg:\n<svg") && !more.contains("A b.svg:"), "{more}");
    }

    /// What starts [`stand_in_figcraft`] in a child of a test: the command line it was given.
    const FIGCRAFT: &str = "PRODUCT_CRAFT_TEST_FIGCRAFT";

    /// Not a test on its own: a stand-in for FigCraft's command line. Whatever it is given to lay
    /// out is a button with the drawing's word on it, and "TOO WIDE" doesn't fit there.
    #[test]
    fn stand_in_figcraft() {
        let Ok(line) = std::env::var(FIGCRAFT) else { return };
        let args: Vec<&str> = line.split('"').enumerate().flat_map(|(i, s)| if i % 2 == 1 { vec![s] } else { s.split_whitespace().collect() }).collect();
        let to = args.iter().position(|a| *a == "--out").map(|i| Path::new(args[i + 1]));
        let mut said = String::new();
        match args[0] {
            "run" => {
                let steps: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(args[1]).unwrap()).unwrap();
                let drawn = steps.iter().find_map(|s| s["params"]["data"].as_str()).unwrap_or_default();
                let drawn = String::from_utf8(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, drawn).unwrap()).unwrap();
                let (word, width) = if drawn.contains("TOO WIDE") { ("TOO WIDE", 200) } else { ("Pay", 40) };
                let at = |x: i32, y: i32, w: i32, h: i32| json!({"x": x, "y": y, "width": w, "height": h});
                let label = json!({"id": 9, "name": word, "characters": word, "absoluteBounds": at(94 - width / 2, 710, width, 20)});
                let button = json!({"id": 8, "name": "Pay button", "absoluteBounds": at(24, 700, 140, 40), "children": [label]});
                let screen = json!({"id": 7, "name": "Basket", "absoluteBounds": at(0, 0, 390, 844), "children": [button]});
                for (n, s) in steps.iter().enumerate() {
                    said.push_str(&format!("{}\n", json!({"command": s["command"], "ok": true, "step": n, "result": screen})));
                }
                if let Some(file) = to {
                    std::fs::write(file, "a design").unwrap();
                }
            }
            "info" => {
                said = json!({"pages": [{"id": 2, "name": "Cart", "frames": [{"id": 7, "name": "Basket", "type": "COMPONENT", "width": 390, "height": 844}]}]})
                    .to_string();
            }
            "export" => std::fs::write(to.unwrap().join("Basket.png"), "a picture").unwrap(),
            other => panic!("{other}"),
        }
        std::fs::write(std::env::var_os("PRODUCT_CRAFT_TEST_FIGCRAFT_SAYS").unwrap(), said).unwrap();
    }

    fn figcraft(dir: &Path) -> PathBuf {
        let exe = std::env::current_exe().unwrap().display().to_string();
        let child = "rebuild::docs_study::draw::tests::stand_in_figcraft";
        let program = dir.join(if cfg!(windows) { "figcraft-cli.cmd" } else { "figcraft-cli" });
        let script = if cfg!(windows) {
            format!(
                "@echo off\r\nset \"{FIGCRAFT}=%*\"\r\nset \"{FIGCRAFT}_SAYS=%~dp0said\"\r\n\"{}\" --exact --test-threads=1 {child} >nul\r\ntype \"%~dp0said\"\r\n",
                exe.replace('%', "%%")
            )
        } else {
            format!(
                "#!/bin/sh\nd=$(cd \"$(dirname \"$0\")\" && pwd)\n{FIGCRAFT}=\"$*\" {FIGCRAFT}_SAYS=\"$d/said\" \"{exe}\" --exact --test-threads=1 {child} >/dev/null\ncat \"$d/said\"\n"
            )
        };
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn a_features_screens_are_drawn_put_right_once_and_become_what_its_build_is_compared_with() {
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::create(d.path(), "Tea", "A tea shop", TargetRef::None).unwrap();
        let app = ws.app_dir();
        for title in ["Cart", "Totals"] {
            features::set_status(&features::add(&app, title, None).unwrap(), FeatureStatus::NeedsApproval, false).unwrap();
        }
        // A picture the person keeps there isn't the export's to take away.
        let mine = app.join(".docs/design/cart/logo.png");
        std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
        std::fs::write(&mine, "mine").unwrap();
        let basket = |word: &str| format!("<svg width=\"390\" height=\"844\"><g id=\"Pay button\"><text>{word}</text></g></svg>");
        let first = files(&[(".docs/design/cart/Basket.svg", &basket("TOO WIDE")), (".docs/design/style.md", "# Look\nTea green")]);
        let artist = agent(
            d.path(),
            "Artist",
            &[
                says(&format!("{first}=== FLOW\n- Basket: Pay button -> Basket\n=== END"), &[]),
                says(&files(&[(".docs/design/cart/Basket.svg", &basket("Pay"))]), &[]),
                says(NO_SCREENS, &[]),
            ],
        );
        let out = draw(&hub(d.path(), false), &plan(&artist, &artist), &mut ws, &figcraft(d.path()), &CancelToken::default(), &|_| {}).unwrap();

        assert_eq!((out.drawn.len(), out.without.as_slice()), (1, ["Totals".to_string()].as_slice()), "{out:?}");
        assert!(out.drawn[0].wrong.is_empty(), "{out:?}");
        let prompts = asked(&artist);
        assert!(prompts[1].contains("\"TOO WIDE\" is") && prompts[1].contains("TOO WIDE</text>"), "it gets its own drawing back: {}", prompts[1]);
        assert!(prompts[2].contains("Tea green") && prompts[2].contains("Basket: Pay button -> Basket"), "the next one keeps to the look: {}", prompts[2]);
        let cart = features::find(&app, "cart").unwrap();
        let picture = cart.images.iter().find(|i| i.path == ".docs/design/cart/").unwrap();
        assert!(picture.exists && picture.kind == features::RefKind::Layout, "{picture:?}");
        assert!(std::fs::read_to_string(app.join(".docs/design/cart/layout.md")).unwrap().contains("Pay button: 24, 700, 140 × 40"));
        assert_eq!(design::undrawn(&app), Vec::new(), "neither is offered again");
        assert!(mine.is_file());
        assert_eq!(ws.manifest.status, Status::NeedsYou);
    }
}
