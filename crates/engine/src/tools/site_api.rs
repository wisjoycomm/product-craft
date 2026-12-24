//! What a site's own server was seen to be asked: its API, from the traffic a study or a play of
//! the site recorded, as OpenAPI documents (shapes only, no values). The hosts left out (ads,
//! analytics, other companies) are named, so an API the site keeps elsewhere isn't lost.

use product_craft_analysis::web_har::{har_from_network, split_url, utc_iso_now};
use product_craft_analysis::web_openapi::export_openapi;
use product_craft_evidence::ToolError;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Most other hosts named, and paths of each.
const OTHER_HOSTS: usize = 60;
const OTHER_PATHS: usize = 5;

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// A request to a server for data, or one that changes something there; not a file of the page.
pub fn is_call(r: &Value) -> bool {
    let method = text(r, "method");
    match text(r, "type") {
        "XHR" | "Fetch" | "EventSource" => method != "OPTIONS",
        "Ping" | "Preflight" | "CSPViolationReport" | "Manifest" | "Script" | "Stylesheet" | "Image" | "Font" | "Media" => false,
        _ => text(r, "mime_type").contains("json") || !matches!(method, "" | "GET" | "HEAD" | "OPTIONS"),
    }
}

fn host_of(url: &str) -> String {
    let (_, host, ..) = split_url(url);
    host.split(':').next().unwrap_or_default().to_ascii_lowercase()
}

/// The part of a host that one owner has: `shop.co.uk` of `api.shop.co.uk`.
// ponytail: guesses two-part endings (`co.uk`, `com.vn`) by their length instead of the public
// suffix list; take the list when a site is mixed up with its neighbours.
fn owner(host: &str) -> String {
    let parts: Vec<&str> = host.split('.').collect();
    let numbers = parts.iter().all(|p| p.parse::<u8>().is_ok());
    let short_ending = matches!(parts.as_slice(), [.., _, second, last] if last.len() == 2 && second.len() <= 3);
    let keep = if numbers {
        parts.len()
    } else if short_ending {
        3
    } else {
        2
    };
    parts.get(parts.len().saturating_sub(keep)..).unwrap_or_default().join(".")
}

/// Whether two addresses are of one owner's site.
pub fn same_site(a: &str, b: &str) -> bool {
    let of = |url: &str| owner(&host_of(url));
    (a.starts_with("https://") || a.starts_with("http://")) && !of(a).is_empty() && of(a) == of(b)
}

/// A path segment that is a name in the API, not an id or somebody's name for something.
// ponytail: by its form alone, so a person's name in a path is taken for a word; compare the
// segments that stand in one place when a site has such paths.
pub(crate) fn is_word(segment: &str) -> bool {
    let digits = segment.chars().filter(char::is_ascii_digit).count();
    let version = segment.strip_prefix('v').is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_digit() || c == '.'));
    version
        || (segment.len() <= 40
            && digits <= 2
            && segment.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && segment.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))
}

/// Write what `requests` show of the API of `site` (its address) to `path`. How many calls to its
/// own server there were, and how many different ones; with none the file says so.
pub fn write_api(requests: &[Value], site: &str, path: &Path) -> Result<(usize, usize), ToolError> {
    let own = owner(&host_of(site));
    let calls = requests.iter().filter(|r| is_call(r));
    let (ours, others): (Vec<&Value>, Vec<&Value>) = calls.partition(|r| owner(&host_of(text(r, "url"))) == own);
    let mut words = BTreeSet::new();
    let mut graphql = BTreeSet::new();
    for r in &ours {
        let (_, _, path, _, _) = split_url(text(r, "url"));
        words.extend(path.split('/').filter(|s| is_word(s)).map(str::to_string));
        let body: Option<Value> = r.pointer("/request_body/text").and_then(Value::as_str).and_then(|b| serde_json::from_str(b).ok());
        for one in body.iter().flat_map(|b| b.as_array().map_or_else(|| std::slice::from_ref(b), Vec::as_slice)) {
            graphql.extend(one.get("operationName").and_then(Value::as_str).map(str::to_string));
        }
    }
    let kept: Vec<Value> = ours.iter().map(|r| (*r).clone()).collect();
    let har = serde_json::to_vec(&har_from_network(&kept, &utc_iso_now())).map_err(|e| ToolError::internal(e.to_string()))?;
    let words: Vec<String> = words.into_iter().collect();
    let seen = export_openapi(&har, &[], &words, kept.len()).map_err(ToolError::internal)?;
    let servers: Vec<&Value> = seen["documents"].as_array().into_iter().flatten().map(|d| &d["openapi"]).collect();
    let mut operations = BTreeSet::new();
    for (route, item) in servers.iter().filter_map(|d| d["paths"].as_object()).flatten() {
        operations.extend(item.as_object().into_iter().flatten().map(|(method, _)| format!("{} {route}", method.to_uppercase())));
    }
    let mut elsewhere: BTreeMap<String, (usize, BTreeSet<String>)> = BTreeMap::new();
    for r in others {
        let (_, _, path, _, _) = split_url(text(r, "url"));
        let entry = elsewhere.entry(host_of(text(r, "url"))).or_default();
        entry.0 += 1;
        if entry.1.len() < OTHER_PATHS {
            entry.1.insert(format!("{} {path}", text(r, "method")));
        }
    }
    let hosts = elsewhere.len();
    let named: Vec<Value> =
        elsewhere.into_iter().take(OTHER_HOSTS).map(|(host, (calls, paths))| json!({"host": host, "calls": calls, "paths": paths})).collect();
    let count = (kept.len(), operations.len() + graphql.len().saturating_sub(1));
    let out = json!({
        "about": "The API the site's own server was seen to have while it was used: shapes only, no values. What nobody did isn't in here.",
        "site": own,
        "calls": kept.len(),
        "operations": operations,
        "graphql_operations": graphql,
        "servers": servers,
        "other_hosts": {
            "about": "Calls to other hosts: mostly ads, analytics and other companies' services. One of them may be the site's own server under another name.",
            "count": hosts,
            "hosts": named,
        },
    });
    let bytes = serde_json::to_vec_pretty(&out).map_err(|e| ToolError::internal(e.to_string()))?;
    product_craft_platform::write_atomic_private(path, &bytes)?;
    Ok(count)
}

/// The operations [`write_api`] listed in `path` (`GET /api/cart`); none when there's no such file.
pub fn operations(path: &Path) -> Vec<String> {
    let read: Value = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    read["operations"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(str::to_string)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_api_is_the_sites_own_calls_with_readable_paths_and_no_values() {
        let call = |method: &str, url: &str, kind: &str, sent: &str, got: &str| {
            json!({"method": method, "url": url, "type": kind, "status": 200, "mime_type": "application/json",
                "request_body": {"state": "captured", "text": sent}, "response_body": {"state": "captured", "text": got, "bytes": got.len()}})
        };
        let seen = [
            call("GET", "https://api.shop.co.uk/v1/products/4821?page=2", "Fetch", "", r#"{"name":"Blue mug","price":12}"#),
            call("POST", "https://www.shop.co.uk/api/cart", "XHR", r#"{"sku":"secret-sku"}"#, r#"{"items":[]}"#),
            call("POST", "https://ads.other.co.uk/collect", "Fetch", "{}", "{}"),
            json!({"method": "GET", "url": "https://www.shop.co.uk/app.js", "type": "Script", "status": 200, "mime_type": "text/javascript"}),
        ];
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("api.json");
        assert_eq!(write_api(&seen, "https://www.shop.co.uk/", &file).unwrap(), (2, 2));
        assert_eq!(operations(&file), ["GET /v1/products/{n}", "POST /api/cart"]);
        let text = std::fs::read_to_string(&file).unwrap();
        for there in ["\"price\"", "\"sku\"", "ads.other.co.uk"] {
            assert!(text.contains(there), "{there}: {text}");
        }
        for not_there in ["Blue mug", "secret-sku", "app.js"] {
            assert!(!text.contains(not_there), "{not_there}: {text}");
        }
        // A site that asks its server nothing says so.
        assert_eq!(write_api(&seen[3..], "https://www.shop.co.uk/", &file).unwrap(), (0, 0));
        assert!(operations(&file).is_empty());
    }
}
