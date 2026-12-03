//! U:Stream Downloader — native GUI (Rune + rune-kit, OpenCode theme) around
//! the opencast-dl logic ported into the library.

#![forbid(unsafe_code)]

use rune::tok::type_;
use rune::TextEdit;
use serde_json::json;
use rune::{App as RuneApp, AppHandle, AppSpec, Color, Cx, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, DateField, DateFieldState, Kit, Progress, SegmentedControl, Switch, TextInput, root};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use ustream_dl::{
    Client, CourseHit, DEFAULT_BASE, JobProgress, Kind, LectureRow, Quality, default_out_dir, filter_dates,
    parse_target, plan_jobs,     resolve, load_lang, load_setting, save_lang, save_setting, set_lang, t, tf, total_bytes, UpdateInfo,
};

const RED: Color = Color { r: 0.898, g: 0.282, b: 0.302, a: 1.0 }; // #e5484d

// ---------------------------------------------------------------- shared job state

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    progress: Mutex<HashMap<String, JobProgress>>,
    log: Mutex<Vec<String>>,
}

fn fmt_mb(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2} GB", n as f64 / 1e9)
    } else {
        format!("{:.1} MB", n as f64 / 1e6)
    }
}

fn push_log(shared: &Shared, line: String) {
    if let Ok(mut l) = shared.log.lock() {
        l.push(line);
        let n = l.len();
        if n > 400 {
            l.drain(0..n - 400);
        }
    }
}

// ---------------------------------------------------------------- app state

struct App {
    handle: Option<AppHandle<App>>,
    url_edit: TextEdit,
    search_edit: TextEdit,
    lang_edit: TextEdit,
    from_date: DateFieldState,
    to_date: DateFieldState,
    dir_edit: TextEdit,
    video: usize, // 0=none 1=480p 2=720p 3=1080p
    extras: usize, // 0=nothing 1=mp3 2=vtt 3=mp3+vtt
    parallel: usize, // 1..=6
    whole_course: bool,
    loading: bool,
    searching: bool,
    course_hits: Vec<CourseHit>,
    lang: String,
    settings_open: bool,
    auto_update: bool,
    update: Option<UpdateInfo>,
    update_note: Option<String>,
    checking: bool,
    updating: Option<String>,
    series_title: Option<String>,
    rows: Vec<LectureRow>,
    events_json: Vec<serde_json::Value>,
    error: Option<String>,
    shared: Option<Arc<Shared>>,
    total_bytes: u64,
    downloading: bool,
    log_lines: Vec<String>,
    file_progress: Vec<JobProgress>,
    overall: Option<f32>,
    finished_msg: Option<String>,
}

impl Default for App {
    fn default() -> Self {
        App {
            handle: None,
            url_edit: TextEdit::new(""),
            search_edit: TextEdit::new(String::new()),
            lang_edit: TextEdit::new("en"),
            from_date: DateFieldState::empty(),
            to_date: DateFieldState::empty(),
            dir_edit: TextEdit::new(""),
            video: 2,
            extras: 2,
            parallel: 3,
            whole_course: false,
            loading: false,
            searching: false,
            course_hits: vec![],
            lang: String::new(),
            settings_open: false,
            auto_update: true,
            update: None,
            update_note: None,
            checking: false,
            updating: None,
            series_title: None,
            rows: vec![],
            events_json: vec![],
            error: None,
            shared: None,
            total_bytes: 0,
            downloading: false,
            log_lines: vec![],
            file_progress: vec![],
            overall: None,
            finished_msg: None,
        }
    }
}

impl App {
    fn lang(&self) -> String {
        let t = self.lang_edit.text.trim().to_string();
        if t.is_empty() { "en".into() } else { t }
    }

    /// Re-run track picking with the current options, keeping check marks.
    fn repick(&mut self) {
        let keep: HashMap<String, bool> = self.rows.iter().map(|r| (r.id.clone(), r.checked)).collect();
        let (video, audio, subs) = self.selection();
        let events = std::mem::take(&mut self.events_json);
        let mut rows = ustream_dl::build_rows(&events, video, audio, subs, &self.lang());
        self.events_json = events;
        for r in &mut rows {
            r.checked = *keep.get(&r.id).unwrap_or(&true);
        }
        self.rows = rows;
    }

    fn apply_date_filter(&mut self) {
        if self.events_json.is_empty() {
            return;
        }
        let from = date_string(self.from_date.value());
        let to = date_string(self.to_date.value());
        if from.is_none() && to.is_none() {
            self.repick();
            return;
        }
        let events = std::mem::take(&mut self.events_json);
        let filtered = filter_dates(events, from.as_deref(), to.as_deref());
        self.events_json = filtered;
        self.repick();
    }
}

fn date_string(v: Option<rune_kit::DateValue>) -> Option<String> {
    v.map(|d| format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day()))
}

/// Open the output folder in the system file manager (creating it if needed).
fn reveal_folder(path: &std::path::Path) {
    if path.exists() || std::fs::create_dir_all(path).is_ok() {
        let p = path.to_path_buf();
        let _ = std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("open").arg(&p).spawn();
            #[cfg(target_os = "windows")]
            let _ = std::process::Command::new("explorer").arg(p.display().to_string().replace('/', "\\")).spawn();
            #[cfg(all(unix, not(target_os = "macos")))]
            let _ = std::process::Command::new("xdg-open").arg(&p).spawn();
        });
    }
}

impl App {
    /// What the current selection downloads: (video quality, mp3, subtitles).
    fn selection(&self) -> (Quality, bool, bool) {
        let q = match self.video {
            1 => Quality::P480,
            2 => Quality::P720,
            3 => Quality::P1080,
            _ => Quality::None,
        };
        (q, self.extras == 1 || self.extras == 3, self.extras == 2 || self.extras == 3)
    }
}

// ---------------------------------------------------------------- actions

fn do_show(s: &mut App, _tx: &mut Tx) {
    if s.loading || s.downloading {
        return;
    }
    let url = s.url_edit.text.trim().to_string();
    let whole = s.whole_course;
    match parse_target(&url, None) {
        Err(e) => s.error = Some(e.to_string()),
        Ok(target) => {
            if target.kind == Some(Kind::Series) {
                s.whole_course = true; // a course link always means the whole course
            }
            s.error = None;
            s.loading = true;
            s.rows.clear();
            s.series_title = None;
            s.finished_msg = None;
            s.file_progress.clear();
            s.overall = None;
            let handle = s.handle.clone().expect("handle");
            let shared = Arc::new(Shared::default());
            s.shared = Some(shared.clone());
            let shared2 = shared.clone();
            let _ = rune::task::spawn("resolve", move || {
                let log = move |m: String| push_log(&shared2, m);
                let client = Client::new();
                let result = resolve(&client, &target, whole, &log);
                let events = result.as_ref().map(|(e, _)| e.clone()).unwrap_or_default();
                let title = result.as_ref().ok().and_then(|(_, t)| t.clone());
                let err = result.err().map(|e| e.to_string());
                handle.update(move |s, _| {
                    s.loading = false;
                    if let Some(e) = err {
                        s.error = Some(e);
                    } else if events.is_empty() {
                                                 s.error = Some(t("Пустой результат", "Empty result").into());
                    } else {
                        s.error = None;
                        s.events_json = events;
                        s.series_title = title;
                        if s.dir_edit.text.trim().is_empty() {
                            let dir = default_out_dir(s.series_title.as_deref(), s.events_json.first());
                            s.dir_edit = TextEdit::new(dir.display().to_string());
                        }
                        s.repick();
                    }
                });
            });
        }
    }
}

fn do_search_courses(s: &mut App, _tx: &mut Tx) {
    if s.loading || s.searching || s.downloading {
        return;
    }
    let q = s.search_edit.text.trim().to_string();
    if q.is_empty() {
        s.error = Some(t("Введите название курса, например «Linear Algebra».", "Type a course name, e.g. “Linear Algebra”.").into());
        return;
    }
    let base = parse_target(&s.url_edit.text, None).map(|t| t.base).unwrap_or_else(|_| DEFAULT_BASE.to_string());
    s.error = None;
    s.searching = true;
    s.course_hits.clear();
    let handle = s.handle.clone().expect("handle");
    let _ = rune::task::spawn("course-search", move || {
        let log = move |m: String| push_log(&Arc::new(Shared::default()), m);
        let result = Client::new().search_courses(&base, &q, &log);
        handle.update(move |s, _| {
            s.searching = false;
            match result {
                Ok(hits) if !hits.is_empty() => s.course_hits = hits,
                Ok(_) => s.error = Some(tf!("Ничего не нашлось по запросу «{q}». Попробуйте короче, например «Algebra».", "Nothing found for “{q}”. Try fewer words, e.g. “Algebra”.", "q" => q)),
                Err(e) => s.error = Some(e.to_string()),
            }
        });
    });
}

fn do_open_course(s: &mut App, tx: &mut Tx, hit: &CourseHit) {
    s.url_edit = TextEdit::new(format!("{DEFAULT_BASE}/paella8/ui/index.html?series={}", hit.series_id));
    s.whole_course = true;
    s.course_hits.clear();
    s.search_edit = TextEdit::new(String::new());
    do_show(s, tx);
}

/// Resolve the folder field: expand a leading "~", fall back to the default folder.
fn resolve_out_dir(s: &App) -> PathBuf {
    let raw = s.dir_edit.text.trim().to_string();
    let expanded = if let Some(rest) = raw.strip_prefix("~") {
        let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
        home.join(rest.trim_start_matches(['/', '\\']))
    } else if raw.is_empty() {
        ustream_dl::default_out_dir(s.series_title.as_deref(), s.events_json.first())
    } else {
        PathBuf::from(&raw)
    };
    expanded
}

fn do_download(s: &mut App, _tx: &mut Tx) {
    if s.downloading || s.loading || s.rows.is_empty() {
        return;
    }
    let out_dir = resolve_out_dir(s);
    s.dir_edit = TextEdit::new(out_dir.display().to_string());
    let jobs = plan_jobs(&s.rows, &out_dir);
    if jobs.is_empty() {
        s.error = Some(t("Нечего скачивать: выбрано «Видео: нет» и «ничего». Выберите видео, mp3 или vtt.", "Nothing to download: “Video: none” and “nothing” are selected. Pick video, mp3 or vtt.").into());
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        s.error = Some(tf!("Не удалось создать папку {dir}: {e}", "Cannot create folder {dir}: {e}", "dir" => out_dir.display(), "e" => e));
        return;
    }
    let shared = s.shared.clone().unwrap_or_else(|| Arc::new(Shared::default()));
    if let Ok(mut m) = shared.progress.lock() {
        m.clear();
    }
    shared.stop.store(false, Ordering::Relaxed);
    s.shared = Some(shared.clone());
    s.error = None;
    s.finished_msg = None;
    s.total_bytes = total_bytes(&jobs);
    s.downloading = true;
    s.overall = Some(0.0);
    let n = jobs.len();
    s.file_progress = jobs
        .iter()
        .map(|(_url, path, size, label)| JobProgress {
            label: label.clone(),
            path: path.display().to_string(),
            done: 0,
            total: size.unwrap_or(0),
            speed_mbps: 0.0,
            done_flag: false,
            ok: false,
            skipped: false,
            error: None,
        })
        .collect();
    push_log(&shared, tf!("{n} файлов, ~{mb}, папка: {dir}", "{n} files, ~{mb}, folder: {dir}", "n" => n, "mb" => fmt_mb(s.total_bytes), "dir" => out_dir.display()));

    let handle = s.handle.clone().expect("handle");
    let queue = Arc::new(Mutex::new(VecDeque::from(jobs)));
    let workers = s.parallel.clamp(1, 6);
    let client = Arc::new(ustream_dl::Client::new());
    for w in 0..workers {
        let queue = queue.clone();
        let shared = shared.clone();
        let client = client.clone();
        let _ = std::thread::Builder::new().name(format!("dl-{w}")).spawn(move || loop {
            let job = match queue.lock().ok().and_then(|mut q| q.pop_front()) {
                Some(j) => j,
                None => break,
            };
            let (url, path, size, label) = job;
            let (status, _p) = ustream_dl::download(
                client.http(),
                &url,
                &path,
                size,
                &shared.stop,
                Some(&shared.progress),
                &label,
                4,
            );
            let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            match status {
                "ok" => push_log(&shared, tf!("готово: {name}", "done: {name}", "name" => name)),
                "skip" => push_log(&shared, tf!("уже есть: {name}", "exists: {name}", "name" => name)),
                "fail" => push_log(&shared, tf!("ОШИБКА: {name}", "FAILED: {name}", "name" => name)),
                _ => push_log(&shared, tf!("остановлено (.part сохранён): {name}", "stopped (.part kept): {name}", "name" => name)),
            }
        });
    }

    let _ = rune::task::spawn("download-supervisor", move || loop {
        std::thread::sleep(std::time::Duration::from_millis(350));
        let snapshot: Vec<JobProgress> = shared.progress.lock().map(|m| m.values().cloned().collect()).unwrap_or_default();
        let log: Vec<String> = shared.log.lock().map(|l| l.clone()).unwrap_or_default();
        let all_done = snapshot.len() >= n && snapshot.iter().filter(|p| p.done_flag).count() >= n;
        let stopped = shared.stop.load(Ordering::Relaxed);
        let ok = snapshot.iter().filter(|p| p.done_flag && p.ok).count();
        let skipped = snapshot.iter().filter(|p| p.skipped).count();
        let failed = n.saturating_sub(ok + skipped);
        let msg = if all_done {
            Some(if stopped {
                tf!("Остановлено. Готово: {ok}, пропущено: {skipped}, не докачано: {failed} (запустите снова для докачки)", "Stopped. Done: {ok}, skipped: {skipped}, incomplete: {failed} (run again to resume)", "ok" => ok, "skipped" => skipped, "failed" => failed)
            } else {
                tf!("Готово: {ok}, пропущено: {skipped}, ошибок: {failed}", "Done: {ok}, skipped: {skipped}, failed: {failed}", "ok" => ok, "skipped" => skipped, "failed" => failed)
            })
        } else {
            None
        };
        handle.update_if(move |s, _| {
            s.log_lines = log.clone();
            for p in &snapshot {
                if let Some(slot) = s.file_progress.iter_mut().find(|f| f.label == p.label) {
                    *slot = p.clone();
                }
            }
            let done_bytes: u64 = s.file_progress.iter().filter(|p| !p.skipped).map(|p| p.done.min(p.total)).sum();
            s.overall = Some((done_bytes as f32 / s.total_bytes.max(1) as f32).clamp(0.0, 1.0));
            if let Some(m) = msg.clone() {
                s.downloading = false;
                s.finished_msg = Some(m);
            }
            true
        });
        if all_done {
            break;
        }
    });
}

fn do_reveal(s: &mut App, _tx: &mut Tx) {
    if s.dir_edit.text.trim().is_empty() && s.events_json.is_empty() {
        s.error = Some(t("Сначала нажмите «Показать» — папка подставится автоматически, или впишите её.", "Press “Show” first — the folder is filled in automatically — or type a path.").into());
        return;
    }
    let p = resolve_out_dir(s);
    s.dir_edit = TextEdit::new(p.display().to_string());
    reveal_folder(&p);
}

fn open_url(url: &str) {
    let url = url.to_string();
    let _ = std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(&url).spawn();
        #[cfg(windows)]
        let _ = std::process::Command::new("cmd").args(["/c", "start", &url]).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    });
}

/// Native folder picker (Finder / Explorer / zenity); blocks, so run it off the UI thread.
fn pick_folder_dialog() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("osascript")
            .args(["-e", "POSIX path of (choose folder with prompt \"UstreamDL\")"])
            .output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().trim_end_matches('/').to_string();
        if s.is_empty() { None } else { Some(s) }
    }
    #[cfg(windows)]
    {
        let ps = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.FolderBrowserDialog; if ($f.ShowDialog() -eq 'OK') { Write-Output $f.SelectedPath }";
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-Command", ps]).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (cmd, args) in [("zenity", vec!["--file-selection", "--directory", "--title=UstreamDL"]), ("kdialog", vec!["--getexistingdirectory", "."])] {
            if let Ok(out) = std::process::Command::new(cmd).args(args).output() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() { return Some(s); }
            }
        }
        None
    }
}

fn do_pick_folder(s: &mut App, _tx: &mut Tx) {
    let handle = s.handle.clone().expect("handle");
    let _ = rune::task::spawn("pick-folder", move || {
        if let Some(p) = pick_folder_dialog() {
            handle.update(move |s, _| s.dir_edit = TextEdit::new(p));
        }
    });
}

fn do_check_update(s: &mut App, _tx: &mut Tx) {
    if s.checking || s.updating.is_some() {
        return;
    }
    s.checking = true;
    s.update_note = None;
    let handle = s.handle.clone().expect("handle");
    let _ = rune::task::spawn("update-check", move || {
        let res = ustream_dl::check_latest(&Client::new(), env!("CARGO_PKG_VERSION"));
        handle.update(move |s, _| {
            s.checking = false;
            match res {
                Ok(Some(info)) => s.update = Some(info),
                Ok(None) => s.update_note = Some(t("У вас последняя версия", "You have the latest version").into()),
                Err(e) => s.update_note = Some(tf!("Не удалось проверить обновления: {e}", "Update check failed: {e}", "e" => e)),
            }
        });
    });
}

fn do_cancel_update(s: &mut App, _tx: &mut Tx) {
    s.update = None;
    s.update_note = None;
}

fn do_toggle_auto_update(s: &mut App, _tx: &mut Tx) {
    s.auto_update = !s.auto_update;
    save_setting("auto_update", if s.auto_update { "1" } else { "0" });
}

fn do_open_release(s: &mut App, _tx: &mut Tx) {
    if let Some(u) = &s.update { open_url(&u.release_url); }
}

fn do_update(s: &mut App, _tx: &mut Tx) {
    let Some(info) = s.update.clone() else { return };
    if info.asset_url.is_empty() {
        open_url(&info.release_url);
        return;
    }
    s.updating = Some(t("Скачиваю обновление…", "Downloading the update…").into());
    s.error = None;
    let handle = s.handle.clone().expect("handle");
    let _ = rune::task::spawn("update-apply", move || {
        let dir = ustream_dl::update_dir();
        let _ = std::fs::create_dir_all(&dir);
        let archive = dir.join(&info.asset_name);
        let client = Client::new();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let res = (|| -> Result<std::path::PathBuf, String> {
            let (status, _) = ustream_dl::download(client.http(), &info.asset_url, &archive, None, &stop, None, "update", 4);
            if status != "ok" && status != "skip" {
                return Err(tf!("не удалось скачать обновление ({s})", "could not download the update ({s})", "s" => status));
            }
            let extracted = dir.join("extracted");
            let _ = std::fs::remove_dir_all(&extracted);
            ustream_dl::extract_archive(&archive, &extracted).map_err(|e| e.to_string())?;
            Ok(extracted)
        })();
        match res {
            Ok(extracted) => {
                if let Err(e) = ustream_dl::install_update_and_restart(&extracted) {
                    handle.update(move |s, _| { s.updating = None; s.error = Some(e); });
                }
            }
            Err(e) => handle.update(move |s, _| { s.updating = None; s.error = Some(e); }),
        }
    });
}

fn do_stop(s: &mut App) {
    if let Some(sh) = &s.shared {
        sh.stop.store(true, Ordering::Relaxed);
        push_log(sh, t("останавливаю (текущие .part сохранены)…", "stopping (current .part files kept)…").into());
    }
}

// ---------------------------------------------------------------- view

fn video_labels() -> [&'static str; 4] {
    if ustream_dl::EN.load(std::sync::atomic::Ordering::Relaxed) { ["none", "480p", "720p", "1080p"] } else { ["нет", "480p", "720p", "1080p"] }
}
fn extras_labels() -> [&'static str; 4] {
    if ustream_dl::EN.load(std::sync::atomic::Ordering::Relaxed) { ["nothing", "mp3", "vtt", "mp3 + vtt"] } else { ["ничего", "mp3", "vtt", "mp3 + vtt"] }
}
const PARALLEL_LABELS: [&str; 6] = ["1", "2", "3", "4", "5", "6"];

fn mono_log(lines: &[String], k: &Kit) -> El {
    let mut c = col().gap(2.0).w_full();
    if !lines.is_empty() {
        let take = lines.len().min(60);
        for (i, l) in lines[lines.len() - take..].iter().rev().enumerate() {
            c = c.child(text(l.clone()).key(format!("log{i}")).font(type_::MONO_CAPTION).color(k.c.text_weak));
        }
    }
    el().key("log-scroll").w_full().h(72.0).radius(6.0).fill(k.c.surface_base).padding(8.0)
        .child(col().child(c)).clip_rounded(6.0)
        .scroll(ScrollSpec { stick_bottom: true })
}

fn settings_panel(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let mut panel = col().key("settings").gap(10.0).w_full().padding(12.0)
        .radius(8.0).fill(k.c.surface_base).border(1.0, k.c.border_weak);

    panel = panel.child(
        row().key("video-row").gap(12.0).w_full()
            .child(text(t("Видео", "Video")).font(type_::LABEL).color(k.c.std_text).w(150.0))
            .child(SegmentedControl::new(&video_labels(), Some(s.video)).fit()
                .on_pick(|s: &mut App, i, _| {
                    s.video = i;
                    if s.video == 0 && s.extras == 0 { s.extras = 2; } // never "nothing at all"
                    s.repick();
                })
                .build(k)),
    );
    panel = panel.child(
        row().key("extras-row").gap(12.0).w_full()
            .child(text(t("Аудио и субтитры", "Audio & subtitles")).font(type_::LABEL).color(k.c.std_text).w(150.0))
            .child(SegmentedControl::new(&extras_labels(), Some(s.extras)).fit()
                .on_pick(|s: &mut App, i, _| {
                    s.extras = i;
                    if s.extras == 0 && s.video == 0 { s.video = 2; }
                    s.repick();
                })
                .build(k)),
    );
    panel = panel.child(
        row().key("lang-dates-row").gap(16.0).w_full()
            .child(text(t("Язык субтитров", "Subtitle language")).font(type_::LABEL).color(k.c.std_text).w(150.0))
            .child(TextInput::new(&s.lang_edit).on_edit(|s: &mut App| &mut s.lang_edit).width(Some(72.0)).build(k))
            .child(text(t("Даты лекций: с", "Lecture dates: from")).font(type_::LABEL).color(k.c.text_weak))
            .child(DateField::new(&s.from_date).key("from-date").allow_empty(true).width(Some(150.0))
                .on_edit(|s: &mut App| &mut s.from_date)
                .on_change(|s: &mut App, _| s.apply_date_filter()).build(k, layer))
            .child(text(t("по", "to")).font(type_::LABEL).color(k.c.text_weak))
            .child(DateField::new(&s.to_date).key("to-date").allow_empty(true).width(Some(150.0))
                .on_edit(|s: &mut App| &mut s.to_date)
                .on_change(|s: &mut App, _| s.apply_date_filter()).build(k, layer)),
    );
    panel = panel.child(
        row().key("dir-row").gap(12.0).w_full()
            .child(text(t("Папка", "Folder")).font(type_::LABEL).color(k.c.std_text).w(150.0))
            .child(el().grow(1.0).child(
                TextInput::new(&s.dir_edit).on_edit(|s: &mut App| &mut s.dir_edit)
                    .placeholder(t("~/Downloads/<курс>", "~/Downloads/<course>")).build(k),
            ))
            .child(Button::new("…").variant(ButtonVariant::Neutral).on_press_tx(do_pick_folder).build(k))
            .child(Button::new(t("Открыть папку", "Open folder")).variant(ButtonVariant::Neutral).on_press_tx(do_reveal).build(k)),
    );
    panel = panel.child(
        row().key("par-row").gap(14.0).w_full()
            .child(text(t("Параллельно", "Parallel")).font(type_::LABEL).color(k.c.std_text).w(150.0))
            .child(SegmentedControl::new(&PARALLEL_LABELS, Some(s.parallel - 1))
                .on_pick(|s: &mut App, i, _| s.parallel = i + 1)
                .build(k)),
    );
    panel
}

/// The Settings "drawer": a full page replacing the main view while open.
fn settings_page(s: &App, k: &Kit) -> El {
    let cur = if s.lang.starts_with("ru") { 0 } else { 1 };
    let section = |key: &'static str, title: String, inner: El| {
        col().key(key).gap(10.0).w_full().padding(16.0).radius(8.0).fill(k.c.surface_base).border(1.0, k.c.border_weak)
            .child(text(title).font(type_::LABEL).color(k.c.text_weak))
            .child(inner)
    };
    let lang_row = row().gap(12.0).w_full().center_y()
        .child(text(t("Язык интерфейса", "Interface language")).font(type_::BODY).color(k.c.std_text).grow(1.0))
        .child(SegmentedControl::new(&["Русский", "English"], Some(cur)).fit()
            .on_pick(|s: &mut App, i, _| {
                let l = if i == 0 { "ru" } else { "en" };
                set_lang(l);
                save_lang(l);
                s.lang = l.to_string();
            })
            .build(k));
    let update_action = if let Some(p) = &s.updating {
        row().gap(10.0).center_y().child(text(p.clone()).font(type_::BODY).color(k.c.text_weak))
    } else if let Some(u) = &s.update {
        row().key("update-actions").gap(10.0).center_y()
            .child(Button::new(tf!("Обновить до {tag}", "Update to {tag}", "tag" => u.tag)).variant(ButtonVariant::Submit).on_press_tx(do_update).build(k))
            .child(Button::new(t("Отмена", "Cancel")).variant(ButtonVariant::Neutral).on_press_tx(do_cancel_update).build(k))
            .child(Button::new(t("Страница релиза", "Release page")).variant(ButtonVariant::Neutral).on_press_tx(do_open_release).build(k))
    } else {
        row().gap(10.0).center_y()
            .child(Button::new(if s.checking { t("Проверяю…", "Checking…") } else { t("Проверить обновления", "Check for updates") })
                .variant(ButtonVariant::Neutral).on_press_tx(do_check_update).build(k))
    };
    let mut update_block = col().gap(10.0).w_full()
        .child(row().gap(12.0).w_full().center_y()
            .child(Switch::new(s.auto_update).label(t("Проверять обновления при запуске", "Check for updates on launch"))
                .on_toggle_tx(do_toggle_auto_update).build(k))
            .child(el().grow(1.0))
            .child(text(concat!("v", env!("CARGO_PKG_VERSION"))).font(type_::MONO_CAPTION).color(k.c.text_weak)))
        .child(update_action);
    if let Some(n) = &s.update_note {
        update_block = update_block.child(text(n.clone()).key("update-note").font(type_::MONO_CAPTION).color(k.c.text_weak).wrap());
    }
    let mut page = col().key("settings-page").gap(14.0).w_full().grow(1.0).padding(20.0).pt(8.0).fill(k.c.page)
        .child(row().gap(12.0).center_y()
            .child(text(t("Настройки", "Settings")).key("settings-title").font(type_::TITLE).color(k.c.std_text).grow(1.0))
            .child(Button::new(t("Готово", "Done")).variant(ButtonVariant::Neutral)
                .on_press(|s: &mut App| s.settings_open = false).build(k)))
        .child(el().w(620.0).child(section("sec-lang", t("Интерфейс", "Interface").to_string(), lang_row)))
        .child(el().w(620.0).child(section("sec-update", t("Обновления", "Updates").to_string(), update_block)));
    if let Some(e) = &s.error {
        page = page.child(el().w(620.0).padding(10.0).radius(8.0).fill(RED.alpha(0.12)).border(1.0, RED)
            .child(text(e.clone()).font(type_::BODY).color(k.c.std_text).wrap()));
    }
    page
}

fn lecture_rows(s: &App, k: &Kit) -> El {
    let mut list = col().key("rows").gap(2.0).w_full();
    for (i, r) in s.rows.iter().enumerate() {
        let row_el = row().key(format!("row{i}")).gap(10.0).w_full().py(3.0).px(6.0)
            .radius(6.0).fill(if r.checked { k.c.surface_base } else { Color::TRANSPARENT })
            .role("option").label(format!("{} {}", r.date, r.title))
            .child(Checkbox::new(r.checked).hide_label().on_toggle({
                move |s: &mut App| {
                    if let Some(row) = s.rows.get_mut(i) {
                        row.checked = !row.checked;
                    }
                }
            }).build(k))
            .child(text(r.date.clone()).key(format!("date{i}")).font(type_::MONO_CAPTION).color(k.c.text_weak).w(80.0))
            .child(text(format!("{:>3} {}", r.minutes, t("мин", "min"))).key(format!("dur{i}")).font(type_::MONO_CAPTION).color(k.c.text_weak).w(52.0))
            .child(text(r.title.clone()).key(format!("title{i}")).font(type_::BODY)
                .color(if r.missing { k.c.text_weak } else { k.c.std_text }).grow(1.0).wrap())
            .child(text(r.tracks.clone()).key(format!("tr{i}")).font(type_::MONO_CAPTION).color(k.c.text_weak));
        list = list.child(row_el);
    }
    el().key("rows-scroll").w_full().grow(1.0).child(col().child(list)).scroll(ScrollSpec::default())
}

fn progress_zone(s: &App, k: &Kit) -> Option<El> {
    if !s.downloading && s.finished_msg.is_none() && s.file_progress.is_empty() {
        return None;
    }
    let mut zone = col().key("progress").gap(6.0).w_full().padding(10.0)
        .radius(8.0).fill(k.c.surface_base).border(1.0, k.c.border_weak);
    zone = zone.child(Progress::new(s.overall).label(t("Общий прогресс", "Overall progress")).show_value().build(k));
    for (i, p) in s.file_progress.iter().enumerate() {
        let name = std::path::Path::new(&p.path)
            .file_name().map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| p.label.clone());
        let pct = if p.total > 0 { (p.done as f32 / p.total as f32).clamp(0.0, 1.0) } else { 0.0 };
        let status = if p.skipped {
            t("уже есть", "exists").to_string()
        } else if let Some(e) = &p.error {
            e.clone()
        } else if p.done_flag && p.ok {
            t("готово", "done").to_string()
        } else if p.done_flag {
            t("не докачано (.part)", "incomplete (.part)").to_string()
        } else {
            format!("{:.1} MB/s", p.speed_mbps)
        };
        zone = zone.child(
            row().key(format!("pj{i}")).gap(8.0).w_full()
                .child(text(name).key(format!("pjn{i}")).font(type_::MONO_CAPTION).color(k.c.std_text).grow(1.0).wrap())
                .child(
                    el().key(format!("pjbar{i}")).w(140.0).h(6.0).radius(3.0).fill(k.c.border_weak)
                        .child(el().key(format!("pjfill{i}")).w((140.0 * pct).max(1.0)).h_full().radius(3.0)
                            .fill(if p.done_flag && !p.ok && !p.skipped { RED } else { rune::tok::accent(0, true) })
                            .absolute(0.0, 0.0))
                        .clip_rounded(3.0),
                )
                .child(text(format!("{} / {}", fmt_mb(p.done), fmt_mb(p.total))).key(format!("pjm{i}")).font(type_::MONO_CAPTION).color(k.c.text_weak))
                .child(text(status).key(format!("pjs{i}")).font(type_::MONO_CAPTION).color(k.c.text_weak).w(150.0)),
        );
    }
    if s.downloading {
        zone = zone.child(Button::new(t("Стоп", "Stop")).variant(ButtonVariant::Danger).on_press(do_stop).build(k));
    }
    if let Some(m) = &s.finished_msg {
        zone = zone.child(text(m.clone()).key("finished").font(type_::LABEL).color(k.c.std_text));
    }
    Some(zone)
}

const TITLEBAR_H: f32 = 44.0;

fn view(s: &App, k: &Kit, layer: &mut Vec<El>, insets: rune::ChromeInsets) -> El {
    let bar = row().key("titlebar").w_full().h(TITLEBAR_H).window_drag()
        .pl(insets.leading.max(16.0) + 10.0).pr(insets.trailing.max(16.0)).gap(12.0).center_y().justify_start()
        .child(text("U:Stream Downloader").key("title").font(type_::TITLE).color(k.c.std_text))
        .child(text(t("лекции U:Stream / Opencast без логина", "U:Stream / Opencast lectures, no login")).key("subtitle").font(type_::MONO_CAPTION).color(k.c.text_weak))
        .child(el().grow(1.0))
        .child(Button::new(t("Настройки", "Settings")).variant(ButtonVariant::Neutral)
            .on_press(|s: &mut App| s.settings_open = !s.settings_open).build(k));
    let mut body = col().key("app").gap(10.0).w_full().grow(1.0).padding(16.0).pt(6.0).fill(k.c.page);
    body = body.child(
        row().key("url-row").gap(8.0).w_full()
            .child(el().grow(1.0).child(
                TextInput::new(&s.url_edit).on_edit(|s: &mut App| &mut s.url_edit)
                    .placeholder("https://ustream.univie.ac.at/paella8/ui/watch.html?id=…")
                    .on_submit(do_show)
                    .build(k),
            ))
            .child(Switch::new(s.whole_course).label(t("весь курс", "whole course"))
                .on_toggle(|s: &mut App| s.whole_course = !s.whole_course).build(k))
            .child(Button::new(if s.loading { t("Загружаю…", "Loading…") } else { t("Показать", "Show") })
                .variant(ButtonVariant::Submit).on_press_tx(do_show).build(k)),
    );
    body = body.child(
        text(t("Ссылка на любую лекцию U:Stream · «весь курс» покажет все лекции этого курса · или найдите курс по названию ниже", "Link to any U:Stream lecture · “whole course” lists every lecture of that course · or find a course by name below"))
            .key("url-hint").font(type_::MONO_CAPTION).color(k.c.text_weak).wrap(),
    );
    body = body.child(
        row().key("search-row").gap(8.0).w_full()
            .child(text(t("или по названию курса", "or by course name")).font(type_::LABEL).color(k.c.text_weak))
            .child(el().grow(1.0).child(
                TextInput::new(&s.search_edit).on_edit(|s: &mut App| &mut s.search_edit)
                    .placeholder("Linear Algebra, STEOP, Statistik …")
                    .on_submit(do_search_courses)
                    .build(k),
            ))
            .child(Button::new(if s.searching { t("Ищу…", "Searching…") } else { t("Найти курс", "Find course") })
                .variant(ButtonVariant::Neutral).on_press_tx(do_search_courses).build(k)),
    );
    if !s.course_hits.is_empty() {
        let mut list = col().key("course-hits").gap(4.0).w_full();
        for (i, h) in s.course_hits.iter().take(8).enumerate() {
            let hit = h.clone();
            list = list.child(
                row().key(format!("hit{i}")).gap(10.0).w_full().py(5.0).px(8.0).radius(6.0)
                    .fill(k.c.surface_base)
                    .child(Button::new(t("Открыть", "Open")).variant(ButtonVariant::Neutral)
                        .on_press_tx(move |s: &mut App, tx: &mut Tx| do_open_course(s, tx, &hit)).build(k))
                    .child(text(h.title.clone()).key(format!("hit-title{i}")).font(type_::BODY).color(k.c.std_text).grow(1.0).wrap())
                    .child(text(tf!("{n} лекц. · посл. {d}", "{n} lectures · latest {d}", "n" => h.count, "d" => &h.latest[..h.latest.len().min(10)]))
                        .key(format!("hit-meta{i}")).font(type_::MONO_CAPTION).color(k.c.text_weak)),
            );
        }
        body = body.child(el().key("course-hits-box").w_full().padding(6.0).radius(8.0)
            .fill(k.c.surface_base).border(1.0, k.c.border_weak).child(list));
    }
    body = body.child(settings_panel(s, k, layer));

    if let Some(e) = &s.error {
        body = body.child(
            el().key("error").w_full().padding(10.0).radius(8.0)
                .fill(RED.alpha(0.12)).border(1.0, RED)
                .child(text(e.clone()).key("error-text").font(type_::BODY).color(k.c.std_text).wrap()),
        );
    }
    if !s.rows.is_empty() {
        if let Some(t) = &s.series_title {
            let n = s.rows.len();
            let mins: u64 = s.rows.iter().map(|r| r.minutes).sum();
            let title = t.clone();
            body = body.child(text(tf!("Курс: {t} — {n} лекций, {m} мин", "Course: {t} — {n} lectures, {m} min", "t" => title, "n" => n, "m" => mins)).key("series").font(type_::LABEL).color(k.c.std_text));
        }
        body = body.child(lecture_rows(s, k));
        let picked = s.rows.iter().filter(|r| r.checked && !r.missing).count();
        body = body.child(
            if s.downloading {
                Button::new(t("Скачиваю…", "Downloading…")).variant(ButtonVariant::Neutral).build(k)
            } else {
                Button::new(tf!("Скачать выбранные ({n})", "Download selected ({n})", "n" => picked)).variant(ButtonVariant::Submit).on_press_tx(do_download).build(k)
            },
        );
    }
    if let Some(u) = &s.update {
        if let Some(p) = &s.updating {
            body = body.child(text(p.clone()).key("update-status").font(type_::LABEL).color(k.c.text_weak));
        } else {
            body = body.child(row().key("update-banner").gap(12.0).w_full().center_y().py(4.0)
                .child(text(tf!("Доступна новая версия {tag}", "New version {tag} available", "tag" => u.tag)).font(type_::LABEL).color(k.c.std_text))
                .child(Button::new(t("Обновить", "Update now")).variant(ButtonVariant::Submit).on_press_tx(do_update).build(k))
                .child(Button::new(t("Подробнее", "Details")).variant(ButtonVariant::Neutral).on_press(|s: &mut App| s.settings_open = true).build(k)));
        }
    }
    if let Some(z) = progress_zone(s, k) {
        body = body.child(z);
    }
    if s.rows.is_empty() && !s.loading && s.error.is_none() && s.update.is_none() {
        body = body.child(
            el().key("empty-state").w_full().grow(1.0).center()
                .child(col().gap(6.0).center()
                    .child(text(t("Вставите ссылку на лекцию и нажмите «Показать»", "Paste a lecture link and press “Show”")).font(type_::BODY).color(k.c.text_weak))
                    .child(text(t("или введите название курса · Enter", "or type a course name · Enter")).font(type_::MONO_CAPTION).color(k.c.text_weak))),
        );
    }
    if !s.log_lines.is_empty() {
        body = body.child(mono_log(&s.log_lines, k));
    }
    if s.settings_open {
        body = settings_page(s, k);
    }
    root(col().key("frame").w_full().h_full().fill(k.c.page).child(bar).child(body), layer.drain(..))
}

fn view_entry(s: &App, cx: &mut Cx<App>) -> El {
    let k = rune_theme_opencode::kit(cx.system_dark());
    let mut layer = Vec::new();
    let insets = cx.chrome_insets();
    view(s, k, &mut layer, insets)
}

// headless snapshots: --snap x.png --scene list|progress|error
// terminal listing:  --list <url> [--all]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(l) = args.iter().position(|a| a == "--lang").and_then(|i| args.get(i + 1)).cloned() {
        set_lang(&l);
        save_lang(&l); // an explicit --lang on the command line is a user choice: remember it
    } else if let Ok(l) = std::env::var("USTREAMDL_LANG") {
        set_lang(&l); // snapshots / one-off runs only
    }
    if args.len() >= 3 && args[1] == "--courses" {
        // course search by name: --courses "Linear Algebra" [--base URL]
        let mut base = DEFAULT_BASE.to_string();
        let mut q = String::new();
        let mut it = args[2..].iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--base" => base = it.next().cloned().unwrap_or(base),
                _ => q = a.clone(),
            }
        }
        let log = |m: String| eprintln!("{m}");
        match Client::new().search_courses(&base, &q, &log) {
            Err(e) => eprintln!("{e}"),
            Ok(hits) => {
                println!("{:>8}  {:10}  {:36}  {}", "lectures", "latest", "series id", "title");
                for h in hits {
                    println!("{:>8}  {:10}  {}  {}", h.count.max(1), &h.latest[..h.latest.len().min(10)], h.series_id, h.title);
                }
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--self-update") {
        // same code path as the "Update now" button, without the window
        match ustream_dl::check_latest(&Client::new(), env!("CARGO_PKG_VERSION")) {
            Err(e) => eprintln!("check failed: {e}"),
            Ok(None) => println!("already up to date (v{})", env!("CARGO_PKG_VERSION")),
            Ok(Some(info)) => {
                println!("updating to {} from {}", info.tag, info.asset_url);
                let dir = ustream_dl::update_dir();
                let _ = std::fs::create_dir_all(&dir);
                let archive = dir.join(&info.asset_name);
                let stop = std::sync::atomic::AtomicBool::new(false);
                let (status, _) = ustream_dl::download(Client::new().http(), &info.asset_url, &archive, None, &stop, None, "update", 4);
                if status != "ok" && status != "skip" { eprintln!("download failed: {status}"); std::process::exit(1); }
                let extracted = dir.join("extracted");
                let _ = std::fs::remove_dir_all(&extracted);
                if let Err(e) = ustream_dl::extract_archive(&archive, &extracted) { eprintln!("extract failed: {e}"); std::process::exit(1); }
                if let Err(e) = ustream_dl::install_update_and_restart(&extracted) { eprintln!("install failed: {e}"); std::process::exit(1); }
            }
        }
        return;
    }
    if args.len() >= 4 && args[1] == "--get" {
        // --get <url> <outdir> [--all] [--audio] [--subs] [--video Q] : synchronous download with progress lines
        let mut out = PathBuf::from(&args[3]);
        if let Some(rest) = args[3].strip_prefix("~") {
            out = std::env::var("HOME").map(PathBuf::from).unwrap_or_default().join(rest.trim_start_matches('/'));
        }
        let whole = args.iter().any(|a| a == "--all");
        let audio = args.iter().any(|a| a == "--audio");
        let subs = args.iter().any(|a| a == "--subs");
        let video = args.iter().position(|a| a == "--video").and_then(|i| args.get(i + 1)).map(|q| match q.as_str() {
            "480p" => Quality::P480, "1080p" => Quality::P1080, "best" => Quality::Best, "none" => Quality::None, _ => Quality::P720,
        }).unwrap_or(Quality::None);
        let log = |m: String| eprintln!("{m}");
        match parse_target(&args[2], None).and_then(|t| resolve(&Client::new(), &t, whole, &log)) {
            Err(e) => eprintln!("{e}"),
            Ok((events, title)) => {
                let rows = ustream_dl::build_rows(&events, video, audio || !subs, subs || !audio, "en");
                if out.as_os_str().is_empty() { out = ustream_dl::default_out_dir(title.as_deref(), events.first()); }
                let _ = std::fs::create_dir_all(&out);
                let client = Client::new();
                let stop = std::sync::atomic::AtomicBool::new(false);
                for (_u, path, size, label) in plan_jobs(&rows, &out) {
                    let (status, _) = ustream_dl::download(client.http(), &_u, &path, size, &stop, None, &label, 4);
                    let mb = std::fs::metadata(&path).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0);
                    println!("{status:6} {mb:>8.1} MB  {}", path.display());
                }
                println!("folder: {}", out.display());
            }
        }
        return;
    }
    if args.len() >= 3 && args[1] == "--list" {
        let whole = args.iter().any(|a| a == "--all");
        let log = |m: String| eprintln!("{m}");
        match parse_target(&args[2], None) {
            Err(e) => eprintln!("{e}"),
            Ok(t) => match resolve(&Client::new(), &t, whole, &log) {
                Err(e) => eprintln!("{e}"),
                Ok((events, title)) => {
                    if let Some(t) = title { println!("Course: {t} ({} lectures)", events.len()); }
                    for (i, r) in ustream_dl::build_rows(&events, Quality::P720, false, true, "en").iter().enumerate() {
                        println!("{:>3}  {}  {:>4} min  {:<60} {}", i + 1, r.date, r.minutes, r.title, r.tracks);
                    }
                }
            },
        }
        return;
    }
    let spec = AppSpec::<App> {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        scenes: &[
            ("list", |s: &mut App| {
                s.series_title = Some("VOPT Einführung Programmieren SS2024".into());
                s.events_json = demo_events();
                s.dir_edit = TextEdit::new("/Users/andrway/Downloads/VOPT");
                s.rows = ustream_dl::build_rows(&s.events_json, Quality::P720, false, true, "en");
            }),
            ("progress", |s: &mut App| {
                s.series_title = Some("VOPT Einführung Programmieren SS2024".into());
                s.events_json = demo_events();
                s.rows = ustream_dl::build_rows(&s.events_json, Quality::P720, false, true, "en");
                s.downloading = true;
                s.overall = Some(0.38);
                s.file_progress = vec![
                    JobProgress { label: "a".into(), path: "/dl/01_2024-03-05_Einführung und Org.mp4".into(), done: 210_000_000, total: 480_000_000, speed_mbps: 11.4, done_flag: false, ok: false, skipped: false, error: None },
                    JobProgress { label: "b".into(), path: "/dl/01_2024-03-05_Einführung und Org.vtt".into(), done: 41_000, total: 41_000, speed_mbps: 0.0, done_flag: true, ok: true, skipped: false, error: None },
                    JobProgress { label: "c".into(), path: "/dl/02_2024-03-12_Kontrollfluss.mp4".into(), done: 512_000_000, total: 502_000_000, speed_mbps: 0.0, done_flag: true, ok: false, skipped: false, error: Some("соединение оборвалось".into()) },
                ];
                s.log_lines = vec![
                    "3 файлов, ~0.98 GB, папка: /Users/andrway/Downloads/VOPT".into(),
                    "готово: 01_2024-03-05_Einführung und Org.vtt".into(),
                    "ОШИБКА: 02_2024-03-12_Kontrollfluss.mp4".into(),
                ];
            }),
            ("update", |s: &mut App| {
                s.series_title = Some("VOPT Einführung Programmieren SS2024".into());
                s.events_json = demo_events();
                s.rows = ustream_dl::build_rows(&s.events_json, Quality::P720, false, true, "en");
                s.update = Some(UpdateInfo { tag: "0.2.0".into(), release_url: String::new(), asset_name: String::new(), asset_url: String::new(), notes: String::new() });
            }),
            ("settings-update", |s: &mut App| {
                s.settings_open = true;
                s.lang = if ustream_dl::EN.load(std::sync::atomic::Ordering::Relaxed) { "en".into() } else { "ru".into() };
                s.update = Some(UpdateInfo { tag: "0.2.0".into(), release_url: String::new(), asset_name: String::new(), asset_url: String::new(), notes: String::new() });
            }),
            ("settings", |s: &mut App| {
                s.series_title = Some("VOPT Einführung Programmieren SS2024".into());
                s.events_json = demo_events();
                s.lang = if ustream_dl::EN.load(std::sync::atomic::Ordering::Relaxed) { "en".into() } else { "ru".into() };
                s.settings_open = true;
                s.rows = ustream_dl::build_rows(&s.events_json, Quality::P720, false, true, "en");
            }),
            ("error", |s: &mut App| {
                s.error = Some("Moodle-ссылки требуют логина, которого у приложения нет.\nОткройте лекцию в Moodle, затем скопируйте ссылку самого плеера на сервере:\nhttps://ustream.univie.ac.at/paella8/ui/watch.html?id=…".into());
            }),
        ],
        ..AppSpec::new("U:Stream Downloader", (780.0, 620.0), App::default, view_entry)
    };
    let mut spec = spec;
    spec.min_size = Some((620.0, 460.0));
    let app = RuneApp::new(spec)
        .titlebar(rune::Titlebar::new(TITLEBAR_H))
        .chrome(rune::Chrome { full_size_content: true, traffic_lights: Some((16.0, 16.0)), drag_regions: true });
    let handle = app.handle();
    let explicit = args.iter().any(|a| a == "--lang") || std::env::var_os("USTREAMDL_LANG").is_some();
    app.init(move || {
        let lang = if explicit { if ustream_dl::EN.load(std::sync::atomic::Ordering::Relaxed) { "en".into() } else { "ru".into() } } else {
            let l = load_lang();
            set_lang(&l);
            l
        };
        let h = handle.clone();
        let _ = rune::task::spawn("startup-update-check", move || {
            std::thread::sleep(std::time::Duration::from_secs(4));
            let res = ustream_dl::check_latest(&Client::new(), env!("CARGO_PKG_VERSION"));
            h.update(move |s, _| {
                if !s.auto_update { return; }
                s.checking = false;
                if let Ok(Some(info)) = res { s.update = Some(info); }
            });
        });
        let auto_update = load_setting("auto_update", "1") != "0";
        App { handle: Some(handle), lang, auto_update, ..App::default() }
    }).run();
}

fn demo_events() -> Vec<serde_json::Value> {
    let track = |res: &str, mime: &str, tags: serde_json::Value| {
        serde_json::json!({
            "mimetype": mime, "url": "https://media-01.ustream.univie.ac.at/x", "size": 480_000_000i64,
            "video": {"resolution": res}, "tags": {"tag": tags}
        })
    };
    vec![
        serde_json::json!({
            "id": "e1", "dcTitle": "Einführung und Organisation", "seriestitle": "VOPT Einführung Programmieren SS2024",
            "mediapackage": {
                "id": "e1", "title": "Einführung und Organisation", "start": "2024-03-05T10:00:00Z",
                "duration": "5400000", "series": "s1", "seriestitle": "VOPT Einführung Programmieren SS2024",
                "media": {"track": [
                    track("1920x1080", "video/mp4", json!(["engage-download"])),
                    track("1280x720", "video/mp4", json!(["engage-download"])),
                    track("640x360", "video/mp4", json!(["engage-download"])),
                    track("", "audio/mpeg", json!(["engage-download"])),
                    track("", "text/vtt", json!(["engage-download", "lang:en"])),
                ]}
            }
        }),
        serde_json::json!({
            "id": "e2", "dcTitle": "Kontrollfluss: if/else und Schleifen", "seriestitle": "VOPT Einführung Programmieren SS2024",
            "mediapackage": {
                "id": "e2", "title": "Kontrollfluss: if/else und Schleifen", "start": "2024-03-12T10:00:00Z",
                "duration": "4980000", "series": "s1", "seriestitle": "VOPT Einführung Programmieren SS2024",
                "media": {"track": [
                    track("1280x720", "video/mp4", json!(["engage-download"])),
                    track("640x360", "video/mp4", json!(["engage-download"])),
                    track("", "text/vtt", json!(["engage-download", "lang:en"])),
                ]}
            }
        }),
        serde_json::json!({
            "id": "e3", "dcTitle": "Funktionen und Rekursion", "seriestitle": "VOPT Einführung Programmieren SS2024",
            "mediapackage": {
                "id": "e3", "title": "Funktionen und Rekursion", "start": "2024-03-19T10:00:00Z",
                "duration": "5520000", "series": "s1", "seriestitle": "VOPT Einführung Programmieren SS2024",
                "media": {"track": [
                    track("1280x720", "video/mp4", json!(["engage-download"])),
                    track("", "text/vtt", json!(["engage-download", "lang:de"])),
                ]}
            }
        }),
    ]
}
