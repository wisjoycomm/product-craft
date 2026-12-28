//! A project's design: a FigCraft file in `.docs/design` with one page per feature, each screen a
//! component on it, and a "Flow" page with a live copy of every screen and an arrow from what is
//! pressed to the screen it leads to. An AI draws the screens as SVG (`crates/ai`), FigCraft's
//! command line puts them in the file, and the person changes what they like in FigCraft. Its
//! pictures are what each build is compared with ([`export`]).

use crate::features::{self, Feature, FeatureStatus, RefKind};
use crate::settings::Settings;
use base64::Engine as _;
use product_craft_evidence::{ErrorCode, ToolError};
use product_craft_platform::process::Process;
use serde::Serialize;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DIR: &str = ".docs/design";
/// Which screen leads where, one line each: the Flow page is drawn from it.
pub const FLOW: &str = ".docs/design/flow.md";
/// What [`FLOW`] says of a feature that works without one.
const NO_SCREEN: &str = "It has no screen of its own.";
/// Files FigCraft opens as a design.
pub const FILES: [&str; 5] = ["figcraft", "fig", "penpot", "sketch", "xd"];
const NEW_FILE: &str = "screens.figcraft";
/// No feature is called this: a page by this name is made anew with each drawing.
const FLOW_PAGE: &str = "Flow (all screens)";
/// The numbers beside a feature's pictures, and how its line of what the export made begins.
const LAYOUT: &str = "layout.md";
const MADE: &str = "Pictures of the design: ";
/// Room between two screens, in the design's own pixels.
const GAP: f64 = 200.0;
const SECONDS: u64 = 300;

/// A screen as an AI drew it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    pub svg: String,
}

/// Pressing `pressed` on `screen` leads to `to`; each screen with its feature's title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub feature: String,
    pub screen: String,
    pub pressed: String,
    pub to_feature: String,
    pub to: String,
}

/// What [`draw`] made.
#[derive(Debug, Clone, Serialize)]
pub struct Drawn {
    pub file: PathBuf,
    /// Lines of [`FLOW`] that name a screen or a layer that isn't there: no arrow is drawn for them.
    pub lost: Vec<String>,
}

/// What [`export`] wrote.
#[derive(Debug, Clone, Serialize)]
pub struct Exported {
    pub feature: Feature,
    pub folder: String,
    pub files: Vec<String>,
    pub kind: RefKind,
}

/// FigCraft's command line: the plugin's, else the one on PATH, else the installed app's.
pub fn figcraft(settings: &Settings) -> Option<PathBuf> {
    let plugin = settings.plugins.mcp.iter().find(|m| m.id == "figcraft" || m.command.to_lowercase().contains("figcraft"));
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let installed = ["ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| env(v))
        .flat_map(|base| [base.join("FigCraft"), base.join("Programs").join("FigCraft")])
        .map(|dir| dir.join("figcraft-cli.exe"))
        .chain([PathBuf::from("/Applications/FigCraft.app/Contents/MacOS/figcraft-cli")]);
    plugin
        .map(|m| PathBuf::from(&m.command))
        .filter(|c| !c.as_os_str().is_empty())
        .or_else(|| product_craft_platform::which::which("figcraft-cli"))
        .or_else(|| installed.into_iter().find(|p| p.is_file()))
}

/// [`figcraft`], or what to tell the person.
pub fn needs_figcraft(settings: &Settings) -> Result<PathBuf, ToolError> {
    figcraft(settings).ok_or_else(|| {
        ToolError::new(ErrorCode::EngineMissing, "This needs FigCraft, the app the design is made in.")
            .with_remediation("Install FigCraft (https://github.com/storytold/figcraft), or add it as a plugin (plugins_add) when it's somewhere else.")
    })
}

/// The project's design: `named` (a path from the app's folder), else the one in `.docs/design`.
pub fn file(app: &Path, named: Option<&str>) -> Result<Option<PathBuf>, ToolError> {
    if let Some(f) = named.map(str::trim).filter(|f| !f.is_empty()) {
        if f.contains("..") || Path::new(f).is_absolute() {
            return Err(ToolError::invalid("file is a path inside the project folder, like .docs/design/app.figcraft."));
        }
        let file = app.join(f);
        return if file.is_file() { Ok(Some(file)) } else { Err(ToolError::new(ErrorCode::NotFound, format!("{} isn't there.", file.display()))) };
    }
    let is_design = |p: &PathBuf| p.is_file() && p.extension().is_some_and(|x| FILES.contains(&x.to_string_lossy().to_lowercase().as_str()));
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir(app)).into_iter().flatten().flatten().map(|e| e.path()).filter(is_design).collect();
    match found.len() {
        0 | 1 => Ok(found.pop()),
        _ => Err(ToolError::invalid(".docs/design holds more than one design: say which with file.")),
    }
}

fn dir(app: &Path) -> PathBuf {
    app.join(".docs").join("design")
}

/// One FigCraft command, which may touch only `.docs/design`.
fn command(cli: &Path, app: &Path, args: &[&std::ffi::OsStr]) -> Result<product_craft_platform::process::Output, ToolError> {
    let dir = dir(app);
    std::fs::create_dir_all(&dir).map_err(|e| ToolError::io(dir.display(), e))?;
    Process::new(cli)
        .args(args)
        .arg("--no-system-fonts")
        .arg("--automation-read-root")
        .arg(&dir)
        .arg("--automation-write-root")
        .arg(&dir)
        .timeout(Duration::from_secs(SECONDS))
        .stdout_cap(64 * 1024 * 1024)
        .label("FigCraft")
        .remediation("Install FigCraft, or add it as a plugin (plugins_add).")
        .run()
}

/// Run `steps` on `file`, saving the result there when `save`; what each step returned.
fn run(cli: &Path, app: &Path, file: Option<&Path>, save: Option<&Path>, steps: &[Value]) -> Result<Vec<Value>, ToolError> {
    let script = dir(app).join(".drawing.json");
    std::fs::create_dir_all(dir(app)).map_err(|e| ToolError::io(dir(app).display(), e))?;
    product_craft_platform::write_atomic(&script, Value::from(steps.to_vec()).to_string().as_bytes())?;
    let mut args: Vec<&std::ffi::OsStr> = vec!["run".as_ref(), script.as_ref()];
    if let Some(f) = file {
        args.extend::<[&std::ffi::OsStr; 2]>(["--in".as_ref(), f.as_ref()]);
    }
    if let Some(f) = save {
        args.extend::<[&std::ffi::OsStr; 2]>(["--out".as_ref(), f.as_ref()]);
        if file == save {
            args.push("--in-place".as_ref());
        }
    }
    let out = command(cli, app, &args);
    let _ = std::fs::remove_file(&script);
    let out = out?;
    let lines: Vec<Value> = out.stdout_text().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    if !out.success {
        let failed = lines.iter().rev().find(|l| l["ok"] == false);
        let said = failed.and_then(|l| l["error"].as_str()).map_or_else(|| out.end_text(), str::to_string);
        let mut e = ToolError::new(ErrorCode::ProgramFailed, format!("FigCraft couldn't make the design: {said}"));
        e.details = failed.map(|l| json!({"step": l["step"]}));
        return Err(e);
    }
    Ok(lines.into_iter().map(|mut l| l["result"].take()).collect())
}

fn step(command: &str, params: Value) -> Value {
    json!({"command": command, "params": params})
}

fn named(name: &str, command: &str, params: Value) -> Value {
    json!({"command": command, "as": name, "params": params})
}

fn import(s: &Screen, x: f64) -> Value {
    let data = base64::engine::general_purpose::STANDARD.encode(s.svg.as_bytes());
    json!({"data": data, "name": format!("{}.svg", s.name), "x": x, "y": 0})
}

/// A layer FigCraft laid out: its name, words and box.
#[derive(Debug, Clone, PartialEq)]
struct Layer {
    id: i64,
    name: String,
    text: Option<String>,
    at: [f64; 4],
    depth: usize,
}

const LAYER_FIELDS: [&str; 7] = ["name", "type", "absoluteBounds", "characters", "fills", "fontSize", "cornerRadius"];

/// Every layer of a `node.get` answer, outermost first.
fn layers(node: &Value, depth: usize, out: &mut Vec<Layer>) {
    let b = &node["absoluteBounds"];
    let n = |k: &str| b[k].as_f64().unwrap_or_default();
    out.push(Layer {
        id: node["id"].as_i64().unwrap_or_default(),
        name: node["name"].as_str().unwrap_or_default().to_string(),
        text: node["characters"].as_str().map(str::to_string),
        at: [n("x"), n("y"), n("width"), n("height")],
        depth,
    });
    for c in node["children"].as_array().into_iter().flatten() {
        layers(c, depth + 1, out);
    }
}

/// What's wrong with `screens` as drawings, as FigCraft lays them out: one it can't read, and words
/// that run out of their box or over other words. Nothing is saved.
pub fn check(cli: &Path, app: &Path, screens: &[Screen]) -> Result<Vec<String>, ToolError> {
    let mut wrong = Vec::new();
    for s in screens {
        let steps = [named("s", "file.import", import(s, 0.0)), step("node.get", json!({"id": {"$ref": "s"}, "depth": 64, "fields": LAYER_FIELDS}))];
        match run(cli, app, None, None, &steps) {
            Ok(said) => {
                let warnings = said.first().and_then(|r| r["warnings"].as_array()).into_iter().flatten().filter_map(Value::as_str);
                wrong.extend(warnings.map(|w| format!("{}: FigCraft leaves this out: {w}", s.name)));
                let mut all = Vec::new();
                if let Some(node) = said.get(1) {
                    layers(node, 0, &mut all);
                }
                wrong.extend(out_of_place(&all).into_iter().map(|w| format!("{}: {w}", s.name)));
            }
            // It couldn't be read: the drawing's fault, any other failure isn't.
            Err(e) if e.details.as_ref().is_some_and(|d| d["step"] == 0) => wrong.push(format!("{}: {}", s.name, e.message)),
            Err(e) => return Err(e),
        }
    }
    Ok(wrong)
}

/// Words that don't fit the box they start in, and words over other words.
fn out_of_place(all: &[Layer]) -> Vec<String> {
    let mut wrong = Vec::new();
    let words: Vec<(&Layer, &str)> = all.iter().filter_map(|l| Some((l, l.text.as_deref()?.trim()))).filter(|(_, t)| !t.is_empty()).collect();
    for (i, (l, text)) in words.iter().enumerate() {
        let [x, y, w, h] = l.at;
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let holds = |b: &&Layer| b.text.is_none() && b.at[0] <= cx && cx <= b.at[0] + b.at[2] && b.at[1] <= cy && cy <= b.at[1] + b.at[3];
        // Of the boxes around its middle, the smallest that is meant to hold a line of words.
        let around = all.iter().filter(holds).filter(|b| b.at[3] >= h * 0.9 && b.at[2] >= h);
        if let Some(b) = around.min_by(|a, b| (a.at[2] * a.at[3]).total_cmp(&(b.at[2] * b.at[3])))
            && (x < b.at[0] - 1.0 || x + w > b.at[0] + b.at[2] + 1.0)
        {
            let over = (b.at[0] - x).max(x + w - b.at[0] - b.at[2]);
            wrong.push(format!("\"{text}\" is {over:.0} px wider than the room it has in \"{}\"", b.name));
        }
        for (o, other) in &words[i + 1..] {
            let side = |a: f64, aw: f64, b: f64, bw: f64| (a + aw).min(b + bw) - a.max(b);
            let (dx, dy) = (side(x, w, o.at[0], o.at[2]), side(y, h, o.at[1], o.at[3]));
            if dx > 2.0 && dy > 0.4 * h.min(o.at[3]) {
                wrong.push(format!("\"{text}\" and \"{other}\" are drawn over each other"));
            }
        }
    }
    wrong
}

/// [`FLOW`]: where each screen leads, and the features without one.
#[derive(Debug, Clone, Default, PartialEq)]
struct Flow {
    links: Vec<Link>,
    without: Vec<String>,
}

impl Flow {
    /// Under a heading per feature, `- <screen>: <what is pressed> -> <screen>`, or
    /// `-> <feature> / <screen>` for another feature's.
    fn parse(text: &str) -> Flow {
        let mut feature = String::new();
        let mut flow = Flow::default();
        for line in text.lines().map(str::trim) {
            if let Some(h) = line.strip_prefix("## ") {
                feature = h.trim().to_string();
            } else if line == NO_SCREEN {
                flow.without.push(feature.clone());
            } else if let Some(l) = line.strip_prefix("- ").and_then(|l| link(&feature, l)) {
                flow.links.push(l);
            }
        }
        flow
    }

    fn read(app: &Path) -> Flow {
        Flow::parse(&std::fs::read_to_string(dir(app).join("flow.md")).unwrap_or_default())
    }

    /// Forget what it says of the feature called `title`, to say it anew.
    fn forget(&mut self, title: &str) {
        self.links.retain(|l| !same(&l.feature, title));
        self.without.retain(|t| !same(t, title));
    }

    fn text(&self) -> String {
        let mut out =
            "# Where each screen leads\n\nThe Flow page of the design is drawn from these lines: `- <screen>: <what is pressed> -> <screen>`.\n".to_string();
        let mut titles: Vec<&str> = Vec::new();
        for l in &self.links {
            if !titles.contains(&l.feature.as_str()) {
                titles.push(&l.feature);
            }
        }
        for title in titles {
            let _ = write!(out, "\n## {title}\n");
            for l in self.links.iter().filter(|l| l.feature == title) {
                let to = if l.to_feature == l.feature { l.to.clone() } else { format!("{} / {}", l.to_feature, l.to) };
                let _ = writeln!(out, "- {}: {} -> {to}", l.screen, l.pressed);
            }
        }
        for title in &self.without {
            let _ = write!(out, "\n## {title}\n{NO_SCREEN}\n");
        }
        out
    }

    fn save(&self, app: &Path) -> Result<(), ToolError> {
        std::fs::create_dir_all(dir(app)).map_err(|e| ToolError::io(dir(app).display(), e))?;
        product_craft_platform::write_atomic(&dir(app).join("flow.md"), self.text().as_bytes())
    }
}

/// The features whose screens are still to be drawn: with a spec to draw from, not built yet (what is
/// built would then be held to a picture it never saw), without pictures, and not known to have no
/// screen.
pub fn undrawn(app: &Path) -> Vec<Feature> {
    let without = Flow::read(app).without;
    let to_build = |s: FeatureStatus| matches!(s, FeatureStatus::NeedsApproval | FeatureStatus::Approved | FeatureStatus::Queued | FeatureStatus::Blocked);
    let wanted = |f: &Feature| to_build(f.status) && f.images.is_empty() && !without.iter().any(|t| same(t, &f.title));
    features::list(app).into_iter().filter(wanted).collect()
}

/// `feature` works without a screen of its own, so it isn't offered to be drawn again.
pub fn has_no_screen(app: &Path, feature: &Feature) -> Result<(), ToolError> {
    let mut flow = Flow::read(app);
    flow.forget(&feature.title);
    flow.without.push(feature.title.clone());
    flow.save(app)
}

/// One line of the flow, for a screen of `feature`.
pub fn link(feature: &str, line: &str) -> Option<Link> {
    let (from, to) = line.split_once("->").or_else(|| line.split_once('→'))?;
    let (screen, pressed) = from.split_once(':')?;
    let plain = |s: &str| s.trim().trim_matches(['"', '`', '*', '“', '”']).trim().to_string();
    let (to_feature, to) = to.split_once(" / ").map_or_else(|| (feature.to_string(), plain(to)), |(f, s)| (plain(f), plain(s)));
    let l = Link { feature: feature.to_string(), screen: plain(screen), pressed: plain(pressed), to_feature, to };
    [&l.screen, &l.pressed, &l.to].iter().all(|s| !s.is_empty()).then_some(l)
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Put a feature's `screens` in the project's design, each a component on the feature's page, and
/// draw the Flow page again from all features' screens and `leads`, this feature's lines of the
/// flow. The page it had is kept as "<title> (before)": the person may have changed it.
pub fn draw(cli: &Path, app: &Path, feature: &Feature, screens: &[Screen], leads: Vec<Link>) -> Result<Drawn, ToolError> {
    let old = file(app, None)?;
    if let Some(f) = old.as_ref().filter(|f| f.extension().is_none_or(|x| !x.eq_ignore_ascii_case("figcraft"))) {
        return Err(ToolError::invalid(format!("The design is {}, which can't hold everything that is drawn.", f.display()))
            .with_remediation("Open it in FigCraft, save it as a .figcraft file in .docs/design, and take the other one away."));
    }
    let to = old.clone().unwrap_or_else(|| dir(app).join(NEW_FILE));
    let pages = match &old {
        Some(f) => {
            let out = command(cli, app, &["info".as_ref(), f.as_ref(), "--json".as_ref()])?;
            if !out.success {
                return Err(ToolError::new(ErrorCode::ProgramFailed, format!("FigCraft can't read {}: {}", f.display(), out.end_text())));
            }
            serde_json::from_str::<Value>(&out.stdout_text()).map(|mut v| v["pages"].take()).unwrap_or_default()
        }
        None => Value::Null,
    };
    let pages: Vec<&Value> = pages.as_array().into_iter().flatten().collect();
    let page_name = |p: &Value| p["name"].as_str().unwrap_or_default().to_string();
    let before = format!("{} (before)", feature.title);

    let mut steps = Vec::new();
    for p in &pages {
        if same(&page_name(p), &feature.title) {
            steps.push(step("page.rename", json!({"id": p["id"], "name": before})));
        }
    }
    steps.push(named("page", "page.add", json!({"name": feature.title})));
    steps.push(step("page.select", json!({"id": {"$ref": "page"}})));
    let mut x = 0.0;
    for (i, s) in screens.iter().enumerate() {
        let id = format!("screen{i}");
        steps.push(named(&format!("{id}-drawn"), "file.import", import(s, x)));
        let drawn = json!([{"$ref": format!("{id}-drawn")}]);
        steps.push(step("node.set", json!({"ids": drawn, "props": {"name": s.name}})));
        steps.push(named(&id, "component.create", json!({"ids": drawn})));
        x += width(&s.svg) + GAP;
    }
    // Taken away once another page is there: a file always has one.
    for p in pages.iter().filter(|p| same(&page_name(p), &before) || same(&page_name(p), FLOW_PAGE)) {
        steps.push(step("page.delete", json!({"id": p["id"]})));
    }
    if old.is_none() {
        // The empty page a new file starts with.
        steps.push(step("page.delete", json!({"id": 1})));
    }

    // The flow: a row per feature, a live copy of each of its screens.
    steps.push(named("flow", "page.add", json!({"name": FLOW_PAGE})));
    steps.push(step("page.move", json!({"id": {"$ref": "flow"}, "index": 0})));
    steps.push(step("page.select", json!({"id": {"$ref": "flow"}})));
    let mut copies: Vec<(String, String, usize)> = Vec::new();
    let mut y = 0.0;
    for f in features::list(app) {
        // (name, main component, width, height)
        let row: Vec<(String, Value, f64, f64)> = if f.slug == feature.slug {
            screens.iter().enumerate().map(|(i, s)| (s.name.clone(), json!({"$ref": format!("screen{i}")}), width(&s.svg), height(&s.svg))).collect()
        } else {
            let page = pages.iter().find(|p| same(&page_name(p), &f.title));
            let frames = page.and_then(|p| p["frames"].as_array()).into_iter().flatten().filter(|n| n["type"] == "COMPONENT");
            let n = |v: &Value| v.as_f64().unwrap_or_default();
            frames.map(|s| (s["name"].as_str().unwrap_or_default().to_string(), s["id"].clone(), n(&s["width"]), n(&s["height"]))).collect()
        };
        if row.is_empty() {
            continue;
        }
        let title = json!({"type": "text", "x": 0, "y": y, "text": f.title, "name": f.title, "props": {"fontSize": 40}});
        steps.push(step("node.create", title));
        let (mut x, top) = (0.0, y + 80.0);
        for (name, main, w, _) in &row {
            let copy = format!("copy{}", copies.len());
            steps.push(named(&copy, "instance.create", json!({"component": main, "x": x, "y": top})));
            copies.push((f.title.clone(), name.clone(), steps.len()));
            steps.push(step("node.get", json!({"id": {"$ref": copy}, "depth": 64, "fields": LAYER_FIELDS})));
            x += w + GAP;
        }
        y = top + row.iter().map(|r| r.3).fold(0.0, f64::max) + GAP;
    }

    let mut flow = Flow::read(app);
    flow.forget(&feature.title);
    flow.links.extend(leads);

    let said = run(cli, app, old.as_deref(), Some(&to), &steps)?;
    let copies: Vec<(String, String, Vec<Layer>)> = copies
        .into_iter()
        .map(|(feature, name, at)| {
            let mut inside = Vec::new();
            if let Some(node) = said.get(at) {
                layers(node, 0, &mut inside);
            }
            (feature, name, inside)
        })
        .collect();
    let (steps, lost) = arrows(&copies, &flow.links);
    if !steps.is_empty() {
        run(cli, app, Some(&to), Some(&to), &steps)?;
    }
    flow.save(app)?;
    Ok(Drawn { file: to, lost })
}

/// The steps that make each link work when the flow is played, with an arrow that shows it, and the
/// links whose screen or layer isn't there.
fn arrows(copies: &[(String, String, Vec<Layer>)], all: &[Link]) -> (Vec<Value>, Vec<String>) {
    let mut steps = Vec::new();
    let mut lost = Vec::new();
    let find = |feature: &str, name: &str| copies.iter().find(|(f, n, _)| same(f, feature) && same(n, name)).map(|(_, _, inside)| inside);
    if let Some(first) = copies.first().and_then(|(_, _, inside)| inside.first()) {
        steps.push(step("page.select", json!({"index": 0})));
        steps.push(step("proto.flow.add", json!({"start": first.id, "name": FLOW_PAGE})));
    }
    for l in all {
        let screen = find(&l.feature, &l.screen);
        let pressed = screen.and_then(|inside| inside.iter().skip(1).find(|x| same(&x.name, &l.pressed)));
        let target = find(&l.to_feature, &l.to).and_then(|inside| inside.first());
        let (Some(on), Some(from), Some(to)) = (screen.and_then(|inside| inside.first()), pressed, target) else {
            let what = if target.is_none() { format!("there is no screen \"{}\"", l.to) } else { format!("\"{}\" isn't on \"{}\"", l.pressed, l.screen) };
            lost.push(format!("{}: {} -> {}: {what}", l.screen, l.pressed, l.to));
            continue;
        };
        steps.push(step("proto.interaction.add", json!({"id": from.id, "dest": to.id})));
        let props = json!({"fill": null, "stroke": "#0D99FF", "strokeWeight": 3, "endCap": "triangleArrow"});
        let arrow = json!({"type": "vector", "path": way(from.at, on.at, to.at), "name": format!("{} to {}", l.pressed, l.to), "props": props});
        steps.push(step("node.create", arrow));
    }
    (steps, lost)
}

/// An arrow's path from what is pressed, on the screen `on`, to another screen, in the room between
/// them: out of the side that faces the other one and into the side that faces back, or, for a
/// screen above or below, around both on the side it starts nearer to.
fn way([x, y, w, h]: [f64; 4], on: [f64; 4], to: [f64; 4]) -> String {
    let (off, down) = (x + w / 2.0 - on[0] - on[2] / 2.0, to[1] > y);
    // A button as wide as the screen starts at neither side: the way there and the way back differ.
    let near_left = if off.abs() < 1.0 { down } else { off < 0.0 };
    let (out_left, in_left) = if to[0] >= on[0] + on[2] {
        (false, true)
    } else if to[0] + to[2] <= on[0] {
        (true, false)
    } else {
        (near_left, near_left)
    };
    // A side of a box, and a point in the room beyond it.
    let side = |b: [f64; 4], left: bool| if left { (b[0], b[0] - GAP * 0.8) } else { (b[0] + b[2], b[0] + b[2] + GAP * 0.8) };
    let (sx, sy) = (if out_left { x } else { x + w }, y + h / 2.0);
    let (ex, bend_in) = side(to, in_left);
    let bend_out = side(on, out_left).1;
    let ey = to[1] + (sy - on[1]).clamp(to[3] * 0.1, to[3] * 0.8);
    format!("M{sx:.0} {sy:.0} C {bend_out:.0} {sy:.0} {bend_in:.0} {ey:.0} {ex:.0} {ey:.0}")
}

fn width(svg: &str) -> f64 {
    size(svg, "width", 2)
}

fn height(svg: &str) -> f64 {
    size(svg, "height", 3)
}

/// The size an SVG's first tag gives, in the attribute or as that number of its viewBox.
fn size(svg: &str, attribute: &str, in_box: usize) -> f64 {
    let tag = svg.find("<svg").and_then(|at| svg.get(at..)).and_then(|s| s.split('>').next()).unwrap_or_default();
    let value = |name: &str| {
        let rest = tag.split_once(&format!(" {name}=")).map(|(_, r)| r)?;
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        rest.get(1..)?.split(quote).next()
    };
    let own = value(attribute).and_then(|v| v.trim().trim_end_matches("px").parse::<f64>().ok());
    own.or_else(|| value("viewBox")?.split([' ', ',']).filter(|n| !n.is_empty()).nth(in_box)?.parse().ok()).unwrap_or(400.0)
}

/// Export each screen on `page` of the design as a picture into `.docs/design/<feature>/`, with its
/// places, sizes and words in `layout.md` beside them, and list that folder under the spec's
/// Reference images. Pictures an earlier export made of screens since renamed or removed go; any
/// other file the person keeps there stays, and an export that fails changes nothing.
pub fn export(cli: &Path, app: &Path, feature: &Feature, file: &Path, page: &str, art: Option<bool>) -> Result<Exported, ToolError> {
    let out = dir(app).join(&feature.slug);
    let fresh = out.join(".new");
    let _ = std::fs::remove_dir_all(&fresh);
    std::fs::create_dir_all(&fresh).map_err(|e| ToolError::io(fresh.display(), e))?;
    let files = export_to(cli, app, file, page, &fresh).and_then(|files| {
        let before = std::fs::read_to_string(out.join(LAYOUT)).unwrap_or_default();
        for old in made_before(&before).into_iter().filter(|old| !files.iter().any(|f| f == old)) {
            let _ = std::fs::remove_file(out.join(old));
        }
        for f in &files {
            std::fs::rename(fresh.join(f), out.join(f)).map_err(|e| ToolError::io(out.join(f).display(), e))?;
        }
        Ok(files)
    });
    let _ = std::fs::remove_dir_all(&fresh);
    let files = files?;
    let folder = format!("{DIR}/{}/", feature.slug);
    let kind = match art {
        Some(true) => RefKind::Art,
        Some(false) => RefKind::Layout,
        None => feature.images.iter().find(|i| i.path == folder).map_or(RefKind::Layout, |i| i.kind),
    };
    let rel = file.strip_prefix(app).map(|r| r.display().to_string().replace('\\', "/")).unwrap_or_default();
    // The numbers are for a builder that can't see pictures; without them the pictures still count.
    let numbers = measured(cli, app, file, page).unwrap_or_else(|e| {
        log::warn!("the measurements of {rel} weren't written: {}", e.message);
        String::new()
    });
    product_craft_platform::write_atomic(&out.join(LAYOUT), format!("{MADE}{}\n\n{numbers}", files.join(" | ")).as_bytes())?;
    let feature = features::set_reference(feature, &folder, kind, &format!("{} screens, from {rel} page {page:?}", feature.title))?;
    Ok(Exported { feature, folder, files, kind })
}

/// FigCraft's pictures of the screens on `page`, in the empty folder `out`: their names.
fn export_to(cli: &Path, app: &Path, file: &Path, page: &str, out: &Path) -> Result<Vec<String>, ToolError> {
    // A design kept elsewhere in the project is read where it is.
    let run = Process::new(cli)
        .arg("export")
        .arg(file)
        .args(["--page", page, "--no-system-fonts", "--out"])
        .arg(out)
        .arg("--automation-read-root")
        .arg(app)
        .arg("--automation-write-root")
        .arg(out)
        .timeout(Duration::from_secs(SECONDS))
        .label("FigCraft export")
        .remediation("Install FigCraft, or add it as a plugin (plugins_add).")
        .run()?;
    if !run.success {
        return Err(ToolError::new(ErrorCode::ProgramFailed, format!("FigCraft couldn't export page {page:?}: {}", run.end_text()))
            .with_remediation("Name the page after the feature, or pass page."));
    }
    let made = std::fs::read_dir(out).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let mut files: Vec<String> = made.filter(|f| f.ends_with(".png")).collect();
    files.sort();
    if files.is_empty() {
        return Err(ToolError::invalid(format!("Page {page:?} has no frames to export.")).with_remediation("Draw each screen as a frame on it."));
    }
    Ok(files)
}

/// The pictures the export that wrote this [`LAYOUT`] made; only ever files right beside it.
fn made_before(layout: &str) -> Vec<&str> {
    let names = layout.lines().find_map(|l| l.strip_prefix(MADE)).unwrap_or_default();
    names.split(" | ").map(str::trim).filter(|n| n.ends_with(".png") && !n.contains(['/', '\\', ':'])).collect()
}

/// The places, sizes and words of every screen on `page`, as text.
fn measured(cli: &Path, app: &Path, file: &Path, page: &str) -> Result<String, ToolError> {
    let info = command(cli, app, &["info".as_ref(), file.as_ref(), "--json".as_ref()])?;
    let info: Value = serde_json::from_str(&info.stdout_text()).map_err(|e| ToolError::internal(format!("FigCraft's answer: {e}")))?;
    let pages = info["pages"].as_array().into_iter().flatten();
    let frames: Vec<&Value> = pages.filter(|p| p["name"].as_str().is_some_and(|n| same(n, page))).flat_map(|p| p["frames"].as_array()).flatten().collect();
    let steps: Vec<Value> = frames.iter().map(|f| step("node.get", json!({"id": f["id"], "depth": 64, "fields": LAYER_FIELDS}))).collect();
    let mut out = "Each screen's layers as the design has them, in its own pixels from the screen's top left: x, y, width × height.\n".to_string();
    for node in run(cli, app, Some(file), None, &steps)? {
        let mut all = Vec::new();
        layers(&node, 0, &mut all);
        let Some(screen) = all.first().cloned() else { continue };
        let _ = write!(out, "\n## {} ({:.0} × {:.0})\n\n", screen.name, screen.at[2], screen.at[3]);
        let mut looks = Vec::new();
        look(&node, &mut looks);
        for (l, look) in all.iter().zip(&looks).skip(1) {
            let said = l.text.as_deref().map(|t| format!(" \"{}\"", t.replace('\n', " / "))).unwrap_or_default();
            let name = if l.text.as_deref() == Some(l.name.as_str()) { "text" } else { l.name.as_str() };
            let indent = "  ".repeat(l.depth - 1);
            let _ =
                writeln!(out, "{indent}- {name}{said}: {:.0}, {:.0}, {:.0} × {:.0}{look}", l.at[0] - screen.at[0], l.at[1] - screen.at[1], l.at[2], l.at[3]);
        }
    }
    Ok(out)
}

/// The colour, text size and corners of each layer, in [`layers`]' order.
fn look(node: &Value, out: &mut Vec<String>) {
    let mut s = String::new();
    for c in node["fills"].as_array().into_iter().flatten().filter_map(|f| f["color"].as_str()) {
        let _ = write!(s, ", {c}");
    }
    if let Some(n) = node["fontSize"].as_f64() {
        let _ = write!(s, ", {n:.0} px text");
    }
    if let Some(n) = node["cornerRadius"].as_f64().filter(|n| *n > 0.0) {
        let _ = write!(s, ", corners {n:.0}");
    }
    out.push(s);
    for c in node["children"].as_array().into_iter().flatten() {
        look(c, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(id: i64, name: &str, text: Option<&str>, at: [f64; 4]) -> Layer {
        Layer { id, name: name.into(), text: text.map(str::to_string), at, depth: usize::from(id > 0) }
    }

    #[test]
    fn words_too_wide_for_their_button_or_over_others_are_found() {
        let mut all = vec![
            layer(0, "Cart", None, [0.0, 0.0, 390.0, 844.0]),
            layer(1, "Button", None, [24.0, 700.0, 100.0, 40.0]),
            layer(2, "label", Some("Pay"), [50.0, 710.0, 40.0, 20.0]),
            layer(3, "title", Some("Cart"), [24.0, 40.0, 80.0, 30.0]),
        ];
        assert_eq!(out_of_place(&all), Vec::<String>::new());
        all[2].at = [10.0, 710.0, 140.0, 20.0];
        all.push(layer(4, "note", Some("3 teas"), [60.0, 45.0, 60.0, 20.0]));
        let wrong = out_of_place(&all);
        assert!(wrong.len() == 2 && wrong[0].contains("\"Pay\"") && wrong[1].contains("\"Cart\" and \"3 teas\""), "{wrong:?}");
    }

    #[test]
    fn the_flow_keeps_every_features_lines_and_draws_what_is_there() {
        let text = "## Menu\n- Teas: \"Cart button\" -> Cart / Basket\n\n## Cart\n- Basket: Back → Menu / Teas\n- Basket: Pay -> Gone\n- no way out\n\n## Totals\nIt has no screen of its own.\n";
        let flow = Flow::parse(text);
        assert_eq!((flow.links.len(), flow.without.as_slice()), (3, ["Totals".to_string()].as_slice()));
        assert_eq!(Flow::parse(&flow.text()), flow);
        let screen = |f: &str, n: &str, id: i64, x: f64, button: &str| {
            (f.to_string(), n.to_string(), vec![layer(id, n, None, [x, 0.0, 390.0, 844.0]), layer(id + 1, button, None, [x + 24.0, 700.0, 100.0, 40.0])])
        };
        let (steps, lost) = arrows(&[screen("Menu", "Teas", 10, 0.0, "Cart button"), screen("Cart", "Basket", 20, 590.0, "Back")], &flow.links);
        let played: Vec<_> = steps.iter().filter(|s| s["command"] == "proto.interaction.add").map(|s| s["params"].clone()).collect();
        assert_eq!(played, [json!({"id": 11, "dest": 20}), json!({"id": 21, "dest": 10})]);
        assert!(lost.len() == 1 && lost[0].contains("no screen \"Gone\""), "{lost:?}");
    }

    #[test]
    fn an_export_takes_away_only_pictures_an_export_made() {
        let layout = format!("{MADE}Cart.png | ../../logo.png | notes.md | C:x.png\n\n## Cart (390 × 844)\n");
        assert_eq!(made_before(&layout), ["Cart.png"]);
        assert!(made_before("# My own notes\n- mine.png\n").is_empty());
    }

    #[test]
    fn an_arrow_to_a_screen_above_or_below_goes_around_the_words_on_both() {
        let (menu, cart) = ([0.0, 0.0, 390.0, 844.0], [0.0, 1124.0, 390.0, 844.0]);
        let wide = [24.0, 740.0, 342.0, 56.0];
        for (pressed, on, to) in [(wide, menu, cart), ([24.0, 1864.0, 342.0, 56.0], cart, menu), ([330.0, 44.0, 40.0, 40.0], menu, cart)] {
            let path = way(pressed, on, to);
            let at: Vec<f64> = path.split(' ').filter_map(|n| n.trim_start_matches('M').parse().ok()).collect();
            let beyond = |x: f64| x < on[0] || x > on[0] + on[2];
            assert!(at.len() == 8 && beyond(at[2]) && beyond(at[4]), "{path}");
        }
    }
}
