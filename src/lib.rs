//! Core logic — a Rust port of opencast-dl (Python) for Opencast servers such as
//! U:Stream (ustream.univie.ac.at). Anonymous access only.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const DEFAULT_BASE: &str = "https://ustream.univie.ac.at";

/// UI language: Russian by default, English with --lang en / USTREAMDL_LANG=en.
pub static EN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_lang(lang: &str) {
    let l = lang.trim().to_lowercase();
    EN.store(l == "en" || l == "eng" || l.starts_with("en_"), std::sync::atomic::Ordering::Relaxed);
}

/// Settings live in a tiny key=value file (unix: ~/.config/ustreamdl/settings).
/// Keys: lang (ru/en), auto_update (1/0).
pub fn load_setting(key: &str, default: &str) -> String {
    if let Ok(s) = std::fs::read_to_string(config_path()) {
        for line in s.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == key && !v.trim().is_empty() { return v.trim().to_string(); }
            }
        }
        if key == "lang" {
            let l = s.trim(); // older versions stored the language alone
            if !l.is_empty() && !l.contains('=') { return l.to_string(); }
        }
    }
    default.to_string()
}

pub fn save_setting(key: &str, value: &str) {
    let p = config_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut lines: Vec<String> = std::fs::read_to_string(&p).unwrap_or_default().lines().map(|l| l.to_string()).collect();
    let line = format!("{key}={}", value.trim());
    match lines.iter_mut().find(|l| l.split_once('=').map(|(k, _)| k.trim() == key).unwrap_or(false)) {
        Some(l) => *l = line,
        None => lines.push(line),
    }
    let _ = std::fs::write(p, lines.join("\n") + "\n");
}

pub fn load_lang() -> String {
    let l = load_setting("lang", "");
    if l.is_empty() { system_lang() } else { l }
}

pub fn save_lang(lang: &str) {
    save_setting("lang", lang);
}

fn config_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    let old = std::path::Path::new(&home).join(if cfg!(windows) { "AppData/UstreamDL/lang" } else { ".config/ustreamdl/lang" });
    let new = old.with_file_name("settings");
    if !new.exists() {
        if let Ok(l) = std::fs::read_to_string(&old) { let _ = std::fs::write(&new, format!("lang={}\n", l.trim())); }
    }
    new
}

/// System language: macOS "AppleLanguages", then LANG/LC_ALL; English if unknown.
fn system_lang() -> String {
    #[cfg(target_os = "macos")]
    {
        use std::sync::atomic::Ordering;
        if let Ok(out) = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output() {
            let s = String::from_utf8_lossy(&out.stdout);
            let _ = EN.load(Ordering::Relaxed);
            for line in s.lines() {
                let w = line.trim().trim_matches(|c| c == '"' || c == ',' || c == '(' || c == ')').trim();
                if w.len() >= 2 && w.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) {
                    return w.to_string();
                }
            }
        }
    }
    for k in ["LC_ALL", "LANG"] {
        if let Ok(v) = std::env::var(k) {
            let v = v.to_lowercase();
            if v.starts_with("ru") { return "ru".into(); }
            if v.len() >= 2 { return v[..2].to_string(); }
        }
    }
    "en".to_string()
}

/// Pick a string in the current language.
pub fn t(ru: &'static str, en: &'static str) -> &'static str {
    if EN.load(std::sync::atomic::Ordering::Relaxed) { en } else { ru }
}

/// Formatted string in the current language: tf!("Курс: {n}", "Course: {n}", "n" => n).
#[macro_export]
macro_rules! tf {
    ($ru:expr, $en:expr, $($k:literal => $v:expr),* $(,)?) => {{
        let tpl: &str = if $crate::EN.load(std::sync::atomic::Ordering::Relaxed) { $en } else { $ru };
        let mut out = tpl.to_string();
        $( out = out.replace(concat!("{", $k, "}"), &$v.to_string()); )*
        out
    }};
}
const UA: &str = "ustream-dl/0.1 (rust; opencast-dl port)";

// ---------------------------------------------------------------- errors

#[derive(Debug, Clone)]
pub enum OpencastError {
    /// Moodle or other login-walled link.
    NeedsLogin,
    /// No UUID in the input.
    NoId(String),
    /// Server returned non-JSON (login page etc.).
    NotPublic { hint: String, url: String },
    /// Persistent server error.
    Server(String),
    /// Event not found / not readable.
    NotFound(String),
    /// Series empty.
    EmptySeries,
    /// This video belongs to no series.
    NoSeries,
    Network(String),
}

impl std::fmt::Display for OpencastError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsLogin => write!(f, "{}", t("Moodle-ссылки требуют логина, которого у приложения нет.\nОткройте лекцию в Moodle, затем скопируйте ссылку самого плеера на сервере:\nhttps://ustream.univie.ac.at/paella8/ui/watch.html?id=…", "Moodle links need a login the app does not have.\nOpen the lecture in Moodle, then copy the player link itself:\nhttps://ustream.univie.ac.at/paella8/ui/watch.html?id=…")),
            Self::NoId(s) => write!(f, "{}", tf!("Это не ссылка и не Opencast ID (UUID): {s}", "This is neither a link nor an Opencast ID (UUID): {s}", "s" => s)),
            Self::NotPublic { hint, url } => write!(f, "{}", tf!("{hint} ({url}).\nЭта запись, вероятно, не публичная — приложение работает только с общедоступными записями.", "{hint} ({url}).\nThis recording is probably not public — the app only works with publicly readable recordings.", "hint" => hint, "url" => url)),
            Self::Server(s) => write!(f, "{}", tf!("Сервер Opencast недоступен: {s}", "Opencast server unavailable: {s}", "s" => s)),
            Self::NotFound(id) => write!(f, "{}", tf!("Запись {id} не найдена или не публичная", "Recording {id} not found or not public", "id" => id)),
            Self::EmptySeries => write!(f, "{}", t("Курс пуст или не публичный", "The course is empty or not public")),
            Self::NoSeries => write!(f, "{}", t("Это видео не принадлежит курсу", "This video belongs to no course")),
            Self::Network(s) => write!(f, "{}", tf!("Ошибка сети: {s}", "Network error: {s}", "s" => s)),
        }
    }
}
impl std::error::Error for OpencastError {}

// ---------------------------------------------------------------- URL parsing

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Event,
    Series,
}

#[derive(Debug, Clone)]
pub struct Target {
    pub base: String,
    pub kind: Option<Kind>,
    pub uid: String,
}

fn uuid_of(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let hex = |c: u8| c.is_ascii_hexdigit();
    let mut i = 0;
    while i + 36 <= b.len() {
        let seg = &b[i..i + 36];
        let dashes = [8usize, 13, 18, 23];
        let ok = dashes.iter().all(|&d| seg[d] == b'-')
            && seg.iter().enumerate().all(|(j, &c)| dashes.contains(&j) || hex(c));
        if ok {
            return Some(seg.iter().map(|&c| c as char).collect::<String>().to_lowercase());
        }
        i += 1;
    }
    None
}

pub fn parse_target(arg: &str, base_opt: Option<&str>) -> Result<Target, OpencastError> {
    let s = arg.trim();
    if !s.contains("://") {
        return match uuid_of(s) {
            Some(uid) => Ok(Target { base: base_opt.unwrap_or(DEFAULT_BASE).to_string(), kind: None, uid }),
            None => Err(OpencastError::NoId(s.to_string())),
        };
    }
    let url = reqwest::Url::parse(s).map_err(|_| OpencastError::NoId(s.to_string()))?;
    let host = url.host_str().unwrap_or("").to_lowercase();
    let path = url.path().to_lowercase();
    if host.contains("moodle") || path.contains("/mod/") {
        return Err(OpencastError::NeedsLogin);
    }
    let base = match (url.scheme(), url.host_str(), url.port()) {
        (sch, Some(h), Some(p)) => format!("{sch}://{h}:{p}"),
        (sch, Some(h), None) => format!("{sch}://{h}"),
        _ => return Err(OpencastError::NoId(s.to_string())),
    };
    let uid = uuid_of(s).ok_or_else(|| OpencastError::NoId(s.to_string()))?;
    let q: HashMap<_, _> = url.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let kind = if q.contains_key("series") || path.contains("/series/") || path.contains("series.json") {
        Some(Kind::Series)
    } else if q.contains_key("id") || path.contains("/live/") || path.contains("/watch/") || path.contains("theodul") {
        Some(Kind::Event)
    } else {
        None
    };
    Ok(Target { base, kind, uid })
}

// ---------------------------------------------------------------- catalogue

fn aslist(x: Option<&Value>) -> Vec<Value> {
    match x {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a.clone(),
        Some(v) => vec![v.clone()],
    }
}

pub struct Client {
    http: reqwest::blocking::Client,
}

impl Client {
    pub fn new() -> Self {
        Client {
            http: reqwest::blocking::Client::builder()
                .user_agent(UA)
                .timeout(Duration::from_secs(60))
                .build()
                .expect("http client"),
        }
    }

    fn http_json(&self, url: &str, retries: u32, log: &dyn Fn(String)) -> Result<Value, OpencastError> {
        let mut last = String::new();
        for attempt in 1..=retries {
            match self.http.get(url).send() {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        let txt = resp.text().map_err(|e| OpencastError::Network(e.to_string()))?;
                        let body = txt.trim_start();
                        if !body.starts_with('{') {
                            let hint = if body.to_lowercase().contains("saml") || body.to_lowercase().contains("login") {
                                t("сервер ответил страницей логина", "the server answered with a login page").to_string()
                            } else {
                                t("неожиданный не-JSON ответ", "unexpected non-JSON answer").to_string()
                            };
                            return Err(OpencastError::NotPublic { hint, url: url.to_string() });
                        }
                        return serde_json::from_str(&txt)
                            .map_err(|e| OpencastError::Server(format!("bad JSON: {e}")));
                    }
                    last = format!("HTTP {status}");
                    if status.as_u16() < 500 || attempt == retries {
                        return Err(OpencastError::Server(last));
                    }
                    log(tf!("сервер Opencast недоступен ({status}), повторяю через {n} с…", "Opencast server unavailable ({status}), retrying in {n}s…", "status" => status, "n" => 3 * attempt));
                }
                Err(e) => {
                    last = e.to_string();
                    if attempt == retries {
                        return Err(OpencastError::Network(last));
                    }
                    log(tf!("ошибка сети ({e}), повторяю через {n} с…", "network error ({e}), retrying in {n}s…", "e" => e, "n" => 3 * attempt));
                }
            }
            std::thread::sleep(Duration::from_secs(3 * attempt as u64));
        }
        Err(OpencastError::Server(last))
    }

    /// Shared blocking HTTP client for download workers.
    pub fn http(&self) -> &reqwest::blocking::Client {
        &self.http
    }

    /// GET a JSON document (retries on 5xx).
    pub fn get_json(&self, url: &str) -> Result<Value, OpencastError> {
        self.http_json(url, 3, &|_| {})
    }


    fn search(&self, base: &str, params: &str, log: &dyn Fn(String)) -> Result<Value, OpencastError> {
        self.http_json(&format!("{base}/search/episode.json?{params}"), 5, log)
    }

    pub fn get_event(&self, base: &str, eid: &str, log: &dyn Fn(String)) -> Result<Value, OpencastError> {
        let d = self.search(base, &format!("id={eid}&limit=1"), log)?;
        let res = aslist(d.get("result"));
        if res.is_empty() {
            return Err(OpencastError::NotFound(eid.to_string()));
        }
        Ok(res[0].clone())
    }

    pub fn series_of(ev: &Value) -> Option<String> {
        let mp = ev.get("mediapackage");
        mp.and_then(|m| m.get("series"))
            .or_else(|| ev.get("series"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }

    pub fn series_title_of(ev: &Value) -> Option<String> {
        let mp = ev.get("mediapackage");
        mp.and_then(|m| m.get("seriestitle"))
            .or_else(|| ev.get("seriestitle"))
            .or_else(|| ev.get("dcIsPartOf"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }

    pub fn get_series_events(&self, base: &str, sid: &str, log: &dyn Fn(String)) -> Result<Vec<Value>, OpencastError> {
        let (limit, mut offset) = (200usize, 0usize);
        let mut out: Vec<Value> = Vec::new();
        loop {
            let d = self.search(base, &format!("sid={sid}&limit={limit}&offset={offset}"), log)?;
            let res = aslist(d.get("result"));
            let total = d.get("total").and_then(|v| v.as_i64()).unwrap_or(out.len() as i64) as usize;
            let got = res.len();
            out.extend(res);
            offset += limit;
            if got == 0 || offset >= total {
                break;
            }
        }
        // Live streams (duration 1 ms, only HLS/DASH) are not recordings — never offer them.
        out.retain(|e| !e.get("live").and_then(|v| v.as_bool()).unwrap_or(false) && dur_sec(e) > 0);
        out.sort_by_key(|e| {
            e.get("mediapackage")
                .and_then(|m| m.get("start"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        });
        Ok(out)
    }
}

/// A course (series) found by a free-text search, e.g. "Linear Algebra".
#[derive(Debug, Clone)]
pub struct CourseHit {
    pub series_id: String,
    pub title: String,
    pub count: usize,
    pub latest: String, // YYYY-MM-DD of the newest lecture
}

/// Minimal percent-encoding for a query string (alphanumerics and -_.~ stay).
fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// Find courses by name: full-text episode search, grouped by series.
/// Course search by name. Opencast's series index is incomplete for new courses, but
/// every course has a live event named after it, so the episode full-text search
/// (live events included) finds it; per-word series queries add older courses.
/// Titles are then read per series (`series.json?id=`) and ranked by words matched.
    pub fn search_courses(&self, base: &str, query: &str, log: &dyn Fn(String)) -> Result<Vec<CourseHit>, OpencastError> {
        let stop = ["to", "of", "the", "and", "for", "in", "der", "die", "das", "und", "fur", "für", "mit", "vo", "ue", "ps", "seminar"];
        let words: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 3 && !stop.contains(&w.to_lowercase().as_str()))
            .map(|w| w.to_lowercase())
            .collect();
        let mut latest: HashMap<String, String> = HashMap::new();

        // 1. episodes matching the whole query (live events carry the course name)
        let d = self.search(base, &format!("q={}&limit=100", enc(query.trim())), log)?;
        for ev in aslist(d.get("result")) {
            let Some(sid) = Self::series_of(&ev) else { continue };
            let start = ev.get("mediapackage").and_then(|m| m.get("start")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            latest.entry(sid).and_modify(|l| { if start > *l { *l = start.clone(); } }).or_insert(start);
        }
        // 2. older series through the (incomplete) series index, one word at a time
        for w in &words {
            let d = self.http_json(&format!("{base}/search/series.json?q={}&limit=200", enc(w)), 5, log)?;
            for s in aslist(d.get("result")) {
                // series results carry the id in dc.identifier (no top-level id)
                let sid = s
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| {
                        s.get("dc")
                            .and_then(|dc| dc.get("identifier"))
                            .and_then(|t| t.as_array().and_then(|a| a.first()).and_then(|v| v.as_str()))
                            .map(|s| s.to_string())
                    });
                if let Some(sid) = sid {
                    latest.entry(sid).or_default();
                }
            }
        }
        // 3. authoritative titles, lecture counts (non-live), ranking
        let mut hits: Vec<CourseHit> = Vec::new();
        for (sid, mut lat) in latest {
            let title = match self.series_title(base, &sid, log) {
                Ok(t) => t,
                Err(_) => continue,
            };
            let tl = title.to_lowercase();
            let matched = words.iter().filter(|w| tl.contains(w.as_str())).count();
            if !words.is_empty() && matched == 0 && words.len() > 1 {
                continue; // came from a single-word series hit, unrelated to the rest of the query
            }
            let events = self.get_series_events(base, &sid, log).unwrap_or_default();
            for e in &events {
                let start = e.get("mediapackage").and_then(|m| m.get("start")).and_then(|v| v.as_str()).unwrap_or("");
                if start > lat.as_str() { lat = start.to_string(); }
            }
            hits.push(CourseHit { series_id: sid, title, count: events.len(), latest: lat, });
        }
        hits.sort_by(|a, b| {
            let ma = words.iter().filter(|w| a.title.to_lowercase().contains(w.as_str())).count();
            let mb = words.iter().filter(|w| b.title.to_lowercase().contains(w.as_str())).count();
            mb.cmp(&ma).then(b.latest.cmp(&a.latest)).then(b.count.cmp(&a.count))
        });
        hits.truncate(10);
        Ok(hits)
    }

    fn series_title(&self, base: &str, sid: &str, log: &dyn Fn(String)) -> Result<String, OpencastError> {
        let d = self.http_json(&format!("{base}/search/series.json?id={sid}"), 3, log)?;
        Ok(aslist(d.get("result"))
            .first()
            .and_then(|s| s.get("dc"))
            .and_then(|dc| dc.get("title"))
            .and_then(|t| t.as_array().and_then(|a| a.first()).and_then(|v| v.as_str()))
            .unwrap_or(sid)
            .to_string())
    }
}

// ---------------------------------------------------------------- updates

pub const REPO: &str = "AnDr-WaY/ustream-dl";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub tag: String,
    pub release_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub notes: String,
}

/// Release asset name for the running platform.
pub fn platform_asset() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("UstreamDL-macos-arm64.zip")
    } else if cfg!(all(target_os = "macos", not(target_arch = "aarch64"))) {
        Some("UstreamDL-macos-intel.zip")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("UstreamDL-windows-x64.zip")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("UstreamDL-linux-x64.tar.gz")
    } else {
        None
    }
}

fn ver_tuple(v: &str) -> Vec<u64> {
    v.trim_start_matches('v').split(['.', '-', '+']).filter_map(|p| p.parse().ok()).collect()
}

/// Ask GitHub for the latest release; Some(info) when it is newer than \`current\`.
pub fn check_latest(client: &Client, current: &str) -> Result<Option<UpdateInfo>, OpencastError> {
    let d = client.get_json(&format!("https://api.github.com/repos/{REPO}/releases/latest"))?;
    let tag = d.get("tag_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let release_url = d.get("html_url").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let notes = d.get("body").and_then(|v| v.as_str()).unwrap_or("").chars().take(400).collect();
    if ver_tuple(&tag) <= ver_tuple(current) {
        return Ok(None);
    }
    let want = platform_asset().unwrap_or("");
    let (asset_name, asset_url) = aslist(d.get("assets"))
        .iter()
        .filter_map(|a| a.get("name").and_then(|n| n.as_str()).map(|n| (n.to_string(), a.get("browser_download_url").and_then(|u| u.as_str()).unwrap_or("").to_string())))
        .find(|(n, _)| n == want)
        .unwrap_or_default();
    Ok(Some(UpdateInfo { tag, release_url, asset_name, asset_url, notes }))
}

/// The .app bundle containing the running executable (macOS only).
pub fn current_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // …/UstreamDL.app/Contents/MacOS/ustream-dl
    let bundle = exe.parent()?.parent()?.parent()?.to_path_buf();
    if bundle.extension().map(|e| e == "app").unwrap_or(false) { Some(bundle) } else { None }
}

/// Cache directory for downloaded updates.
pub fn update_dir() -> PathBuf {
    let home = std::env::var("HOME").or_else(|_| std::env::var("LOCALAPPDATA")).unwrap_or_else(|_| ".".into());
    if cfg!(windows) { PathBuf::from(home).join("UstreamDL").join("updates") } else { PathBuf::from(home).join(".cache").join("ustreamdl") }
}

/// Extract an archive (zip / tar.gz) into \`dest\` with the platform's built-in tools.
pub fn extract_archive(archive: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/ditto").arg("-x").arg("-k").arg(archive).arg(dest).status()?.exit_ok()
    }
    #[cfg(windows)]
    {
        let ps = format!("Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force", archive.display(), dest.display());
        std::process::Command::new("powershell").args(["-NoProfile", "-Command", &ps]).status()?.exit_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(dest).status()?.exit_ok()
    }
}

trait ExitOk {
    fn exit_ok(self) -> std::io::Result<()>;
}
impl ExitOk for std::process::ExitStatus {
    fn exit_ok(self) -> std::io::Result<()> {
        if self.success() { Ok(()) } else { Err(std::io::Error::new(std::io::ErrorKind::Other, "extractor failed")) }
    }
}

/// Replace the running app with the extracted one and relaunch it.
/// macOS: the extracted folder must contain UstreamDL.app. Windows/Linux: a ustream-dl(.exe) binary.
pub fn install_update_and_restart(extracted: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let new_app = std::fs::read_dir(extracted).map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|e| e.path())).find(|p| p.extension().map(|e| e == "app").unwrap_or(false))
            .ok_or("UstreamDL.app not found in the update archive")?;
        let old_app = current_app_bundle().ok_or("not running from an .app bundle")?;
        let backup = old_app.with_extension("app.old");
        let _ = std::fs::remove_dir_all(&backup);
        std::fs::rename(&old_app, &backup).map_err(|e| format!("cannot move the old app aside: {e}"))?;
        if let Err(e) = std::process::Command::new("/usr/bin/ditto").arg(&new_app).arg(&old_app).status() {
            let _ = std::fs::rename(&backup, &old_app);
            return Err(format!("cannot copy the new app: {e}"));
        }
        let _ = std::process::Command::new("/usr/bin/open").arg(&old_app).spawn();
        let _ = std::fs::remove_dir_all(&backup);
        std::process::exit(0);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let name = exe.file_name().ok_or("no exe name")?.to_os_string();
        let new_exe = std::fs::read_dir(extracted).map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|e| e.path())).find(|p| p.file_name() == Some(&name))
            .ok_or("binary not found in the update archive")?;
        let tmp = exe.with_extension("new");
        std::fs::copy(&new_exe, &tmp).map_err(|e| format!("cannot stage the update: {e}"))?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let script = format!("Start-Sleep -Milliseconds 800; Move-Item -Force '{}' '{}'; Start-Process '{}'", tmp.display(), exe.display(), exe.display());
            std::process::Command::new("powershell").args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]).creation_flags(0x08000000).spawn().map_err(|e| e.to_string())?;
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let sh = format!("sleep 1; mv -f '{}' '{}' && chmod +x '{}' && nohup '{}' >/dev/null 2>&1 &", tmp.display(), exe.display(), exe.display(), exe.display());
            std::process::Command::new("sh").args(["-c", &sh]).spawn().map_err(|e| e.to_string())?;
        }
        std::process::exit(0);
    }
}

// ---------------------------------------------------------------- tracks

// ---------------------------------------------------------------- tracks

fn track_tags(t: &Value) -> Vec<String> {
    aslist(t.get("tags").and_then(|x| x.get("tag")))
        .iter()
        .map(|x| x.as_str().unwrap_or_default().to_string())
        .collect()
}

fn is_downloadable(t: &Value) -> bool {
    let tags = track_tags(t);
    tags.contains(&"engage-download".to_string()) && !tags.contains(&"exclude-publish".to_string())
}

/// Opencast JSON sizes come as floats ("168992.0"); serde_json as_u64() would give None.
fn size_f(v: &Value) -> Option<u64> {
    let f = v.as_f64()?;
    if f > 0.0 { Some(f as u64) } else { None }
}

fn resolution(t: &Value) -> (u32, u32) {
    let r = t.get("video").and_then(|v| v.get("resolution")).and_then(|v| v.as_str()).unwrap_or("");
    let mut it = r.split('x');
    let w = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let h = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (w, h)
}

#[derive(Debug, Clone)]
pub struct Pick {
    pub kind: &'static str, // "video" | "audio" | "subtitles"
    pub url: String,
    pub ext: &'static str,
    pub size: Option<u64>,
    pub note: String, // "720p" | "mp3" | "en"
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Quality {
    P480,
    P720,
    P1080,
    Best,
    Worst,
    None,
}

impl Quality {
    pub fn target_height(self) -> u32 {
        match self {
            Self::P480 => 480,
            Self::P720 => 720,
            Self::P1080 => 1080,
            Self::Best | Self::Worst | Self::None => 0,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::P480 => "480p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::Best => "best",
            Self::Worst => "worst",
            Self::None => "none",
        }
    }
}

pub fn pick_tracks(ev: &Value, video: Quality, audio: bool, subs: bool, lang: &str) -> Vec<Pick> {
    let tracks: Vec<Value> = aslist(
        ev.get("mediapackage")
            .and_then(|m| m.get("media"))
            .and_then(|m| m.get("track")),
    )
    .into_iter()
    .filter(|t| is_downloadable(t))
    .collect();
    let mut picked = Vec::new();
    fn mime_of(t: &Value) -> &str { t.get("mimetype").and_then(|v| v.as_str()).unwrap_or("") }
    let mut vids: Vec<&Value> = tracks.iter().filter(|t| mime_of(t) == "video/mp4").collect();
    let auds: Vec<&Value> = tracks
        .iter()
        .filter(|t| ["audio/mpeg", "audio/mp3", "audio/mp4", "audio/m4a"].contains(&mime_of(t)))
        .collect();
    let caps: Vec<&Value> = tracks
        .iter()
        .filter(|t| ["text/vtt", "application/x-subrip", "text/srt"].contains(&mime_of(t)))
        .collect();
    if video != Quality::None && !vids.is_empty() {
        vids.sort_by_key(|t| resolution(t).1);
        let v = match video {
            Quality::Best => vids.last().unwrap(),
            Quality::Worst => vids.first().unwrap(),
            q => {
                let target = q.target_height();
                vids.iter()
                    .find(|t| resolution(t).1 == target)
                    .copied()
                    .unwrap_or_else(|| {
                        let lower: Vec<&&Value> = vids.iter().filter(|t| resolution(t).1 < target).collect();
                        match lower.last() {
                            Some(t) => *t,
                            None => vids.first().unwrap(),
                        }
                    })
            }
        };
        picked.push(Pick {
            kind: "video",
            url: v.get("url").and_then(|u| u.as_str()).unwrap_or_default().to_string(),
            ext: ".mp4",
            size: v.get("size").and_then(size_f),
            note: format!("{}p", resolution(v).1),
        });
    }
    if audio {
        if let Some(a) = auds.first() {
            picked.push(Pick {
                kind: "audio",
                url: a.get("url").and_then(|u| u.as_str()).unwrap_or_default().to_string(),
                ext: ".mp3",
                size: a.get("size").and_then(size_f),
                note: "mp3".to_string(),
            });
        }
    }
    if subs {
        let lang = if lang.is_empty() { "en" } else { lang };
        let mut cs = caps.clone();
        cs.sort_by_key(|t| {
            let tags = track_tags(t);
            let has_lang = tags.contains(&format!("lang:{lang}"));
            let is_archive = tags.contains(&"archive".to_string());
            (!has_lang, is_archive)
        });
        if let Some(c) = cs.first() {
            let tags = track_tags(c);
            let cl = tags
                .iter()
                .find(|t| t.starts_with("lang:"))
                .map(|t| t[5..].to_string())
                .unwrap_or_else(|| "?".to_string());
            let ext = if mime_of(c).contains("vtt") { ".vtt" } else { ".srt" };
            picked.push(Pick {
                kind: "subtitles",
                url: c.get("url").and_then(|u| u.as_str()).unwrap_or_default().to_string(),
                ext,
                size: c.get("size").and_then(size_f),
                note: cl,
            });
        }
    }
    picked
}

pub fn dur_sec(ev: &Value) -> u64 {
    ev.get("mediapackage")
        .and_then(|m| m.get("duration"))
        // Opencast sends "4622144.0" (JSON float) — as_str/as_i64 alone would give None.
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_i64().map(|i| i as f64))
                .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
        })
        .map(|f| (f / 1000.0) as u64)
        .unwrap_or(0)
}

static BAD_CHARS: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

pub fn safe_name(s: &str, maxlen: usize) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if BAD_CHARS.contains(&c) || c.is_control() {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    let mut s = out.split_whitespace().collect::<Vec<_>>().join(" ");
    s = s.trim_matches(|c| c == ' ' || c == '.').to_string();
    if s.chars().count() > maxlen {
        s = s.chars().take(maxlen).collect::<String>();
    }
    let s = s.trim_matches(|c| c == ' ' || c == '.').to_string();
    if s.is_empty() { "untitled".to_string() } else { s }
}

/// (date "YYYY-MM-DD", title)
pub fn describe(ev: &Value) -> (String, String) {
    let mp = ev.get("mediapackage");
    let d = mp
        .and_then(|m| m.get("start"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let date = if d.len() >= 10 { d[..10].to_string() } else { "????-??-??".to_string() };
    let title = mp
        .and_then(|m| m.get("title"))
        .or_else(|| ev.get("dcTitle"))
        .or_else(|| ev.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    (date, safe_name(title, 110))
}

/// A row in the lecture table.
#[derive(Debug, Clone)]
pub struct LectureRow {
    pub id: String,
    pub date: String,
    pub title: String,
    pub minutes: u64,
    pub tracks: String, // human summary of available tracks (quality-independent)
    pub picks: Vec<Pick>,
    pub checked: bool,
    pub missing: bool, // nothing downloadable with current options
}

pub fn filter_dates(events: Vec<Value>, from: Option<&str>, to: Option<&str>) -> Vec<Value> {
    if from.is_none() && to.is_none() {
        return events;
    }
    events
        .into_iter()
        .filter(|e| {
            let (d, _) = describe(e);
            from.map(|f| d.as_str() >= f).unwrap_or(true) && to.map(|t| d.as_str() <= t).unwrap_or(true)
        })
        .collect()
}

/// Summary of tracks available on an event, independent of chosen quality.
pub fn tracks_summary(ev: &Value) -> String {
    let tracks: Vec<Value> = aslist(
        ev.get("mediapackage")
            .and_then(|m| m.get("media"))
            .and_then(|m| m.get("track")),
    )
    .into_iter()
    .filter(|t| is_downloadable(t))
    .collect();
    fn mime_of(t: &Value) -> &str { t.get("mimetype").and_then(|v| v.as_str()).unwrap_or("") }
    let mut parts: Vec<String> = Vec::new();
    let mut vids: Vec<(u32, u32)> = tracks.iter().filter(|t| mime_of(t) == "video/mp4").map(|t| resolution(t)).collect();
    if !vids.is_empty() {
        vids.sort();
        vids.dedup();
        parts.push(format!("video {}", vids.iter().map(|(_w, h)| format!("{}p", h)).collect::<Vec<_>>().join("/")));
    }
    if tracks.iter().any(|t| ["audio/mpeg", "audio/mp3", "audio/mp4", "audio/m4a"].contains(&mime_of(t))) {
        parts.push("mp3".into());
    }
    if tracks.iter().any(|t| ["text/vtt", "application/x-subrip", "text/srt"].contains(&mime_of(t))) {
        parts.push("vtt".into());
    }
    if parts.is_empty() { "—".to_string() } else { parts.join(" · ") }
}

// ---------------------------------------------------------------- download

#[derive(Debug, Clone)]
pub struct JobProgress {
    pub label: String,
    pub path: String,
    pub done: u64,
    pub total: u64,
    pub speed_mbps: f32,
    pub done_flag: bool,
    pub ok: bool,
    pub skipped: bool,
    pub error: Option<String>,
}

pub struct DownloadStats {
    pub ok: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// Download one file with resume (.part + Range), retries on network errors,
/// honouring `stop`. Returns ("ok"|"skip"|"fail", final path).
pub fn download(
    http: &reqwest::blocking::Client,
    url: &str,
    path: &Path,
    expected: Option<u64>,
    stop: &AtomicBool,
    progress: Option<&Mutex<HashMap<String, JobProgress>>>,
    label: &str,
    retries: u32,
) -> (&'static str, PathBuf) {
    let key = label.to_string();
    let report = |done: u64, total: u64, speed: f32, done_flag: bool, ok: bool, skipped: bool, err: Option<String>| {
        if let Some(m) = progress {
            if let Ok(mut map) = m.lock() {
                map.insert(
                    key.clone(),
                    JobProgress {
                        label: key.clone(),
                        path: path.display().to_string(),
                        done,
                        total,
                        speed_mbps: speed,
                        done_flag,
                        ok,
                        skipped,
                        error: err,
                    },
                );
            }
        }
    };

    if path.exists() {
        if let (Some(exp), Ok(actual)) = (expected, std::fs::metadata(path)) {
            if actual.len() == exp {
                report(exp, exp, 0.0, true, false, true, None);
                return ("skip", path.to_path_buf());
            }
        }
    }
    let tmp = path.with_extension(""); // placeholder, real name below
    let _ = tmp;
    let tmp = PathBuf::from(format!("{}.part", path.display()));
    let mut attempt = 0;
    loop {
        attempt += 1;
        if stop.load(Ordering::Relaxed) {
            report(0, 0, 0.0, true, false, false, Some(t("остановлено", "stopped").into()));
            return ("stop", tmp);
        }
        let have = tmp.metadata().map(|m| m.len()).unwrap_or(0);
        let mut req = http.get(url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let resp = match req.send() {
            Ok(r) => r,
            Err(e) => {
                if attempt >= retries {
                    report(have, 0, 0.0, true, false, false, Some(e.to_string()));
                    return ("fail", tmp);
                }
                std::thread::sleep(Duration::from_secs(2 * attempt as u64));
                continue;
            }
        };
        let status = resp.status().as_u16();
        let have = if have > 0 && status == 206 { have } else { 0 };
        let total = resp
            .content_length()
            .map(|cl| have + cl)
            .or(expected)
            .unwrap_or(0);
        let mut file = match std::fs::OpenOptions::new().create(true).append(!false).write(true).open(&tmp) {
            Ok(f) => f,
            Err(e) => {
                report(0, 0, 0.0, true, false, false, Some(e.to_string()));
                return ("fail", tmp);
            }
        };
        if have == 0 {
            let _ = file.set_len(0);
        }
        let resp = resp;
        let mut done = have;
        let t0 = Instant::now();
        let mut last_report = Instant::now();
        let mut buf = [0u8; 1 << 16];
        let mut reader = resp.take(64 * 1024 * 1024 * 1024);
        loop {
            if stop.load(Ordering::Relaxed) {
                report(done, total, 0.0, true, false, false, Some(t("остановлено", "stopped").into()));
                return ("stop", tmp);
            }
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if file.write_all(&buf[..n]).is_err() {
                        report(done, total, 0.0, true, false, false, Some(t("ошибка записи", "write error").into()));
                        return ("fail", tmp);
                    }
                    done += n as u64;
                    if last_report.elapsed() >= Duration::from_millis(300) {
                        let speed = (done - have) as f32 / 1e6 / t0.elapsed().as_secs_f32().max(1e-6);
                        report(done, total, speed, false, false, false, None);
                        last_report = Instant::now();
                    }
                }
                Err(e) => {
                    if attempt >= retries {
                        report(done, total, 0.0, true, false, false, Some(e.to_string()));
                        return ("fail", tmp);
                    }
                    std::thread::sleep(Duration::from_secs(2 * attempt as u64));
                    break; // retry the whole request (resume from .part)
                }
            }
        }
        let finished = total == 0 || done >= total;
        if finished {
            let final_path = path;
            match std::fs::rename(&tmp, final_path) {
                Ok(_) => {
                    report(done, total, 0.0, true, true, false, None);
                    return ("ok", final_path.to_path_buf());
                }
                Err(e) => {
                    report(done, total, 0.0, true, false, false, Some(e.to_string()));
                    return ("fail", tmp);
                }
            }
        }
        // partial read with no error and no retries left guard: loop continues via outer retry
        if attempt >= retries {
            report(done, total, 0.0, true, false, false, Some(t("соединение оборвалось", "connection lost").into()));
            return ("fail", tmp);
        }
    }
}

/// Resolve URL -> (events, series_title). kind None means probe as event, and
/// if the event belongs to a series the caller can load the whole course.
pub fn resolve(
    client: &Client,
    target: &Target,
    whole_course: bool,
    log: &dyn Fn(String),
) -> Result<(Vec<Value>, Option<String>), OpencastError> {
    match target.kind {
        Some(Kind::Series) => {
            let events = client.get_series_events(&target.base, &target.uid, log)?;
            if events.is_empty() {
                return Err(OpencastError::EmptySeries);
            }
            let title = Client::series_title_of(&events[0]).unwrap_or_else(|| target.uid.clone());
            Ok((events, Some(title)))
        }
        _ => {
            let ev = client.get_event(&target.base, &target.uid, log)?;
            if whole_course {
                let sid = Client::series_of(&ev).ok_or(OpencastError::NoSeries)?;
                let events = client.get_series_events(&target.base, &sid, log)?;
                let title = Client::series_title_of(&ev)
                    .or_else(|| events.first().and_then(Client::series_title_of))
                    .unwrap_or_else(|| sid.clone());
                Ok((events, Some(title)))
            } else {
                let title = Client::series_title_of(&ev);
                Ok((vec![ev], title))
            }
        }
    }
}

/// Build lecture rows for the table.
pub fn build_rows(events: &[Value], video: Quality, audio: bool, subs: bool, lang: &str) -> Vec<LectureRow> {
    events
        .iter()
        .map(|ev| {
            let id = ev
                .get("mediapackage")
                .and_then(|m| m.get("id"))
                .or_else(|| ev.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let (date, title) = describe(ev);
            let picks = pick_tracks(ev, video, audio, subs, lang);
            LectureRow {
                id,
                date,
                title,
                minutes: dur_sec(ev) / 60,
                tracks: tracks_summary(ev),
                missing: picks.is_empty(),
                picks,
                checked: true,
            }
        })
        .collect()
}

/// Default output dir: ~/Downloads/<course title>
pub fn default_out_dir(series_title: Option<&str>, first_event: Option<&Value>) -> PathBuf {
    let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    let downloads = home.join("Downloads");
    let name = series_title
        .map(|t| safe_name(t, 110))
        .unwrap_or_else(|| match first_event {
            Some(ev) => {
                let (d, t) = describe(ev);
                safe_name(&format!("{d} {t}"), 110)
            }
            None => "ustream".to_string(),
        });
    downloads.join(name)
}

/// Plan (url, dest, expected size, label) jobs for the checked rows.
pub fn plan_jobs(rows: &[LectureRow], out_dir: &Path) -> Vec<(String, PathBuf, Option<u64>, String)> {
    let multi = rows.iter().filter(|r| r.checked).count() > 1;
    let mut jobs = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if !row.checked || row.missing {
            continue;
        }
        let stem = if multi {
            format!("{:02}_{}_{}", i + 1, row.date, row.title)
        } else {
            format!("{}_{}", row.date, row.title)
        };
        for p in &row.picks {
            jobs.push((
                p.url.clone(),
                out_dir.join(format!("{stem}{}", p.ext)),
                p.size,
                format!("[{}] {}", row.date, p.kind),
            ));
        }
    }
    jobs
}

pub fn total_bytes(jobs: &[(String, PathBuf, Option<u64>, String)]) -> u64 {
    jobs.iter().map(|j| j.2.unwrap_or(0)).sum()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use super::*;

    #[test]
    fn uuid_detection() {
        assert_eq!(
            uuid_of("https://ustream.univie.ac.at/paella8/ui/watch.html?id=AB012CDE-2345-6789-ABCD-EF0123456789"),
            Some("ab012cde-2345-6789-abcd-ef0123456789".to_string())
        );
        assert_eq!(uuid_of("nope"), None);
    }

    #[test]
    fn url_kinds() {
        let t = parse_target("https://ustream.univie.ac.at/paella8/ui/watch.html?id=ab012cde-2345-6789-abcd-ef0123456789", None).unwrap();
        assert_eq!(t.kind, Some(Kind::Event));
        let t = parse_target("https://ustream.univie.ac.at/paella8/ui/index.html?series=ab012cde-2345-6789-abcd-ef0123456789", None).unwrap();
        assert_eq!(t.kind, Some(Kind::Series));
        let t = parse_target("https://ustream.univie.ac.at/live/ab012cde-2345-6789-abcd-ef0123456789", None).unwrap();
        assert_eq!(t.kind, Some(Kind::Event));
        assert!(parse_target("https://moodle.univie.ac.at/mod/x", None).is_err());
        assert!(parse_target("hello", None).is_err());
    }

    #[test]
    fn names() {
        assert_eq!(safe_name("A<B>:c/\"d|e?", 110), "A B c d e");
        assert_eq!(safe_name("  trimmed.  ", 110), "trimmed");
    }

    #[test]
    fn pick_quality_fallback() {
        let mk = |res: &str| serde_json::json!({
            "mimetype": "video/mp4", "url": "u", "size": 1,
            "video": {"resolution": res},
            "tags": {"tag": ["engage-download"]}
        });
        let ev = serde_json::json!({"mediapackage": {"media": {"track": [mk("1920x1080"), mk("1280x720"), mk("640x360")]}}});
        let picks = pick_tracks(&ev, Quality::P480, false, false, "en");
        assert_eq!(picks[0].note, "360p"); // nearest below, else smallest
        let ev = serde_json::json!({"mediapackage": {"media": {"track": [mk("1920x1080"), mk("1280x720")]}}});
        let picks = pick_tracks(&ev, Quality::P720, false, false, "en");
        assert_eq!(picks[0].note, "720p");
        let picks = pick_tracks(&ev, Quality::Best, false, false, "en");
        assert_eq!(picks[0].note, "1080p"); // best = highest available
    }

    #[test]
    fn subs_language_pref() {
        let mk = |tags: Value| serde_json::json!({
            "mimetype": "text/vtt", "url": "u", "size": 1,
            "tags": {"tag": tags}
        });
        let ev = serde_json::json!({"mediapackage": {"media": {"track": [
            mk(json!(["engage-download", "lang:de"])),
            mk(json!(["engage-download", "lang:en"]))
        ]}}});
        let picks = pick_tracks(&ev, Quality::None, false, true, "de");
        assert_eq!(picks[0].note, "de");
    }
}
