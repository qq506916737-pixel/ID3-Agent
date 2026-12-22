use base64::{
    engine::general_purpose::{STANDARD as BASE64_STD, URL_SAFE_NO_PAD},
    Engine,
};
use lofty::{
    config::{ParseOptions, WriteOptions},
    file::AudioFile,
    id3::v2::{
        AttachedPictureFrame, CommentFrame, Frame, FrameId, Id3v2Tag, Id3v2Version,
        TextInformationFrame, TimestampFrame, UniqueFileIdentifierFrame, UnsynchronizedTextFrame,
    },
    mpeg::MpegFile,
    picture::{Picture, PictureType},
    tag::{items::Timestamp, TagExt, TagType},
    TextEncoding,
};
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::BTreeSet,
    fs::{self, File},
    io::Cursor,
    path::{Path, PathBuf},
    str::FromStr,
    time::{SystemTime, UNIX_EPOCH},
};
use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    errors::Error,
    formats::{probe::Hint, FormatOptions},
    io::MediaSourceStream,
    meta::MetadataOptions,
};
use walkdir::WalkDir;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Tags {
    pub title: String,
    pub subtitle: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track: String,
    pub disc: String,
    pub date: String,
    pub original_date: String,
    pub genre: String,
    pub composer: String,
    pub lyricist: String,
    pub conductor: String,
    pub remixer: String,
    pub publisher: String,
    pub copyright: String,
    pub bpm: String,
    pub initial_key: String,
    pub language: String,
    pub media_format: String,
    pub compilation: String,
    pub encoded_by: String,
    pub comment: String,
    pub isrc: String,
    pub barcode: String,
    pub catalog_number: String,
    pub release_country: String,
    pub release_type: String,
    pub mb_recording_id: String,
    pub mb_release_id: String,
    pub mb_release_group_id: String,
    pub mb_artist_id: String,
    pub acoustid_id: String,
    pub shazam_key: String,
    pub lyrics: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CoverArt {
    pub present: bool,
    pub mime: String,
    pub bytes: usize,
    pub width: u32,
    pub height: u32,
    pub pic_type: String,
    pub description: String,
    pub data_url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RawId3Frame {
    pub id: String,
    pub label: String,
    pub subkey: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WriteReceipt {
    pub status: String,
    pub written: bool,
    pub id3_version: String,
    pub frames_written: usize,
    pub fields_updated: usize,
    pub cover_written: bool,
    pub lyrics_written: bool,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub backup_saved: bool,
    pub output_path: String,
    pub renamed_to: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    pub id: String,
    pub stamp: String,
    pub name: String,
    pub path: String,
    pub tags: Tags,
    pub duration: u64,
    pub version: String,
    pub bitrate: u32,
    pub rate: u32,
    pub channels: u8,
    pub file_size: u64,
    pub has_id3v1: bool,
    pub has_ape: bool,
    pub frame_count: usize,
    pub cover: CoverArt,
    pub raw_frames: Vec<RawId3Frame>,
    pub issue: String,
    pub error: String,
}

pub fn is_mp3(p: &Path) -> bool {
    p.extension().is_some_and(|s| s.eq_ignore_ascii_case("mp3"))
}

pub fn path_id(p: &Path) -> String {
    format!("{:x}", Sha256::digest(format!("path:{p:?}").as_bytes()))
}

pub fn stamp(p: &Path) -> String {
    let Ok(m) = p.metadata() else {
        return String::new();
    };
    let date = m
        .modified()
        .ok()
        .and_then(|d| d.duration_since(UNIX_EPOCH).ok())
        .map(|n| n.as_nanos());
    format!(
        "{:x}",
        Sha256::digest(format!("{p:?}/{}/{date:?}", m.len()))
    )
}

pub fn scan_one(raw_path: &Path) -> Result<Song, String> {
    let path = raw_path
        .canonicalize()
        .map_err(|e| format!("无法访问文件 · {e}"))?;
    let mut s = Song {
        id: path_id(&path),
        stamp: stamp(&path),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        path: path.to_string_lossy().trim_start_matches(r"\\?\").into(),
        ..Song::default()
    };
    if s.path.starts_with(r"UNC\") {
        s.path = format!(r"\\{}", &s.path[4..]);
    }
    if let Err(e) = read(&path, &mut s) {
        s.error = e;
    }
    Ok(s)
}

pub fn scan(paths: Vec<PathBuf>, recursive: bool) -> (Vec<Song>, usize) {
    let mut all = BTreeSet::new();
    let mut skipped = 0;
    for path in paths {
        for e in WalkDir::new(path)
            .follow_links(false)
            .max_depth(if recursive { usize::MAX } else { 1 })
        {
            match e {
                Ok(item) if item.file_type().is_file() && is_mp3(item.path()) => {
                    match item.path().canonicalize() {
                        Ok(p) => {
                            all.insert(p);
                        }
                        Err(_) => skipped += 1,
                    }
                }
                Err(_) => skipped += 1,
                _ => {}
            }
        }
    }
    let mut songs = Vec::with_capacity(all.len());
    for path in all {
        let mut s = Song {
            id: path_id(&path),
            stamp: stamp(&path),
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            path: path.to_string_lossy().trim_start_matches(r"\\?\").into(),
            ..Song::default()
        };
        if s.path.starts_with(r"UNC\") {
            s.path = format!(r"\\{}", &s.path[4..]);
        }
        if let Err(e) = read(&path, &mut s) {
            s.error = e;
        }
        songs.push(s);
    }
    (songs, skipped)
}

pub fn unchanged(s: &Song) -> bool {
    let expected = if !s.stamp.is_empty() {
        &s.stamp
    } else {
        &s.id
    };
    !expected.is_empty()
        && Path::new(&s.path)
            .canonicalize()
            .is_ok_and(|p| stamp(&p) == *expected)
}

pub fn image_dimensions(data: &[u8]) -> (u32, u32) {
    // PNG: 89 50 4E 47 0D 0A 1A 0A + [4B len] + "IHDR" + [4B width] + [4B height]
    if data.len() >= 24 && &data[0..8] == b"\x89PNG\r\n\x1a\n" && &data[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
        return (w, h);
    }
    // JPEG: FF D8 ... scan markers for SOF0..SOF3 / SOF5..SOF7 / SOF9..SOF11 / SOF13..SOF15
    if data.len() >= 11 && data[0] == 0xFF && data[1] == 0xD8 {
        let mut i = 2;
        while i + 8 < data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < data.len() && data[i] == 0xFF {
                i += 1;
            }
            if i >= data.len() {
                break;
            }
            let marker = data[i];
            i += 1;
            if marker == 0xD8 || marker == 0xD9 || (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
                continue;
            }
            if i + 2 > data.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > data.len() {
                break;
            }
            let is_sof = matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            );
            if is_sof && seg_len >= 7 && i + 7 <= data.len() {
                let h = u16::from_be_bytes([data[i + 3], data[i + 4]]) as u32;
                let w = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
                return (w, h);
            }
            i += seg_len;
        }
    }
    (0, 0)
}

pub fn frame_label(id: &str) -> &'static str {
    match id {
        "TIT2" => "标题 (Title)",
        "TIT3" => "副标题 / 版本 (Subtitle)",
        "TPE1" => "艺人 / 演唱者 (Artist)",
        "TPE2" => "专辑艺人 (Album Artist)",
        "TPE3" => "指挥 / 演出者 (Conductor)",
        "TPE4" => "混音 / 改编 (Remixer)",
        "TALB" => "专辑 (Album)",
        "TRCK" => "曲号 (Track)",
        "TPOS" => "碟号 (Disc)",
        "TDRC" | "TYER" => "发行日期 (Release Date)",
        "TDOR" | "TORY" => "原始发行日期 (Original Date)",
        "TCON" => "流派 (Genre)",
        "TCOM" => "作曲 (Composer)",
        "TEXT" => "作词 (Lyricist)",
        "TPUB" => "唱片公司 / 厂牌 (Publisher)",
        "TCOP" => "版权信息 (Copyright)",
        "TSRC" => "国际标准录音码 (ISRC)",
        "TBPM" => "速度 (BPM)",
        "TKEY" => "调性 (Initial Key)",
        "TLAN" => "语言 (Language)",
        "TMED" => "媒介格式 (Media Type)",
        "TCMP" => "合辑标记 (Compilation)",
        "TENC" => "编码者 (Encoded By)",
        "TSSE" => "编码软件与参数 (Encoder Settings)",
        "COMM" => "备注 (Comment)",
        "USLT" => "内嵌歌词 (Unsynced Lyrics)",
        "SYLT" => "同步时间戳歌词 (Synced Lyrics)",
        "APIC" => "内嵌封面图片 (Attached Picture)",
        "TXXX" => "自定义扩展字段 (User Text)",
        "WXXX" => "自定义链接 (User URL)",
        "UFID" => "唯一文件标识 (Unique File ID)",
        "PRIV" => "私有元数据帧 (Private Frame)",
        "POPM" => "评分与播放计数 (Popularimeter)",
        "RVA2" => "音量增益归一化 (Relative Volume)",
        "GEOB" => "通用封装对象 (Encapsulated Object)",
        "WOAR" | "WOAS" | "WCOM" | "WCOP" => "官方链接 (URL)",
        _ => "ID3 数据帧",
    }
}

fn clean_text(raw: &str) -> String {
    raw.trim_matches('\0').trim().replace('\0', " / ")
}

fn read_frame_text(tag: &Id3v2Tag, id: &'static str) -> String {
    match tag.get(&FrameId::Valid(Cow::Borrowed(id))) {
        Some(Frame::Text(tf)) => clean_text(&tf.value),
        Some(Frame::Timestamp(ts)) => ts.timestamp.to_string(),
        Some(Frame::Url(u)) => clean_text(u.url()),
        _ => String::new(),
    }
}

fn find_user_text_ci(tag: &Id3v2Tag, keys: &[&str]) -> String {
    for frame in tag {
        if let Frame::UserText(ut) = frame {
            let desc = ut.description.trim();
            if keys.iter().any(|k| desc.eq_ignore_ascii_case(k)) {
                let v = clean_text(&ut.content);
                if !v.is_empty() {
                    return v;
                }
            }
        }
    }
    String::new()
}

fn read(p: &Path, s: &mut Song) -> Result<(), String> {
    s.file_size = p.metadata().map(|m| m.len()).unwrap_or(0);
    let mut f = File::open(p).map_err(|e| e.to_string())?;
    let audio = MpegFile::read_from(&mut f, ParseOptions::new().read_cover_art(true))
        .map_err(|e| format!("MP3 解析失败 · {e}"))?;
    let prop = audio.properties();
    s.duration = prop.duration().as_millis() as u64;
    s.bitrate = prop.audio_bitrate();
    s.rate = prop.sample_rate();
    s.channels = prop.channels();
    if s.duration == 0 || s.rate == 0 {
        return Err("无法读取音频流".into());
    }
    s.has_id3v1 = audio.id3v1().is_some();
    s.has_ape = audio.ape().is_some();

    let mut raw_frames = Vec::new();
    let mut best_pic: Option<&Picture> = None;

    if let Some(t) = audio.id3v2() {
        s.version = match t.original_version() {
            Id3v2Version::V2 => "2.2",
            Id3v2Version::V3 => "2.3",
            Id3v2Version::V4 => "2.4",
        }
        .into();

        let mut ufid_mbid = String::new();
        let mut lyrics_out = String::new();
        let mut comment_out = String::new();

        for frame in t {
            let fid = frame.id_str().to_string();
            let lbl = frame_label(&fid).to_string();
            match frame {
                Frame::Text(tf) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: String::new(),
                        value: clean_text(&tf.value),
                    });
                }
                Frame::Timestamp(ts) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: String::new(),
                        value: ts.timestamp.to_string(),
                    });
                }
                Frame::UserText(ut) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: clean_text(&ut.description),
                        value: clean_text(&ut.content),
                    });
                }
                Frame::Url(ul) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: String::new(),
                        value: clean_text(ul.url()),
                    });
                }
                Frame::UserUrl(uu) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: clean_text(&uu.description),
                        value: clean_text(&uu.content),
                    });
                }
                Frame::Comment(cm) => {
                    let cval = clean_text(&cm.content);
                    if comment_out.is_empty() && !cval.is_empty() {
                        comment_out = cval.clone();
                    }
                    let lang = String::from_utf8_lossy(&cm.language).trim().to_string();
                    let sub = if cm.description.trim().is_empty() {
                        lang
                    } else {
                        format!("{lang} · {}", clean_text(&cm.description))
                    };
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: sub,
                        value: cval,
                    });
                }
                Frame::UnsynchronizedText(us) => {
                    let lval = us.content.trim_matches('\0').trim().to_string();
                    if lyrics_out.is_empty() && !lval.is_empty() {
                        lyrics_out = lval.clone();
                    }
                    let lang = String::from_utf8_lossy(&us.language).trim().to_string();
                    let line_cnt = lval.lines().count();
                    let preview: String = lval.chars().take(180).collect();
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: format!("{lang} · {line_cnt} 行"),
                        value: if lval.chars().count() > 180 {
                            format!("{preview}…")
                        } else {
                            preview
                        },
                    });
                }
                Frame::Picture(ap) => {
                    let pic = &ap.picture;
                    if best_pic.is_none() || pic.pic_type() == PictureType::CoverFront {
                        best_pic = Some(pic);
                    }
                    let mime = pic
                        .mime_type()
                        .map(|m| m.as_str().to_string())
                        .unwrap_or_else(|| "image/*".into());
                    let (w, h) = image_dimensions(pic.data());
                    let dim = if w > 0 && h > 0 {
                        format!("{w}×{h} · ")
                    } else {
                        String::new()
                    };
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: format!("{:?} ({mime})", pic.pic_type()),
                        value: format!("{dim}{} 字节", pic.data().len()),
                    });
                }
                Frame::UniqueFileIdentifier(uf) => {
                    let val = String::from_utf8_lossy(&uf.identifier).trim().to_string();
                    if uf.owner == "http://musicbrainz.org" && !val.is_empty() {
                        ufid_mbid = val.clone();
                    }
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: uf.owner.clone(),
                        value: val,
                    });
                }
                Frame::Popularimeter(pop) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: pop.email.clone(),
                        value: format!("rating={} · counter={}", pop.rating, pop.counter),
                    });
                }
                Frame::Private(pr) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: pr.owner.clone(),
                        value: format!("{} 字节私有数据", pr.private_data.len()),
                    });
                }
                Frame::Binary(bin) => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: String::new(),
                        value: format!("{} 字节二进制帧", bin.data.len()),
                    });
                }
                _ => {
                    raw_frames.push(RawId3Frame {
                        id: fid,
                        label: lbl,
                        subkey: String::new(),
                        value: "复合元数据帧".into(),
                    });
                }
            }
        }

        if let Some(pic) = best_pic {
            let bytes = pic.data().len();
            let mime = pic
                .mime_type()
                .map(|m| m.as_str().to_string())
                .unwrap_or_else(|| "image/jpeg".into());
            let (width, height) = image_dimensions(pic.data());
            let data_url = if bytes > 0 && bytes <= 2_500_000 {
                format!("data:{mime};base64,{}", BASE64_STD.encode(pic.data()))
            } else {
                String::new()
            };
            s.cover = CoverArt {
                present: bytes > 0,
                mime,
                bytes,
                width,
                height,
                pic_type: format!("{:?}", pic.pic_type()),
                description: pic.description().unwrap_or("").to_string(),
                data_url,
            };
        }

        let date_val = {
            let d = read_frame_text(t, "TDRC");
            if !d.is_empty() {
                d
            } else {
                let tyer = read_frame_text(t, "TYER");
                let tdat = read_frame_text(t, "TDAT");
                if tyer.len() == 4
                    && tdat.len() == 4
                    && tdat.chars().all(|c| c.is_ascii_digit())
                {
                    format!("{}-{}-{}", tyer, &tdat[2..4], &tdat[0..2])
                } else {
                    tyer
                }
            }
        };
        let orig_date_val = {
            let d = read_frame_text(t, "TDOR");
            if !d.is_empty() {
                d
            } else {
                let tory = read_frame_text(t, "TORY");
                if !tory.is_empty() {
                    tory
                } else {
                    find_user_text_ci(t, &["ORIGINALDATE", "ORIGINALYEAR"])
                }
            }
        };
        let genre_val = t
            .genres()
            .map(|it| it.collect::<Vec<_>>().join(" / "))
            .filter(|g| !g.trim().is_empty())
            .unwrap_or_else(|| read_frame_text(t, "TCON"));
        let enc_val = {
            let e = read_frame_text(t, "TENC");
            if !e.is_empty() {
                e
            } else {
                read_frame_text(t, "TSSE")
            }
        };
        let mb_rec = if !ufid_mbid.is_empty() {
            ufid_mbid
        } else {
            find_user_text_ci(
                t,
                &[
                    "MusicBrainz Release Track Id",
                    "MusicBrainz Recording Id",
                    "MUSICBRAINZ_TRACKID",
                ],
            )
        };

        s.tags = Tags {
            title: read_frame_text(t, "TIT2"),
            subtitle: read_frame_text(t, "TIT3"),
            artist: read_frame_text(t, "TPE1"),
            album: read_frame_text(t, "TALB"),
            album_artist: read_frame_text(t, "TPE2"),
            track: read_frame_text(t, "TRCK"),
            disc: read_frame_text(t, "TPOS"),
            date: date_val,
            original_date: orig_date_val,
            genre: genre_val,
            composer: read_frame_text(t, "TCOM"),
            lyricist: read_frame_text(t, "TEXT"),
            conductor: read_frame_text(t, "TPE3"),
            remixer: read_frame_text(t, "TPE4"),
            publisher: read_frame_text(t, "TPUB"),
            copyright: read_frame_text(t, "TCOP"),
            bpm: read_frame_text(t, "TBPM"),
            initial_key: read_frame_text(t, "TKEY"),
            language: read_frame_text(t, "TLAN"),
            media_format: read_frame_text(t, "TMED"),
            compilation: read_frame_text(t, "TCMP"),
            encoded_by: enc_val,
            comment: comment_out,
            isrc: {
                let v = read_frame_text(t, "TSRC");
                if !v.is_empty() {
                    v
                } else {
                    find_user_text_ci(t, &["ISRC"])
                }
            },
            barcode: find_user_text_ci(t, &["BARCODE", "UPC"]),
            catalog_number: find_user_text_ci(t, &["CATALOGNUMBER", "CATALOG NUMBER"]),
            release_country: find_user_text_ci(
                t,
                &["MusicBrainz Album Release Country", "RELEASECOUNTRY"],
            ),
            release_type: find_user_text_ci(t, &["MusicBrainz Album Type", "RELEASETYPE"]),
            mb_recording_id: mb_rec,
            mb_release_id: find_user_text_ci(
                t,
                &["MusicBrainz Album Id", "MUSICBRAINZ_ALBUMID"],
            ),
            mb_release_group_id: find_user_text_ci(
                t,
                &["MusicBrainz Release Group Id", "MUSICBRAINZ_RELEASEGROUPID"],
            ),
            mb_artist_id: find_user_text_ci(
                t,
                &["MusicBrainz Artist Id", "MUSICBRAINZ_ARTISTID"],
            ),
            acoustid_id: find_user_text_ci(t, &["Acoustid Id", "ACOUSTID_ID"]),
            shazam_key: find_user_text_ci(t, &["SHAZAM_TRACK_KEY", "Shazam Track Key"]),
            lyrics: lyrics_out,
        };
    } else if let Some(t) = audio.id3v1() {
        s.version = "1".into();
        s.tags = Tags {
            title: t.title.clone().unwrap_or_default(),
            artist: t.artist.clone().unwrap_or_default(),
            album: t.album.clone().unwrap_or_default(),
            track: t.track_number.map(|x| x.to_string()).unwrap_or_default(),
            date: t.year.clone().unwrap_or_default(),
            comment: t.comment.clone().unwrap_or_default(),
            ..Tags::default()
        };
        raw_frames.push(RawId3Frame {
            id: "ID3v1".into(),
            label: "旧版 128 字节尾部标签".into(),
            subkey: "v1".into(),
            value: format!("{} - {}", s.tags.title, s.tags.artist),
        });
    }

    s.frame_count = raw_frames.len();
    s.raw_frames = raw_frames;

    let a = &s.tags;
    if a.title.is_empty() || a.artist.is_empty() {
        s.issue = "缺少标题或艺人".into();
    } else if !a.track.is_empty() && !valid_track(&a.track) {
        s.issue = "曲号异常".into();
    } else if a.album.is_empty() || a.track.is_empty() {
        s.issue = "标签不完整".into();
    } else {
        s.issue.clear();
    }
    Ok(())
}

pub fn valid_track(raw: &str) -> bool {
    let mut parts = raw.split('/');
    let Some(n) = parts
        .next()
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|v| *v > 0)
    else {
        return false;
    };
    parts
        .next()
        .is_none_or(|v| v.parse::<u16>().is_ok_and(|t| t >= n))
        && parts.next().is_none()
}

fn upsert_text_frame(tag: &mut Id3v2Tag, id: &'static str, value: &str) -> bool {
    let val = value.trim();
    if val.is_empty() {
        return false;
    }
    let fid = FrameId::Valid(Cow::Borrowed(id));
    let _ = tag.remove(&fid);
    tag.insert(Frame::Text(TextInformationFrame::new(
        fid,
        TextEncoding::UTF8,
        val.to_string(),
    )));
    true
}

fn upsert_timestamp_frame(tag: &mut Id3v2Tag, id: &'static str, value: &str) -> bool {
    let val = value.trim();
    if val.is_empty() {
        return false;
    }
    let fid = FrameId::Valid(Cow::Borrowed(id));
    let _ = tag.remove(&fid);
    if let Ok(ts) = Timestamp::from_str(val) {
        tag.insert(Frame::Timestamp(TimestampFrame::new(
            fid,
            TextEncoding::UTF8,
            ts,
        )));
        true
    } else if val.len() >= 4 && val[..4].chars().all(|c| c.is_ascii_digit()) {
        if let Ok(ts) = Timestamp::from_str(&val[..4]) {
            tag.insert(Frame::Timestamp(TimestampFrame::new(
                fid,
                TextEncoding::UTF8,
                ts,
            )));
            return true;
        }
        false
    } else {
        false
    }
}

fn upsert_user_text(tag: &mut Id3v2Tag, canonical_desc: &str, aliases: &[&str], value: &str) -> bool {
    let val = value.trim();
    if val.is_empty() {
        return false;
    }
    tag.retain(|f| match f {
        Frame::UserText(ut) => {
            !ut.description.trim().eq_ignore_ascii_case(canonical_desc)
                && !aliases
                    .iter()
                    .any(|a| ut.description.trim().eq_ignore_ascii_case(a))
        }
        _ => true,
    });
    let _ = tag.insert_user_text(canonical_desc.to_string(), val.to_string());
    true
}

/// Reads the raw bytes of the embedded front cover (or first APIC picture) from an MP3 file.
pub fn read_front_cover_bytes(path: &Path) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let mpeg = MpegFile::read_from(&mut f, ParseOptions::new().read_cover_art(true)).ok()?;
    let tag = mpeg.id3v2()?;
    let pics: Vec<&Picture> = tag
        .into_iter()
        .filter_map(|f| match f {
            Frame::Picture(ap) => Some(&ap.picture),
            _ => None,
        })
        .collect();
    let chosen = pics
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| pics.first())?;
    let data = chosen.data();
    (!data.is_empty()).then(|| data.to_vec())
}

/// Atomically writes the highest-weighted resolved ID3 metadata, cover art, and lyrics into an MP3 file.
/// Verifies MPEG audio stream duration and sample rate on a sibling temp file before atomic replacement.
pub fn write_tags_atomic(
    path: &Path,
    winning: &Tags,
    cover_bytes: Option<&[u8]>,
    use_id3v23: bool,
    fields_updated: usize,
) -> Result<WriteReceipt, String> {
    write_tags_atomic_inner(path, winning, cover_bytes, use_id3v23, fields_updated, false)
}

/// Atomically restores a previously backed-up ID3 tag snapshot (including original embedded cover art).
pub fn restore_tags_atomic(
    path: &Path,
    backup: &Tags,
    backup_cover: Option<&[u8]>,
    use_id3v23: bool,
) -> Result<WriteReceipt, String> {
    write_tags_atomic_inner(path, backup, backup_cover, use_id3v23, 0, true)
}

fn write_tags_atomic_inner(
    path: &Path,
    winning: &Tags,
    cover_bytes: Option<&[u8]>,
    use_id3v23: bool,
    fields_updated: usize,
    replace_existing_tag: bool,
) -> Result<WriteReceipt, String> {
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("无法定位目标音频文件 · {e}"))?;
    let bytes_before = canonical.metadata().map(|m| m.len()).unwrap_or(0);

    let mut orig_file = File::open(&canonical).map_err(|e| format!("打开原文件失败 · {e}"))?;
    let orig_mpeg = MpegFile::read_from(&mut orig_file, ParseOptions::new().read_cover_art(true))
        .map_err(|e| format!("解析原 MP3 失败 · {e}"))?;
    drop(orig_file);
    let orig_dur = orig_mpeg.properties().duration().as_millis() as u64;
    let orig_rate = orig_mpeg.properties().sample_rate();

    let mut tag = if replace_existing_tag {
        Id3v2Tag::new()
    } else {
        let mut t = orig_mpeg.id3v2().cloned().unwrap_or_else(Id3v2Tag::new);
        // Drop any outdated ID3v2.2 3-char binary frames that lofty refuses to serialize in v2.3/v2.4.
        t.retain(|f| matches!(f.id(), FrameId::Valid(_)));
        // Work around lofty 0.22.4 APIC ID3v2.3 bug when an existing picture has None description + UTF-8/UTF-16 encoding.
        let normalized_pics: Vec<Frame<'static>> = t
            .into_iter()
            .map(|f| match f {
                Frame::Picture(mut ap) if ap.picture.description().is_none() => {
                    ap.encoding = TextEncoding::Latin1;
                    Frame::Picture(ap)
                }
                other => other,
            })
            .collect();
        let mut clean = Id3v2Tag::new();
        for f in normalized_pics {
            clean.insert(f);
        }
        clean
    };

    let mut written_count = 0usize;
    for (fid, val) in [
        ("TIT2", winning.title.as_str()),
        ("TIT3", winning.subtitle.as_str()),
        ("TPE1", winning.artist.as_str()),
        ("TALB", winning.album.as_str()),
        ("TPE2", winning.album_artist.as_str()),
        ("TRCK", winning.track.as_str()),
        ("TPOS", winning.disc.as_str()),
        ("TCON", winning.genre.as_str()),
        ("TCOM", winning.composer.as_str()),
        ("TEXT", winning.lyricist.as_str()),
        ("TPE3", winning.conductor.as_str()),
        ("TPE4", winning.remixer.as_str()),
        ("TPUB", winning.publisher.as_str()),
        ("TCOP", winning.copyright.as_str()),
        ("TBPM", winning.bpm.as_str()),
        ("TKEY", winning.initial_key.as_str()),
        ("TLAN", winning.language.as_str()),
        ("TMED", winning.media_format.as_str()),
        ("TCMP", winning.compilation.as_str()),
        ("TENC", winning.encoded_by.as_str()),
        ("TSRC", winning.isrc.as_str()),
    ] {
        if upsert_text_frame(&mut tag, fid, val) {
            written_count += 1;
        }
    }

    if !winning.date.trim().is_empty() {
        // Clear all legacy ID3v2.3 date/time sub-frames so stale TDAT/TIME never concatenate with a new year.
        let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TYER")));
        let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TDAT")));
        let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TIME")));
        if upsert_timestamp_frame(&mut tag, "TDRC", &winning.date) {
            written_count += 1;
        }
    }
    if !winning.original_date.trim().is_empty() {
        let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TORY")));
        if upsert_timestamp_frame(&mut tag, "TDOR", &winning.original_date) {
            written_count += 1;
        }
    }

    if !winning.comment.trim().is_empty() {
        tag.retain(|f| !matches!(f, Frame::Comment(_)));
        tag.insert(Frame::Comment(CommentFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            String::new(),
            winning.comment.trim().to_string(),
        )));
        written_count += 1;
    }

    let mut lyrics_written = false;
    if !winning.lyrics.trim().is_empty() {
        tag.retain(|f| !matches!(f, Frame::UnsynchronizedText(_)));
        let has_cjk = winning
            .lyrics
            .chars()
            .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
        let lang = if has_cjk { *b"zho" } else { *b"eng" };
        tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
            TextEncoding::UTF8,
            lang,
            String::new(),
            winning.lyrics.trim().to_string(),
        )));
        written_count += 1;
        lyrics_written = true;
    }

    for (desc, aliases, val) in [
        ("BARCODE", &["UPC"][..], winning.barcode.as_str()),
        (
            "CATALOGNUMBER",
            &["CATALOG NUMBER"][..],
            winning.catalog_number.as_str(),
        ),
        (
            "MusicBrainz Album Release Country",
            &["RELEASECOUNTRY"][..],
            winning.release_country.as_str(),
        ),
        (
            "MusicBrainz Album Type",
            &["RELEASETYPE"][..],
            winning.release_type.as_str(),
        ),
        (
            "MusicBrainz Release Track Id",
            &["MusicBrainz Recording Id", "MUSICBRAINZ_TRACKID"][..],
            winning.mb_recording_id.as_str(),
        ),
        (
            "MusicBrainz Album Id",
            &["MUSICBRAINZ_ALBUMID"][..],
            winning.mb_release_id.as_str(),
        ),
        (
            "MusicBrainz Release Group Id",
            &["MUSICBRAINZ_RELEASEGROUPID"][..],
            winning.mb_release_group_id.as_str(),
        ),
        (
            "MusicBrainz Artist Id",
            &["MUSICBRAINZ_ARTISTID"][..],
            winning.mb_artist_id.as_str(),
        ),
        (
            "Acoustid Id",
            &["ACOUSTID_ID"][..],
            winning.acoustid_id.as_str(),
        ),
        (
            "SHAZAM_TRACK_KEY",
            &["Shazam Track Key"][..],
            winning.shazam_key.as_str(),
        ),
    ] {
        if upsert_user_text(&mut tag, desc, aliases, val) {
            written_count += 1;
        }
    }

    if !winning.mb_recording_id.trim().is_empty()
        && winning.mb_recording_id.trim().len() <= 64
    {
        tag.retain(|f| {
            !matches!(
                f,
                Frame::UniqueFileIdentifier(uf) if uf.owner == "http://musicbrainz.org"
            )
        });
        tag.insert(Frame::UniqueFileIdentifier(UniqueFileIdentifierFrame::new(
            "http://musicbrainz.org".to_string(),
            winning.mb_recording_id.trim().as_bytes().to_vec(),
        )));
        written_count += 1;
    }

    let mut cover_written = false;
    if let Some(raw_img) = cover_bytes.filter(|b| b.len() >= 16) {
        if let Ok(mut pic) = Picture::from_reader(&mut Cursor::new(raw_img)) {
            pic.set_pic_type(PictureType::CoverFront);
            tag.remove_picture_type(PictureType::CoverFront);
            // Use Latin1 header encoding for APIC with empty description to avoid lofty's
            // single-byte null terminator bug when description is None under UTF-16 in ID3v2.3.
            tag.insert(Frame::Picture(AttachedPictureFrame::new(
                TextEncoding::Latin1,
                pic,
            )));
            written_count += 1;
            cover_written = true;
        }
    }

    let parent = canonical
        .parent()
        .ok_or_else(|| "无效的目标目录".to_string())?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let stem = canonical
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let tmp_path = parent.join(format!(".{stem}.id3genius-{}-{nonce}.tmp", std::process::id()));

    fs::copy(&canonical, &tmp_path).map_err(|e| format!("创建临时写入副本失败 · {e}"))?;

    let write_opts = WriteOptions::new()
        .use_id3v23(use_id3v23)
        .remove_others(true)
        .preferred_padding(2048);

    if let Err(e) = tag.save_to_path(&tmp_path, write_opts) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("ID3 标签序列化失败 · {e}"));
    }
    if orig_mpeg.id3v1().is_some() {
        let _ = TagType::Id3v1.remove_from_path(&tmp_path);
    }

    // Verify audio stream integrity and parseable ID3v2 before replacing original file.
    let verify_res = (|| -> Result<(), String> {
        let mut vf = File::open(&tmp_path).map_err(|e| e.to_string())?;
        let vmpeg = MpegFile::read_from(&mut vf, ParseOptions::new().read_cover_art(true))
            .map_err(|e| format!("回读校验失败 · {e}"))?;
        let vdur = vmpeg.properties().duration().as_millis() as u64;
        let vrate = vmpeg.properties().sample_rate();
        if vrate != orig_rate || vdur.abs_diff(orig_dur) > 10 {
            return Err(format!(
                "音频流完整性校验未通过（原时长 {orig_dur}ms/{orig_rate}Hz vs 新文件 {vdur}ms/{vrate}Hz）"
            ));
        }
        if written_count > 0 && vmpeg.id3v2().is_none() {
            return Err("写入后未检测到有效 ID3v2 标签头".into());
        }
        Ok(())
    })();

    if let Err(e) = verify_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = fs::rename(&tmp_path, &canonical) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("原子替换音频文件失败（文件可能被播放器占用或只读） · {e}"));
    }

    let bytes_after = canonical.metadata().map(|m| m.len()).unwrap_or(0);
    Ok(WriteReceipt {
        status: "written".into(),
        written: true,
        id3_version: if use_id3v23 { "2.3".into() } else { "2.4".into() },
        frames_written: written_count,
        fields_updated,
        cover_written,
        lyrics_written,
        bytes_before,
        bytes_after,
        backup_saved: false,
        output_path: String::new(),
        renamed_to: String::new(),
        error: String::new(),
    })
}

/// Cover art edit instruction for manual single/batch ID3 editing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoverEditAction {
    Keep,
    Remove,
    Replace(Vec<u8>),
}

fn remove_user_text(tag: &mut Id3v2Tag, canonical_desc: &str, aliases: &[&str]) {
    tag.retain(|f| match f {
        Frame::UserText(ut) => {
            !ut.description.trim().eq_ignore_ascii_case(canonical_desc)
                && !aliases
                    .iter()
                    .any(|a| ut.description.trim().eq_ignore_ascii_case(a))
        }
        _ => true,
    });
}

/// Applies one manual field edit onto `tag`. Empty values delete the corresponding ID3 frame(s);
/// non-empty values upsert the frame cleanly.
fn apply_manual_field_to_tag(
    tag: &mut Id3v2Tag,
    field: &str,
    raw_value: &str,
    lyrics_written: &mut bool,
) -> Result<(), String> {
    let val = raw_value.trim();
    match field {
        "title" | "subtitle" | "artist" | "album" | "album_artist" | "track" | "disc"
        | "genre" | "composer" | "lyricist" | "conductor" | "remixer" | "publisher"
        | "copyright" | "bpm" | "initial_key" | "language" | "media_format" | "compilation"
        | "encoded_by" | "isrc" => {
            let fid_str: &'static str = match field {
                "title" => "TIT2",
                "subtitle" => "TIT3",
                "artist" => "TPE1",
                "album" => "TALB",
                "album_artist" => "TPE2",
                "track" => "TRCK",
                "disc" => "TPOS",
                "genre" => "TCON",
                "composer" => "TCOM",
                "lyricist" => "TEXT",
                "conductor" => "TPE3",
                "remixer" => "TPE4",
                "publisher" => "TPUB",
                "copyright" => "TCOP",
                "bpm" => "TBPM",
                "initial_key" => "TKEY",
                "language" => "TLAN",
                "media_format" => "TMED",
                "compilation" => "TCMP",
                "encoded_by" => "TENC",
                "isrc" => "TSRC",
                _ => unreachable!(),
            };
            let fid = FrameId::Valid(Cow::Borrowed(fid_str));
            let _ = tag.remove(&fid);
            if !val.is_empty() {
                upsert_text_frame(tag, fid_str, val);
            }
        }
        "date" => {
            let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TDRC")));
            let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TYER")));
            let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TDAT")));
            let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TIME")));
            if !val.is_empty() && !upsert_timestamp_frame(tag, "TDRC", val) {
                return Err(format!("发行日期格式无效（请使用 YYYY 或 YYYY-MM-DD）：{val}"));
            }
        }
        "original_date" => {
            let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TDOR")));
            let _ = tag.remove(&FrameId::Valid(Cow::Borrowed("TORY")));
            if !val.is_empty() && !upsert_timestamp_frame(tag, "TDOR", val) {
                return Err(format!("原始发行日期格式无效（请使用 YYYY 或 YYYY-MM-DD）：{val}"));
            }
        }
        "comment" => {
            tag.retain(|f| !matches!(f, Frame::Comment(_)));
            if !val.is_empty() {
                tag.insert(Frame::Comment(CommentFrame::new(
                    TextEncoding::UTF8,
                    *b"eng",
                    String::new(),
                    val.to_string(),
                )));
            }
        }
        "lyrics" => {
            tag.retain(|f| !matches!(f, Frame::UnsynchronizedText(_)));
            if !val.is_empty() {
                let has_cjk = val.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
                let lang = if has_cjk { *b"zho" } else { *b"eng" };
                tag.insert(Frame::UnsynchronizedText(UnsynchronizedTextFrame::new(
                    TextEncoding::UTF8,
                    lang,
                    String::new(),
                    val.to_string(),
                )));
                *lyrics_written = true;
            }
        }
        "barcode" | "catalog_number" | "release_country" | "release_type" | "mb_release_id"
        | "mb_release_group_id" | "mb_artist_id" | "acoustid_id" | "shazam_key" => {
            let (desc, aliases): (&str, &[&str]) = match field {
                "barcode" => ("BARCODE", &["UPC"]),
                "catalog_number" => ("CATALOGNUMBER", &["CATALOG NUMBER"]),
                "release_country" => ("MusicBrainz Album Release Country", &["RELEASECOUNTRY"]),
                "release_type" => ("MusicBrainz Album Type", &["RELEASETYPE"]),
                "mb_release_id" => ("MusicBrainz Album Id", &["MUSICBRAINZ_ALBUMID"]),
                "mb_release_group_id" => {
                    ("MusicBrainz Release Group Id", &["MUSICBRAINZ_RELEASEGROUPID"])
                }
                "mb_artist_id" => ("MusicBrainz Artist Id", &["MUSICBRAINZ_ARTISTID"]),
                "acoustid_id" => ("Acoustid Id", &["ACOUSTID_ID"]),
                "shazam_key" => ("SHAZAM_TRACK_KEY", &["Shazam Track Key"]),
                _ => unreachable!(),
            };
            remove_user_text(tag, desc, aliases);
            if !val.is_empty() {
                upsert_user_text(tag, desc, aliases, val);
            }
        }
        "mb_recording_id" => {
            remove_user_text(
                tag,
                "MusicBrainz Release Track Id",
                &["MusicBrainz Recording Id", "MUSICBRAINZ_TRACKID"],
            );
            tag.retain(|f| {
                !matches!(
                    f,
                    Frame::UniqueFileIdentifier(uf) if uf.owner == "http://musicbrainz.org"
                )
            });
            if !val.is_empty() {
                upsert_user_text(
                    tag,
                    "MusicBrainz Release Track Id",
                    &["MusicBrainz Recording Id", "MUSICBRAINZ_TRACKID"],
                    val,
                );
                if val.len() <= 64 {
                    tag.insert(Frame::UniqueFileIdentifier(UniqueFileIdentifierFrame::new(
                        "http://musicbrainz.org".to_string(),
                        val.as_bytes().to_vec(),
                    )));
                }
            }
        }
        other => return Err(format!("不支持手动编辑字段：{other}")),
    }
    Ok(())
}

/// Atomically patches only the specified ID3 fields (supporting explicit field clearing and
/// cover replacement/removal) while keeping all untouched frames and MPEG stream intact.
pub fn write_manual_patch_atomic(
    path: &Path,
    patch: &std::collections::BTreeMap<String, String>,
    cover_action: &CoverEditAction,
    use_id3v23: bool,
) -> Result<WriteReceipt, String> {
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("无法定位目标音频文件 · {e}"))?;
    let bytes_before = canonical.metadata().map(|m| m.len()).unwrap_or(0);

    let mut orig_file = File::open(&canonical).map_err(|e| format!("打开原文件失败 · {e}"))?;
    let orig_mpeg = MpegFile::read_from(&mut orig_file, ParseOptions::new().read_cover_art(true))
        .map_err(|e| format!("解析原 MP3 失败 · {e}"))?;
    drop(orig_file);
    let orig_dur = orig_mpeg.properties().duration().as_millis() as u64;
    let orig_rate = orig_mpeg.properties().sample_rate();

    let mut tag = {
        let mut t = orig_mpeg.id3v2().cloned().unwrap_or_else(Id3v2Tag::new);
        t.retain(|f| matches!(f.id(), FrameId::Valid(_)));
        let normalized_pics: Vec<Frame<'static>> = t
            .into_iter()
            .map(|f| match f {
                Frame::Picture(mut ap) if ap.picture.description().is_none() => {
                    ap.encoding = TextEncoding::Latin1;
                    Frame::Picture(ap)
                }
                other => other,
            })
            .collect();
        let mut clean = Id3v2Tag::new();
        for f in normalized_pics {
            clean.insert(f);
        }
        clean
    };

    let mut lyrics_written = false;
    for (field, value) in patch {
        apply_manual_field_to_tag(&mut tag, field, value, &mut lyrics_written)?;
    }

    let mut cover_written = false;
    match cover_action {
        CoverEditAction::Keep => {}
        CoverEditAction::Remove => {
            tag.remove_picture_type(PictureType::CoverFront);
            tag.retain(|f| !matches!(f, Frame::Picture(_)));
        }
        CoverEditAction::Replace(raw_img) => {
            if raw_img.len() < 16 {
                return Err("封面图片内容无效或过小".into());
            }
            let mut pic = Picture::from_reader(&mut Cursor::new(raw_img))
                .map_err(|_| "无法解析所选封面图片（仅支持有效 JPG / PNG）".to_string())?;
            pic.set_pic_type(PictureType::CoverFront);
            tag.remove_picture_type(PictureType::CoverFront);
            tag.insert(Frame::Picture(AttachedPictureFrame::new(
                TextEncoding::Latin1,
                pic,
            )));
            cover_written = true;
        }
    }

    let frames_written = tag.len();
    let fields_updated = patch.len() + usize::from(!matches!(cover_action, CoverEditAction::Keep));

    let parent = canonical
        .parent()
        .ok_or_else(|| "无效的目标目录".to_string())?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let stem = canonical
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let tmp_path = parent.join(format!(
        ".{stem}.id3genius-edit-{}-{nonce}.tmp",
        std::process::id()
    ));

    fs::copy(&canonical, &tmp_path).map_err(|e| format!("创建临时写入副本失败 · {e}"))?;

    let write_opts = WriteOptions::new()
        .use_id3v23(use_id3v23)
        .remove_others(true)
        .preferred_padding(2048);

    if let Err(e) = tag.save_to_path(&tmp_path, write_opts) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("ID3 标签序列化失败 · {e}"));
    }
    if orig_mpeg.id3v1().is_some() {
        let _ = TagType::Id3v1.remove_from_path(&tmp_path);
    }

    let verify_res = (|| -> Result<(), String> {
        let mut vf = File::open(&tmp_path).map_err(|e| e.to_string())?;
        let vmpeg = MpegFile::read_from(&mut vf, ParseOptions::new().read_cover_art(true))
            .map_err(|e| format!("回读校验失败 · {e}"))?;
        let vdur = vmpeg.properties().duration().as_millis() as u64;
        let vrate = vmpeg.properties().sample_rate();
        if vrate != orig_rate || vdur.abs_diff(orig_dur) > 10 {
            return Err(format!(
                "音频流完整性校验未通过（原时长 {orig_dur}ms/{orig_rate}Hz vs 新文件 {vdur}ms/{vrate}Hz）"
            ));
        }
        Ok(())
    })();

    if let Err(e) = verify_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = fs::rename(&tmp_path, &canonical) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("原子替换音频文件失败（文件可能被播放器占用或只读） · {e}"));
    }

    let bytes_after = canonical.metadata().map(|m| m.len()).unwrap_or(0);
    Ok(WriteReceipt {
        status: "written".into(),
        written: true,
        id3_version: if use_id3v23 { "2.3".into() } else { "2.4".into() },
        frames_written,
        fields_updated,
        cover_written,
        lyrics_written,
        bytes_before,
        bytes_after,
        backup_saved: false,
        output_path: String::new(),
        renamed_to: String::new(),
        error: String::new(),
    })
}

/// Interleaved PCM stays in the worker. Only a compressed fingerprint leaves it.
pub fn fingerprint(path: &Path) -> Result<String, String> {
    let err = |_| "无法解码音频".to_string();
    let stream = MediaSourceStream::new(
        Box::new(File::open(path).map_err(|e| e.to_string())?),
        Default::default(),
    );
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let mut reader = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(err)?;
    let (id, audio_params) = reader
        .tracks()
        .iter()
        .find_map(|t| Some((t.id, t.codec_params.as_ref()?.audio()?)))
        .ok_or("没有音轨")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(audio_params, &AudioDecoderOptions::default())
        .map_err(err)?;
    let conf = Configuration::default();
    let mut fp = Fingerprinter::new(&conf);
    let mut frames = 0usize;
    let mut initial = None;
    let mut pcm: Vec<i16> = Vec::new();
    loop {
        let pkt = match reader.next_packet() {
            Ok(Some(v)) => v,
            Ok(None) => break,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(err(e)),
        };
        if pkt.track_id != id {
            continue;
        }
        match decoder.decode(&pkt) {
            Ok(_) => {}
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(err(e)),
        }
        let buf = decoder.last_decoded();
        let spec = buf.spec().clone();
        let ch = spec.channels().count();
        if ch == 0 {
            continue;
        }
        if initial.is_none() {
            fp.start(spec.rate(), ch as u32)
                .map_err(|_| "指纹初始化失败")?;
            initial = Some(spec.clone());
        }
        if initial.as_ref() != Some(&spec) {
            return Err("采样率或声道发生变化".into());
        }
        buf.copy_to_vec_interleaved(&mut pcm);
        let remain = spec.rate() as usize * 120 - frames;
        let take = remain.min(pcm.len() / ch);
        fp.consume(&pcm[..take * ch]);
        frames += take;
        if take == remain {
            break;
        }
    }
    if frames == 0 {
        return Err("没有可用音频帧".into());
    }
    fp.finish();
    if fp.fingerprint().is_empty() {
        return Err("音频过短".into());
    }
    Ok(URL_SAFE_NO_PAD.encode(FingerprintCompressor::from(&conf).compress(fp.fingerprint())))
}
