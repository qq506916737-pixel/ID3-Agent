use crate::{
    audio::{self, Song, Tags, WriteReceipt},
    enrich::FolderClusters,
    matching::Resolution,
    providers::{self, Network, Settings},
};
use futures::{stream, StreamExt};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use tauri::{ipc::Channel, AppHandle, Manager, State, Window};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::watch;

#[derive(Default)]
struct Workspace {
    songs: Mutex<HashMap<String, Song>>,
    job: Mutex<Option<watch::Sender<bool>>>,
    net: Network,
}

struct Session<'a>(&'a Workspace);
impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.0.job.lock().unwrap().take();
    }
}

#[derive(Serialize)]
struct Scan {
    songs: Vec<Song>,
    skipped: usize,
}

#[tauri::command]
fn audio_capabilities() -> [bool; 2] {
    [
        std::env::var("ACOUSTID_APP_KEY").is_ok_and(|s| !s.trim().is_empty()),
        std::env::var("ACOUSTID_USER_KEY").is_ok_and(|s| !s.trim().is_empty()),
    ]
}

#[tauri::command]
fn groq_available() -> bool {
    std::env::var("GROQ_API_KEY").is_ok_and(|s| !s.trim().is_empty())
}

#[tauri::command]
fn llm_env_capabilities() -> [bool; 3] {
    [
        std::env::var("GROQ_API_KEY").is_ok_and(|s| !s.trim().is_empty()),
        std::env::var("LLM_API_KEY").is_ok_and(|s| !s.trim().is_empty()),
        std::env::var("OPENAI_API_KEY").is_ok_and(|s| !s.trim().is_empty()),
    ]
}

#[tauri::command]
fn spotify_env_capabilities() -> bool {
    std::env::var("SPOTIFY_SP_DC").is_ok_and(|s| !s.trim().is_empty())
}

pub(crate) fn fallback_output_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let dl = PathBuf::from(&profile).join("Downloads");
        if dl.is_dir() {
            return dl.join("ID3Genius");
        }
        return PathBuf::from(profile).join("ID3Genius");
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("ID3Genius")
}

#[tauri::command]
fn default_output_dir(app: AppHandle) -> String {
    let dir = app
        .path()
        .download_dir()
        .map(|d| d.join("ID3Genius"))
        .unwrap_or_else(|_| fallback_output_dir());
    dir.to_string_lossy().to_string()
}

#[derive(Serialize)]
struct CoverPick {
    path: String,
    data_url: String,
    mime: String,
    bytes: usize,
}

#[tauri::command]
async fn pick_cover_image(app: AppHandle, window: Window) -> Result<Option<CoverPick>, String> {
    use base64::{engine::general_purpose::STANDARD as BASE64_STD, Engine};
    tauri::async_runtime::spawn_blocking(move || {
        let picked = app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("选择专辑封面图片")
            .add_filter("图片文件", &["jpg", "jpeg", "png"])
            .blocking_pick_file();
        let Some(p) = picked else { return Ok(None) };
        let path = p.into_path().map_err(|e| e.to_string())?;
        let data = fs::read(&path).map_err(|e| format!("读取封面失败 · {e}"))?;
        if data.len() < 16 || data.len() > 10 * 1024 * 1024 {
            return Err("封面图片需在 16B – 10MB 之间".into());
        }
        let mime = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "image/jpeg"
        } else {
            return Err("仅支持标准 JPG 或 PNG 封面图片".into());
        };
        let data_url = format!("data:{mime};base64,{}", BASE64_STD.encode(&data));
        Ok(Some(CoverPick {
            path: path.to_string_lossy().to_string(),
            data_url,
            mime: mime.into(),
            bytes: data.len(),
        }))
    })
    .await
    .map_err(|_| "封面选择异常".to_string())?
}

#[derive(Serialize)]
pub struct ManualEditItem {
    pub id: String,
    pub song: Option<Song>,
    pub receipt: WriteReceipt,
}

#[derive(Serialize)]
pub struct ManualEditReport {
    pub updated: usize,
    pub failed: usize,
    pub items: Vec<ManualEditItem>,
}

/// Applies manual single-track or batch ID3 edits with backup + atomic writeback.
/// In batch mode (`songs.len() > 1`), `title` is forcefully excluded so song titles are never overwritten.
pub(crate) fn apply_manual_edit_batch(
    songs: &[Song],
    fields: &std::collections::BTreeMap<String, String>,
    cover_action: &audio::CoverEditAction,
    auto_track_number: bool,
    only_fill_empty: bool,
    use_id3v23: bool,
    db: Option<&Mutex<Connection>>,
) -> ManualEditReport {
    let is_batch = songs.len() > 1;
    let total = songs.len();
    let mut items = Vec::with_capacity(total);
    let mut updated = 0usize;
    let mut failed = 0usize;

    for (idx, song) in songs.iter().enumerate() {
        let mut per_song_patch = std::collections::BTreeMap::new();
        for (k, v) in fields {
            if is_batch && k == "title" {
                continue;
            }
            if only_fill_empty && !crate::enrich::tag_field_ref(&song.tags, k).trim().is_empty() {
                continue;
            }
            per_song_patch.insert(k.clone(), v.clone());
        }
        if auto_track_number {
            let track_val = format!("{}/{total}", idx + 1);
            if !only_fill_empty || song.tags.track.trim().is_empty() {
                per_song_patch.insert("track".into(), track_val);
            }
        }
        if per_song_patch.is_empty() && matches!(cover_action, audio::CoverEditAction::Keep) {
            items.push(ManualEditItem {
                id: song.id.clone(),
                song: None,
                receipt: WriteReceipt {
                    status: "unchanged".into(),
                    written: false,
                    id3_version: song.version.clone(),
                    ..Default::default()
                },
            });
            continue;
        }

        let backup_saved = db.is_some_and(|d| backup_tags(&d.lock().unwrap(), song));
        let path = Path::new(&song.path);
        match audio::write_manual_patch_atomic(path, &per_song_patch, cover_action, use_id3v23) {
            Ok(mut receipt) => {
                receipt.backup_saved = backup_saved;
                let fresh = scan_one_with_retry(path).ok().map(|mut s| {
                    s.id = song.id.clone();
                    s
                });
                updated += 1;
                items.push(ManualEditItem {
                    id: song.id.clone(),
                    song: fresh,
                    receipt,
                });
            }
            Err(e) => {
                failed += 1;
                items.push(ManualEditItem {
                    id: song.id.clone(),
                    song: None,
                    receipt: WriteReceipt {
                        status: "error".into(),
                        written: false,
                        id3_version: song.version.clone(),
                        backup_saved,
                        error: e,
                        ..Default::default()
                    },
                });
            }
        }
    }

    ManualEditReport {
        updated,
        failed,
        items,
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn manual_edit_songs(
    app: AppHandle,
    state: State<'_, Workspace>,
    ids: Vec<String>,
    fields: std::collections::BTreeMap<String, String>,
    cover_mode: String,
    cover_path: String,
    auto_track_number: bool,
    only_fill_empty: bool,
    id3_v23: bool,
) -> Result<ManualEditReport, String> {
    if ids.is_empty() {
        return Err("请至少选择一首歌曲".into());
    }
    // Strictly block manual modification while any recognition/matching batch is running.
    let _session = {
        let mut job = state.job.lock().unwrap();
        if job.is_some() {
            return Err("识别匹配进行中，请等待完成或停止后再修改 ID3 信息".into());
        }
        let (tx, _rx) = watch::channel(false);
        *job = Some(tx);
        Session(&state)
    };

    let targets: Vec<Song> = {
        let map = state.songs.lock().unwrap();
        let mut out = Vec::with_capacity(ids.len());
        for id in &ids {
            let s = map.get(id).ok_or("列表已变更，请重新导入")?.clone();
            if !s.error.is_empty() {
                return Err(format!("文件「{}」读取异常，无法修改", s.name));
            }
            out.push(s);
        }
        out
    };

    let cover_action = match cover_mode.as_str() {
        "remove" => audio::CoverEditAction::Remove,
        "replace" => {
            let p = cover_path.trim();
            if p.is_empty() {
                return Err("请先选择要替换的封面图片".into());
            }
            let bytes = fs::read(p).map_err(|e| format!("读取封面图片失败 · {e}"))?;
            if bytes.len() < 16 || bytes.len() > 10 * 1024 * 1024 {
                return Err("封面图片大小超出限制（16B – 10MB）".into());
            }
            audio::CoverEditAction::Replace(bytes)
        }
        _ => audio::CoverEditAction::Keep,
    };

    let db_path = app
        .path()
        .app_cache_dir()
        .ok()
        .and_then(|dir| fs::create_dir_all(&dir).ok().map(|()| dir.join("results.sqlite")));

    let report = tauri::async_runtime::spawn_blocking(move || {
        let db = db_path.and_then(|p| cache(&p).ok().map(Mutex::new));
        apply_manual_edit_batch(
            &targets,
            &fields,
            &cover_action,
            auto_track_number,
            only_fill_empty,
            id3_v23,
            db.as_ref(),
        )
    })
    .await
    .map_err(|_| "手动写入任务异常".to_string())?;

    {
        let mut map = state.songs.lock().unwrap();
        for item in &report.items {
            if let Some(fresh) = &item.song {
                map.insert(fresh.id.clone(), fresh.clone());
            }
        }
    }
    Ok(report)
}

#[tauri::command]
async fn pick_output_dir(app: AppHandle, window: Window) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let picked = app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("选择另存为输出目录")
            .blocking_pick_folder();
        let Some(p) = picked else { return Ok(None) };
        let path = p.into_path().map_err(|e| e.to_string())?;
        Ok(Some(path.to_string_lossy().to_string()))
    })
    .await
    .map_err(|_| "目录选择取消或异常".to_string())?
}

#[tauri::command]
fn startup_paths() -> Vec<PathBuf> {
    std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir() || (audio::is_mp3(p) && p.is_file()))
        .collect()
}

#[tauri::command]
async fn import_music(
    app: AppHandle,
    window: Window,
    state: State<'_, Workspace>,
    folder: bool,
    recursive: bool,
    dropped: Vec<PathBuf>,
) -> Result<Option<Scan>, String> {
    let scan = tauri::async_runtime::spawn_blocking(move || {
        let paths = if !dropped.is_empty() {
            dropped
        } else {
            let chooser = app.dialog().file().set_parent(&window);
            let files = if folder {
                chooser
                    .set_title("选择音乐目录")
                    .blocking_pick_folder()
                    .map(|v| vec![v])
            } else {
                chooser
                    .set_title("选择一首或多首歌曲")
                    .add_filter("MP3 音频", &["mp3"])
                    .blocking_pick_files()
            };
            files?
                .into_iter()
                .filter_map(|p| p.into_path().ok())
                .collect()
        };
        let (songs, skipped) = audio::scan(paths, recursive);
        Some(Scan { songs, skipped })
    })
    .await
    .map_err(|_| "扫描任务异常")?;
    if let Some(scan) = &scan {
        let mut map = state.songs.lock().unwrap();
        for song in &scan.songs {
            map.insert(song.id.clone(), song.clone());
        }
    }
    Ok(scan)
}

#[tauri::command]
fn forget(state: State<'_, Workspace>, ids: Vec<String>) {
    let mut map = state.songs.lock().unwrap();
    for id in ids {
        map.remove(&id);
    }
}

#[tauri::command]
fn cancel_batch(state: State<'_, Workspace>) {
    if let Some(tx) = state.job.lock().unwrap().as_ref() {
        let _ = tx.send(true);
    }
}

pub fn cache(path: &Path) -> rusqlite::Result<Connection> {
    let con = Connection::open(path)?;
    con.execute_batch(
        "CREATE TABLE IF NOT EXISTS hits(k TEXT PRIMARY KEY, ts INTEGER NOT NULL, result TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS tag_backups(
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             path TEXT NOT NULL,
             ts INTEGER NOT NULL,
             before_tags TEXT NOT NULL,
             before_cover BLOB,
             id3_version TEXT
         );
         DELETE FROM hits WHERE ts<unixepoch()-86400;",
    )?;
    // Idempotent schema migration for pre-v5.1 databases created without cover/version backup columns.
    let _ = con.execute("ALTER TABLE tag_backups ADD COLUMN before_cover BLOB", []);
    let _ = con.execute("ALTER TABLE tag_backups ADD COLUMN id3_version TEXT", []);
    Ok(con)
}

pub fn backup_tags(con: &Connection, song: &Song) -> bool {
    let Ok(json) = serde_json::to_string(&song.tags) else {
        return false;
    };
    let cover_blob: Option<Vec<u8>> = if song.cover.present {
        audio::read_front_cover_bytes(Path::new(&song.path))
    } else {
        None
    };
    con.execute(
        "INSERT INTO tag_backups(path, ts, before_tags, before_cover, id3_version) VALUES(?, unixepoch(), ?, ?, ?)",
        params![song.path, json, cover_blob, song.version],
    )
    .is_ok()
}

/// Restores the most recent backed-up ID3 tags and original embedded cover art for `path`.
pub fn restore_latest_backup(con: &Connection, path: &Path) -> Result<Song, String> {
    let path_str = path.to_string_lossy().to_string();
    let row: (String, Option<Vec<u8>>, Option<String>) = con
        .query_row(
            "SELECT before_tags, before_cover, id3_version FROM tag_backups WHERE path=? ORDER BY id DESC LIMIT 1",
            params![path_str],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| "未找到该文件的历史标签备份".to_string())?;
    let tags: Tags =
        serde_json::from_str(&row.0).map_err(|e| format!("备份标签解析失败 · {e}"))?;
    let use_v23 = row.2.as_deref() != Some("2.4");
    audio::restore_tags_atomic(path, &tags, row.1.as_deref(), use_v23)?;
    scan_one_with_retry(path)
}

fn scan_one_with_retry(path: &Path) -> Result<Song, String> {
    let mut last_err = String::new();
    for attempt in 0..4 {
        match audio::scan_one(path) {
            Ok(s) => return Ok(s),
            Err(e) => {
                last_err = e;
                if attempt < 3 {
                    std::thread::sleep(Duration::from_millis(120 * (attempt + 1)));
                }
            }
        }
    }
    Err(last_err)
}

#[tauri::command]
async fn restore_backup(
    app: AppHandle,
    state: State<'_, Workspace>,
    id: String,
) -> Result<Song, String> {
    let song = state
        .songs
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or("未找到该歌曲记录，请重新导入")?;
    let db_path = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("无法访问备份目录 · {e}"))?
        .join("results.sqlite");
    let target = PathBuf::from(&song.path);
    let restored = tokio::task::spawn_blocking(move || {
        let con = cache(&db_path).map_err(|e| format!("无法打开备份库 · {e}"))?;
        restore_latest_backup(&con, &target)
    })
    .await
    .map_err(|_| "标签恢复任务异常".to_string())??;
    state
        .songs
        .lock()
        .unwrap()
        .insert(restored.id.clone(), restored.clone());
    Ok(restored)
}

pub fn cache_read(con: &Connection, key: &str) -> Option<Resolution> {
    let s: String = con
        .query_row(
            "SELECT result FROM hits WHERE k=? AND ts>=unixepoch()-86400",
            [key],
            |row| row.get(0),
        )
        .ok()?;
    serde_json::from_str(&s).ok()
}

pub fn cache_key(song: &Song, cfg: &Settings) -> String {
    let skew_bits = (cfg.shazam_max_skew * 100_000.0).round() as i64;
    let file_stamp = if !song.stamp.is_empty() {
        &song.stamp
    } else {
        &song.id
    };
    let llm = cfg.resolved_llm().ok().flatten();
    let (llm_model, llm_base, llm_web_search) = match llm {
        Some(l) => (l.model, l.base_url, l.web_search),
        None => (
            cfg.model.trim().to_string(),
            cfg.llm_base.trim().to_string(),
            cfg.llm_web_search || cfg.groq,
        ),
    };
    let mut locked_sorted = cfg.locked_fields.clone();
    locked_sorted.sort();
    locked_sorted.dedup();
    format!(
        "v5.5-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}-{}",
        file_stamp,
        cfg.country,
        cfg.lookup,
        !cfg.app_key().is_empty(),
        llm_model,
        llm_base,
        !cfg.brave.is_empty(),
        llm_web_search,
        !cfg.user_key().is_empty(),
        cfg.shazam,
        cfg.shazam_seconds,
        cfg.shazam_windows,
        skew_bits,
        !cfg.shazam_proxy.trim().is_empty(),
        cfg.fetch_cover,
        cfg.fetch_lyrics,
        cfg.id3_v23,
        cfg.normalized_discovery_mode(),
        cfg.youtube_clean,
        cfg.spotify,
        !cfg.effective_spotify_proxy().is_empty(),
        !cfg.spotify_cookie().is_empty(),
        cfg.fill_missing_only,
        locked_sorted.join(","),
        cfg.auto_rename,
        cfg.normalized_rename_pattern(),
        cfg.save_as_new,
        cfg.save_output_dir.trim(),
        cfg.save_to_subfolder,
        cfg.normalized_subfolder_by()
    )
}

pub fn cache_save(con: &Connection, key: &str, r: &Resolution) {
    let shazam_failed = r
        .shazam
        .as_ref()
        .is_some_and(|s| matches!(s.status.as_str(), "error" | "rate_limited"));
    let spotify_failed = r
        .pivot
        .as_ref()
        .and_then(|p| p.spotify.as_ref())
        .is_some_and(|s| s.status == "error");
    let write_failed = r
        .write_receipt
        .as_ref()
        .is_some_and(|w| w.status == "error");
    if matches!(r.status.as_str(), "matched" | "partial")
        && !r
            .fingerprint
            .as_ref()
            .is_some_and(|fp| fp.status == "error")
        && !shazam_failed
        && !spotify_failed
        && !write_failed
        && r.notes.iter().all(|s| {
            s.contains("条候选")
                || s.starts_with("模型检索词")
                || s.contains("条检索线索")
                || s.starts_with("ShazamIO-Rust")
                || s.starts_with("YouTube ")
                || s.starts_with("语义清洗")
                || s.starts_with("黄金锚点")
                || s.starts_with("Spotify")
                || s.starts_with("裁决 ·")
                || s.starts_with("ID 枢纽 ·")
                || s.starts_with("免 Key 公开搜索")
                || s.starts_with("自动写入 ·")
                || s.starts_with("另存为新文件")
                || s.starts_with("自动重命名")
                || (s.contains(" · 搜索 ")
                    && r.research.as_ref().is_some_and(|t| !t.pages.is_empty()))
        })
    {
        let mut compact = r.clone();
        // Avoid persisting multi-megabyte Base64 cover previews into SQLite hits cache;
        // embedded covers are already read directly from the MP3 file on scan.
        compact.cover_data_url.clear();
        if let Ok(s) = serde_json::to_string(&compact) {
            let _ = con.execute(
                "INSERT OR REPLACE INTO hits VALUES(?,unixepoch(),?)",
                params![key, s],
            );
        }
    }
}

/// Sanitizes one filename or folder segment for Windows/macOS/Linux filesystems.
pub(crate) fn sanitize_filename_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for c in raw.trim().chars() {
        let mapped = match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        };
        if mapped.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    let trimmed = out
        .trim()
        .trim_end_matches(['.', ' '])
        .chars()
        .take(100)
        .collect::<String>()
        .trim()
        .trim_end_matches(['.', ' '])
        .to_string();
    if trimmed.is_empty() {
        return String::new();
    }
    let upper = trimmed.to_ascii_uppercase();
    let is_reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        format!("_{trimmed}")
    } else {
        trimmed
    }
}

fn format_track_pad(track: &str) -> String {
    let num = track.trim().split('/').next().unwrap_or("").trim();
    match num.parse::<u32>() {
        Ok(n) if n > 0 => format!("{n:02}"),
        _ => String::new(),
    }
}

fn extract_year_4(date: &str) -> String {
    let digits: String = date.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 4 {
        digits[..4].to_string()
    } else {
        String::new()
    }
}

/// Renders a sanitized output filename stem from a pattern like `"{Artist} - {Title}"`.
pub(crate) fn render_rename_stem(pattern: &str, tags: &Tags, fallback_stem: &str) -> String {
    let artist = sanitize_filename_segment(if !tags.artist.trim().is_empty() {
        &tags.artist
    } else {
        &tags.album_artist
    });
    let title = sanitize_filename_segment(&tags.title);
    let album = sanitize_filename_segment(&tags.album);
    let track = format_track_pad(&tags.track);
    let year = extract_year_4(if !tags.date.trim().is_empty() {
        &tags.date
    } else {
        &tags.original_date
    });
    let genre = sanitize_filename_segment(&tags.genre);

    let replaced = pattern
        .replace("{Artist}", &artist)
        .replace("{Title}", &title)
        .replace("{Album}", &album)
        .replace("{Track}", &track)
        .replace("{Year}", &year)
        .replace("{Genre}", &genre);

    // Collapse empty separator parts such as " - Title" or "Artist -  - Title"
    let parts: Vec<String> = replaced
        .split(" - ")
        .map(sanitize_filename_segment)
        .filter(|p| !p.is_empty())
        .collect();
    let candidate = if parts.is_empty() {
        sanitize_filename_segment(&replaced)
    } else {
        parts.join(" - ")
    };
    if candidate.is_empty() {
        sanitize_filename_segment(fallback_stem)
    } else {
        candidate
    }
}

/// Resolves relative subfolder path segments when `save_to_subfolder` is enabled.
pub(crate) fn resolve_subfolder_segments(subfolder_by: &str, tags: &Tags) -> Vec<String> {
    let artist_seg = || {
        let a = sanitize_filename_segment(if !tags.album_artist.trim().is_empty() {
            &tags.album_artist
        } else {
            &tags.artist
        });
        if a.is_empty() {
            "Unknown Artist".into()
        } else {
            a
        }
    };
    let album_seg = || {
        let a = sanitize_filename_segment(&tags.album);
        if a.is_empty() {
            "Unknown Album".into()
        } else {
            a
        }
    };
    match subfolder_by {
        "album" => vec![album_seg()],
        "artist_album" => vec![artist_seg(), album_seg()],
        "genre" => {
            let g = sanitize_filename_segment(&tags.genre);
            vec![if g.is_empty() { "Unknown Genre".into() } else { g }]
        }
        "year" => {
            let y = extract_year_4(if !tags.date.trim().is_empty() {
                &tags.date
            } else {
                &tags.original_date
            });
            vec![if y.is_empty() { "Unknown Year".into() } else { y }]
        }
        _ => vec![artist_seg()],
    }
}

fn paths_same_location(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn unique_destination_path(
    dir: &Path,
    stem: &str,
    ext: &str,
    self_path: Option<&Path>,
) -> PathBuf {
    let safe_stem = if stem.is_empty() { "track" } else { stem };
    let first = dir.join(format!("{safe_stem}.{ext}"));
    if self_path.is_some_and(|sp| paths_same_location(&first, sp)) || !first.exists() {
        return first;
    }
    for idx in 2..=9999 {
        let cand = dir.join(format!("{safe_stem} ({idx}).{ext}"));
        if self_path.is_some_and(|sp| paths_same_location(&cand, sp)) || !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{safe_stem}_copy.{ext}"))
}

/// Applies automatic highest-weight ID3 writeback (supporting overwrite + backup, Save as New File,
/// Subfolder organization, and Auto Rename) and returns the refreshed Song when the workspace entry changed.
pub fn apply_auto_write(
    song: &Song,
    res: &mut Resolution,
    cover_bytes: Option<&[u8]>,
    fields_updated: usize,
    cfg: &Settings,
    db: Option<&Mutex<Connection>>,
) -> Option<Song> {
    if !cfg.auto_write {
        res.write_receipt = Some(WriteReceipt {
            status: "disabled".into(),
            written: false,
            id3_version: song.version.clone(),
            ..Default::default()
        });
        return None;
    }

    if !matches!(res.status.as_str(), "matched" | "partial") || res.tags.title.trim().is_empty() {
        res.write_receipt = Some(WriteReceipt {
            status: "kept_local".into(),
            written: false,
            id3_version: song.version.clone(),
            ..Default::default()
        });
        return None;
    }

    let needs_tag_write = fields_updated > 0 || cover_bytes.is_some();
    if !needs_tag_write && !cfg.save_as_new && !cfg.auto_rename {
        res.write_receipt = Some(WriteReceipt {
            status: "unchanged".into(),
            written: false,
            id3_version: song.version.clone(),
            ..Default::default()
        });
        return None;
    }

    let src_path = Path::new(&song.path);
    let src_ext = src_path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .unwrap_or("mp3");
    let src_stem = src_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let desired_stem = if cfg.auto_rename {
        render_rename_stem(cfg.normalized_rename_pattern(), &res.tags, src_stem)
    } else {
        src_stem.to_string()
    };

    // Mode A: Save as New File (original file stays 100% untouched)
    if cfg.save_as_new {
        let base_dir = if !cfg.save_output_dir.trim().is_empty() {
            PathBuf::from(cfg.save_output_dir.trim())
        } else {
            fallback_output_dir()
        };
        let mut dest_dir = base_dir;
        if cfg.save_to_subfolder {
            for seg in resolve_subfolder_segments(cfg.normalized_subfolder_by(), &res.tags) {
                dest_dir.push(seg);
            }
        }
        if let Err(e) = fs::create_dir_all(&dest_dir) {
            let msg = format!("无法创建输出目录 · {e}");
            res.notes.push(format!("另存为新文件失败 · {msg}"));
            res.write_receipt = Some(WriteReceipt {
                status: "error".into(),
                written: false,
                id3_version: song.version.clone(),
                error: msg,
                ..Default::default()
            });
            return None;
        }
        let dest_path = unique_destination_path(&dest_dir, &desired_stem, src_ext, None);
        if let Err(e) = fs::copy(src_path, &dest_path) {
            let msg = format!("复制原始音频失败 · {e}");
            res.notes.push(format!("另存为新文件失败 · {msg}"));
            res.write_receipt = Some(WriteReceipt {
                status: "error".into(),
                written: false,
                id3_version: song.version.clone(),
                error: msg,
                ..Default::default()
            });
            return None;
        }

        let write_result = if needs_tag_write {
            audio::write_tags_atomic(&dest_path, &res.tags, cover_bytes, cfg.id3_v23, fields_updated)
        } else {
            let bytes = fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);
            Ok(WriteReceipt {
                status: "written".into(),
                written: true,
                id3_version: if cfg.id3_v23 { "2.3".into() } else { "2.4".into() },
                bytes_before: bytes,
                bytes_after: bytes,
                ..Default::default()
            })
        };

        match write_result {
            Ok(mut receipt) => {
                let dest_str = dest_path.to_string_lossy().to_string();
                let new_name = dest_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                receipt.backup_saved = false;
                receipt.output_path = dest_str.clone();
                if cfg.auto_rename {
                    receipt.renamed_to = new_name.clone();
                }
                res.notes.push(format!(
                    "另存为新文件 · {}（ID3v{} · 写入 {} 帧 · 原文件未改动）",
                    dest_str, receipt.id3_version, receipt.frames_written
                ));
                res.write_receipt = Some(receipt);
                // Keep original workspace item unchanged since original file was not modified.
                return None;
            }
            Err(e) => {
                let _ = fs::remove_file(&dest_path);
                res.notes.push(format!("另存为新文件失败 · {e}"));
                res.write_receipt = Some(WriteReceipt {
                    status: "error".into(),
                    written: false,
                    id3_version: song.version.clone(),
                    error: e,
                    ..Default::default()
                });
                return None;
            }
        }
    }

    // Mode B: Overwrite original file (with automatic backup) + optional in-place Auto Rename
    let backup_saved = needs_tag_write && db.is_some_and(|d| backup_tags(&d.lock().unwrap(), song));
    let mut receipt = if needs_tag_write {
        match audio::write_tags_atomic(
            src_path,
            &res.tags,
            cover_bytes,
            cfg.id3_v23,
            fields_updated,
        ) {
            Ok(mut r) => {
                r.backup_saved = backup_saved;
                r
            }
            Err(e) => {
                res.notes.push(format!("自动写入失败 · {e}"));
                res.write_receipt = Some(WriteReceipt {
                    status: "error".into(),
                    written: false,
                    id3_version: song.version.clone(),
                    backup_saved,
                    error: e,
                    ..Default::default()
                });
                return None;
            }
        }
    } else {
        let bytes = fs::metadata(src_path).map(|m| m.len()).unwrap_or(0);
        WriteReceipt {
            status: "written".into(),
            written: true,
            id3_version: song.version.clone(),
            bytes_before: bytes,
            bytes_after: bytes,
            ..Default::default()
        }
    };

    let mut final_path = src_path.to_path_buf();
    if cfg.auto_rename {
        if let Some(parent) = src_path.parent() {
            let candidate = unique_destination_path(parent, &desired_stem, src_ext, Some(src_path));
            if !paths_same_location(&candidate, src_path) {
                match fs::rename(src_path, &candidate) {
                    Ok(()) => {
                        let new_name = candidate
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_string();
                        receipt.renamed_to = new_name.clone();
                        res.notes.push(format!("自动重命名 · {new_name}"));
                        final_path = candidate;
                    }
                    Err(e) => {
                        res.notes.push(format!("自动重命名失败（标签已写入）· {e}"));
                    }
                }
            }
        }
    }

    if needs_tag_write {
        res.notes.push(format!(
            "自动写入 · ID3v{} 写入 {} 帧（更新 {} 项{}{})",
            receipt.id3_version,
            receipt.frames_written,
            receipt.fields_updated,
            if receipt.cover_written { " · 含封面" } else { "" },
            if receipt.lyrics_written { " · 含歌词" } else { "" }
        ));
    }
    res.write_receipt = Some(receipt);
    scan_one_with_retry(&final_path).ok().map(|mut fresh| {
        // Keep stable workspace row ID so UI selection, focus, and results remain aligned after rename.
        fresh.id = song.id.clone();
        fresh
    })
}

#[derive(Serialize)]
struct Update {
    id: String,
    phase: String,
    result: Option<Resolution>,
    song: Option<Song>,
}

#[tauri::command]
async fn resolve_batch(
    app: AppHandle,
    state: State<'_, Workspace>,
    ids: Vec<String>,
    settings: Settings,
    updates: Channel<Update>,
    refresh: bool,
) -> Result<(), String> {
    settings.validate()?;
    let client = providers::client()?;
    let (songs, all_workspace_songs) = {
        let map = state.songs.lock().unwrap();
        let mut selected = Vec::with_capacity(ids.len());
        for id in ids {
            selected.push(map.get(&id).ok_or("列表已变更，请重新导入")?.clone());
        }
        let all: Vec<Song> = map.values().cloned().collect();
        (selected, all)
    };
    let clusters = FolderClusters::from_songs(&all_workspace_songs);

    let (tx, rx) = watch::channel(false);
    {
        let mut job = state.job.lock().unwrap();
        if job.is_some() {
            return Err("已有查询任务".into());
        }
        *job = Some(tx);
    }
    let _session = Session(&state);
    let db = app.path().app_cache_dir().ok().and_then(|path| {
        fs::create_dir_all(&path).ok()?;
        cache(&path.join("results.sqlite")).ok().map(Mutex::new)
    });
    let cfg = &settings;
    let net = &state.net;
    let db = &db;
    let updates = &updates;
    let client = &client;
    let clusters = &clusters;
    let state_ref = &*state;

    stream::iter(songs)
        .for_each_concurrent(3, |song| {
            let mut stop = rx.clone();
            async move {
                if *stop.borrow() {
                    return;
                }
                let push = |phase: &str, result, updated_song| {
                    let _ = updates.send(Update {
                        id: song.id.clone(),
                        phase: phase.into(),
                        result,
                        song: updated_song,
                    });
                };
                push("running", None, None);
                let k = cache_key(&song, cfg);
                if !audio::unchanged(&song) || !song.error.is_empty() {
                    push(
                        "done",
                        Some(Resolution::empty(
                            "failed",
                            "文件已改变、不可读或已移动，请重新导入",
                        )),
                        None,
                    );
                    return;
                }
                if !refresh {
                    if let Some(mut r) = db.as_ref().and_then(|d| cache_read(&d.lock().unwrap(), &k))
                    {
                        let already_ok = !cfg.auto_write
                            || r.write_receipt
                                .as_ref()
                                .is_some_and(|w| matches!(w.status.as_str(), "written" | "unchanged" | "kept_local"));
                        if already_ok {
                            r.notes.push("命中本地缓存".into());
                            push("done", Some(r), None);
                            return;
                        }
                    }
                }

                let web_search_on = cfg
                    .resolved_llm()
                    .ok()
                    .flatten()
                    .is_some_and(|l| l.web_search);
                let timeout_secs = if web_search_on { 185 } else { 110 };
                let full_opt = tokio::select! {
                    _ = stop.changed() => return,
                    outcome = tokio::time::timeout(
                        Duration::from_secs(timeout_secs),
                        net.resolve_full(client, &song, cfg, Some(clusters))
                    ) => outcome.ok(),
                };

                let Some(mut full) = full_opt else {
                    push("done", Some(Resolution::empty("failed", "本次查询超时")), None);
                    return;
                };

                if !audio::unchanged(&song) {
                    push(
                        "done",
                        Some(Resolution::empty(
                            "failed",
                            "查询期间文件被外部程序修改，请重新导入",
                        )),
                        None,
                    );
                    return;
                }

                full.resolution.before_tags = Some(song.tags.clone());

                // Automatic system decision & direct atomic ID3 writeback into the audio file
                let song_clone = song.clone();
                let cfg_clone = cfg.clone();
                let cover_bytes = full.cover_bytes.take();
                let fields_updated = full.fields_updated;
                let mut res = full.resolution;

                let backup_ok = cfg_clone.auto_write
                    && !cfg_clone.save_as_new
                    && matches!(res.status.as_str(), "matched" | "partial")
                    && !res.tags.title.trim().is_empty()
                    && (fields_updated > 0 || cover_bytes.is_some())
                    && db
                        .as_ref()
                        .is_some_and(|d| backup_tags(&d.lock().unwrap(), &song_clone));

                let (res_after, updated_song) = tokio::task::spawn_blocking(move || {
                    let mut r = res;
                    let maybe_song = apply_auto_write(
                        &song_clone,
                        &mut r,
                        cover_bytes.as_deref(),
                        fields_updated,
                        &cfg_clone,
                        None,
                    );
                    if let Some(wr) = r.write_receipt.as_mut() {
                        if backup_ok {
                            wr.backup_saved = true;
                        }
                    }
                    (r, maybe_song)
                })
                .await
                .unwrap_or_else(|_| {
                    (
                        Resolution::empty("failed", "标签写入工作线程异常"),
                        None,
                    )
                });
                res = res_after;

                if let Some(ref fresh) = updated_song {
                    // Cover is already embedded in `fresh.cover.data_url`; drop duplicate IPC payload.
                    if fresh.cover.present {
                        res.cover_data_url.clear();
                    }
                    state_ref
                        .songs
                        .lock()
                        .unwrap()
                        .insert(fresh.id.clone(), fresh.clone());
                    if let Some(db) = db {
                        let post_key = cache_key(fresh, cfg);
                        cache_save(&db.lock().unwrap(), &post_key, &res);
                    }
                } else if res.write_receipt.as_ref().is_some_and(|w| w.written) {
                    // File was modified on disk but post-write rescan failed; do not save under stale pre-write key.
                    res.notes
                        .push("写入完成但文件回读失败（可能被外部占用），请重新导入刷新".into());
                } else if let Some(db) = db {
                    cache_save(&db.lock().unwrap(), &k, &res);
                }

                push("done", Some(res), updated_song);
            }
        })
        .await;
    Ok(())
}

#[derive(Serialize, serde::Deserialize)]
pub struct Report {
    pub song: Song,
    pub result: Option<Resolution>,
}

fn safe_cell(x: &str) -> String {
    if x.trim_start().starts_with(['@', '+', '-', '=']) || x.starts_with(['\t', '\n', '\r']) {
        format!("'{x}")
    } else {
        x.into()
    }
}

fn columns(t: &Tags) -> Vec<String> {
    [
        &t.title,
        &t.artist,
        &t.album,
        &t.album_artist,
        &t.track,
        &t.disc,
        &t.date,
        &t.original_date,
        &t.genre,
        &t.composer,
        &t.lyricist,
        &t.publisher,
        &t.isrc,
        &t.barcode,
        &t.catalog_number,
        &t.release_country,
        &t.release_type,
        &t.mb_recording_id,
        &t.mb_release_id,
    ]
    .into_iter()
    .map(|x| safe_cell(x))
    .collect()
}

pub fn csv_bytes(rows: &[Report]) -> Result<Vec<u8>, String> {
    let mut w = csv::Writer::from_writer(vec![239, 187, 191]);
    let mut head = vec![
        "文件名".to_string(),
        "路径".into(),
        "时长(ms)".into(),
        "ID3 版本".into(),
        "本地异常".into(),
        "查询状态".into(),
        "自动写入状态".into(),
        "写入帧数".into(),
        "说明".into(),
    ];
    for p in ["写入前", "最终写入"] {
        for key in [
            "标题",
            "艺人",
            "专辑",
            "专辑艺人",
            "曲号",
            "碟号",
            "日期",
            "原始日期",
            "流派",
            "作曲",
            "作词",
            "厂牌",
            "ISRC",
            "条形码",
            "目录号",
            "发行地区",
            "发行类型",
            "MB Recording ID",
            "MB Album ID",
        ] {
            head.push(format!("{p}{key}"));
        }
    }
    head.extend(["内嵌封面", "内嵌歌词行数", "候选链接"].map(String::from));
    head.extend(
        [
            "模型",
            "请求 ID",
            "网页查询词",
            "搜索结果数",
            "核对的视频地址",
        ]
        .map(String::from),
    );
    head.extend(
        [
            "指纹状态",
            "指纹匹配数",
            "录音关联数",
            "指纹最高分",
        ]
        .map(String::from),
    );
    head.extend(
        [
            "裁决胜出路径",
            "路径一致性",
            "裁决方式",
            "裁决说明",
            "路径1状态",
            "路径1标题",
            "路径1艺人",
            "路径2状态",
            "路径2标题",
            "路径2艺人",
            "Shazam状态",
            "Shazam Track Key",
            "Shazam窗口数",
            "Shazam共识票数",
            "Shazam签名时长(ms)",
            "Shazam时间偏斜",
            "Shazam频率偏斜",
            "Shazam链接",
            "Shazam ISRC",
            "Shazam流派",
            "Shazam错误",
        ]
        .map(String::from),
    );
    w.write_record(head).map_err(|e| e.to_string())?;
    for row in rows {
        let s = &row.song;
        let r = row.result.as_ref();
        let before = r
            .and_then(|x| x.before_tags.as_ref())
            .unwrap_or(&s.tags);
        let final_tags = r.map(|x| &x.tags).unwrap_or(&s.tags);
        let wr = r.and_then(|x| x.write_receipt.as_ref());
        let mut cells = vec![
            safe_cell(&s.name),
            safe_cell(&s.path),
            s.duration.to_string(),
            s.version.clone(),
            safe_cell(&format!("{}{}", s.issue, s.error)),
            safe_cell(r.map_or("idle", |v| &v.status)),
            safe_cell(wr.map_or("none", |v| &v.status)),
            wr.map_or_else(|| "0".into(), |v| v.frames_written.to_string()),
            safe_cell(r.map_or("", |v| &v.reason)),
        ];
        cells.extend(columns(before));
        cells.extend(columns(final_tags));
        cells.push(safe_cell(&if s.cover.present {
            format!("{} ({}B)", s.cover.mime, s.cover.bytes)
        } else {
            r.and_then(|x| x.pivot.as_ref())
                .map(|p| p.cover_source.clone())
                .unwrap_or_default()
        }));
        cells.push(final_tags.lyrics.lines().count().to_string());
        cells.push(safe_cell(
            &r.map(|v| {
                v.evidence
                    .iter()
                    .map(|e| e.url.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .unwrap_or_default(),
        ));
        let trace = r.and_then(|v| v.research.as_ref());
        if let Some(t) = trace {
            cells.extend([
                safe_cell(&t.model),
                safe_cell(&t.request_id),
                safe_cell(&t.queries.join(" | ")),
                t.pages.len().to_string(),
                safe_cell(
                    &t.video_checks
                        .iter()
                        .map(|v| v.url.as_str())
                        .collect::<Vec<_>>()
                        .join(" | "),
                ),
            ]);
        } else {
            cells.resize(cells.len() + 5, String::new());
        }
        if let Some(fp) = r.and_then(|x| x.fingerprint.as_ref()) {
            cells.extend([
                safe_cell(&fp.status),
                fp.matches.to_string(),
                fp.recordings.to_string(),
                fp.top_score.map(|v| format!("{v:.5}")).unwrap_or_default(),
            ]);
        } else {
            cells.resize(cells.len() + 4, String::new());
        }
        if let Some(adj) = r.and_then(|x| x.adjudication.as_ref()) {
            let p1 = adj.schemes.iter().find(|s| s.path_id == "primary");
            let p2 = adj.schemes.iter().find(|s| s.path_id == "shazam_rust");
            cells.extend([
                safe_cell(&adj.winner),
                safe_cell(&adj.agreement),
                safe_cell(&adj.strategy),
                safe_cell(&adj.summary),
                safe_cell(p1.map_or("", |v| &v.status)),
                safe_cell(p1.map_or("", |v| &v.tags.title)),
                safe_cell(p1.map_or("", |v| &v.tags.artist)),
                safe_cell(p2.map_or("", |v| &v.status)),
                safe_cell(p2.map_or("", |v| &v.tags.title)),
                safe_cell(p2.map_or("", |v| &v.tags.artist)),
            ]);
        } else {
            cells.resize(cells.len() + 10, String::new());
        }
        if let Some(sh) = r.and_then(|x| x.shazam.as_ref()) {
            let err_or_skip = if !sh.error.is_empty() {
                sh.error.as_str()
            } else {
                sh.skip_reason.as_str()
            };
            cells.extend([
                safe_cell(&sh.status),
                safe_cell(&sh.track_key),
                sh.windows_probed.to_string(),
                sh.consensus_votes.to_string(),
                sh.signature_ms.to_string(),
                format!("{:.6}", sh.time_skew),
                format!("{:.6}", sh.frequency_skew),
                safe_cell(&sh.url),
                safe_cell(&sh.isrc),
                safe_cell(&sh.genre),
                safe_cell(err_or_skip),
            ]);
        } else {
            cells.resize(cells.len() + 11, String::new());
        }
        w.write_record(cells).map_err(|e| e.to_string())?;
    }
    w.into_inner().map_err(|e| e.to_string())
}

#[tauri::command]
async fn export_report(
    app: AppHandle,
    window: Window,
    rows: Vec<Report>,
    format: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = match format.as_str() {
            "json" => serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?,
            "csv" => csv_bytes(&rows)?,
            _ => return Err("不支持的格式".into()),
        };
        let file = app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("导出标签报告")
            .add_filter("标签报告", &[&format])
            .set_file_name(format!(
                "ID3Genius-{}.{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                format
            ))
            .blocking_save_file();
        let Some(target) = file else { return Ok(None) };
        let path = target.into_path().map_err(|e| e.to_string())?;
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case(&format))
        {
            return Err(format!("请使用 .{format} 扩展名"));
        }
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("请使用新文件名 · {e}"))?;
        f.write_all(&bytes)
            .and_then(|_| f.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(Some(path.to_string_lossy().to_string()))
    })
    .await
    .map_err(|_| "导出失败".to_string())?
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Workspace::default())
        .invoke_handler(tauri::generate_handler![
            audio_capabilities,
            groq_available,
            llm_env_capabilities,
            spotify_env_capabilities,
            default_output_dir,
            pick_output_dir,
            pick_cover_image,
            manual_edit_songs,
            startup_paths,
            import_music,
            forget,
            cancel_batch,
            resolve_batch,
            restore_backup,
            export_report
        ])
        .run(tauri::generate_context!())
        .expect("无法启动 ID3Genius");
}
