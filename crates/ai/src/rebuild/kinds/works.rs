//! Whether a site works, whatever it looks like: its scripts run, its files load, its links lead
//! somewhere and, for a copy, it has every part, price and colour the original has. Likeness in
//! pictures alone called a copy ready with a wrong price, with every link dead and with a product
//! missing, and a new site ready once it built.
//!
//! Where the person asked for something to differ from the original, the builder says so in
//! `.docs/differences.json` beside the app's other docs, quoting them. The quote has to be in what they wrote, so a builder can't
//! excuse its own mistake.

use super::website::{Route, design_values, missing_colours, open_and_capture, read_json, words};
use super::*;
use product_craft_engine::feed::{self, FeedItem};
use product_craft_engine::workspace::Claim;
use product_craft_platform::serve;
use regex::Regex;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// What a website's builder is told about its links and pages; `copy`: it recreates a site.
pub(super) fn links_brief(copy: bool) -> String {
    let elsewhere = if copy { ", or, for a page of the original you don't rebuild, to its full address on the original site" } else { "" };
    format!(
        "Every link must lead somewhere: to a page you build, or to a place on the page (an element with that id){elsewhere}. Leave no # placeholders. After each build Product Craft opens the site, follows its links, and reads what goes wrong on each page: script errors, files that don't load, blank pages, pages that scroll sideways. Any of them keeps the build from being ready."
    )
}

/// How a copy's builder records what the person asked to differ from the original.
pub(super) fn differences_brief(ws: &Workspace) -> String {
    format!(
        "What the person asks for comes before the original. Where they ask for something to differ from it, do what they ask and record it in {DIFFERENCES_FILE} in {}, or the check holds you to the original there: a list of {{\"what\": \"parts\", \"prices\", \"colours\" or \"look\" (the whole look), \"page\": \"/about\" (leave it out for every page), \"asked\": \"<their exact words>\"}}. Quote only what they wrote: a quote that isn't in their messages doesn't count, and they see it.",
        ws.app_place()
    )
}

/// Pages a copy links to beyond the ones studied that are opened too, to see that they work.
pub(super) const LINKED_PAGES: usize = 6;
/// Most problems of one sort a claim names; the rest are counted.
const NAMED: usize = 8;
/// A path no site has. What the build shows for it (its start page, or its own "not found") is
/// what it shows for any path it has no page for.
const NO_SUCH_PAGE: &str = "/craft-no-such-page";
/// A page's outline and figures are cut at these; past them, what's missing can't be told.
const OUTLINE_CUT: usize = 900;
const FIGURES_CUT: usize = 300;

/// One page of the build as the check saw it.
pub(super) struct Seen {
    /// What a claim calls it: "The start page", "/about".
    pub page: String,
    pub path: String,
    /// The original's capture of the same page, when there is one.
    pub original: Option<Value>,
    pub built: Value,
}

/// The first few of `items`, and how many more there are.
pub(in crate::rebuild) fn some_of(items: &[String]) -> String {
    let more = items.len().saturating_sub(NAMED);
    let shown = items.iter().take(NAMED).cloned().collect::<Vec<_>>().join("; ");
    if more == 0 { shown } else { format!("{shown}; and {more} more") }
}

fn text_of(v: &Value) -> &str {
    v.get("text").and_then(Value::as_str).unwrap_or_default()
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn same_words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

// ---------------------------------------------------------------------------------------------
// Links

/// A link as a claim names it.
fn named(text: &str) -> String {
    if text.trim().is_empty() { "a link without text".into() } else { format!("\"{}\"", text.trim()) }
}

/// The path of a web address, without its query and fragment.
fn path_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1.split(['?', '#']).next()?;
    Some(rest.split_once('/').map_or_else(|| "/".to_string(), |(_, p)| format!("/{p}")))
}

fn same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// The links of one page of the build that go nowhere by themselves: to a place that isn't on the
/// page, or a stand-in (`#`, `javascript:`) where the original's link of the same name goes
/// somewhere. A stand-in with no original to compare with may be a control its script handles.
pub(super) fn dead_ends(original: Option<&Value>, built: &Value) -> Vec<String> {
    let mut out: Vec<String> = list(built, "lost_anchors")
        .map(|l| format!("{} goes to {}, which isn't on the page", named(text_of(l)), l.get("to").and_then(Value::as_str).unwrap_or("#")))
        .collect();
    let href = |l: &Value| l.get("href").and_then(Value::as_str).unwrap_or_default().to_string();
    if let Some(o) = original {
        let own = o.get("url").and_then(Value::as_str).and_then(path_of).unwrap_or_else(|| "/".into());
        // Where the original's link goes, when that's another page or a place on this one.
        let leads = |l: &Value| {
            let place = || l.get("in_page").is_some().then(|| "a place on the page".to_string());
            path_of(&href(l)).filter(|p| !same_path(p, &own)).or_else(place)
        };
        let theirs: BTreeMap<String, String> = list(o, "links").filter_map(|l| Some((same_words(text_of(l)), leads(l)?))).collect();
        for l in list(built, "links").filter(|l| href(l).ends_with('#') || href(l).starts_with("javascript:")) {
            if let Some(to) = theirs.get(&same_words(text_of(l))).filter(|_| !text_of(l).trim().is_empty()) {
                out.push(format!("{} goes nowhere (the original's goes to {to})", named(text_of(l))));
            }
        }
    }
    out.dedup();
    out
}

/// Whether two pages, each with the path it was opened at, show the same words, but for each
/// naming its own path: "No page at /careers".
fn show_the_same((a, a_path): (&Value, &str), (b, b_path): (&Value, &str)) -> bool {
    let (a, b) = (words(text_of(a)), words(text_of(b)));
    let only = |x: &BTreeMap<String, usize>, y: &BTreeMap<String, usize>| -> Vec<String> {
        x.iter().filter(|(w, n)| y.get(*w).copied().unwrap_or(0) < **n).map(|(w, _)| w.clone()).collect()
    };
    let names = |own: &[String], path: &str| own.iter().all(|w| words(path).contains_key(w));
    let (ours, theirs) = (only(&a, &b), only(&b, &a));
    ours.is_empty() == theirs.is_empty() && names(&ours, a_path) && names(&theirs, b_path)
}

/// Follow the build's own links from the pages in `seen`: open the ones the check hasn't looked at
/// (at most `max`, added to `seen`) with `look`, and return the links that lead nowhere, each with
/// the page it's on. A path the build has no file for is served its start page (as a host set up
/// for a single-page app does), whose script may know the path; one that shows what any unknown
/// path does leads nowhere.
pub(super) fn follow_links(
    site: &Path,
    base: &str,
    seen: &mut Vec<Seen>,
    max: usize,
    mut look: impl FnMut(&Route) -> Result<Option<Value>, ToolError>,
) -> Result<Vec<String>, ToolError> {
    let site = std::fs::canonicalize(site).unwrap_or_else(|_| site.to_path_buf());
    let start = serve::resolve(&site, "/");
    let origin = base.trim_end_matches('/').to_string();
    let norm = |p: &str| p.trim_end_matches('/').to_string();
    let mut judged: BTreeSet<String> = seen.iter().map(|s| norm(&s.path)).chain([String::new(), "/index.html".into()]).collect();
    let (mut dead, mut opened, mut at) = (Vec::new(), 0, 0);
    let mut nowhere: Option<Vec<(Value, String)>> = None;
    while let Some(page) = seen.get(at) {
        at += 1;
        let on = page.page.clone();
        dead.extend(dead_ends(page.original.as_ref(), &page.built).into_iter().map(|d| format!("{on}: {d}")));
        let links: Vec<(String, String)> = list(&page.built, "links")
            .filter_map(|l| {
                let url = l.get("href").and_then(Value::as_str)?;
                let here = url.strip_prefix(&origin).is_some_and(|r| r.is_empty() || r.starts_with(['/', '?', '#']));
                here.then(|| Some((text_of(l).to_string(), path_of(url)?))).flatten()
            })
            .collect();
        for (text, path) in links {
            if !judged.insert(norm(&path)) {
                continue;
            }
            let Some(file) = serve::resolve(&site, &path) else {
                dead.push(format!("{on}: {} goes to {path}, which isn't in the build", named(&text)));
                continue;
            };
            let is_page = file.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
            if !is_page || opened >= max {
                continue;
            }
            opened += 1;
            let slug = path.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect::<String>();
            let slug = Some(slug.trim_matches('-').to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("page-{opened}"));
            let route = Route { url: format!("{origin}{path}"), path: path.clone(), slug };
            let Some(built) = look(&route)? else {
                dead.push(format!("{on}: {} goes to {path}, which didn't open", named(&text)));
                continue;
            };
            let guessed = Some(&file) == start.as_ref();
            if guessed && nowhere.is_none() {
                let none = Route { url: format!("{origin}{NO_SUCH_PAGE}"), path: NO_SUCH_PAGE.into(), slug: "no-such-page".into() };
                let unknown = look(&none)?.map(|v| (v, NO_SUCH_PAGE.to_string()));
                nowhere = Some(unknown.into_iter().chain(seen.first().map(|s| (s.built.clone(), "/".to_string()))).collect());
            }
            if guessed && nowhere.iter().flatten().any(|(v, p)| show_the_same((&built, &path), (v, p))) {
                dead.push(format!("{on}: {} goes to {path}, which the build has no page for", named(&text)));
            } else {
                seen.push(Seen { page: path.clone(), path, original: None, built });
            }
        }
    }
    Ok(dead)
}

/// The claim that every link leads somewhere.
pub(super) fn links_claim(dead: &[String]) -> Claim {
    Claim::new("Every link leads somewhere", dead.is_empty(), some_of(dead))
}

/// The titles of the features still to build. Until there are none, what a site lacks may only be
/// not built yet: its links aren't held to lead somewhere, nor a copy to look like its original.
pub(super) fn still_to_build(ws: &Workspace) -> Vec<String> {
    product_craft_engine::features::still_to_build(&ws.app_dir()).into_iter().map(|f| f.title).collect()
}

// ---------------------------------------------------------------------------------------------
// A page of the build on its own

/// What any page must do, judged on the build alone: show something, log no errors, load every
/// file it asks for, and not scroll sideways at any width. A request a script makes to the site's
/// own server isn't a file: the check serves the built files only, so that server isn't running.
pub(super) fn alone_claims(page: &str, built: &Value) -> Vec<Claim> {
    let mut out = vec![Claim::new(format!("{page} shows something"), !blank(built), "it's blank")];
    for l in list(built, "layouts") {
        let n = |k: &str| l.get(k).and_then(Value::as_u64).unwrap_or(0);
        let phone = if n("page_w") == 980 && n("width") < 980 { ", as a phone shows a page without a viewport meta tag" } else { "" };
        let wide = format!("it's {} px wide{phone}", n("page_w"));
        out.push(Claim::new(format!("{page} doesn't scroll sideways at {} px", n("width")), n("page_w") <= n("width") + 1, wide));
    }
    if built.get("health").is_some() {
        let errors = super::website::new_errors(&Value::Null, built);
        out.push(Claim::new(format!("{page} logs no errors"), errors.is_empty(), some_of(&errors)));
        let failing = super::website::new_failures(&Value::Null, &without_calls(built));
        out.push(Claim::new(format!("{page} loads every file it asks for"), failing.is_empty(), some_of(&failing)));
    }
    out
}

/// Nothing to see: no words, no parts, and no drawing or embedded page.
pub(super) fn blank(built: &Value) -> bool {
    text_of(built).trim().is_empty() && list(built, "outline").next().is_none() && built.get("drawn").and_then(Value::as_u64).unwrap_or(0) == 0
}

/// `built` without the failed requests its scripts made (`fetch`, XHR).
fn without_calls(built: &Value) -> Value {
    let kept: Vec<Value> = failed_requests(built).filter(|f| !is_call(f)).cloned().collect();
    json!({"meta": built.get("meta"), "health": {"failed_requests": kept}})
}

fn failed_requests(built: &Value) -> impl Iterator<Item = &Value> {
    built.pointer("/health/failed_requests").and_then(Value::as_array).into_iter().flatten()
}

fn is_call(request: &Value) -> bool {
    matches!(request.get("type").and_then(Value::as_str), Some("Fetch" | "XHR"))
}

/// The addresses a page's scripts called without an answer, once each.
fn unanswered_calls(built: &Value) -> BTreeSet<String> {
    failed_requests(built).filter(|f| is_call(f)).filter_map(|f| f.get("url").and_then(Value::as_str).and_then(path_of)).collect()
}

// ---------------------------------------------------------------------------------------------
// A copy beside its original

/// What the person asked to differ from the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum What {
    /// Headings, form fields, buttons and links the original has.
    Parts,
    Prices,
    #[serde(alias = "colors")]
    Colours,
    /// The whole look: the pictures aren't meant to match.
    Look,
}

#[derive(Debug, Clone, Deserialize)]
struct Difference {
    what: What,
    /// The page's path; left out: the whole site.
    #[serde(default)]
    page: Option<String>,
    /// The person's own words.
    asked: String,
}

/// The differences the person asked for, as the builder recorded them in [`DIFFERENCES_FILE`].
#[derive(Debug, Default)]
pub(super) struct Asked {
    /// The person chose art of its own when they made the project: its colours, fonts and
    /// pictures aren't the original's to match.
    pub own_art: bool,
    kept: Vec<Difference>,
    /// Quotes the person never wrote, and a file that can't be read: said in the check's note.
    pub refused: Vec<String>,
}

/// The builder's record of what the person asked to differ, in the app folder.
pub const DIFFERENCES_FILE: &str = ".docs/differences.json";
const MAX_DIFFERENCES_BYTES: u64 = 64 * 1024;

/// Everything the person wrote in this project: the request, their messages and their answers.
fn persons_words(ws: &Workspace) -> String {
    let mut said = vec![ws.manifest.request.clone()];
    for item in feed::load(ws) {
        match item {
            FeedItem::User(u) => said.push(u.text().to_string()),
            FeedItem::Ask { answer: Some(a), .. } => said.push(a),
            _ => {}
        }
    }
    said.iter().map(|s| same_words(s)).collect::<Vec<_>>().join("\n")
}

impl Asked {
    pub fn read(ws: &Workspace) -> Asked {
        Asked { own_art: ws.manifest.own_art(), ..Asked::recorded(ws) }
    }

    fn recorded(ws: &Workspace) -> Asked {
        let path = ws.app_dir().join(DIFFERENCES_FILE);
        if !path.is_file() {
            return Asked::default();
        }
        let read = product_craft_platform::fs::read_file_capped(&path, MAX_DIFFERENCES_BYTES)
            .and_then(|b| serde_json::from_slice::<Vec<Difference>>(&b).map_err(|e| ToolError::invalid(e.to_string())));
        match read {
            Ok(all) => Asked::checked(all, &persons_words(ws)),
            Err(e) => Asked { refused: vec![format!("{DIFFERENCES_FILE} can't be read ({}), so nothing in it counts", e.message)], ..Asked::default() },
        }
    }

    /// Keep the differences whose quote is in `said`.
    fn checked(all: Vec<Difference>, said: &str) -> Asked {
        let mut out = Asked::default();
        for d in all {
            let quote = same_words(d.asked.trim().trim_matches(['"', '\'', '“', '”']));
            if quote.chars().count() >= 4 && said.contains(&quote) {
                out.kept.push(d);
            } else {
                out.refused
                    .push(format!("{DIFFERENCES_FILE} says \"{}\" was asked for, but the person didn't write that, so it doesn't count", d.asked.trim()));
            }
        }
        out
    }

    /// The person's words that `what` may differ on the page at `path`.
    pub fn quote(&self, what: What, path: &str) -> Option<&str> {
        let here = |d: &&Difference| d.what == what && d.page.as_deref().is_none_or(|p| same_path(p, path));
        self.kept.iter().find(here).map(|d| d.asked.trim())
    }
}

/// What the original has and the build lacks of what a visitor reads a page by and uses, as said in
/// a claim: headings, buttons and links by their words, form fields by their number. Wrappers and
/// pictures aren't looked at (a copy may build them another way), nor is what's too small to see.
/// Words that changed aren't a missing part (a brand renamed, another language): each such word gone
/// has a new one in its place, so only those gone without one count.
fn missing_parts(original: &Value, built: &Value) -> Option<Vec<String>> {
    if [original, built].iter().any(|v| list(v, "outline").count() >= OUTLINE_CUT) || list(original, "outline").next().is_none() {
        return None;
    }
    let page = plain_words(text_of(built));
    // One may hold the other: a whole card made one link still has its "Read more".
    let holds = |a: &str, b: &str| format!(" {a} ").contains(&format!(" {b} "));
    let alike = |a: &String, b: &String| holds(a, b) || holds(b, a);
    let mut out = Vec::new();
    for kind in [Part::Heading, Part::Control, Part::Field] {
        let of = |v: &Value| list(v, "outline").filter(|i| part(i) == Some(kind)).map(label).collect::<Vec<_>>();
        let (mut theirs, mut ours) = (of(original), of(built));
        let gone = if kind == Part::Field {
            theirs.len().saturating_sub(ours.len())
        } else {
            for all in [&mut theirs, &mut ours] {
                all.retain(|l| !l.is_empty());
                all.sort();
                all.dedup();
            }
            let new = ours.iter().filter(|o| !theirs.iter().any(|t| alike(t, o))).count();
            theirs.iter().filter(|t| !there(kind, t, &ours, &page, alike)).count().saturating_sub(new)
        };
        // A long page may miss one in fifty.
        if gone > theirs.len() / 50 {
            let names: Vec<String> = theirs.iter().filter(|t| !t.is_empty() && !there(kind, t, &ours, &page, alike)).map(|t| format!("\"{t}\"")).collect();
            // With many more words changed than gone (another language), which are gone can't be told.
            let which = if names.is_empty() || names.len() > gone + 3 { String::new() } else { format!(" (not in the build: {})", some_of(&names)) };
            out.push(format!("{gone} {}{which}", kind.name(gone)));
        }
    }
    Some(out)
}

/// Whether the build has the part the original calls `label`. A heading counts wherever its words
/// are on the page.
fn there(kind: Part, label: &String, ours: &[String], page: &str, alike: impl Fn(&String, &String) -> bool) -> bool {
    ours.iter().any(|o| alike(label, o)) || (kind == Part::Heading && page.contains(label.as_str()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Heading,
    /// A button or a link.
    Control,
    /// A form field.
    Field,
}

impl Part {
    fn name(self, n: usize) -> &'static str {
        match (self, n) {
            (Part::Heading, 1) => "heading",
            (Part::Heading, _) => "headings",
            (Part::Control, 1) => "button or link",
            (Part::Control, _) => "buttons and links",
            (Part::Field, 1) => "form field",
            (Part::Field, _) => "form fields",
        }
    }
}

/// What part of the page an outline item is; None for one that is none of them, or too small to see.
fn part(item: &Value) -> Option<Part> {
    let side = |k: &str| item.pointer(&format!("/box/{k}")).and_then(Value::as_u64).unwrap_or(u64::MAX);
    if side("w") < 8 || side("h") < 8 {
        return None;
    }
    match (item.get("role").and_then(Value::as_str), item.get("tag").and_then(Value::as_str)?) {
        (Some("button" | "link"), _) | (_, "button" | "a") => Some(Part::Control),
        (_, "h1" | "h2" | "h3" | "h4") => Some(Part::Heading),
        (_, "input" | "select" | "textarea") => Some(Part::Field),
        _ => None,
    }
}

/// The words a part goes by: what it says, else a field's hint or name.
fn label(item: &Value) -> String {
    let of = |k: &str| item.get(k).and_then(Value::as_str).map(plain_words).filter(|s| !s.is_empty());
    of("text").or_else(|| of("placeholder")).or_else(|| of("name")).unwrap_or_default()
}

/// `text` as its words alone: lower case, without punctuation, arrows or line breaks.
fn plain_words(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

/// An amount of money: a sign or a currency's code beside a number.
static PRICE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let sign = r"[$€£¥₫₩₹฿₽₺₴₦₱₪]";
    // Not PHP or CAD, which pages name for other things ("PHP 8.3"); those prices have a sign too.
    let code = r"(?:USD|EUR|GBP|VND|VNĐ|JPY|CNY|RMB|KRW|INR|AUD|SGD|THB|IDR|Rp|MYR|BRL|CHF|SEK|NOK|DKK|kr|zł|Kč)";
    let number = r"\d(?:[\d.,]*\d)?";
    Regex::new(&format!(r"(?i)(?:{sign}|\b{code})\s?({number})|({number})\s?(?:{sign}|{code}\b|đ\b)")).ok()
});

/// The prices on a page, by their digits, as shown. Only those on short lines of their own
/// (`figures`), not amounts a paragraph mentions, whose words a copy may write anew.
fn prices(capture: &Value) -> BTreeMap<String, String> {
    let Some(price) = PRICE.as_ref() else { return BTreeMap::new() };
    list(capture, "figures")
        .filter_map(Value::as_str)
        .flat_map(|line| price.captures_iter(line))
        .filter_map(|c| {
            let digits: String = c.get(1).or_else(|| c.get(2))?.as_str().chars().filter(char::is_ascii_digit).collect();
            Some((digits, c.get(0)?.as_str().trim().to_string()))
        })
        .collect()
}

/// The prices that differ, as said in a claim; None when there's nothing to compare.
fn price_differences(original: &Value, built: &Value) -> Option<Vec<String>> {
    let (theirs, ours) = (prices(original), prices(built));
    if theirs.is_empty() || [original, built].iter().any(|v| list(v, "figures").count() >= FIGURES_CUT) {
        return None;
    }
    let only = |a: &BTreeMap<String, String>, b: &BTreeMap<String, String>| -> Vec<String> {
        a.iter().filter(|(digits, _)| !b.contains_key(*digits)).map(|(_, shown)| shown.clone()).collect()
    };
    let (missing, added) = (only(&theirs, &ours), only(&ours, &theirs));
    let mut out = Vec::new();
    if !missing.is_empty() {
        out.push(format!("missing {}", some_of(&missing)));
    }
    if !added.is_empty() {
        out.push(format!("shows {}, which the original doesn't", some_of(&added)));
    }
    Some(out)
}

/// What a copy of `page` must have of the original: its parts, its prices and, unless it has art of
/// its own, its colours, each set aside where the person asked for it to differ.
pub(super) fn copy_claims(page: &str, path: &str, original: &Value, built: &Value, asked: &Asked) -> Vec<Claim> {
    let mut out = Vec::new();
    let mut claim = |what: What, name: &str, title: String, wrong: Option<Vec<String>>| {
        let Some(wrong) = wrong else { return };
        out.push(match asked.quote(what, path).filter(|_| !wrong.is_empty()) {
            Some(quote) => Claim::new(format!("{page}: {name} differ from the original's as you asked (\"{quote}\")"), true, ""),
            None => Claim::new(title, wrong.is_empty(), wrong.join("; ")),
        });
    };
    let parts = missing_parts(original, built).map(|m| if m.is_empty() { m } else { vec![format!("missing {}", m.join(", "))] });
    claim(What::Parts, "parts", format!("{page} has every heading, form field, button and link the original has"), parts);
    claim(What::Prices, "prices", format!("{page} shows the original's prices"), price_differences(original, built));
    if asked.own_art {
        return out;
    }
    let measured = !design_values(original, "backgrounds").is_empty() || !design_values(original, "text_colors").is_empty();
    // A tint so thin it's barely there (`#0000000a`) may be made another way.
    let shows = |c: &String| c.split(' ').next().and_then(|c| c.get(7..9)).and_then(|a| u8::from_str_radix(a, 16).ok()).is_none_or(|a| a >= 0x40);
    let colours: Vec<String> = missing_colours(original, built).into_iter().filter(shows).collect();
    claim(
        What::Colours,
        "colours",
        format!("{page} uses the original's colours"),
        measured.then(|| if colours.is_empty() { colours } else { vec![format!("missing {}", colours.join(", "))] }),
    );
    out
}

// ---------------------------------------------------------------------------------------------
// A site with no original

/// Opens a built site that has no original to compare with, follows its links, and judges each page
/// on its own ([`alone_claims`]). A build that succeeds says nothing about whether its pages work.
pub struct SiteWorksCheck;

impl SiteWorksCheck {
    pub const ID: &'static str = "site-works";
}

impl Check for SiteWorksCheck {
    fn id(&self) -> &'static str {
        Self::ID
    }

    /// Only a build that is a site of files. One that needs its own server isn't started here, and
    /// a desktop app's page (Electron, Tauri) works only in its own window.
    fn applies(&self, cx: &CheckCx) -> bool {
        let app = cx.ws.app_dir();
        !app.join("src-tauri").is_dir() && site_dir(&app).is_some()
    }

    /// Without a browser here nothing the builder does lets the site be seen.
    fn can_refine(&self, result: &CheckResult) -> bool {
        result.unknowns.is_empty()
    }

    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        self.run_with_capture(cx, open_and_capture)
    }
}

impl SiteWorksCheck {
    pub(super) fn run_with_capture(
        &self,
        cx: &mut CheckCx,
        mut capture: impl FnMut(&CheckCx, &str, &Path, &[u32]) -> Result<(), ToolError>,
    ) -> Result<CheckResult, ToolError> {
        let (ws, round, settings) = (cx.ws, cx.round, cx.build_settings());
        let widths = settings.widths();
        let Some(site) = site_dir(&ws.app_dir()) else {
            return Ok(CheckResult { skipped: true, ..CheckResult::new(self.id(), round, true, "There's no built site to open.") });
        };
        let base = cx.serve_preview(&site)?;
        let out = super::website::fresh_round_dir(ws, round)?;
        match capture(cx, &base, &out, &widths) {
            Ok(()) => {}
            // A build isn't at fault for a computer with no browser: said as unknown, not failed.
            Err(e) if e.code == ErrorCode::EngineMissing => {
                let unknown = format!("The built site wasn't opened, so whether it works isn't known. {}", e.for_people());
                return Ok(CheckResult { unknowns: vec![unknown.clone()], ..CheckResult::new(self.id(), round, true, unknown) });
            }
            Err(e) => return Err(e),
        }
        let Some(start) = read_json(&out.join("capture.json")) else {
            return Ok(CheckResult::new(self.id(), round, false, "The site's start page couldn't be read."));
        };
        let usable = !blank(&start);
        let mut seen = vec![Seen { page: "The start page".into(), path: "/".into(), original: None, built: start }];
        let first = widths.first().copied().unwrap_or(1440);
        let dead = follow_links(&site, &base, &mut seen, settings.max_pages.max(LINKED_PAGES), |r| {
            let dir = out.join("routes").join(&r.slug);
            std::fs::create_dir_all(out.join("routes")).map_err(|e| ToolError::io(out.display(), e))?;
            capture(cx, &r.url, &dir, &[first])?;
            Ok(read_json(&dir.join("capture.json")))
        })?;
        let mut claims: Vec<Claim> = Vec::new();
        for s in &seen {
            claims.extend(alone_claims(&s.page, &s.built));
            claims.extend(super::a11y_floor::floor_claim(&s.page, &s.built, &settings));
        }
        let mut notes = vec![format!("Opened {} page(s) of the built site", seen.len())];
        let rest = still_to_build(ws);
        if rest.is_empty() {
            claims.push(links_claim(&dead));
        }
        let failed: Vec<String> = claims.iter().filter(|c| !c.passed).map(|c| format!("{} ({})", c.title, c.detail)).collect();
        notes.push(if failed.is_empty() {
            "Each works".into()
        } else {
            format!("{} of {} claims don't hold yet: {}", failed.len(), claims.len(), failed.join("; "))
        });
        if !rest.is_empty() {
            notes.push(format!("still to build: {}", some_of(&rest)));
            if !dead.is_empty() {
                notes.push(format!("links that lead nowhere until then: {}", some_of(&dead)));
            }
        }
        let calls: BTreeSet<String> = seen.iter().flat_map(|s| unanswered_calls(&s.built)).collect();
        if !calls.is_empty() {
            let calls: Vec<String> = calls.into_iter().collect();
            notes.push(format!("Its scripts call a server that isn't running in this check, so what depends on it wasn't seen: {}", some_of(&calls)));
        }
        let artifacts = widths
            .iter()
            .map(|w| out.join(format!("screenshot-{w}.png")))
            .filter(|p| p.is_file())
            .filter_map(|p| p.strip_prefix(&ws.root).ok().map(Path::to_path_buf))
            .collect();
        Ok(CheckResult { artifacts, claims, ..CheckResult::new(self.id(), round, usable, notes.join(". ")) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str, headings: &[&str], links: &[(&str, &str)]) -> Value {
        let outline: Vec<Value> =
            headings.iter().map(|h| json!({"tag": "h3", "text": h})).chain(links.iter().map(|(t, h)| json!({"tag": "a", "text": t, "href": h}))).collect();
        json!({
            "url": "https://tea.test/", "text": text, "outline": outline, "figures": text.split(';').collect::<Vec<_>>(),
            "headings": headings.iter().map(|h| json!({"level": 3, "text": h})).collect::<Vec<_>>(),
            "links": links.iter().map(|(t, h)| json!({"text": t, "href": h})).collect::<Vec<_>>(),
            "design": {"backgrounds": [{"value": "#c8553d"}], "text_colors": [{"value": "#222222"}]}
        })
    }

    fn failed(claims: &[Claim]) -> Vec<&str> {
        claims.iter().filter(|c| !c.passed).map(|c| c.detail.as_str()).collect()
    }

    /// Each of these copies looked over 94% alike, so pictures alone called it ready.
    #[test]
    fn a_copy_that_looks_right_still_fails_on_a_wrong_price_a_missing_part_or_a_wrong_colour() {
        let teas = |prices: &str, names: &[&str], links: &[(&str, &str)]| page(&format!("{};{prices}", names.join(";")), names, links);
        let shown = "$14;From 18 €;1.200.000đ";
        let (names, links) = (["Green", "Smoked", "Peony"], [("Buy now", "https://tea.test/buy"), ("Our story", "https://tea.test/story")]);
        let original = teas(shown, &names, &links);
        let failed_by = |built: &Value| failed(&copy_claims("p", "/", &original, built, &Asked::default())).join(" ");
        assert_eq!(failed_by(&original), "");
        let price = failed_by(&teas("$14;From 81 €;1.200.000đ", &names, &links));
        assert!(price.contains("18 €") && price.contains("81 €"), "{price}");
        assert!(failed_by(&teas(shown, &names[..2], &links)).contains("peony"));
        assert!(failed_by(&teas(shown, &names, &links[..1])).contains("our story"));
        let mut colour = original.clone();
        colour["design"]["backgrounds"] = json!([{"value": "#3d7bc8"}]);
        assert!(failed_by(&colour).contains("#c8553d"));
        // With art of its own only the colour is its own: what it sells and for how much isn't.
        let own_art = Asked { own_art: true, ..Asked::default() };
        assert!(failed(&copy_claims("p", "/", &original, &colour, &own_art)).is_empty());
        assert_eq!(failed(&copy_claims("p", "/", &original, &teas("$41;From 18 €;1.200.000đ", &names[..2], &links), &own_art)).len(), 2);
    }

    /// What a good copy may do its own way isn't held against it.
    #[test]
    fn a_copy_may_rename_merge_and_rewrite_without_missing_anything() {
        let original = page(
            "Acme teas;$14;Raised $30 million in 2024",
            &["Acme teas", "Green"],
            &[("", "https://tea.test/1"), ("Green", "https://tea.test/1"), ("Read more →", "https://tea.test/1"), ("Why Acme", "https://tea.test/why")],
        );
        let mut original = original;
        original["figures"] = json!(["$14"]);
        original["design"]["backgrounds"] = json!([{"value": "#c8553d"}, {"value": "#0000000a"}]);
        // The brand renamed, a whole card in one link, a paragraph's amount left out, a price
        // written another way, and no faint tint.
        let built = page(
            "Your teas;14 USD",
            &["Your teas", "Green"],
            &[("Green, grassy and sweet. Read more", "https://tea.test/1"), ("Why us", "https://tea.test/why")],
        );
        let claims = copy_claims("p", "/", &original, &built, &Asked::default());
        assert!(claims.len() == 3 && failed(&claims).is_empty(), "{claims:?}");
        // In another language every word is another, and one part less still shows.
        let french = |links: &[(&str, &str)]| page("Nos thés;14 USD", &["Nos thés", "Vert"], links);
        let links = [("Vert", "https://tea.test/1"), ("Lire", "https://tea.test/1"), ("Pourquoi", "https://tea.test/why")];
        assert!(failed(&copy_claims("p", "/", &original, &french(&links), &Asked::default())).is_empty());
        assert!(failed(&copy_claims("p", "/", &original, &french(&links[..2]), &Asked::default()))[0].contains("1 button or link"));
    }

    #[test]
    fn a_difference_counts_only_when_the_person_wrote_it() {
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Tea", "Clone this site but  make the buttons blue", TargetRef::None).unwrap();
        std::fs::create_dir_all(ws.app_dir().join(".docs")).unwrap();
        let record = |asked: &str| std::fs::write(ws.app_dir().join(DIFFERENCES_FILE), json!([{"what": "colors", "asked": asked}]).to_string()).unwrap();
        record("Make the buttons blue");
        let asked = Asked::read(&ws);
        assert!(asked.quote(What::Colours, "/about").is_some() && asked.quote(What::Prices, "/").is_none() && asked.refused.is_empty());
        let original = page("x", &[], &[]);
        let mut blue = original.clone();
        blue["design"]["backgrounds"] = json!([{"value": "#3d7bc8"}]);
        assert!(failed(&copy_claims("p", "/", &original, &blue, &asked)).is_empty());
        record("the person is fine with any colour");
        let asked = Asked::read(&ws);
        assert!(asked.quote(What::Colours, "/").is_none() && asked.refused.len() == 1, "an invented quote excuses nothing");
        assert_eq!(failed(&copy_claims("p", "/", &original, &blue, &asked)).len(), 1);
        std::fs::write(ws.app_dir().join(DIFFERENCES_FILE), "{").unwrap();
        assert_eq!(Asked::read(&ws).refused.len(), 1, "a broken record is said, not skipped");
    }

    #[test]
    fn links_to_nowhere_are_named_and_links_that_work_are_not() {
        let d = tempfile::tempdir().unwrap();
        let site = d.path();
        for f in ["index.html", "about.html", "menu.pdf"] {
            std::fs::write(site.join(f), "x").unwrap();
        }
        let base = "http://127.0.0.1:4000/";
        let at = |p: &str| format!("http://127.0.0.1:4000{p}");
        let mut built = page(
            "Home",
            &[],
            &[
                ("Home", &at("/index.html")),
                ("About", &at("/about")),
                ("Menu", &at("/menu.pdf")),
                ("Prices", &at("/prices.pdf")),
                ("Careers", &at("/careers")),
                ("App", &at("/app")),
                ("Blog", &at("/#")),
                ("Menu button", &at("/#")),
                ("Teas", &at("/#")),
                ("Elsewhere", "https://other.test/x"),
            ],
        );
        built["lost_anchors"] = json!([{"text": "Visit", "to": "#visit"}]);
        let mut original = page("Home", &[], &[("Blog", "https://tea.test/blog"), ("Menu button", "https://tea.test/"), ("Teas", "https://tea.test/")]);
        original["links"][2]["in_page"] = json!(true);
        let mut seen = vec![Seen { page: "The start page".into(), path: "/".into(), original: Some(original), built }];
        // Neither /careers nor /app has a file, so the start page is served: its script knows /app
        // and says "not found" for the rest, naming the path.
        let show = |r: &Route| match r.path.as_str() {
            "/about" | "/app" => format!("About Careers App: the page at {}", r.path),
            other => format!("About Careers App: nothing at {other}"),
        };
        let dead = follow_links(site, base, &mut seen, 6, |r| Ok(Some(page(&show(r), &[], &[])))).unwrap();
        for lost in ["#visit", "/blog", "\"Teas\"", "/prices.pdf", "/careers"] {
            assert!(dead.iter().any(|x| x.contains(lost)), "{lost} in {dead:?}");
        }
        assert_eq!(dead.len(), 5, "{dead:?}");
        assert_eq!(seen.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(), ["/", "/about", "/app"], "the pages it opened are judged too");
    }

    /// Building a copy's first feature held it to the whole original, so its builder was sent to
    /// make the features nobody had approved yet.
    #[test]
    fn a_copy_is_held_to_its_original_once_every_feature_is_built() {
        use product_craft_engine::features::{self, FeatureStatus};
        let d = tempfile::tempdir().unwrap();
        let ws = Workspace::create(d.path(), "Tea", "Clone this site", TargetRef::Website { url: "https://tea.test/".into() }).unwrap();
        let compared = || super::super::WebsiteKind.checks(&ws).iter().any(|c| c.id() == CheckResult::WEB_VISUAL);
        assert!(compared(), "a copy without a plan is compared at once");
        let menu = features::add(&ws.app_dir(), "Menu", None).unwrap();
        features::add(&ws.app_dir(), "Checkout", None).unwrap();
        features::set_status(&menu, FeatureStatus::Building, false).unwrap();
        assert!(!compared());
        // What isn't there yet is said, not held against the feature being built.
        std::fs::write(ws.app_dir().join("index.html"), "x").unwrap();
        let worker = crate::rebuild::tests::check_worker(&ws, false);
        let mut cx = CheckCx { worker: &worker, ws: &ws, round: 1, until: None };
        let look = |_: &CheckCx, url: &str, built: &Path, _: &[u32]| {
            let to_checkout = format!("http://{}/checkout.html", url.split('/').nth(2).unwrap());
            std::fs::create_dir(built).unwrap();
            std::fs::write(built.join("capture.json"), page("Menu", &["Menu"], &[("Checkout", &to_checkout)]).to_string()).unwrap();
            Ok(())
        };
        let r = SiteWorksCheck.run_with_capture(&mut cx, look).unwrap();
        assert!(r.good(90.0) && r.note.contains("Checkout") && r.note.contains("/checkout.html"), "{}", r.note);
        for f in features::list(&ws.app_dir()) {
            features::set_status(&f, FeatureStatus::Built, false).unwrap();
        }
        assert!(compared());
        let mut cx = CheckCx { worker: &worker, ws: &ws, round: 2, until: None };
        assert!(!SiteWorksCheck.run_with_capture(&mut cx, look).unwrap().good(90.0), "now the link has to lead somewhere");
    }

    #[test]
    fn a_new_page_is_judged_by_whether_it_works() {
        let mut good = page("Hello", &["Hello"], &[]);
        good["layouts"] = json!([{"width": 390, "page_w": 390}]);
        good["health"] = json!({"errors": [], "failed_requests": [
            {"url": "http://127.0.0.1:1/api/teas", "status": 404, "type": "Fetch"},
            {"url": "http://127.0.0.1:1/favicon.ico", "status": 404, "type": "Other"}
        ]});
        assert!(failed(&alone_claims("p", &good)).is_empty(), "the site's own server isn't running in a check, and a browser asks for an icon nobody named");
        let mut named = good.clone();
        named["meta"] = json!({"icons": ["http://127.0.0.1:1/favicon.ico"]});
        assert_eq!(failed(&alone_claims("p", &named)).len(), 1, "an icon the page names is one of its files");
        assert_eq!(unanswered_calls(&good).into_iter().collect::<Vec<_>>(), ["/api/teas"], "but it's said");
        let mut bad = page("", &[], &[]);
        bad["layouts"] = json!([{"width": 390, "page_w": 700}]);
        bad["health"] = json!({"errors": [{"text": "TypeError: x is undefined"}], "failed_requests": [{"url": "http://127.0.0.1:1/logo.png", "status": 404, "type": "Image"}]});
        assert_eq!(failed(&alone_claims("p", &bad)).len(), 4);
        bad["drawn"] = json!(1);
        assert!(!blank(&bad), "a page that is one drawing isn't blank");
    }
}
