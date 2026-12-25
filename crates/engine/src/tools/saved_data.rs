//! What an app or a website keeps on the device it's used on: databases, settings and JSON files,
//! read for how they're made (tables, columns, keys, types) with a sample of the values, so the
//! product rebuilt from it can store the same things. Nothing is changed, and what looks like a
//! credential or a person's detail is hidden before anything is written.

use super::adb_tools::{adb_for, dev_ev, ensure_online, serial_of};
use super::artifact_tools::{UnlessWritten, create_absent_dir};
use super::site_api::is_word;
use super::website_tools::{eval, open_site, page_client};
use super::{browser_tools, web_common};
use crate::tool::{Ctx, Effects, Requires, ToolOutput, ToolSpec, Toolset, parse_params, schema_of};
use product_craft_engines::adb::{self, Adb};
use product_craft_evidence::{Confidence, Coverage, ErrorCode, EvidenceBuilder, Limitation, Location, Subject, ToolError};
use product_craft_formats::sqlite::{SqliteDb, is_sqlite};
use product_craft_formats::tarcpio::{MemberKind, member_data, tar};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// Most files read, bytes of one, and rows of a table or records of a store kept as a sample.
const FILES: usize = 300;
const FILE_BYTES: u64 = 8 * 1024 * 1024;
const SAMPLE: usize = 50;
/// Most fields named of one store, and characters kept of one value.
const FIELDS: usize = 300;
const VALUE: usize = 2000;
const HIDDEN: &str = "(hidden)";

pub fn specs() -> Vec<ToolSpec> {
    let read = Effects::MUTATES_SESSION | Effects::LAUNCHES_PROCESS | Effects::ACCESSES_NETWORK | Effects::WRITES_FILESYSTEM | Effects::CARRIES_TARGET_CONTENT;
    vec![
        super::native_common::spec(
            "adb_app_data_read",
            "Data an app saved on the device",
            "Read what an installed app keeps on a phone or emulator (its databases, shared_prefs, files and Android/data folder) and write how it is made into a new folder: README.md lists each database's tables, columns and row counts, each settings file's keys and types and each JSON file's fields; values/ holds a sample of the values. Reads through run-as (a debuggable app) or root (most emulators have it); without either only the shared Android/data folder can be read, which the result says. Pictures, code, caches and the files of ad and analytics SDKs are left out, and values that look like credentials or personal details are hidden. Nothing on the device is changed.",
            "See what an app stores on the phone: its save data, settings and databases.",
            Toolset::Adb,
            read,
            Requires::Engine("adb"),
            schema_of::<AppDataParams>,
            adb_app_data_read,
        ),
        super::native_common::spec(
            "web_saved_data_read",
            "Data a website saved in the browser",
            "Read what the open website keeps in its browser (localStorage, sessionStorage, IndexedDB; cookies by name only) and write how it is made into a new folder: README.md lists each store's keys, fields and types and how many records it has; values/ holds a sample. Values that look like credentials or personal details are hidden. Use the site first (web_site_play), or there is little to find.",
            "See what a website stores in the browser: drafts, settings, carts, saved games.",
            Toolset::Browser,
            read,
            Requires::Engine("chromium"),
            schema_of::<WebDataParams>,
            web_saved_data_read,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppDataParams {
    /// Device serial from adb_devices_find (e.g. emulator-5554).
    serial: String,
    /// The app's package name, e.g. com.example.game.
    package: String,
    /// Absolute path of a folder that does not exist yet.
    output_directory: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WebDataParams {
    /// Absolute path of a folder that does not exist yet.
    output_directory: String,
    #[serde(default = "d_timeout")]
    timeout_secs: u64,
}

fn d_timeout() -> u64 {
    60
}

/// One place data is kept: what it is, and its values with the private ones hidden.
struct Store {
    /// Where it is, from the app's or the site's own data.
    path: String,
    /// What it is, in words ("SQLite database", "settings").
    kind: &'static str,
    /// A line each on how it's made.
    made: Vec<String>,
    values: Option<Value>,
}

/// A name whose value is a credential or says who the person or their device is.
fn is_private(name: &str) -> bool {
    let bare: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    crate::journal::is_secret_field(name)
        || [
            "token",
            "secret",
            "passw",
            "session",
            "cookie",
            "credential",
            "signature",
            "email",
            "phone",
            "openid",
            "deviceid",
            "androidid",
            "idfa",
            "gaid",
            "oaid",
            "imei",
            "uuid",
        ]
        .iter()
        .any(|p| bare.contains(p))
}

/// `v` with what is private hidden, JSON inside strings opened, and long texts cut.
fn hidden(v: Value) -> Value {
    match v {
        Value::Object(m) => m.into_iter().map(|(k, v)| if is_private(&k) { (k, json!(HIDDEN)) } else { (k, hidden(v)) }).collect(),
        Value::Array(a) => a.into_iter().take(SAMPLE).map(hidden).collect(),
        Value::String(s) => {
            if s.trim_start().starts_with(['{', '['])
                && let Ok(inner) = serde_json::from_str::<Value>(&s)
            {
                return hidden(inner);
            }
            let kept: String = crate::journal::scrubbed_line(&s).chars().take(VALUE).collect();
            json!(if product_craft_analysis::standin::looks_secret(&s) { HIDDEN.to_string() } else { kept })
        }
        v => v,
    }
}

/// The fields in `v` with their types, as `player.items[].count: number`; an id used as a name is `{id}`.
fn fields(v: &Value, at: &str, out: &mut BTreeMap<String, &'static str>) {
    if out.len() >= FIELDS {
        return;
    }
    let kind = match v {
        Value::Object(m) if !m.is_empty() => {
            for (k, v) in m {
                let name = if is_word(k) { k } else { "{id}" };
                fields(v, &if at.is_empty() { name.to_string() } else { format!("{at}.{name}") }, out);
            }
            return;
        }
        Value::Array(a) if !a.is_empty() => return a.iter().for_each(|v| fields(v, &format!("{at}[]"), out)),
        Value::Object(_) => "object",
        Value::Array(_) => "list",
        Value::String(s) if s == HIDDEN => "hidden",
        Value::String(_) => "text",
        Value::Number(_) => "number",
        Value::Bool(_) => "yes or no",
        Value::Null => "nothing",
    };
    out.insert(at.to_string(), kind);
}

impl Store {
    /// Named values: settings, or a JSON file.
    fn named(path: &str, kind: &'static str, values: Value) -> Store {
        let values = hidden(values);
        let mut all = BTreeMap::new();
        fields(&values, "", &mut all);
        Store { path: path.into(), kind, made: all.iter().map(|(name, kind)| format!("`{name}`: {kind}")).collect(), values: Some(values) }
    }

    /// One file as it's stored.
    fn file(path: &str, bytes: &[u8]) -> Store {
        if is_sqlite(bytes) {
            return Store::sqlite(path, bytes);
        }
        let text = std::str::from_utf8(bytes).ok().map(|t| t.trim_start_matches('\u{feff}'));
        match text {
            Some(t) if t.contains("<map") && path.ends_with(".xml") => Store::named(path, "settings (shared_prefs)", preferences(t)),
            Some(t) if t.trim_start().starts_with(['{', '[']) && serde_json::from_str::<Value>(t).is_ok() => {
                Store::named(path, "JSON file", serde_json::from_str(t).unwrap_or_default())
            }
            Some(t) if !t.contains('\0') => {
                let lines: Vec<Value> = t.lines().take(200).map(|l| hidden(json!(l))).collect();
                Store { path: path.into(), kind: "text file", made: vec![format!("{} line(s)", t.lines().count())], values: Some(json!(lines)) }
            }
            _ => {
                let start: String = bytes.iter().take(16).map(|b| format!("{b:02x} ")).collect();
                let made = vec![format!("{} bytes in a form of its own, not read; it starts with {}", bytes.len(), start.trim_end())];
                Store { path: path.into(), kind: "binary file", made, values: None }
            }
        }
    }

    fn sqlite(path: &str, bytes: &[u8]) -> Store {
        let db = match SqliteDb::parse(bytes) {
            Ok(db) => db,
            Err(e) => return Store { path: path.into(), kind: "SQLite database", made: vec![format!("it couldn't be read: {e}")], values: None },
        };
        let (mut made, mut values) = (Vec::new(), Map::new());
        for t in db.schema().0.iter().filter(|o| o.obj_type == "table" && !o.name.starts_with("sqlite_") && o.name != "android_metadata") {
            let columns: Vec<String> = t.columns.iter().map(|c| format!("{} {}", c.name, c.type_name).trim_end().to_string()).collect();
            let count = db.count_rows(t.rootpage);
            made.push(format!("table `{}`, {}{} row(s): {}", t.name, if count.bounded { "at least " } else { "" }, count.count, columns.join(", ")));
            let rows = db.read_rows(t.rootpage, 0, SAMPLE).rows;
            let rows = rows.iter().map(|r| {
                let named = t.columns.iter().zip(&r.values).map(|(c, v)| (c.name.clone(), serde_json::to_value(v).unwrap_or_default()));
                hidden(named.collect::<Map<_, _>>().into())
            });
            values.insert(t.name.clone(), rows.collect());
        }
        Store { path: path.into(), kind: "SQLite database", made, values: Some(values.into()) }
    }
}

/// The values in an Android `shared_prefs` file, by name.
// ponytail: reads the flat form Android writes; a set's texts are only counted as a set.
fn preferences(xml: &str) -> Value {
    let quoted = |tag: &str, name: &str| tag.split_once(&format!(" {name}=\"")).and_then(|(_, rest)| rest.split_once('"')).map(|(v, _)| plain(v));
    let mut out = Map::new();
    for tag in xml.split('<') {
        let kind = tag.split([' ', '>']).next().unwrap_or_default();
        let Some(name) = quoted(tag, "name") else { continue };
        let given = quoted(tag, "value").unwrap_or_default();
        let value = match kind {
            "string" => json!(tag.split_once('>').map(|(_, text)| plain(text)).unwrap_or_default()),
            "boolean" => json!(given == "true"),
            "int" | "long" => given.parse::<i64>().map_or(Value::Null, |n| json!(n)),
            "float" => given.parse::<f64>().map_or(Value::Null, |n| json!(n)),
            "set" => json!([]),
            _ => continue,
        };
        out.insert(name, value);
    }
    out.into()
}

/// `s` without XML's escapes and the percent escapes Unity's PlayerPrefs adds.
fn plain(s: &str) -> String {
    let s = s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&#10;", "\n").replace("&amp;", "&");
    let (bytes, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while let Some(&b) = bytes.get(i) {
        let escaped = (b == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(escaped.unwrap_or(b));
        i += if escaped.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or(s)
}

/// Write README.md (how each store is made) and values/ (its values) into `dir`.
fn write(dir: &Path, about: &str, stores: &[Store], left_out: &[String]) -> Result<(), ToolError> {
    let mut readme = format!(
        "{about}\n\nHow each thing is stored, seen on one device: a table, key or field nobody filled in yet isn't here. Values that look private are hidden.\n"
    );
    for (i, s) in stores.iter().enumerate() {
        let _ = write!(readme, "\n## {}\n\n{}", s.path, s.kind);
        if let Some(values) = s.values.as_ref().filter(|v| !matches!(v, Value::Array(a) if a.is_empty()) && !matches!(v, Value::Object(m) if m.is_empty())) {
            let name: String = s
                .path
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' })
                .take(60)
                .collect();
            let file = format!("values/{}-{name}.json", i + 1);
            std::fs::create_dir_all(dir.join("values")).map_err(|e| ToolError::io(dir.display(), e))?;
            let bytes = serde_json::to_vec_pretty(values).map_err(|e| ToolError::internal(e.to_string()))?;
            product_craft_platform::write_atomic_private(&dir.join(&file), &bytes)?;
            let _ = write!(readme, "; a sample of its values is in {file}");
        }
        readme.push_str(".\n\n");
        s.made.iter().for_each(|m| {
            let _ = writeln!(readme, "- {m}");
        });
    }
    if stores.is_empty() {
        readme.push_str("\nNothing was found.\n");
    }
    if !left_out.is_empty() {
        let _ = write!(readme, "\n## Left out\n\n- {}\n", left_out.join("\n- "));
    }
    product_craft_platform::write_atomic_private(&dir.join("README.md"), readme.as_bytes())
}

/// Why a file isn't read, if it isn't: not data of the app's own.
fn skipped(path: &str, size: u64) -> Option<&'static str> {
    let p = path.to_ascii_lowercase();
    let holds = |words: &[&str]| words.iter().any(|w| p.contains(w));
    if holds(&["cookie", "/auth", "token", "credential", "keystore"]) {
        return Some("may hold sign-ins");
    }
    if holds(&["/cache/", "localcache/", "code_cache", "unitycache", "gpucache", "/il2cpp/", "/lib/", "/oat/", "app_webview", "/no_backup/", "shader"]) {
        return Some("caches and code");
    }
    let sdks = [
        "appsflyer",
        "firebase",
        "crashlytics",
        "facebook",
        "adjust",
        "bugly",
        "thinkingdata",
        "tpush",
        "tencent",
        "google",
        "com.android.vending",
        "applovin",
        "unityads",
        "ironsource",
        "mintegral",
        "pangle",
        "bytedance",
        "umeng",
        "sentry",
        "admob",
        "vungle",
        "singular",
        "datatransport",
        "helpshift",
        "aihelp",
        "profileinstall",
        "persistedinstallation",
        "phenotype",
    ];
    if holds(&sdks) {
        return Some("ad, analytics and other SDKs' files");
    }
    let media = [
        ".png", ".jpg", ".jpeg", ".webp", ".gif", ".mp4", ".webm", ".ogg", ".mp3", ".wav", ".so", ".dex", ".apk", ".jar", ".zip", ".bundle", ".unity3d",
        ".assets", ".ress", ".ttf", ".otf", ".log",
    ];
    if media.iter().any(|m| p.ends_with(m)) {
        return Some("pictures, sounds, code and packages");
    }
    (size > FILE_BYTES).then_some("over 8 MB")
}

/// How files that only the app may read are read.
fn ways(package: &str) -> [(&'static str, String); 3] {
    [("as the app (it's debuggable)", format!("run-as {package} sh -c ")), ("as root", "su -c ".into()), ("as root", "su 0 sh -c ".into())]
}

/// The files under `dir` that are the app's own data, read through `with` (a command that runs
/// another), smallest first. What was left out is counted by reason in `left`.
fn read_folder(adb: &Adb, serial: &str, dir: &str, with: Option<&str>, left: &mut BTreeMap<&'static str, usize>) -> Result<Vec<(String, Vec<u8>)>, ToolError> {
    let line = |command: &str| {
        let command = format!("cd {} && {command}", adb::quote_device(dir));
        with.map_or(command.clone(), |w| format!("{w}{}", adb::quote_device(&command)))
    };
    let listed = adb.exec_out(serial, &line("find . -type f -exec stat -c '%s %n' {} +"))?.stdout_text();
    let mut files: Vec<(u64, &str)> = Vec::new();
    for (size, path) in listed.lines().filter_map(|l| l.trim_end().split_once(' ')) {
        let (Ok(size), true) = (size.parse::<u64>(), path.starts_with("./")) else { continue };
        match skipped(path.get(1..).unwrap_or_default(), size) {
            Some(why) => *left.entry(why).or_default() += 1,
            None if size > 0 => files.push((size, path)),
            None => {}
        }
    }
    files.sort_unstable();
    if files.len() > FILES {
        *left.entry("past the first 300").or_default() += files.len() - FILES;
        files.truncate(FILES);
    }
    let mut out = Vec::new();
    // Under both the longest command Windows starts and what one answer may hold.
    let mut rest = files.as_slice();
    while !rest.is_empty() {
        let (mut names, mut bytes, mut n) = (String::new(), 0, 0);
        for (size, path) in rest {
            let name = format!(" {}", adb::quote_device(path));
            if n > 0 && (names.len() + name.len() > 6000 || bytes + size > FILE_BYTES) {
                break;
            }
            names.push_str(&name);
            bytes += size;
            n += 1;
        }
        rest = rest.get(n..).unwrap_or_default();
        // As text: some emulators' su puts a carriage return before each line feed in what it passes on.
        let packed = adb.exec_out(serial, &line(&format!("tar -cf -{names} 2>/dev/null | base64")))?.stdout_text();
        let archive = unpacked(&packed)?;
        let Some(listing) = tar(&archive, FILES) else { continue };
        for m in listing.members.iter().filter(|m| m.kind == MemberKind::File) {
            if let Some(data) = member_data(&archive, m) {
                out.push((m.name.trim_start_matches("./").to_string(), data.to_vec()));
            }
        }
    }
    Ok(out)
}

/// The bytes of what `base64` printed on a device, whatever ends its lines.
fn unpacked(text: &str) -> Result<Vec<u8>, ToolError> {
    super::web_common::b64_decode(&text.split_ascii_whitespace().collect::<String>())
}

fn adb_app_data_read(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: AppDataParams = parse_params(params)?;
    let (serial, package) = (serial_of(&p.serial)?, adb::validate_package(&p.package)?);
    let dir = create_absent_dir(&p.output_directory)?;
    let made = UnlessWritten::new(&dir);
    let adb = adb_for(ctx)?.stdout_cap(4 * FILE_BYTES as usize);
    ensure_online(&adb, serial)?;
    if !adb.shell(serial, &format!("pm path {package}"))?.stdout_text().contains("package:") {
        return Err(ToolError::new(ErrorCode::NotFound, format!("{package} isn't installed on {serial}."))
            .with_remediation("Install it there (adb_app_install) and use it for a while, then read what it saved."));
    }
    let (mut left, mut stores, mut notes) = (BTreeMap::new(), Vec::new(), Vec::new());
    let home = format!("/data/data/{package}");
    let probe = adb::quote_device(&format!("cd {home} && ls > /dev/null && echo craft-ok"));
    let mut way = None;
    for (how, with) in ways(package) {
        if adb.shell(serial, &format!("{with}{probe}")).is_ok_and(|o| o.stdout_text().contains("craft-ok")) {
            way = Some((how, with));
            break;
        }
    }
    match &way {
        Some((how, with)) => {
            ctx.report(None, format!("reading what {package} keeps, {how}"));
            let files = read_folder(&adb, serial, &home, Some(with), &mut left)?;
            stores.extend(files.iter().map(|(path, bytes)| Store::file(path, bytes)));
        }
        None => notes.push("its private folder (databases, shared_prefs, files): this device gives neither run-as nor root, so only the shared folder was read. An emulator with root turned on can show it".to_string()),
    }
    let shared = format!("/sdcard/Android/data/{package}");
    let files = read_folder(&adb, serial, &shared, None, &mut left)?;
    stores.extend(files.iter().map(|(path, bytes)| Store::file(&format!("Android/data/{package}/{path}"), bytes)));
    if stores.is_empty() && way.is_none() {
        return Err(ToolError::new(
            ErrorCode::NoPermission,
            format!("What {package} keeps on {serial} can't be read: the device gives neither run-as nor root."),
        )
        .with_remediation("Turn on root in the emulator's settings (LDPlayer: Settings, Other settings, ROOT permission), then try again."));
    }
    notes.extend(left.iter().map(|(why, n)| format!("{n} file(s): {why}")));
    write(&dir, &format!("# What {package} keeps on the device"), &stores, &notes)?;
    let e = dev_ev(ctx, "adb_app_data_read", serial, json!({"serial": serial, "package": package, "output_directory": dir}))
        .result(result(&dir, &stores, &notes, way.map(|(how, _)| how)))
        .summary(format!("Read {} thing(s) {package} keeps; how each is made is in {}.", stores.len(), dir.join("README.md").display()))
        .limitation(Limitation::new("one_device", "What this app saved on this device so far; other use saves other things."))
        .location(Location::new("path", dir.to_string_lossy()))
        .coverage(Coverage::complete(stores.len() as u64))
        .target_content(true)
        .build()?;
    made.keep();
    Ok(ToolOutput::evidence(e))
}

fn result(dir: &Path, stores: &[Store], left_out: &[String], read: Option<&str>) -> Value {
    let list: Vec<Value> = stores.iter().take(60).map(|s| json!({"path": s.path, "kind": s.kind, "parts": s.made.len()})).collect();
    json!({"readme": dir.join("README.md"), "read": read, "stores": list, "store_count": stores.len(), "left_out": left_out})
}

const STORES_JS: &str = r#"(async () => {
  const area = s => { const o = {}; try { for (let i = 0; i < s.length && i < 1000; i++) { const k = s.key(i); o[k] = String(s.getItem(k)).slice(0, 200000); } } catch (e) {} return o; };
  const plain = v => { try { return JSON.parse(JSON.stringify(v, (k, x) => x instanceof ArrayBuffer || ArrayBuffer.isView(x) || x instanceof Blob ? '(binary)' : typeof x === 'bigint' ? String(x) : x)); } catch (e) { return '(unreadable)'; } };
  const ask = r => new Promise((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); r.onblocked = () => no('blocked'); });
  const databases = [];
  try {
    for (const {name, version} of (await indexedDB.databases()).slice(0, 30)) {
      const db = await ask(indexedDB.open(name));
      const stores = [];
      for (const s of Array.from(db.objectStoreNames).slice(0, 60)) {
        try {
          const store = db.transaction(s).objectStore(s);
          const indexes = Array.from(store.indexNames).map(n => `${n} on ${[].concat(store.index(n).keyPath).join('+')}`);
          const key = [].concat(store.keyPath || []).join('+');
          stores.push({name: s, key, indexes, count: await ask(store.count()), records: plain(await ask(store.getAll(null, 50)))});
        } catch (e) {}
      }
      db.close();
      databases.push({name, version, stores});
    }
  } catch (e) {}
  return {origin: location.origin, local: area(localStorage), session: area(sessionStorage), databases};
})()"#;

fn web_saved_data_read(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: WebDataParams = parse_params(params)?;
    let dl = browser_tools::deadline(ctx, p.timeout_secs)?;
    let site = open_site(ctx, &dl)?;
    let dir = create_absent_dir(&p.output_directory)?;
    let made = UnlessWritten::new(&dir);
    let mut client = page_client(&site, &dl)?;
    let seen = eval(&mut client, STORES_JS, &dl)?;
    let cookies = client.call("Network.getCookies", json!({}), None, &dl).unwrap_or_default();
    let origin = seen["origin"].as_str().unwrap_or_default().to_string();
    let mut stores = Vec::new();
    for (key, name) in [("local", "localStorage"), ("session", "sessionStorage")] {
        if seen[key].as_object().is_some_and(|m| !m.is_empty()) {
            stores.push(Store::named(name, "settings and small records", seen[key].clone()));
        }
    }
    for db in seen["databases"].as_array().into_iter().flatten() {
        let (mut lines, mut values) = (Vec::new(), Map::new());
        for s in db["stores"].as_array().into_iter().flatten() {
            let (name, records) = (s["name"].as_str().unwrap_or_default(), hidden(s["records"].clone()));
            let mut all = BTreeMap::new();
            fields(&records, "", &mut all);
            let of: Vec<String> = all.iter().map(|(n, kind)| format!("{} {kind}", n.trim_start_matches("[]").trim_start_matches('.'))).collect();
            let indexes: Vec<&str> = s["indexes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let index = if indexes.is_empty() { String::new() } else { format!("; indexes {}", indexes.join(", ")) };
            lines.push(format!("store `{name}`, {} record(s), key `{}`{index}: {}", s["count"], s["key"].as_str().unwrap_or_default(), of.join(", ")));
            values.insert(name.to_string(), records);
        }
        stores.push(Store {
            path: format!("indexedDB/{}", db["name"].as_str().unwrap_or_default()),
            kind: "IndexedDB database",
            made: lines,
            values: Some(values.into()),
        });
    }
    let names: Vec<String> = cookies["cookies"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()).map(|n| format!("`{n}`: hidden")).collect();
    if !names.is_empty() {
        stores.push(Store { path: "cookies".into(), kind: "cookies, by name only", made: names, values: None });
    }
    write(&dir, &format!("# What {origin} keeps in the browser"), &stores, &[])?;
    let subject = Subject { kind: "website".into(), sha256: None, name: Some(origin.clone()) };
    let e = EvidenceBuilder::new("web_saved_data_read", subject, web_common::cdp_env(ctx.session.clean_room(), Some(site.version.clone())))
        .params(json!({"output_directory": dir}))
        .result(result(&dir, &stores, &[], None))
        .summary(format!("Read {} thing(s) {origin} keeps in the browser; how each is made is in {}.", stores.len(), dir.join("README.md").display()))
        .confidence(Confidence::Observed)
        .limitation(Limitation::new("one_browser", "What this site saved in this browser so far; other use saves other things."))
        .location(Location::new("url", origin))
        .coverage(Coverage::complete(stores.len() as u64))
        .target_content(true)
        .build()?;
    made.keep();
    Ok(ToolOutput::evidence(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_stored_is_told_by_its_form_and_private_values_are_hidden() {
        let prefs = r#"<?xml version='1.0'?><map>
            <string name="player%5Fsave">%7B%22level%22%3A12%2C%22items%22%3A%5B%7B%22id%22%3A7%7D%5D%2C%22accessToken%22%3A%22abc-very-private%22%7D</string>
            <int name="coins" value="250" /><boolean name="sound" value="true" /><string name="email">me@example.com</string></map>"#;
        let s = Store::file("shared_prefs/game.xml", prefs.as_bytes());
        for line in ["`player_save.level`: number", "`player_save.items[].id`: number", "`coins`: number", "`sound`: yes or no", "`email`: hidden"] {
            assert!(s.made.iter().any(|m| m == line), "{line}: {:?}", s.made);
        }
        let d = tempfile::tempdir().unwrap();
        let json = Store::file("files/quests.json", br#"{"quests":{"1001":{"done":true},"1002":{"done":false}}}"#);
        assert_eq!(json.made, ["`quests.{id}.done`: yes or no"]);
        let binary = Store::file("files/save.dat", &[0, 159, 146, 150]);
        write(d.path(), "# Kept", &[s, json, binary], &["2 file(s): caches and code".into()]).unwrap();
        let mut all = std::fs::read_to_string(d.path().join("README.md")).unwrap();
        assert!(all.contains("files/save.dat") && all.contains("caches and code"), "{all}");
        for f in std::fs::read_dir(d.path().join("values")).unwrap() {
            all.push_str(&std::fs::read_to_string(f.unwrap().path()).unwrap());
        }
        assert!(all.contains("250"), "{all}");
        for private in ["abc-very-private", "me@example.com"] {
            assert!(!all.contains(private), "{private}: {all}");
        }
    }

    #[test]
    fn sign_ins_and_sdks_files_are_not_read() {
        for path in [
            "/shared_prefs/cookieStore.xml",
            "/files/AppsFlyer/x.json",
            "/cache/a.json",
            "/files/HTTP.v3/LocalCache/Content/1/headers.cache",
            "/files/hero.png",
        ] {
            assert!(skipped(path, 10).is_some(), "{path}");
        }
        for path in ["/databases/game.db", "/files/config/items.json", "/shared_prefs/com.example.v2.playerprefs.xml"] {
            assert!(skipped(path, 10).is_none(), "{path}");
        }
        assert!(skipped("/databases/game.db", FILE_BYTES + 1).is_some());
        assert_eq!(unpacked("AAoN\r\r\nCg==\r\n").unwrap(), [0, 10, 13, 10], "an emulator's su changed the line ends only");
    }
}
