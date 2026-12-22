#[test]
fn track_numbers() {
    assert!(crate::audio::valid_track("03/12"));
    assert!(!crate::audio::valid_track("兄妹/"));
}
use crate::matching::{decide, hints, Candidate, Resolution};
use crate::{adjudicate, audio, desktop, enrich, matching, providers, research, semantic, shazam, spotify};
use audio::{Song, Tags};
#[tokio::test]
#[ignore = "real Groq search using explicitly selected manifest"]
async fn selected_research() {
    let source = std::env::var("ID3_TEST_MANIFEST").unwrap();
    let input: Vec<desktop::Report> =
        serde_json::from_slice(&std::fs::read(source).unwrap()).unwrap();
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "HK".into(),
        groq: true,
        lookup: true,
        ..Default::default()
    };
    let mut trials = vec![];
    for old in input {
        let s = old.song;
        assert!(audio::unchanged(&s));
        let trace = crate::research::run(&net, &client, &cfg, &s, &[]).await;
        match &trace {
            Ok(t) => println!(
                "{} {:?} {} {:?}",
                s.name,
                t.proposal,
                t.pages.len(),
                t.queries
            ),
            Err(e) => println!("{} {e}", s.name),
        }
        trials.push((s.name, trace));
        std::fs::write(
            "../design/search-trials.json",
            serde_json::to_vec_pretty(&trials).unwrap(),
        )
        .unwrap();
    }
    assert!(trials.iter().all(|(_, r)| r.is_ok()));
}
fn example() -> (Song, Candidate) {
    let tags = Tags {
        title: "新星".into(),
        artist: "樂隊".into(),
        album: "遠方".into(),
        ..Tags::default()
    };
    (
        Song {
            tags: tags.clone(),
            name: "新星.mp3".into(),
            duration: 200000,
            ..Song::default()
        },
        Candidate {
            source: "iTunes".into(),
            url: "a".into(),
            ms: 200900,
            album_id: "album".into(),
            tags: Tags {
                date: "2000-01-01".into(),
                track: "3/12".into(),
                disc: "1/1".into(),
                ..tags
            },
            ..Candidate::default()
        },
    )
}
#[test]
fn untagged_disordered() {
    let (mut song, c) = example();
    song.tags = Tags::default();
    song.name = "[320K] 开车听_新星-乐队.mp3".into();
    assert_eq!(hints(&song)[0], "新星 乐队");
    let r = decide(&song, vec![c]);
    assert_eq!(r.status, "partial");
    assert_eq!(r.tags.artist, "樂隊");
    assert!(r.tags.track.is_empty());
}
#[test]
fn title_only_needs_support() {
    let (mut s, c) = example();
    s.tags = Tags::default();
    assert_eq!(decide(&s, vec![c.clone()]).status, "unresolved");
    let mb = Candidate {
        source: "MusicBrainz".into(),
        url: "b".into(),
        ..c.clone()
    };
    assert_eq!(decide(&s, vec![c, mb]).status, "partial");
}
#[test]
fn version_and_duration() {
    let (mut s, mut c) = example();
    c.ms += 40000;
    assert_eq!(decide(&s, vec![c.clone()]).status, "unresolved");
    c.ms = s.duration;
    c.tags.title = "新星 (Live)".into();
    assert_eq!(decide(&s, vec![c.clone()]).status, "unresolved");
    s.tags.album = "2016 Concert".into();
    assert_eq!(decide(&s, vec![c]).tags.title, "新星 (Live)");
}
#[test]
fn conflicting_tag_cannot_authorize() {
    let (mut s, c) = example();
    s.tags.artist = "完全不同".into();
    assert!(decide(&s, vec![c]).tags.title.is_empty());
}
#[test]
fn preserve_shared_position() {
    let (s, c) = example();
    let mut other = c.clone();
    other.url = "b".into();
    other.tags.track = "3".into();
    other.tags.disc = "1".into();
    other.tags.date = "2025".into();
    let r = decide(&s, vec![c.clone(), other.clone()]);
    assert_eq!(r.tags.track, "3");
    assert_eq!(r.tags.date, "");
    other.tags.track = "4/12".into();
    assert!(decide(&s, vec![c, other]).tags.track.is_empty());
}
#[test]
fn storefront_date_is_not_album_date() {
    let (s, c) = example();
    let r = decide(&s, vec![c]);
    assert_eq!(r.status, "matched");
    assert!(r.tags.date.is_empty());
    assert_eq!(r.evidence[0].tags.date, "2000-01-01");
}
#[test]
fn cache_skips_provider_failure() {
    let db = desktop::cache(std::path::Path::new(":memory:")).unwrap();
    let mut r = Resolution::empty("partial", "ok");
    r.notes.push("MusicBrainz · HTTP 503".into());
    desktop::cache_save(&db, "a", &r);
    assert!(desktop::cache_read(&db, "a").is_none());
    r.notes.clear();
    desktop::cache_save(&db, "a", &r);
    assert_eq!(desktop::cache_read(&db, "a").unwrap().reason, "ok");
}
#[test]
fn export_formula_guard() {
    let (mut s, _) = example();
    s.tags.title = "=1+1".into();
    s.name = "@demo.mp3".into();
    let doc = desktop::csv_bytes(&[desktop::Report {
        song: s,
        result: None,
    }])
    .unwrap();
    let csv = String::from_utf8(doc).unwrap();
    assert!(csv.contains("'=1+1") && csv.contains("'@demo.mp3"));
}
#[test]
fn untrusted_endpoint() {
    let mut cfg = providers::Settings {
        country: "HK".into(),
        llm_base: "http://example.org/v1".into(),
        model: "demo".into(),
        ..Default::default()
    };
    assert!(cfg.validate().is_err());
    cfg.llm_base = "http://localhost:11434/v1".into();
    assert!(cfg.validate().is_ok());
}
fn sample_files() -> Vec<audio::Song> {
    audio::scan(
        vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()],
        false,
    )
    .0
}
#[test]
#[ignore = "requires original MP3 files"]
fn local_audio() {
    let files = sample_files();
    assert_eq!(files.len(), 16);
    for f in &files {
        println!(
            "{} {} {} {} {} {} {}",
            f.name, f.duration, f.tags.title, f.tags.artist, f.tags.track, f.version, f.error
        );
        assert!(audio::unchanged(f));
        assert!(f.error.is_empty() && f.duration > 180000 && f.issue == "曲号异常");
    }
    let fp = audio::fingerprint(std::path::Path::new(&files[0].path)).unwrap();
    assert!(fp.len() > 80);
    assert_eq!(
        fp,
        audio::fingerprint(std::path::Path::new(&files[0].path)).unwrap()
    );
    // Strip the leading ID3v2 block only in a disposable test copy.
    let original = std::fs::read(&files[0].path).unwrap();
    assert_eq!(&original[..3], b"ID3");
    let start = 10
        + original[6..10]
            .iter()
            .fold(0usize, |n, b| (n << 7) + usize::from(*b));
    let dir = std::env::temp_dir().join(format!(
        "id3-read-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let copy = dir.join("[320K] 开车听_一絲不掛-陳奕迅.mp3");
    std::fs::write(&copy, &original[start..]).unwrap();
    let untagged = audio::scan(vec![copy.clone(), dir.clone()], false).0;
    let copy_fp = audio::fingerprint(&copy);
    std::fs::remove_file(copy).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert_eq!(untagged.len(), 1);
    let s = &untagged[0];
    assert!(s.error.is_empty() && s.version.is_empty() && s.tags == Tags::default());
    assert_eq!(s.duration, files[0].duration);
    assert_eq!(copy_fp.unwrap(), fp);
    assert_eq!(hints(s)[0], "一絲不掛 陳奕迅");
}
#[tokio::test]
#[ignore = "live, rate-limited music catalogues"]
async fn live_library() {
    use futures::{stream, StreamExt};
    let net = providers::Network::default();
    let cfg = providers::Settings {
        country: "HK".into(),
        ..Default::default()
    };
    let client = providers::client().unwrap();
    let reports: Vec<_> = stream::iter(sample_files())
        .map(|song| {
            let (net, cfg, client) = (&net, &cfg, &client);
            async move {
                let result = net.resolve(client, &song, cfg).await;
                println!(
                    "{} | {} | {} {} | {} | {:?}",
                    song.name,
                    result.status,
                    result.tags.album,
                    result.tags.track,
                    result.reason,
                    result.notes
                );
                desktop::Report {
                    song,
                    result: Some(result),
                }
            }
        })
        .buffered(3)
        .collect()
        .await;
    let report_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../design");
    std::fs::write(
        report_dir.join("live-results.json"),
        serde_json::to_vec_pretty(&reports).unwrap(),
    )
    .unwrap();
    std::fs::write(
        report_dir.join("live-results.csv"),
        desktop::csv_bytes(&reports).unwrap(),
    )
    .unwrap();
    assert!(reports
        .iter()
        .any(|r| !r.result.as_ref().unwrap().tags.title.is_empty()));
}

#[tokio::test]
#[ignore = "explicit manifest; sends metadata to live services"]
async fn selected_batch() {
    use futures::{stream, StreamExt};
    let src = std::env::var("ID3_TEST_MANIFEST").unwrap();
    let selected: Vec<desktop::Report> =
        serde_json::from_slice(&std::fs::read(src).unwrap()).unwrap();
    let (files, skipped) = audio::scan(
        selected
            .iter()
            .map(|r| r.song.path.clone().into())
            .collect(),
        false,
    );
    assert_eq!(skipped, 0);
    assert_eq!(files.len(), selected.len());
    let net = providers::Network::default();
    let cfg = providers::Settings {
        country: "HK".into(),
        groq: true,
        lookup: true,
        ..Default::default()
    };
    cfg.validate().unwrap();
    let client = providers::client().unwrap();
    let start = std::time::Instant::now();
    let mut reports = vec![];
    let mut work = stream::iter(files)
        .map(|song| {
            let (net, cfg, client) = (&net, &cfg, &client);
            async move {
                assert!(song.error.is_empty() && audio::unchanged(&song));
                let r = net.resolve(client, &song, cfg).await;
                assert!(audio::unchanged(&song));
                desktop::Report {
                    song,
                    result: Some(r),
                }
            }
        })
        .buffered(3);
    while let Some(row) = work.next().await {
        let r = row.result.as_ref().unwrap();
        println!(
            "{} | {} / {} | {} | {:?}",
            row.song.name, r.tags.title, r.tags.artist, r.reason, r.notes
        );
        reports.push(row);
        std::fs::write(
            "../design/v03-batch.json",
            serde_json::to_vec_pretty(&reports).unwrap(),
        )
        .unwrap();
    }
    println!("{} files in {:?}.", reports.len(), start.elapsed());
    std::fs::write(
        "../design/v03-batch.csv",
        desktop::csv_bytes(&reports).unwrap(),
    )
    .unwrap();
    assert!(reports.iter().all(|v| v
        .result
        .as_ref()
        .unwrap()
        .research
        .as_ref()
        .is_some_and(|t| !t.queries.is_empty() && !t.pages.is_empty())));
    assert!(reports.iter().all(
        |v| v
            .result
            .as_ref()
            .unwrap()
            .fingerprint
            .as_ref()
            .is_some_and(|p| matches!(
                p.status.as_str(),
                "candidates" | "no_supported_recording" | "no_match"
            ) && !p.sha256.is_empty())
    ));
}

#[tokio::test]
#[ignore = "explicit manifest and live AcoustID application key"]
async fn selected_fingerprints() {
    let source = std::env::var("ID3_TEST_MANIFEST").unwrap();
    let files: Vec<desktop::Report> =
        serde_json::from_slice(&std::fs::read(source).unwrap()).unwrap();
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        lookup: true,
        ..Default::default()
    };
    assert!(!cfg.app_key().is_empty());
    let mut reports = vec![];
    for row in files {
        assert!(audio::unchanged(&row.song));
        let mut fp = providers::PrintTrace::default();
        let result = net.acoustic(&client, &row.song, &cfg, &mut fp).await;
        println!(
            "{} | {:?} {} {:?} {:?}",
            row.song.name,
            fp.top_score,
            fp.matches,
            result.as_ref().map(|v| v.len()),
            result
                .as_ref()
                .ok()
                .and_then(|v| v.first())
                .map(|c| &c.tags.title)
        );
        reports.push((row.song.name, fp, result));
    }
    std::fs::write(
        "../design/acoustid-trials.json",
        serde_json::to_vec_pretty(&reports).unwrap(),
    )
    .unwrap();
    assert!(reports
        .iter()
        .all(|(_, fp, r)| r.is_ok() && !fp.sha256.is_empty()));
}

#[test]
fn cache_key_isolates_shazam_settings_and_skips_shazam_errors() {
    let (s, _) = example();
    let mut cfg = providers::Settings {
        country: "HK".into(),
        shazam: true,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    let k_on = desktop::cache_key(&s, &cfg);
    cfg.shazam = false;
    assert_ne!(k_on, desktop::cache_key(&s, &cfg));
    cfg.shazam = true;
    cfg.shazam_seconds = 10;
    assert_ne!(k_on, desktop::cache_key(&s, &cfg));
    cfg.shazam_seconds = 12;
    cfg.shazam_windows = 1;
    assert_ne!(k_on, desktop::cache_key(&s, &cfg));
    cfg.shazam_windows = 3;
    cfg.shazam_max_skew = 0.001;
    assert_ne!(k_on, desktop::cache_key(&s, &cfg));
    cfg.shazam_max_skew = 0.005;
    cfg.shazam_proxy = "http://127.0.0.1:7890".into();
    assert_ne!(k_on, desktop::cache_key(&s, &cfg));

    // Cache must NOT persist results when Shazam encountered transient error or rate limit,
    // and MUST persist clean Shazam + adjudication notes.
    let db = desktop::cache(std::path::Path::new(":memory:")).unwrap();
    let mut r = Resolution::empty("partial", "ok");
    r.shazam = Some(crate::shazam::Trace {
        status: "rate_limited".into(),
        error: "429".into(),
        ..Default::default()
    });
    r.notes.push("ShazamIO-Rust · 触发限流".into());
    desktop::cache_save(&db, "k1", &r);
    assert!(desktop::cache_read(&db, "k1").is_none());

    r.shazam = Some(crate::shazam::Trace {
        status: "matched".into(),
        track_key: "12345".into(),
        ..Default::default()
    });
    r.notes = vec![
        "iTunes · 2 条候选".into(),
        "ShazamIO-Rust · 命中测试曲目".into(),
        "裁决 · winner=consensus · agreement=agree · deterministic_rules".into(),
    ];
    desktop::cache_save(&db, "k1", &r);
    assert!(desktop::cache_read(&db, "k1").is_some());
}

#[test]
fn settings_validation_checks_shazam_options() {
    let base = providers::Settings {
        country: "HK".into(),
        shazam: true,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    assert!(base.validate().is_ok());

    let mut bad = base.clone();
    bad.shazam_seconds = 0;
    assert!(bad.validate().is_err());

    let mut bad = base.clone();
    bad.shazam_windows = 6;
    assert!(bad.validate().is_err());

    let mut bad = base.clone();
    bad.shazam_max_skew = -0.01;
    assert!(bad.validate().is_err());

    let mut bad = base.clone();
    bad.shazam_proxy = "ftp://bad.example".into();
    assert!(bad.validate().is_err());

    let mut ok_proxy = base;
    ok_proxy.shazam_proxy = "http://127.0.0.1:7890".into();
    assert!(ok_proxy.validate().is_ok());
}

#[test]
fn csv_export_includes_adjudication_and_shazam_columns_safely() {
    let (s, _) = example();
    let mut r = Resolution::empty("matched", "双路径一致");
    r.shazam = Some(crate::shazam::Trace {
        status: "matched".into(),
        track_key: "53982678".into(),
        windows_probed: 2,
        consensus_votes: 2,
        signature_ms: 12000,
        time_skew: 0.00012,
        frequency_skew: -0.00008,
        url: "https://www.shazam.com/track/53982678".into(),
        isrc: "US1234567890".into(),
        genre: "Pop".into(),
        error: "=CMD()".into(),
        ..Default::default()
    });
    r.adjudication = Some(crate::adjudicate::Adjudication {
        winner: "consensus".into(),
        agreement: "agree".into(),
        strategy: "deterministic_rules".into(),
        summary: "双路径一致".into(),
        schemes: vec![
            crate::adjudicate::RecognitionScheme {
                path_id: "primary".into(),
                status: "matched".into(),
                tags: Tags {
                    title: "新星".into(),
                    artist: "樂隊".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            crate::adjudicate::RecognitionScheme {
                path_id: "shazam_rust".into(),
                status: "partial".into(),
                tags: Tags {
                    title: "新星".into(),
                    artist: "樂隊".into(),
                    ..Default::default()
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let doc = desktop::csv_bytes(&[desktop::Report {
        song: s,
        result: Some(r),
    }])
    .unwrap();
    let csv = String::from_utf8(doc).unwrap();
    assert!(csv.contains("裁决胜出路径"));
    assert!(csv.contains("Shazam Track Key"));
    assert!(csv.contains("53982678"));
    assert!(csv.contains("US1234567890"));
    assert!(csv.contains("'=CMD()"));
}

#[tokio::test]
async fn shazam_path_preflight_skips_disabled_and_short() {
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let mut cfg = providers::Settings {
        country: "HK".into(),
        shazam: false,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    let (mut song, _) = example();

    let disabled = crate::shazam::run_recognition_path(&net, &client, &cfg, &song).await;
    assert_eq!(disabled.trace.status, "disabled");
    assert_eq!(disabled.scheme.status, "disabled");

    cfg.shazam = true;
    song.duration = 2000;
    let short = crate::shazam::run_recognition_path(&net, &client, &cfg, &song).await;
    assert_eq!(short.trace.status, "skipped_short");
    assert_eq!(short.scheme.status, "skipped");
}

#[test]
fn shazam_path_guards_long_mix_version_conflict_and_short_excerpt() {
    // 1. Long mix (>= 10 min) where Shazam matches a 3-minute song -> rejected as multi_track_mix.
    let long_mix = Song {
        name: "DJ Mix Episode 100.mp3".into(),
        duration: 7_200_000,
        ..Default::default()
    };
    let trace = crate::shazam::Trace {
        status: "matched".into(),
        track_key: "111".into(),
        title: "Random Single".into(),
        artist: "DJ A".into(),
        url: "https://www.shazam.com/track/111".into(),
        consensus_votes: 1,
        ..Default::default()
    };
    let cat = vec![Candidate {
        source: "iTunes".into(),
        tags: Tags {
            title: "Random Single".into(),
            artist: "DJ A".into(),
            ..Default::default()
        },
        ms: 210_000,
        ..Default::default()
    }];
    let out = crate::shazam::evaluate_shazam_outcome(&long_mix, trace, cat, vec![]);
    assert_eq!(out.trace.status, "multi_track_mix");
    assert_eq!(out.scheme.status, "unresolved");

    // 2. Explicit local "(Live)" cue rejects studio Shazam hit.
    let live_song = Song {
        name: "Starlight (Live).mp3".into(),
        duration: 240_000,
        ..Default::default()
    };
    let studio_trace = crate::shazam::Trace {
        status: "matched".into(),
        track_key: "222".into(),
        title: "Starlight".into(),
        artist: "Band".into(),
        url: "https://www.shazam.com/track/222".into(),
        ..Default::default()
    };
    let out_live = crate::shazam::evaluate_shazam_outcome(&live_song, studio_trace, vec![], vec![]);
    assert_eq!(out_live.scheme.status, "unresolved");

    // 3. Short music excerpt (< 45s) with clean acoustic Shazam hit -> valid partial recording candidate.
    let clip = Song {
        name: "clip.mp3".into(),
        duration: 29_800,
        ..Default::default()
    };
    let clip_trace = crate::shazam::Trace {
        status: "matched".into(),
        track_key: "333".into(),
        title: "Short Cue".into(),
        artist: "Composer X".into(),
        isrc: "USABC2400001".into(),
        genre: "Electronic".into(),
        time_skew: 0.0002,
        frequency_skew: -0.0001,
        consensus_votes: 2,
        url: "https://www.shazam.com/track/333".into(),
        ..Default::default()
    };
    let out_clip = crate::shazam::evaluate_shazam_outcome(&clip, clip_trace, vec![], vec![]);
    assert_eq!(out_clip.scheme.status, "partial");
    assert_eq!(out_clip.scheme.tags.title, "Short Cue");
    assert_eq!(out_clip.scheme.tags.isrc, "USABC2400001");
    assert!(out_clip.scheme.tags.track.is_empty());

    // 4. Short uncorroborated clip with single-window high skew (> 0.0015) -> conservative unresolved.
    let noisy_clip_trace = crate::shazam::Trace {
        status: "matched".into(),
        track_key: "334".into(),
        title: "Unrelated Song".into(),
        artist: "Someone".into(),
        time_skew: -0.00354,
        frequency_skew: 0.0004,
        consensus_votes: 1,
        url: "https://www.shazam.com/track/334".into(),
        ..Default::default()
    };
    let out_noisy = crate::shazam::evaluate_shazam_outcome(&clip, noisy_clip_trace, vec![], vec![]);
    assert_eq!(out_noisy.scheme.status, "unresolved");
    assert_eq!(out_noisy.pool[0].rank, 0);

    // 5. Cross-script bilingual artist alias (e.g. localized local artist vs romanized Shazam artist)
    //    with matching title and duration-verified catalog -> accepted and keeps localized artist + ISRC.
    let cn_song = Song {
        name: "新星.mp3".into(),
        duration: 240_000,
        tags: Tags {
            title: "新星".into(),
            artist: "張三".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let cn_trace = crate::shazam::Trace {
        status: "matched".into(),
        track_key: "555".into(),
        title: "新星".into(),
        artist: "San Zhang".into(),
        isrc: "HK0002400001".into(),
        genre: "Cantopop/HK-Pop".into(),
        time_skew: 0.0001,
        consensus_votes: 1,
        url: "https://www.shazam.com/track/555".into(),
        ..Default::default()
    };
    let cn_cat = vec![Candidate {
        source: "iTunes".into(),
        tags: Tags {
            title: "新星".into(),
            artist: "張三".into(),
            album: "測試專輯".into(),
            track: "1/8".into(),
            disc: "1/1".into(),
            ..Default::default()
        },
        album_id: "alb-1".into(),
        ms: 240_200,
        url: "https://music.apple.com/hk/album/1".into(),
        ..Default::default()
    }];
    let out_cn = crate::shazam::evaluate_shazam_outcome(&cn_song, cn_trace, cn_cat, vec![]);
    assert_eq!(out_cn.scheme.status, "partial");
    assert_eq!(out_cn.scheme.tags.artist, "張三");
    assert_eq!(out_cn.scheme.tags.isrc, "HK0002400001");
}

#[tokio::test]
async fn agent_adjudication_handles_consensus_single_path_and_conflicts() {
    use crate::adjudicate::{adjudicate, PrimaryPathOutcome, RecognitionScheme};

    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "HK".into(),
        shazam: true,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    let (song, cand) = example();

    // Case 1: Both paths agree -> consensus & safe enrichment of ISRC/genre from Shazam.
    let p_res = decide(&song, vec![cand.clone()]);
    let p_out = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            label: "主多模态路径".into(),
            status: p_res.status.clone(),
            confidence: 92,
            evidence_tier: 4,
            tags: p_res.tags.clone(),
            reason: p_res.reason.clone(),
            evidence_count: p_res.evidence.len(),
            top_url: cand.url.clone(),
            notes: vec![],
        },
        resolution: p_res,
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_out = crate::shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "Rust ShazamIO 路径".into(),
            status: "partial".into(),
            confidence: 88,
            evidence_tier: 4,
            tags: Tags {
                title: "新星".into(),
                artist: "樂隊".into(),
                isrc: "HK0012300001".into(),
                genre: "Pop".into(),
                ..Default::default()
            },
            reason: "ShazamIO-Rust 声纹命中".into(),
            evidence_count: 1,
            top_url: "https://www.shazam.com/track/99".into(),
            notes: vec![],
        },
        trace: crate::shazam::Trace {
            status: "matched".into(),
            track_key: "99".into(),
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };
    let merged = adjudicate(&net, &client, &cfg, &song, p_out, s_out).await;
    assert_eq!(merged.status, "matched");
    assert_eq!(merged.tags.isrc, "HK0012300001");
    assert_eq!(merged.tags.genre, "Pop");
    assert_eq!(merged.tags.track, "3/12");
    assert_eq!(merged.adjudication.as_ref().unwrap().winner, "consensus");
    assert_eq!(merged.adjudication.as_ref().unwrap().schemes.len(), 2);

    // Case 2: Primary works while Shazam path errors/rate-limits -> failure isolated, primary wins.
    let p_res2 = decide(&song, vec![cand.clone()]);
    let p_out2 = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            status: p_res2.status.clone(),
            confidence: 90,
            evidence_tier: 3,
            tags: p_res2.tags.clone(),
            reason: p_res2.reason.clone(),
            ..Default::default()
        },
        resolution: p_res2,
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_fail = crate::shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            status: "failed".into(),
            reason: "429".into(),
            ..Default::default()
        },
        trace: crate::shazam::Trace {
            status: "rate_limited".into(),
            error: "429".into(),
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };
    let isolated = adjudicate(&net, &client, &cfg, &song, p_out2, s_fail).await;
    assert_eq!(isolated.status, "matched");
    assert_eq!(isolated.adjudication.as_ref().unwrap().winner, "primary");
    assert_eq!(isolated.shazam.as_ref().unwrap().status, "rate_limited");

    // Case 3: Primary unresolved, Shazam path succeeds -> Shazam wins.
    let p_empty = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            status: "unresolved".into(),
            reason: "无目录命中".into(),
            ..Default::default()
        },
        resolution: Resolution::empty("unresolved", "无目录命中"),
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_win = crate::shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            status: "partial".into(),
            confidence: 86,
            evidence_tier: 4,
            tags: Tags {
                title: "Hidden Track".into(),
                artist: "Artist Z".into(),
                ..Default::default()
            },
            reason: "ShazamIO-Rust 命中".into(),
            ..Default::default()
        },
        trace: crate::shazam::Trace {
            status: "matched".into(),
            track_key: "777".into(),
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };
    let adopted = adjudicate(&net, &client, &cfg, &song, p_empty, s_win).await;
    assert_eq!(adopted.status, "partial");
    assert_eq!(adopted.tags.title, "Hidden Track");
    assert_eq!(adopted.adjudication.as_ref().unwrap().winner, "shazam_rust");

    // Case 4: Close irreconcilable conflict (no LLM) -> conservative unresolved preserving both schemes.
    let mut s_untagged = Song {
        name: "unknown.mp3".into(),
        duration: 200_000,
        ..Default::default()
    };
    s_untagged.tags = Tags::default();
    let p_c = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            status: "partial".into(),
            confidence: 82,
            evidence_tier: 3,
            tags: Tags {
                title: "Song Alpha".into(),
                artist: "Artist A".into(),
                ..Default::default()
            },
            reason: "路径 1".into(),
            ..Default::default()
        },
        resolution: Resolution::empty("partial", "路径 1"),
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_c = crate::shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            status: "partial".into(),
            confidence: 80,
            evidence_tier: 3,
            tags: Tags {
                title: "Song Beta".into(),
                artist: "Artist B".into(),
                ..Default::default()
            },
            reason: "路径 2".into(),
            ..Default::default()
        },
        trace: crate::shazam::Trace {
            status: "matched".into(),
            track_key: "888".into(),
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };
    let conflicted = adjudicate(&net, &client, &cfg, &s_untagged, p_c, s_c).await;
    assert_eq!(conflicted.status, "unresolved");
    assert_eq!(
        conflicted.adjudication.as_ref().unwrap().agreement,
        "conflict_unresolved"
    );
    assert_eq!(conflicted.adjudication.as_ref().unwrap().schemes.len(), 2);
}

#[tokio::test]
async fn agent_adjudication_uses_constrained_llm_on_close_conflict() {
    use crate::adjudicate::{adjudicate, PrimaryPathOutcome, RecognitionScheme};
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        let mut all = String::new();
        let mut buf = [0u8; 8192];
        while !all.contains("scheme_shazam_rust") {
            let n = socket.read(&mut buf).unwrap();
            assert_ne!(n, 0);
            all.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(!all.contains("secret-folder"));
        let reply = serde_json::json!({
            "id": "adj-req-42",
            "choices": [{"message": {"content": r#"{"winner":"shazam_rust","reason":"Shazam 声纹偏斜极低且双窗口一致"}"#}}]
        })
        .to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            reply.len(),
            reply
        )
        .unwrap();
    });

    let cfg = providers::Settings {
        country: "HK".into(),
        llm_base: format!("http://{addr}/v1"),
        model: "mock-judge".into(),
        shazam: true,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .unwrap();
    let net = providers::Network::default();
    let song = Song {
        name: "mystery.mp3".into(),
        path: "C:/secret-folder/mystery.mp3".into(),
        duration: 210_000,
        ..Default::default()
    };
    let p_c = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            status: "partial".into(),
            confidence: 80,
            evidence_tier: 3,
            tags: Tags {
                title: "Candidate One".into(),
                artist: "Artist One".into(),
                ..Default::default()
            },
            reason: "目录匹配".into(),
            ..Default::default()
        },
        resolution: Resolution::empty("partial", "目录匹配"),
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_c = crate::shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            status: "partial".into(),
            confidence: 82,
            evidence_tier: 3,
            tags: Tags {
                title: "Candidate Two".into(),
                artist: "Artist Two".into(),
                ..Default::default()
            },
            reason: "Shazam 双窗口命中".into(),
            ..Default::default()
        },
        trace: crate::shazam::Trace {
            status: "matched".into(),
            track_key: "444".into(),
            consensus_votes: 2,
            windows_probed: 2,
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };

    let res = adjudicate(&net, &client, &cfg, &song, p_c, s_c).await;
    server.join().unwrap();
    assert_eq!(res.status, "partial");
    assert_eq!(res.tags.title, "Candidate Two");
    let adj = res.adjudication.unwrap();
    assert_eq!(adj.winner, "shazam_rust");
    assert_eq!(adj.strategy, "llm_agent_verified");
    assert!(adj.llm_used);
    assert_eq!(adj.llm_request_id, "adj-req-42");
}

#[tokio::test]
async fn shazam_path_fault_injection_records_structured_rate_limit_without_panicking() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        let mut buf = [0u8; 8192];
        let _ = socket.read(&mut buf);
        let resp = "HTTP/1.1 429 Too Many Requests\r\nContent-Type: text/plain\r\nRetry-After: 99\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = socket.write_all(resp.as_bytes());
    });

    let probe = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../third_party/shazamio-core-rust/tests/data/probe.flac");
    let song = Song {
        name: "probe.flac".into(),
        path: probe.to_string_lossy().into_owned(),
        duration: 8_000,
        ..Default::default()
    };
    let cfg = providers::Settings {
        country: "GB".into(),
        shazam: true,
        shazam_seconds: 4,
        shazam_windows: 2,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .unwrap();
    let mut net = providers::Network::default();
    net.shazam_http = std::sync::Arc::new(shazamio_rust::ShazamHttpClient::with_client(
        client.clone(),
        shazamio_rust::RetryOptions::fast_for_tests(1),
    ));

    let out = crate::shazam::run_recognition_path_with_endpoints(
        &net,
        &client,
        &cfg,
        &song,
        shazamio_rust::Endpoints::with_base(&format!("http://{addr}")),
        false,
    )
    .await;
    server.join().unwrap();
    assert_eq!(out.trace.status, "rate_limited");
    assert_eq!(out.trace.error_kind, "rate_limited");
    assert!(!out.trace.error.is_empty());
    assert_eq!(out.scheme.status, "failed");
    assert_eq!(out.trace.windows.len(), 1);
    assert_eq!(out.trace.windows[0].status, "rate_limited");
}

#[tokio::test]
#[ignore = "real dual-path (Primary + ShazamIO-Rust) live batch against explicit manifest"]
async fn selected_dual_path() {
    use futures::{stream, StreamExt};
    let src = std::env::var("ID3_TEST_MANIFEST")
        .unwrap_or_else(|_| "../design/ID3-1797476064.json".into());
    let selected: Vec<desktop::Report> =
        serde_json::from_slice(&std::fs::read(src).unwrap()).unwrap();
    let (files, skipped) = audio::scan(
        selected
            .iter()
            .map(|r| r.song.path.clone().into())
            .collect(),
        false,
    );
    assert_eq!(skipped, 0);
    assert_eq!(files.len(), selected.len());
    let net = providers::Network::default();
    let cfg = providers::Settings {
        country: "HK".into(),
        groq: std::env::var("GROQ_API_KEY").is_ok_and(|s| !s.trim().is_empty()),
        lookup: true,
        shazam: true,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    cfg.validate().unwrap();
    let client = providers::client().unwrap();
    let start = std::time::Instant::now();
    let mut reports = vec![];
    let mut work = stream::iter(files)
        .map(|song| {
            let (net, cfg, client) = (&net, &cfg, &client);
            async move {
                assert!(song.error.is_empty() && audio::unchanged(&song));
                let r = net.resolve(client, &song, cfg).await;
                assert!(audio::unchanged(&song));
                desktop::Report {
                    song,
                    result: Some(r),
                }
            }
        })
        .buffered(2);
    while let Some(row) = work.next().await {
        let r = row.result.as_ref().unwrap();
        let sh = r.shazam.as_ref();
        let adj = r.adjudication.as_ref();
        println!(
            "{} | final={} ({} / {}) | shazam={} ({} / {}, key={}, skew={:.5}) | winner={} ({})",
            row.song.name,
            r.status,
            r.tags.title,
            r.tags.artist,
            sh.map_or("none", |x| x.status.as_str()),
            sh.map_or("", |x| x.title.as_str()),
            sh.map_or("", |x| x.artist.as_str()),
            sh.map_or("", |x| x.track_key.as_str()),
            sh.map_or(0.0, |x| x.time_skew.abs().max(x.frequency_skew.abs())),
            adj.map_or("", |x| x.winner.as_str()),
            adj.map_or("", |x| x.agreement.as_str()),
        );
        reports.push(row);
    }
    println!("{} files in {:?}.", reports.len(), start.elapsed());
    std::fs::write(
        "../design/shazam-dual-path-batch.json",
        serde_json::to_vec_pretty(&reports).unwrap(),
    )
    .unwrap();
    std::fs::write(
        "../design/shazam-dual-path-batch.csv",
        desktop::csv_bytes(&reports).unwrap(),
    )
    .unwrap();
    assert!(reports.iter().all(|v| {
        let r = v.result.as_ref().unwrap();
        r.shazam.is_some() && r.adjudication.as_ref().is_some_and(|a| a.schemes.len() == 2)
    }));
}

#[tokio::test]
#[ignore = "live ShazamIO-Rust dual-path test on local workspace MP3 samples"]
async fn live_dual_path_samples() {
    let files = sample_files();
    assert!(!files.is_empty());
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "HK".into(),
        groq: false,
        lookup: false,
        shazam: true,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        ..Default::default()
    };
    cfg.validate().unwrap();
    let mut reports = vec![];
    for song in files.into_iter().take(4) {
        assert!(audio::unchanged(&song));
        let r = net.resolve(&client, &song, &cfg).await;
        assert!(audio::unchanged(&song));
        let sh = r.shazam.as_ref().unwrap();
        let adj = r.adjudication.as_ref().unwrap();
        println!(
            "{} | final={} ({} - {} / {} [{}]) | shazam={} ({} - {}, key={}, isrc={}, genre={}) | winner={} ({})",
            song.name,
            r.status,
            r.tags.title,
            r.tags.artist,
            r.tags.album,
            r.tags.track,
            sh.status,
            sh.title,
            sh.artist,
            sh.track_key,
            sh.isrc,
            sh.genre,
            adj.winner,
            adj.agreement
        );
        reports.push(desktop::Report {
            song,
            result: Some(r),
        });
    }
    std::fs::write(
        "../design/shazam-samples-live.json",
        serde_json::to_vec_pretty(&reports).unwrap(),
    )
    .unwrap();
    assert!(reports
        .iter()
        .any(|r| r.result.as_ref().unwrap().shazam.as_ref().unwrap().status == "matched"));
}

#[test]
fn atomic_id3_writeback_roundtrip_writes_all_extended_frames_cover_and_lyrics() {
    use std::time::{SystemTime, UNIX_EPOCH};

    // Build a minimal valid MPEG-1 Layer III 128kbps 44.1kHz stereo stream (40 frames, ~1.04s) + legacy ID3v1 tail
    let mut mp3_bytes = Vec::new();
    let frame_len = 417usize;
    for _ in 0..40 {
        let mut frame = vec![0u8; frame_len];
        frame[0] = 0xFF;
        frame[1] = 0xFB; // MPEG1 Layer3 no-CRC
        frame[2] = 0x90; // 128kbps, 44100Hz, no-pad
        frame[3] = 0x00; // Stereo
        mp3_bytes.extend_from_slice(&frame);
    }
    // Append a 128-byte ID3v1 tag at the end to verify writeback strips legacy truncated ID3v1
    let mut id3v1 = vec![0u8; 128];
    id3v1[0..3].copy_from_slice(b"TAG");
    id3v1[3..11].copy_from_slice(b"OldTitle");
    mp3_bytes.extend_from_slice(&id3v1);

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!("id3_agent_test_{nonce}"));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let mp3_path = tmp_dir.join("roundtrip_test.mp3");
    std::fs::write(&mp3_path, &mp3_bytes).unwrap();

    let before = audio::scan_one(&mp3_path).unwrap();
    assert!(before.error.is_empty(), "scan_one failed: {}", before.error);
    assert!(before.has_id3v1);
    let orig_logical_id = before.id.clone();
    let orig_stamp = before.stamp.clone();

    // Minimal valid 1x1 RGB PNG image
    let png_1x1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    let full_tags = Tags {
        title: "一絲不掛".into(),
        subtitle: "Studio Master".into(),
        artist: "陳奕迅".into(),
        album: "Time Flies".into(),
        album_artist: "陳奕迅".into(),
        track: "3/6".into(),
        disc: "1/1".into(),
        date: "2010-03-12".into(),
        original_date: "2010".into(),
        genre: "Cantopop".into(),
        composer: "Christopher Chak".into(),
        lyricist: "林夕".into(),
        publisher: "Cinepoly Records".into(),
        copyright: "2010 Universal Music Hong Kong".into(),
        bpm: "76".into(),
        initial_key: "Cm".into(),
        language: "yue".into(),
        media_format: "CD".into(),
        compilation: "0".into(),
        encoded_by: "LAME 3.100".into(),
        comment: "Auto-enriched by ID3 Agent".into(),
        isrc: "HKUM71000261".into(),
        barcode: "0602527348124".into(),
        catalog_number: "8899022".into(),
        release_country: "HK".into(),
        release_type: "EP".into(),
        mb_recording_id: "e958aac9-4f24-3077-96de-117ec44d4dbb".into(),
        mb_release_id: "a1111111-2222-3333-4444-555555555555".into(),
        mb_release_group_id: "b1111111-2222-3333-4444-555555555555".into(),
        mb_artist_id: "c1111111-2222-3333-4444-555555555555".into(),
        acoustid_id: "d1111111-2222-3333-4444-555555555555".into(),
        shazam_key: "51971125".into(),
        lyrics: "[00:15.20] 分手時內疚的你一轉臉\n[00:21.80] 為日後不想有甚麼牽連".into(),
        ..Default::default()
    };

    let receipt = audio::write_tags_atomic(&mp3_path, &full_tags, Some(png_1x1), true, 30).unwrap();
    assert!(receipt.written);
    assert_eq!(receipt.id3_version, "2.3");
    assert!(receipt.cover_written);
    assert!(receipt.lyrics_written);
    assert!(receipt.frames_written >= 25);

    let after = audio::scan_one(&mp3_path).unwrap();
    assert!(after.error.is_empty());
    assert_eq!(after.id, orig_logical_id, "logical path ID must stay stable");
    assert_ne!(after.stamp, orig_stamp, "physical file stamp must reflect write");
    assert!(!after.has_id3v1, "legacy truncated ID3v1 must be stripped");
    assert_eq!(after.version, "2.3");
    assert_eq!(after.tags.title, "一絲不掛");
    assert_eq!(after.tags.artist, "陳奕迅");
    assert_eq!(after.tags.album, "Time Flies");
    assert_eq!(after.tags.track, "3/6");
    assert_eq!(after.tags.isrc, "HKUM71000261");
    assert_eq!(after.tags.composer, "Christopher Chak");
    assert_eq!(after.tags.lyricist, "林夕");
    assert_eq!(after.tags.publisher, "Cinepoly Records");
    assert_eq!(after.tags.barcode, "0602527348124");
    assert_eq!(after.tags.mb_recording_id, "e958aac9-4f24-3077-96de-117ec44d4dbb");
    assert_eq!(after.tags.mb_release_id, "a1111111-2222-3333-4444-555555555555");
    assert_eq!(after.tags.shazam_key, "51971125");
    assert!(after.tags.lyrics.contains("分手時內疚的你一轉臉"));
    assert!(after.cover.present);
    assert_eq!(after.cover.width, 1);
    assert_eq!(after.cover.height, 1);
    assert_eq!(after.cover.mime, "image/png");
    assert!(after.cover.data_url.starts_with("data:image/png;base64,"));
    assert!(after.raw_frames.iter().any(|f| f.id == "APIC"));
    assert!(after.raw_frames.iter().any(|f| f.id == "USLT"));
    assert!(after.raw_frames.iter().any(|f| f.id == "UFID"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn release_distance_prefers_studio_album_and_folder_cluster_over_compilation() {
    let song = Song {
        name: "03 Track.mp3".into(),
        path: "C:/Music/AlbumX/03 Track.mp3".into(),
        duration: 240_000,
        ..Default::default()
    };
    let studio = Candidate {
        source: "MusicBrainz".into(),
        recording: "e958aac9-4f24-3077-96de-117ec44d4dbb".into(),
        album_id: "rel-studio".into(),
        ms: 240_100,
        tags: Tags {
            title: "Track".into(),
            artist: "Band".into(),
            album: "AlbumX".into(),
            track: "3/10".into(),
            release_type: "Album".into(),
            release_country: "HK".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let compilation = Candidate {
        source: "MusicBrainz".into(),
        recording: "e958aac9-4f24-3077-96de-117ec44d4dbb".into(),
        album_id: "rel-comp".into(),
        ms: 240_100,
        tags: Tags {
            title: "Track".into(),
            artist: "Band".into(),
            album: "Greatest Hits".into(),
            track: "14/30".into(),
            release_type: "Compilation".into(),
            compilation: "1".into(),
            release_country: "US".into(),
            ..Default::default()
        },
        ..Default::default()
    };

    let d_studio = crate::enrich::compute_release_distance(
        &song,
        &studio,
        "Track",
        "Band",
        "e958aac9-4f24-3077-96de-117ec44d4dbb",
        "",
        "HK",
        Some("AlbumX"),
        10,
        2,
    );
    let d_comp = crate::enrich::compute_release_distance(
        &song,
        &compilation,
        "Track",
        "Band",
        "e958aac9-4f24-3077-96de-117ec44d4dbb",
        "",
        "HK",
        Some("AlbumX"),
        10,
        0,
    );
    assert!(
        d_studio + 0.15 < d_comp,
        "studio distance {d_studio} should strongly beat compilation distance {d_comp}"
    );
}

fn minimal_png_bytes(fill: u8) -> Vec<u8> {
    // Valid 1x1 PNG header + minimal signature bytes readable by lofty::Picture::from_reader
    // (lofty inspects PNG magic + IHDR dimensions).
    let mut png = vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
        0x00, 0x00, 0x00, 0x0D, // IHDR length = 13
        b'I', b'H', b'D', b'R', // IHDR
        0x00, 0x00, 0x00, 0x01, // width = 1
        0x00, 0x00, 0x00, 0x01, // height = 1
        0x08, 0x02, 0x00, 0x00, 0x00, // 8-bit RGB
        0x90, 0x77, 0x53, 0xDE, // CRC
        0x00, 0x00, 0x00, 0x01, // dummy data chunk
        b't', b'E', b'X', b't', fill, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
    ];
    png[37] = b't';
    png
}

#[tokio::test]
async fn rejected_shazam_does_not_poison_enrichment_or_isrc() {
    let song = audio::Song {
        id: "song-1".into(),
        name: "岁月如歌.mp3".into(),
        duration: 210_000,
        ..Default::default()
    };
    let mut res = matching::Resolution {
        status: "matched".into(),
        tags: audio::Tags {
            title: "岁月如歌".into(),
            artist: "陈奕迅".into(),
            album: "Live For Today".into(),
            track: "5/11".into(),
            date: "2003".into(),
            ..Default::default()
        },
        shazam: Some(shazam::Trace {
            status: "matched".into(),
            title: "兄妹".into(),
            artist: "Eason Chan".into(),
            isrc: "HKG990000001".into(),
            genre: "WrongGenre".into(),
            track_key: "99999".into(),
            label: "WrongLabel".into(),
            photo_url: "https://wrong.example/p.jpg".into(),
            lyrics_text: "wrong lyrics".into(),
            ..Default::default()
        }),
        adjudication: Some(adjudicate::Adjudication {
            winner: "primary".into(),
            agreement: "conflict_resolved".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    res.fingerprint = Some(providers::PrintTrace {
        status: "no_supported_recording".into(),
        top_score: Some(0.51),
        ids: vec!["low-score-acid".into()],
        ..Default::default()
    });

    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "CN".into(),
        fetch_cover: false,
        fetch_lyrics: false,
        ..Default::default()
    };

    let full = enrich::enrich_and_decide(&net, &client, &cfg, &song, res, None).await;
    let pivot = full.resolution.pivot.as_ref().unwrap();
    assert_eq!(pivot.isrc_queried, "", "rejected Shazam ISRC must not trigger L2 lookup");
    assert_eq!(full.resolution.tags.isrc, "");
    assert_ne!(full.resolution.tags.genre, "WrongGenre");
    assert_eq!(full.resolution.tags.shazam_key, "");
    assert_ne!(full.resolution.tags.publisher, "WrongLabel");
    assert_ne!(full.resolution.tags.lyrics, "wrong lyrics");
    // Also verify low-score unverified AcoustID ID is withheld
    assert_eq!(full.resolution.tags.acoustid_id, "");
    // And verify L1 adjudicated release fields survive when L3 has no candidates
    assert_eq!(full.resolution.tags.album, "Live For Today");
    assert_eq!(full.resolution.tags.track, "5/11");
    assert_eq!(full.resolution.tags.date, "2003");
}

#[tokio::test]
async fn rejected_rank0_wrong_artist_candidates_never_overwrite_release_or_genre() {
    let song = audio::Song {
        id: "song-2".into(),
        name: "十年.mp3".into(),
        duration: 205_000,
        ..Default::default()
    };
    let wrong_itunes = matching::Candidate {
        source: "iTunes".into(),
        ms: 205_000,
        rank: 0, // explicitly rejected in L1
        artwork_url: "https://wrong.example/600x600.jpg".into(),
        tags: audio::Tags {
            title: "十年".into(),
            artist: "完全无关的艺人".into(),
            album: "错误同名专辑".into(),
            track: "1/10".into(),
            genre: "Heavy Metal".into(),
            copyright: "Wrong Records".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let res = matching::Resolution {
        status: "matched".into(),
        tags: audio::Tags {
            title: "十年".into(),
            artist: "陈奕迅".into(),
            ..Default::default()
        },
        evidence: vec![wrong_itunes],
        adjudication: Some(adjudicate::Adjudication {
            winner: "primary".into(),
            agreement: "single_path".into(),
            ..Default::default()
        }),
        ..Default::default()
    };

    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "CN".into(),
        fetch_cover: false,
        fetch_lyrics: false,
        ..Default::default()
    };

    let full = enrich::enrich_and_decide(&net, &client, &cfg, &song, res, None).await;
    assert_ne!(full.resolution.tags.album, "错误同名专辑");
    assert_ne!(full.resolution.tags.genre, "Heavy Metal");
    assert_ne!(full.resolution.tags.copyright, "Wrong Records");
}

#[tokio::test]
async fn ambiguous_edition_withholds_mb_release_id() {
    let song = audio::Song {
        id: "song-3".into(),
        name: "Track.mp3".into(),
        duration: 200_000,
        ..Default::default()
    };
    let rel_a = matching::Candidate {
        source: "MusicBrainz".into(),
        ms: 200_000,
        rank: 150,
        album_id: "rel-a".into(),
        tags: audio::Tags {
            title: "Track".into(),
            artist: "Artist A".into(),
            album: "Album Alpha".into(),
            track: "1/10".into(),
            mb_release_id: "11111111-1111-1111-1111-111111111111".into(),
            mb_release_group_id: "33333333-3333-3333-3333-333333333333".into(),
            release_type: "Album".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let rel_b = matching::Candidate {
        source: "MusicBrainz".into(),
        ms: 200_000,
        rank: 150,
        album_id: "rel-b".into(),
        tags: audio::Tags {
            title: "Track".into(),
            artist: "Artist A".into(),
            album: "Album Alpha".into(),
            track: "2/10".into(),
            mb_release_id: "22222222-2222-2222-2222-222222222222".into(),
            mb_release_group_id: "33333333-3333-3333-3333-333333333333".into(),
            release_type: "Album".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let res = matching::Resolution {
        status: "matched".into(),
        tags: audio::Tags {
            title: "Track".into(),
            artist: "Artist A".into(),
            ..Default::default()
        },
        evidence: vec![rel_a, rel_b],
        adjudication: Some(adjudicate::Adjudication {
            winner: "primary".into(),
            agreement: "single_path".into(),
            ..Default::default()
        }),
        ..Default::default()
    };

    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "US".into(),
        fetch_cover: false,
        fetch_lyrics: false,
        ..Default::default()
    };

    let full = enrich::enrich_and_decide(&net, &client, &cfg, &song, res, None).await;
    let pivot = full.resolution.pivot.as_ref().unwrap();
    assert!(
        pivot.mb_release_id.is_empty(),
        "ambiguous edition must not lock mb_release_id for release-specific CAA cover"
    );
    assert_eq!(
        pivot.mb_release_group_id,
        "33333333-3333-3333-3333-333333333333"
    );
}

#[test]
fn synced_lrc_detection_and_research_ssrf_guard() {
    assert!(enrich::is_synced_lrc("[00:05.12]Intro"));
    assert!(enrich::is_synced_lrc("[02:15.40]Delayed vocal entry"));
    assert!(enrich::is_synced_lrc("[12:00]Post-rock vocal"));
    assert!(!enrich::is_synced_lrc("Plain lyrics without timestamps"));

    assert!(research::is_safe_public_https_syntax("https://127.0.0.1/admin").is_none());
    assert!(research::is_safe_public_https_syntax("https://localhost/internal").is_none());
    assert!(research::is_safe_public_https_syntax("https://169.254.169.254/latest").is_none());
    assert!(research::is_safe_public_https_syntax("https://10.0.0.5/secret").is_none());
    assert!(research::is_safe_public_https_syntax("https://192.168.1.1/").is_none());
    assert!(research::is_safe_public_https_syntax("https://[::1]/local").is_none());
    assert!(research::is_safe_public_https_syntax("http://musicbrainz.org/").is_none());
    assert!(research::is_safe_public_https_syntax("https://musicbrainz.org/release/1").is_some());
}

#[test]
fn id3v23_date_update_clears_stale_tdat_and_backup_restores_cover() {
    use lofty::{
        config::WriteOptions,
        id3::v2::{AttachedPictureFrame, Frame, FrameId, Id3v2Tag, TextInformationFrame},
        picture::{Picture, PictureType},
        tag::TagExt,
        TextEncoding,
    };
    use std::borrow::Cow;
    use std::io::Cursor;
    use std::time::{SystemTime, UNIX_EPOCH};

    let probe_mp3 = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../third_party/shazamio-core-rust/tests/data/probe.mp3");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!("id3_tdat_backup_test_{nonce}"));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let tmp_mp3 = tmp_dir.join("test.mp3");
    std::fs::copy(&probe_mp3, &tmp_mp3).unwrap();

    // Seed original ID3v2.3 tag with TYER + TDAT + TIME + front PNG cover
    let orig_png = minimal_png_bytes(b'A');
    let new_png = minimal_png_bytes(b'B');
    {
        let mut tag = Id3v2Tag::new();
        tag.insert(Frame::Text(TextInformationFrame::new(
            FrameId::Valid(Cow::Borrowed("TIT2")),
            TextEncoding::UTF16,
            "Old Title".into(),
        )));
        tag.insert(Frame::Text(TextInformationFrame::new(
            FrameId::Valid(Cow::Borrowed("TYER")),
            TextEncoding::Latin1,
            "1999".into(),
        )));
        tag.insert(Frame::Text(TextInformationFrame::new(
            FrameId::Valid(Cow::Borrowed("TDAT")),
            TextEncoding::Latin1,
            "3112".into(),
        )));
        tag.insert(Frame::Text(TextInformationFrame::new(
            FrameId::Valid(Cow::Borrowed("TIME")),
            TextEncoding::Latin1,
            "2359".into(),
        )));
        let mut pic = Picture::from_reader(&mut Cursor::new(&orig_png)).unwrap();
        pic.set_pic_type(PictureType::CoverFront);
        tag.insert(Frame::Picture(AttachedPictureFrame::new(
            TextEncoding::Latin1,
            pic,
        )));
        tag.save_to_path(&tmp_mp3, WriteOptions::new().use_id3v23(true))
            .unwrap();
    }

    let orig_song = audio::scan_one(&tmp_mp3).unwrap();
    assert_eq!(orig_song.tags.date, "1999-12-31T23:59");
    assert!(orig_song.cover.present);

    let con = desktop::cache(std::path::Path::new(":memory:")).unwrap();
    assert!(desktop::backup_tags(&con, &orig_song));

    // Overwrite with year-only date ("2024") and a replacement cover
    let updated_tags = audio::Tags {
        title: "New Title".into(),
        date: "2024".into(),
        ..Default::default()
    };
    audio::write_tags_atomic(&tmp_mp3, &updated_tags, Some(&new_png), true, 2).unwrap();
    let after = audio::scan_one(&tmp_mp3).unwrap();
    assert_eq!(after.tags.title, "New Title");
    assert_eq!(
        after.tags.date, "2024",
        "stale TDAT/TIME must be removed when writing a year-only TDRC in ID3v2.3"
    );
    assert_eq!(audio::read_front_cover_bytes(&tmp_mp3), Some(new_png));

    // Restore backup and verify both text tags AND original binary cover art are restored
    let restored = desktop::restore_latest_backup(&con, &tmp_mp3).unwrap();
    assert_eq!(restored.tags.title, "Old Title");
    assert_eq!(restored.tags.date, "1999-12-31T23:59");
    assert_eq!(audio::read_front_cover_bytes(&tmp_mp3), Some(orig_png));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn cache_key_includes_id3_version_and_cache_save_strips_cover_data_url() {
    let song = audio::Song {
        id: "id-1".into(),
        stamp: "stamp-1".into(),
        ..Default::default()
    };
    let cfg_v23 = providers::Settings {
        id3_v23: true,
        ..Default::default()
    };
    let cfg_v24 = providers::Settings {
        id3_v23: false,
        ..cfg_v23.clone()
    };
    assert_ne!(
        desktop::cache_key(&song, &cfg_v23),
        desktop::cache_key(&song, &cfg_v24)
    );

    let con = desktop::cache(std::path::Path::new(":memory:")).unwrap();
    let key = desktop::cache_key(&song, &cfg_v23);
    let res = matching::Resolution {
        status: "matched".into(),
        cover_data_url: "data:image/jpeg;base64,AAAA".into(),
        ..Default::default()
    };
    desktop::cache_save(&con, &key, &res);
    let cached = desktop::cache_read(&con, &key).expect("expected cached hit");
    assert!(
        cached.cover_data_url.is_empty(),
        "cache_save should strip large Base64 cover_data_url before writing to SQLite"
    );
}

#[test]
fn unified_llm_layer_supports_custom_groq_openai_ollama_and_legacy_alias() {
    // 1. Disabled when all LLM fields are empty
    let off = providers::Settings {
        country: "HK".into(),
        ..Default::default()
    };
    assert_eq!(off.resolved_llm().unwrap(), None);

    // 2. Groq host with custom model ID + web search enabled
    let groq_custom = providers::Settings {
        country: "HK".into(),
        llm_base: "https://api.groq.com/openai/v1/".into(),
        model: "openai/gpt-oss-20b".into(),
        key: "gsk_test_custom".into(),
        llm_web_search: true,
        ..Default::default()
    };
    let llm = groq_custom.resolved_llm().unwrap().unwrap();
    assert_eq!(llm.endpoint, "https://api.groq.com/openai/v1/chat/completions");
    assert_eq!(llm.model, "openai/gpt-oss-20b");
    assert_eq!(llm.api_key, "gsk_test_custom");
    assert!(llm.web_search);
    assert!(llm.is_groq_host);
    assert!(llm.supports_reasoning_effort());
    assert_eq!(llm.wait_ms, 9500);

    // 3. Groq host with non-reasoning custom model & web search disabled
    let groq_llama = providers::Settings {
        country: "HK".into(),
        llm_base: "https://api.groq.com/openai/v1/chat/completions".into(),
        model: "llama-3.3-70b-versatile".into(),
        key: "gsk_test_llama".into(),
        llm_web_search: false,
        ..Default::default()
    };
    let llm_llama = groq_llama.resolved_llm().unwrap().unwrap();
    assert_eq!(llm_llama.endpoint, "https://api.groq.com/openai/v1/chat/completions");
    assert_eq!(llm_llama.base_url, "https://api.groq.com/openai/v1");
    assert!(!llm_llama.web_search);
    assert!(!llm_llama.supports_reasoning_effort());
    assert_eq!(llm_llama.wait_ms, 1500);

    // 4. Legacy `groq: true` + `groq_key` still resolves cleanly
    let legacy = providers::Settings {
        country: "HK".into(),
        groq: true,
        groq_key: "gsk_legacy".into(),
        ..Default::default()
    };
    let llm_legacy = legacy.resolved_llm().unwrap().unwrap();
    assert_eq!(llm_legacy.endpoint, "https://api.groq.com/openai/v1/chat/completions");
    assert_eq!(llm_legacy.model, research::MODEL);
    assert_eq!(llm_legacy.api_key, "gsk_legacy");
    assert!(llm_legacy.web_search);

    // 5. Local Ollama HTTP without key is allowed; non-local HTTP is rejected
    let ollama = providers::Settings {
        country: "HK".into(),
        llm_base: "http://127.0.0.1:11434/v1".into(),
        model: "qwen2.5:7b".into(),
        ..Default::default()
    };
    let llm_local = ollama.resolved_llm().unwrap().unwrap();
    assert_eq!(llm_local.endpoint, "http://127.0.0.1:11434/v1/chat/completions");
    assert_eq!(llm_local.wait_ms, 350);

    // 6. Cache key isolates model name & llm_web_search toggle
    let song = audio::Song {
        id: "id-llm".into(),
        stamp: "stamp-llm".into(),
        ..Default::default()
    };
    assert_ne!(
        desktop::cache_key(&song, &groq_custom),
        desktop::cache_key(&song, &groq_llama)
    );
}

#[tokio::test]
async fn spotapi_rust_contract_extracts_id_plans_strategy_and_hydrates_full_id3_bundle() {
    assert_eq!(
        spotify::extract_spotify_track_id("spotify:track:4cOdK2wGLETKBW3PvgPWqT").as_deref(),
        Some("4cOdK2wGLETKBW3PvgPWqT")
    );
    assert_eq!(
        spotify::extract_spotify_track_id("https://open.spotify.com/intl-zh/track/4cOdK2wGLETKBW3PvgPWqT?si=abc")
            .as_deref(),
        Some("4cOdK2wGLETKBW3PvgPWqT")
    );
    assert!(spotify::extract_spotify_track_id("https://evil.example/track/4cOdK2wGLETKBW3PvgPWqT").is_none());
    assert_eq!(spotify::country_to_spotify_language("HK"), "zh-HK");
    assert_eq!(spotify::country_to_spotify_language("CN"), "zh-CN");
    assert_eq!(spotify::country_to_spotify_language("JP"), "ja");
    assert_eq!(spotify::country_to_spotify_language("US"), "en");

    let req_id = spotify::SpotifyLookupRequest {
        track_id: "4cOdK2wGLETKBW3PvgPWqT".into(),
        isrc: "HKG991000001".into(),
        title: "一絲不掛".into(),
        artist: "陳奕迅".into(),
        duration_ms: 242_000,
        country: "HK".into(),
    };
    assert_eq!(
        spotify::plan_lookup(&req_id),
        ("track_id", "spotify:track:4cOdK2wGLETKBW3PvgPWqT".into())
    );

    let req_isrc = spotify::SpotifyLookupRequest {
        track_id: String::new(),
        ..req_id.clone()
    };
    assert_eq!(
        spotify::plan_lookup(&req_isrc),
        ("isrc", "isrc:HKG991000001".into())
    );

    let req_text = spotify::SpotifyLookupRequest {
        isrc: String::new(),
        ..req_isrc
    };
    assert_eq!(
        spotify::plan_lookup(&req_text),
        ("track_artist", "track:一絲不掛 artist:陳奕迅".into())
    );

    // Disabled channel and empty-anchor query must return cleanly without network calls
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg_off = providers::Settings {
        country: "HK".into(),
        spotify: false,
        ..Default::default()
    };
    let (trace_off, hit_off) = spotify::query_spotify_pivot(&net, &client, &cfg_off, &req_id).await;
    assert_eq!(trace_off.status, "disabled");
    assert!(hit_off.is_none());

    let cfg_on = providers::Settings {
        country: "HK".into(),
        spotify: true,
        ..Default::default()
    };
    let (trace_empty, _) = spotify::query_spotify_pivot(
        &net,
        &client,
        &cfg_on,
        &spotify::SpotifyLookupRequest::default(),
    )
    .await;
    assert_eq!(trace_empty.status, "no_match");

    // Verify invalid SpotAPI proxy URL is rejected by Settings::validate
    let bad_proxy_cfg = providers::Settings {
        country: "HK".into(),
        spotify: true,
        spotify_proxy: "ftp://bad.proxy".into(),
        ..Default::default()
    };
    assert!(bad_proxy_cfg.validate().is_err());

    // Verify full SpotAPI combo bundle mapping -> SpotifyTrackHit
    let bundle = spotapi_rust::SpotifyId3Bundle {
        track_id: "6NjkshrS3C9nyqaXNSSuQ1".into(),
        track_uri: "spotify:track:6NjkshrS3C9nyqaXNSSuQ1".into(),
        track_url: "https://open.spotify.com/track/6NjkshrS3C9nyqaXNSSuQ1".into(),
        album_id: "2KBuKqXxOl1cHqU6EYBD9y".into(),
        artist_id: "2QcZxAgcs2I1q7CtCkl6MI".into(),
        strategy: "track_artist".into(),
        query_used: "一絲不掛 陳奕迅".into(),
        title: "一絲不掛".into(),
        artist: "陳奕迅".into(),
        artists: vec!["陳奕迅".into()],
        album: "Time Flies".into(),
        album_artist: "陳奕迅".into(),
        album_artists: vec!["陳奕迅".into()],
        album_type: "EP".into(),
        track_number: Some(3),
        total_tracks: Some(6),
        track_tag: "3/6".into(),
        disc_number: Some(1),
        total_discs: Some(1),
        disc_tag: "1/1".into(),
        release_date: "2010-03-12".into(),
        year: "2010".into(),
        label: "Cinepoly Records Co. Ltd.".into(),
        copyright: "© 2010 Cinepoly Records Co. Ltd.".into(),
        isrc: "HKUM71000261".into(),
        composers: vec!["澤日生".into()],
        composer: "澤日生".into(),
        lyricists: vec!["林夕".into()],
        lyricist: "林夕".into(),
        remixers: vec!["DJ Remix".into()],
        remixer: "DJ Remix".into(),
        producers: vec!["Alvin Leung".into()],
        producer: "Alvin Leung".into(),
        duration_ms: 242_280,
        cover_url: "https://i.scdn.co/image/test640".into(),
        lyrics_lrc: Some("[00:15.20] 分手時內疚的你一轉臉".into()),
        lyrics_synced: true,
        operations_used: vec![
            "searchDesktop(track_artist)".into(),
            "getTrack".into(),
            "queryTrackCreditsGroupedModal".into(),
            "getAlbum".into(),
        ],
        ..Default::default()
    };

    let hit = spotify::build_track_hit(spotify::raw_from_bundle(bundle, "HK"));
    assert_eq!(hit.candidate.source, "Spotify");
    assert_eq!(hit.label, "Cinepoly Records Co. Ltd.");
    assert_eq!(hit.composer, "澤日生");
    assert_eq!(hit.lyricist, "林夕");
    assert_eq!(hit.remixer, "DJ Remix");
    assert_eq!(hit.candidate.tags.album_artist, "陳奕迅");
    assert_eq!(hit.candidate.tags.track, "3/6");
    assert_eq!(hit.candidate.tags.disc, "1/1");
    assert_eq!(hit.candidate.tags.release_type, "EP");
    assert_eq!(hit.candidate.tags.composer, "澤日生");
    assert_eq!(hit.candidate.tags.lyricist, "林夕");
    assert_eq!(hit.candidate.tags.remixer, "DJ Remix");
    assert!(hit.lyrics_synced);
}

#[tokio::test]
async fn semantic_youtube_topic_parser_remixer_llm_validation_and_early_cancel() {
    let desc = "Provided to YouTube by Universal Music Group\n\n\
                Blinding Lights (Major Lazer Remix) · The Weeknd · Major Lazer\n\n\
                After Hours (Deluxe)\n\n\
                ℗ 2020 Republic Records\n\n\
                Released on: 2020-04-15\n\n\
                Composer: Abel Tesfaye\n\
                Lyricist: Max Martin\n\
                Remixer: Major Lazer\n\n\
                Auto-generated by YouTube.";
    let meta = semantic::parse_youtube_topic_description(desc);
    assert_eq!(meta.label, "Universal Music Group");
    assert_eq!(meta.track_title, "Blinding Lights (Major Lazer Remix)");
    assert_eq!(meta.track_artist, "The Weeknd & Major Lazer");
    assert_eq!(meta.album, "After Hours (Deluxe)");
    assert_eq!(meta.released, "2020-04-15");
    assert_eq!(meta.composer, "Abel Tesfaye");
    assert_eq!(meta.lyricist, "Max Martin");
    assert_eq!(meta.remixer, "Major Lazer");

    assert_eq!(
        semantic::extract_remixer_from_title("Blinding Lights (Major Lazer Remix)").as_deref(),
        Some("Major Lazer")
    );
    assert_eq!(
        semantic::extract_remixer_from_title("Song [Calvin Harris Bootleg]").as_deref(),
        Some("Calvin Harris")
    );
    assert!(semantic::extract_remixer_from_title("Song (Official Remix)").is_none());
    assert!(semantic::extract_remixer_from_title("Song (Radio Edit)").is_none());

    let parsed = semantic::parse_semantic_llm_json(
        r#"```json
        {"title":"十年","artist":"陈奕迅","version":"original","remixer":"","confidence":88,"reason":"去除搬运UP主后缀"}
        ```"#,
    )
    .unwrap();
    assert_eq!(parsed.title, "十年");
    assert_eq!(parsed.artist, "陈奕迅");
    assert_eq!(parsed.version, "original");
    assert!(semantic::parse_semantic_llm_json(r#"{"title":"https://evil.com","artist":"x"}"#).is_err());

    // Cooperative early-cancel aborts immediately with zero network I/O
    let (tx, rx) = tokio::sync::watch::channel(true);
    let _ = tx;
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "HK".into(),
        youtube_clean: true,
        ..Default::default()
    };
    let song = Song {
        name: "一絲不掛.mp3".into(),
        duration: 240_000,
        ..Default::default()
    };
    let cancelled = semantic::run_semantic_path(&net, &client, &cfg, &song, Some(rx)).await;
    assert_eq!(cancelled.trace.status, "early_cancelled");
    assert_eq!(cancelled.scheme.status, "skipped");
}

#[tokio::test]
async fn three_way_adjudication_consensus_cross_language_merge_and_stage3_credits() {
    use crate::adjudicate::{adjudicate_three_way, PrimaryPathOutcome, RecognitionScheme};
    use std::io::{Read, Write};

    let net = providers::Network::default();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .unwrap();

    // Case 1: 2:1 Consensus (Shazam + Path C YouTube/LLM agree, overriding disagreeing Primary)
    let song = Song {
        name: "Blinding Lights (Major Lazer Remix) [320K].mp3".into(),
        duration: 205_000,
        ..Default::default()
    };
    let cfg = providers::Settings {
        country: "US".into(),
        spotify: false,
        fetch_cover: false,
        fetch_lyrics: false,
        ..Default::default()
    };
    let p_wrong = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            label: "主路径".into(),
            status: "partial".into(),
            confidence: 74,
            evidence_tier: 2,
            tags: Tags {
                title: "Different Song".into(),
                artist: "Other Artist".into(),
                ..Default::default()
            },
            reason: "文件名误判".into(),
            ..Default::default()
        },
        resolution: Resolution::empty("partial", "文件名误判"),
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_hit = shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "ShazamIO-Rust".into(),
            status: "partial".into(),
            confidence: 88,
            evidence_tier: 4,
            tags: Tags {
                title: "Blinding Lights (Major Lazer Remix)".into(),
                artist: "The Weeknd".into(),
                isrc: "USUG12000123".into(),
                shazam_key: "555111".into(),
                ..Default::default()
            },
            reason: "Shazam 声纹命中".into(),
            ..Default::default()
        },
        trace: shazam::Trace {
            status: "matched".into(),
            track_key: "555111".into(),
            title: "Blinding Lights (Major Lazer Remix)".into(),
            artist: "The Weeknd".into(),
            isrc: "USUG12000123".into(),
            spotify_uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT".into(),
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };
    let c_hit = semantic::SemanticPathOutcome {
        scheme: RecognitionScheme {
            path_id: "semantic_yt_llm".into(),
            label: "路径 C · YouTube + LLM".into(),
            status: "partial".into(),
            confidence: 86,
            evidence_tier: 3,
            tags: Tags {
                title: "Blinding Lights (Major Lazer Remix)".into(),
                artist: "The Weeknd".into(),
                remixer: "Major Lazer".into(),
                publisher: "Republic Records".into(),
                composer: "Abel Tesfaye".into(),
                lyricist: "Max Martin".into(),
                ..Default::default()
            },
            reason: "YouTube Topic 时长吻合".into(),
            ..Default::default()
        },
        trace: semantic::SemanticTrace {
            status: "matched".into(),
            cleaned_title: "Blinding Lights (Major Lazer Remix)".into(),
            cleaned_artist: "The Weeknd".into(),
            cleaned_remixer: "Major Lazer".into(),
            topic_label: "Republic Records".into(),
            topic_composer: "Abel Tesfaye".into(),
            topic_lyricist: "Max Martin".into(),
            ..Default::default()
        },
        notes: vec![],
    };

    let mut adj_res = adjudicate_three_way(&net, &client, &cfg, &song, p_wrong, s_hit, Some(c_hit)).await;
    assert_eq!(adj_res.adjudication.as_ref().unwrap().winner, "consensus");
    assert_eq!(adj_res.adjudication.as_ref().unwrap().schemes.len(), 3);
    let ga = adj_res.golden_anchor.as_mut().expect("GoldenAnchor must be emitted");
    assert_eq!(ga.primary.spotify_track_id, "4cOdK2wGLETKBW3PvgPWqT");
    assert_eq!(ga.primary.remixer, "Major Lazer");
    assert_eq!(ga.runner_up.as_ref().unwrap().title, "Different Song");
    // Keep test strictly offline for Stage 3 verification
    ga.needs_catalog_hydration = false;
    ga.primary.isrc.clear();
    adj_res.tags.isrc.clear();
    if let Some(sh) = adj_res.shazam.as_mut() {
        sh.isrc.clear();
    }

    let full = enrich::enrich_and_decide(&net, &client, &cfg, &song, adj_res, None).await;
    let pivot = full.resolution.pivot.as_ref().unwrap();
    let sp = pivot.spotify.as_ref().expect("Spotify trace must be present");
    assert_eq!(sp.status, "disabled");
    assert_eq!(full.resolution.tags.remixer, "Major Lazer");
    assert_eq!(full.resolution.tags.composer, "Abel Tesfaye");
    assert_eq!(full.resolution.tags.lyricist, "Max Martin");
    assert_eq!(full.resolution.tags.publisher, "Republic Records");

    // Case 2: Cross-language LLM arbitration returning `same_work_merge`
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        let mut all = String::new();
        let mut buf = [0u8; 8192];
        while !all.contains("scheme_semantic_yt_llm") {
            let n = socket.read(&mut buf).unwrap();
            assert_ne!(n, 0);
            all.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        let reply = serde_json::json!({
            "id": "merge-req-7",
            "choices": [{"message": {"content": r#"{"winner":"same_work_merge","reason":"Ten Years 与 十年 为陈奕迅同一作品的中英文名"}"#}}]
        })
        .to_string();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            reply.len(),
            reply
        )
        .unwrap();
    });

    let cfg_llm = providers::Settings {
        country: "CN".into(),
        llm_base: format!("http://{addr}/v1"),
        model: "mock-arbiter".into(),
        ..Default::default()
    };
    let cn_song = Song {
        name: "unknown_track.mp3".into(),
        duration: 205_000,
        ..Default::default()
    };
    let p_empty = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            status: "unresolved".into(),
            ..Default::default()
        },
        resolution: Resolution::empty("unresolved", "无候选"),
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_en = shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "ShazamIO-Rust".into(),
            status: "partial".into(),
            confidence: 84,
            evidence_tier: 3,
            tags: Tags {
                title: "Ten Years".into(),
                artist: "Eason Chan".into(),
                isrc: "HKG990300010".into(),
                ..Default::default()
            },
            reason: "Shazam 命中英文标题".into(),
            ..Default::default()
        },
        trace: shazam::Trace {
            status: "matched".into(),
            title: "Ten Years".into(),
            artist: "Eason Chan".into(),
            isrc: "HKG990300010".into(),
            spotify_uri: "spotify:track:7xGfFoTpQ2E7fRF5lN10tr".into(),
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };
    let c_zh = semantic::SemanticPathOutcome {
        scheme: RecognitionScheme {
            path_id: "semantic_yt_llm".into(),
            label: "路径 C".into(),
            status: "partial".into(),
            confidence: 82,
            evidence_tier: 3,
            tags: Tags {
                title: "十年".into(),
                artist: "陈奕迅".into(),
                ..Default::default()
            },
            reason: "YouTube/LLM 中文名".into(),
            ..Default::default()
        },
        trace: semantic::SemanticTrace {
            status: "matched".into(),
            cleaned_title: "十年".into(),
            cleaned_artist: "陈奕迅".into(),
            ..Default::default()
        },
        notes: vec![],
    };

    let merged = adjudicate_three_way(&net, &client, &cfg_llm, &cn_song, p_empty, s_en, Some(c_zh)).await;
    server.join().unwrap();
    let ga_merged = merged.golden_anchor.as_ref().unwrap();
    assert!(ga_merged.merged_cross_language);
    assert_eq!(ga_merged.primary.title, "十年");
    assert_eq!(ga_merged.primary.artist, "陈奕迅");
    assert_eq!(ga_merged.primary.isrc, "HKG990300010");
    assert_eq!(ga_merged.primary.spotify_track_id, "7xGfFoTpQ2E7fRF5lN10tr");
    assert_eq!(merged.adjudication.as_ref().unwrap().winner, "consensus");
}

#[tokio::test]
#[ignore = "live end-to-end auto-writeback test on temporary MP3 copy"]
async fn live_auto_write_temp_copy() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let files = sample_files();
    let src_song = files
        .into_iter()
        .find(|s| s.name.contains("一絲不掛"))
        .expect("missing sample MP3");

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!("id3_live_write_{nonce}"));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let tmp_mp3 = tmp_dir.join(&src_song.name);
    std::fs::copy(&src_song.path, &tmp_mp3).unwrap();

    let song = audio::scan_one(&tmp_mp3).unwrap();
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "HK".into(),
        shazam: true,
        shazam_seconds: 12,
        shazam_windows: 3,
        shazam_max_skew: 0.005,
        spotify: true,
        auto_write: true,
        id3_v23: true,
        fetch_cover: true,
        fetch_lyrics: true,
        ..Default::default()
    };
    let db = std::sync::Mutex::new(desktop::cache(std::path::Path::new(":memory:")).unwrap());

    let mut full = net.resolve_full(&client, &song, &cfg, None).await;
    let updated = desktop::apply_auto_write(
        &song,
        &mut full.resolution,
        full.cover_bytes.as_deref(),
        full.fields_updated,
        &cfg,
        Some(&db),
    )
    .expect("expected MP3 to be automatically written and rescanned");

    println!(
        "LIVE AUTO-WRITE OK: title={} | artist={} | album={} [{}] | isrc={} | genre={} | composer={} | lyricist={} | publisher={} | mb_rec={} | mb_rel={} | cover={} ({}x{}, {}B) | lyrics_lines={} | total_frames={}",
        updated.tags.title,
        updated.tags.artist,
        updated.tags.album,
        updated.tags.track,
        updated.tags.isrc,
        updated.tags.genre,
        updated.tags.composer,
        updated.tags.lyricist,
        updated.tags.publisher,
        updated.tags.mb_recording_id,
        updated.tags.mb_release_id,
        updated.cover.present,
        updated.cover.width,
        updated.cover.height,
        updated.cover.bytes,
        updated.tags.lyrics.lines().count(),
        updated.frame_count
    );

    assert_eq!(updated.tags.title, "一絲不掛");
    assert_eq!(updated.tags.artist, "陳奕迅");
    assert!(!updated.tags.isrc.is_empty());
    assert!(updated.frame_count >= 10);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn antdigital_default_llm_fallback_and_json_body() {
    let cfg = providers::Settings {
        country: "HK".into(),
        llm_base: providers::DEFAULT_LLM_BASE.into(),
        model: providers::DEFAULT_LLM_MODEL.into(),
        key: String::new(),
        ..Default::default()
    };
    cfg.validate().unwrap();
    let llm = cfg.resolved_llm().unwrap().unwrap();
    assert!(llm.is_antdigital_host);
    assert_eq!(
        llm.endpoint,
        "https://maas-api.antdigital.com/v1/chat/completions"
    );
    assert_eq!(llm.model, providers::DEFAULT_LLM_MODEL);
    assert!(!llm.api_key.is_empty());

    let body = llm.chat_json_body("sys", "usr", 180);
    assert_eq!(body["thinking"]["type"], "disabled");
    assert_eq!(body["response_format"]["type"], "json_object");
    assert!(body["max_tokens"].as_u64().unwrap_or(0) >= 512);
}

#[tokio::test]
#[ignore = "live end-to-end verification against AntDigital MaaS deepseek-v4.1-flash-1214"]
async fn live_antdigital_llm_pipeline() {
    use crate::adjudicate::{adjudicate_three_way, PrimaryPathOutcome, RecognitionScheme};

    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "HK".into(),
        llm_base: providers::DEFAULT_LLM_BASE.into(),
        model: providers::DEFAULT_LLM_MODEL.into(),
        key: providers::DEFAULT_LLM_KEY.into(),
        youtube_clean: false,
        ..Default::default()
    };
    cfg.validate().unwrap();

    // 1. Planner (dirty filename -> clean query)
    let dirty_song = audio::Song {
        name: "【无损FLAC】周杰伦 Jay Chou - 七里香 (2004 Official MV 320K).mp3".into(),
        duration: 299_000,
        ..Default::default()
    };
    let mut notes = Vec::new();
    let query = net
        .planner(&client, &cfg, &dirty_song, &[], &mut notes)
        .await
        .expect("planner should succeed on AntDigital MaaS");
    println!("LIVE PLANNER OK: query={query:?}");
    assert!(
        query.contains("七里香") || query.to_ascii_lowercase().contains("qi li xiang"),
        "unexpected planner query: {query}"
    );

    // 2. Path C semantic cleaner (dirty remix filename -> structured title/artist/remixer)
    let remix_song = audio::Song {
        name: "[320K HQ] Alan Walker - Faded (Tiesto Northern Lights Remix) Official Audio.mp3"
            .into(),
        duration: 250_000,
        ..Default::default()
    };
    let sem = crate::semantic::run_semantic_path(&net, &client, &cfg, &remix_song, None).await;
    println!(
        "LIVE SEMANTIC OK: status={} llm_used={} model={} req_id={} title={:?} artist={:?} version={:?} remixer={:?} reason={:?}",
        sem.trace.status,
        sem.trace.llm_used,
        sem.trace.llm_model,
        sem.trace.llm_request_id,
        sem.trace.cleaned_title,
        sem.trace.cleaned_artist,
        sem.trace.cleaned_version,
        sem.trace.cleaned_remixer,
        sem.trace.reason
    );
    assert!(sem.trace.llm_used, "semantic path must use AntDigital LLM");
    assert!(!sem.trace.llm_request_id.is_empty());
    assert_eq!(sem.trace.status, "matched");
    assert!(sem.trace.cleaned_title.to_ascii_lowercase().contains("faded"));
    assert!(sem.trace.cleaned_artist.to_ascii_lowercase().contains("alan walker"));

    // 3. Stage 2 Agent Adjudicator (cross-language close conflict -> same_work_merge)
    let cn_song = audio::Song {
        name: "Eason Chan - Shi Nian.mp3".into(),
        duration: 205_000,
        ..Default::default()
    };
    let p_empty = PrimaryPathOutcome {
        scheme: RecognitionScheme {
            path_id: "primary".into(),
            status: "unresolved".into(),
            ..Default::default()
        },
        resolution: Resolution::empty("unresolved", "无"),
        fingerprint: providers::PrintTrace::default(),
        research: None,
        notes: vec![],
    };
    let s_en = crate::shazam::ShazamPathOutcome {
        scheme: RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "Rust ShazamIO".into(),
            status: "partial".into(),
            confidence: 82,
            evidence_tier: 3,
            tags: audio::Tags {
                title: "Ten Years".into(),
                artist: "Eason Chan".into(),
                isrc: "HKG990300010".into(),
                ..Default::default()
            },
            reason: "Shazam 声纹命中".into(),
            ..Default::default()
        },
        trace: crate::shazam::Trace {
            status: "matched".into(),
            track_key: "555".into(),
            ..Default::default()
        },
        pool: vec![],
        notes: vec![],
    };
    let c_zh = crate::semantic::SemanticPathOutcome {
        scheme: RecognitionScheme {
            path_id: "semantic_yt_llm".into(),
            label: "路径 C".into(),
            status: "partial".into(),
            confidence: 81,
            evidence_tier: 3,
            tags: audio::Tags {
                title: "十年".into(),
                artist: "陳奕迅".into(),
                ..Default::default()
            },
            reason: "YouTube Topic 中文正式名".into(),
            ..Default::default()
        },
        trace: crate::semantic::SemanticTrace {
            status: "matched".into(),
            cleaned_title: "十年".into(),
            cleaned_artist: "陳奕迅".into(),
            ..Default::default()
        },
        notes: vec![],
    };
    let adj_res = adjudicate_three_way(&net, &client, &cfg, &cn_song, p_empty, s_en, Some(c_zh)).await;
    let adj = adj_res.adjudication.as_ref().unwrap();
    let ga = adj_res.golden_anchor.as_ref().unwrap();
    println!(
        "LIVE ADJUDICATE OK: llm_used={} req_id={} winner={} merged_cross_lang={} title={:?} artist={:?} isrc={:?} summary={}",
        adj.llm_used,
        adj.llm_request_id,
        adj.winner,
        ga.merged_cross_language,
        ga.primary.title,
        ga.primary.artist,
        ga.primary.isrc,
        adj.summary
    );
    assert!(adj.llm_used, "adjudicator must invoke AntDigital LLM");
    assert!(!adj.llm_request_id.is_empty());
    assert!(
        matches!(adj.winner.as_str(), "consensus" | "shazam_rust" | "semantic_yt_llm"),
        "unexpected winner: {}",
        adj.winner
    );
}

#[test]
fn keyless_public_search_parsers_cover_all_seven_channels() {
    use crate::websearch;

    let bing_html = r#"<ol><li class="b_algo"><h2><a href="https://y.qq.com/song/1">周杰伦 - <strong>七里香</strong></a></h2><div class="b_caption"><p>2004年发行专辑《七里香》同名主打歌。</p></div></li></ol>"#;
    let bing = websearch::parse_bing_html(bing_html, 4);
    assert_eq!(bing.len(), 1);
    assert_eq!(bing[0].source, "Bing");
    assert_eq!(bing[0].title, "周杰伦 - 七里香");
    assert!(bing[0].snippet.contains("2004"));

    let ddg_html = r#"<div class="result"><h2 class="result__title"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FFaded&amp;rut=1">Alan Walker - <b>Faded</b></a></h2><a class="result__snippet">Tiesto Northern Lights Remix official release.</a></div>"#;
    let ddg = websearch::parse_ddg_html(ddg_html, 4);
    assert_eq!(ddg.len(), 1);
    assert_eq!(ddg[0].url, "https://en.wikipedia.org/wiki/Faded");
    assert_eq!(ddg[0].title, "Alan Walker - Faded");

    let ddg_lite = r#"<tr><td><a rel="nofollow" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Ftrack" class='result-link'>Lite Track</a></td></tr><tr><td class='result-snippet'>Lite snippet text</td></tr>"#;
    let lite = websearch::parse_ddg_lite_html(ddg_lite, 4);
    assert_eq!(lite.len(), 1);
    assert_eq!(lite[0].url, "https://example.com/track");
    assert_eq!(lite[0].snippet, "Lite snippet text");

    let wiki_doc = serde_json::json!({"query":{"search":[{"title":"七里香 (專輯)","snippet":"<span class=\"searchmatch\">七里香</span>是周杰倫第五張錄音室專輯"}]}});
    let wiki = websearch::parse_wikipedia_json(&wiki_doc, "zh", 3);
    assert_eq!(wiki.len(), 1);
    assert_eq!(wiki[0].source, "Wikipedia-zh");
    assert!(wiki[0].snippet.contains("周杰倫"));

    let kg_doc = serde_json::json!({"data":{"lists":[{"SongName":"<em>七里香</em>","SingerName":"周杰伦","AlbumName":"七里香","Duration":299,"FileHash":"ABC123"}]}});
    let kg = websearch::parse_kugou_json(&kg_doc, 4);
    assert_eq!(kg.len(), 1);
    assert_eq!(kg[0].title, "七里香");
    assert_eq!(kg[0].duration_ms, 299_000);

    let qq_doc = serde_json::json!({"data":{"album":{"itemlist":[{"name":"七里香","singer":"周杰伦"}]},"song":{"itemlist":[{"name":"七里香","singer":"周杰伦","mid":"004Z8Ihr0JIu5s"}]}}});
    let qq = websearch::parse_qqmusic_json(&qq_doc, 4);
    assert_eq!(qq.len(), 1);
    assert_eq!(qq[0].album, "七里香");
    assert!(qq[0].url.contains("004Z8Ihr0JIu5s"));

    let ne_doc = serde_json::json!({"result":{"songs":[{"id":186016,"name":"晴天","duration":269000,"artists":[{"name":"周杰伦"}],"album":{"name":"叶惠美"}}]}});
    let ne = websearch::parse_netease_json(&ne_doc, 4);
    assert_eq!(ne.len(), 1);
    assert_eq!(ne[0].artist, "周杰伦");
    assert_eq!(ne[0].duration_ms, 269_000);

    let lrc_doc = serde_json::json!([
        {"id":1,"trackName":"Faded","artistName":"Alan Walker","albumName":"Different World","duration":212.0},
        {"id":2,"trackName":"Faded (Tiesto Remix)","artistName":"Alan Walker","albumName":"Faded Remixes","duration":250.2}
    ]);
    let lrc = websearch::parse_lrclib_json(&lrc_doc, 250_000, 2);
    assert_eq!(lrc.len(), 2);
    assert_eq!(lrc[0].title, "Faded (Tiesto Remix)");
}

#[tokio::test]
#[ignore = "live end-to-end verification of 7 keyless public search sources + AntDigital LLM"]
async fn live_keyless_public_search_and_llm() {
    let net = providers::Network::default();
    let client = providers::client().unwrap();
    let cfg = providers::Settings {
        country: "HK".into(),
        llm_base: providers::DEFAULT_LLM_BASE.into(),
        model: providers::DEFAULT_LLM_MODEL.into(),
        key: providers::DEFAULT_LLM_KEY.into(),
        youtube_clean: true,
        ..Default::default()
    };

    // 1. Direct 7-source keyless search on a Chinese classic
    let hits_zh = crate::websearch::search_public_sources(&net, &client, "周杰伦 七里香", 299_000).await;
    let sum_zh = crate::websearch::format_source_summary(&hits_zh);
    println!("LIVE KEYLESS ZH ({} hits): {sum_zh}", hits_zh.len());
    for h in hits_zh.iter().take(6) {
        println!(
            "  - [{}] {} | artist={} | album={} | dur={}ms",
            h.source, h.title, h.artist, h.album, h.duration_ms
        );
    }
    assert!(
        hits_zh.len() >= 4,
        "expected >=4 keyless search hits for ZH query, got {} ({sum_zh})",
        hits_zh.len()
    );

    // 2. Full Path C (YouTube + 7 keyless search sources + AntDigital deepseek-v4.1-flash-1214)
    let dirty_zh = audio::Song {
        name: "【无损FLAC】周杰伦 - 七里香 (2004 完整版 320K).mp3".into(),
        duration: 299_000,
        ..Default::default()
    };
    let sem_zh = crate::semantic::run_semantic_path(&net, &client, &cfg, &dirty_zh, None).await;
    println!(
        "LIVE PATH-C ZH: status={} yt={} web={} ({}) llm={} title={:?} artist={:?} reason={}",
        sem_zh.trace.status,
        sem_zh.trace.youtube_hits.len(),
        sem_zh.trace.web_hits.len(),
        crate::websearch::format_source_summary(&sem_zh.trace.web_hits),
        sem_zh.trace.llm_used,
        sem_zh.trace.cleaned_title,
        sem_zh.trace.cleaned_artist,
        sem_zh.trace.reason
    );
    assert_eq!(sem_zh.trace.status, "matched");
    assert!(!sem_zh.trace.web_hits.is_empty());
    assert!(sem_zh.trace.llm_used);
    assert!(sem_zh.trace.cleaned_title.contains("七里香"));

    // 3. International remix test
    let dirty_en = audio::Song {
        name: "[320K] Alan Walker - Faded (Tiesto Northern Lights Remix) Official.mp3".into(),
        duration: 250_000,
        ..Default::default()
    };
    let sem_en = crate::semantic::run_semantic_path(&net, &client, &cfg, &dirty_en, None).await;
    println!(
        "LIVE PATH-C EN: status={} yt={} web={} ({}) llm={} title={:?} artist={:?} remixer={:?}",
        sem_en.trace.status,
        sem_en.trace.youtube_hits.len(),
        sem_en.trace.web_hits.len(),
        crate::websearch::format_source_summary(&sem_en.trace.web_hits),
        sem_en.trace.llm_used,
        sem_en.trace.cleaned_title,
        sem_en.trace.cleaned_artist,
        sem_en.trace.cleaned_remixer
    );
    assert_eq!(sem_en.trace.status, "matched");
    assert!(!sem_en.trace.web_hits.is_empty());
    assert!(sem_en.trace.cleaned_title.to_ascii_lowercase().contains("faded"));
}

#[tokio::test]
async fn acoustid_300_key_pool_random_pick_and_failover_switch() {
    use std::{
        collections::HashSet,
        io::{Read, Write},
        sync::{Arc, Mutex},
    };

    assert_eq!(providers::AcoustidKeyPool::pool_len(), 300);
    assert!(providers::AcoustidKeyPool::is_pool_key("INyCl5kc2A"));
    assert!(providers::AcoustidKeyPool::is_pool_key("kzdBV5680t"));
    assert!(!providers::AcoustidKeyPool::is_pool_key("custom-bad-key"));

    let net = providers::Network::default();

    // Random picks across 20 draws should produce multiple distinct keys from the 300-key pool.
    let mut sampled = HashSet::new();
    let empty = HashSet::new();
    for _ in 0..20 {
        sampled.insert(net.acoustid_pool.pick_random(&empty).unwrap());
    }
    assert!(sampled.len() >= 10, "expected diverse random draws, got {}", sampled.len());

    // Local mock AcoustID server:
    // Attempt 1 -> HTTP 400 error code 4 (invalid API key)
    // Attempt 2 -> HTTP 429 rate limited
    // Attempt 3 -> HTTP 200 ok with matching recording
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_keys: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen_keys);

    let server = std::thread::spawn(move || {
        for step in 0..3 {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut raw = String::new();
            let mut buf = [0u8; 4096];
            while !raw.contains("\r\n\r\n") {
                let n = socket.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                raw.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            let key = raw
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("acoustid-app-key")
                        .then(|| v.trim().to_string())
                })
                .unwrap_or_default();
            seen_clone.lock().unwrap().push(key);

            let (status, body) = match step {
                0 => (
                    "400 Bad Request",
                    r#"{"status":"error","error":{"code":4,"message":"invalid API key"}}"#,
                ),
                1 => ("429 Too Many Requests", r#"{"status":"error","error":{"code":10}}"#),
                _ => (
                    "200 OK",
                    r#"{"status":"ok","results":[{"id":"ac-track-99","score":0.97,"recordings":[{"id":"11111111-2222-3333-4444-555555555555","duration":240,"title":"Failover Song","artists":[{"id":"aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee","name":"Pool Artist"}]}]}]}"#,
                ),
            };
            write!(
                socket,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .unwrap();
    let mut trace = providers::PrintTrace::default();
    let rows = net
        .acoustic_lookup_with_endpoint(
            &client,
            &format!("http://{addr}/v2/lookup"),
            "custom-bad-key",
            "l2enBZ871y",
            240,
            "AQAA-TEST-FP",
            &mut trace,
        )
        .await
        .expect("should succeed after automatically switching random keys");
    server.join().unwrap();

    let keys_used = seen_keys.lock().unwrap().clone();
    assert_eq!(keys_used.len(), 3);
    assert_eq!(keys_used[0], "custom-bad-key");
    assert!(providers::AcoustidKeyPool::is_pool_key(&keys_used[1]));
    assert!(providers::AcoustidKeyPool::is_pool_key(&keys_used[2]));
    assert_ne!(keys_used[1], keys_used[2]);
    assert!(net.acoustid_pool.is_in_cooldown(&keys_used[0]));
    assert!(net.acoustid_pool.is_in_cooldown(&keys_used[1]));
    assert!(!net.acoustid_pool.is_in_cooldown(&keys_used[2]));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tags.title, "Failover Song");
    assert!(trace.message.contains("自动随机切换 2 次"));
}

#[test]
fn custom_save_rename_subfolder_and_tag_protection_lock() {
    use std::time::{SystemTime, UNIX_EPOCH};

    // 1. Rename template & filename sanitizer
    let sample_tags = audio::Tags {
        title: "Shape of You: Live?".into(),
        artist: "Ed Sheeran".into(),
        album: "÷ (Divide)".into(),
        track: "4/16".into(),
        date: "2017-03-03".into(),
        genre: "Pop/Dance".into(),
        ..Default::default()
    };
    assert_eq!(
        desktop::render_rename_stem("{Artist} - {Title}", &sample_tags, "orig"),
        "Ed Sheeran - Shape of You Live"
    );
    assert_eq!(
        desktop::render_rename_stem("{Track} - {Artist} - {Title}", &sample_tags, "orig"),
        "04 - Ed Sheeran - Shape of You Live"
    );
    let no_artist_tags = audio::Tags {
        title: "Solo Track".into(),
        ..Default::default()
    };
    assert_eq!(
        desktop::render_rename_stem("{Artist} - {Title}", &no_artist_tags, "orig"),
        "Solo Track"
    );
    assert_eq!(
        desktop::resolve_subfolder_segments("artist_album", &sample_tags),
        vec!["Ed Sheeran".to_string(), "÷ (Divide)".to_string()]
    );
    assert_eq!(
        desktop::resolve_subfolder_segments("year", &sample_tags),
        vec!["2017".to_string()]
    );

    // 2. Original Data Protection (`fill_missing_only`) & ID3 Fields Lock (`locked_fields`)
    let protect_cfg = providers::Settings {
        country: "HK".into(),
        fill_missing_only: true,
        locked_fields: vec!["genre".into(), "year".into(), "cover".into()],
        ..Default::default()
    };
    assert!(protect_cfg.is_field_locked("genre"));
    assert!(protect_cfg.is_field_locked("date"));
    assert!(protect_cfg.is_field_locked("cover"));
    assert!(!protect_cfg.is_field_locked("album"));

    let existing_dec = enrich::FieldDecision {
        field: "title".into(),
        label: "歌曲名".into(),
        frame_id: "TIT2".into(),
        value: "New Title".into(),
        previous_value: "Original Title".into(),
        source: "SpotAPI".into(),
        tier: "E2".into(),
        weight: 88,
        action: "updated".into(),
        candidates: vec![],
    };
    let protected = enrich::apply_field_protection("title", existing_dec, "Original Title", &protect_cfg);
    assert_eq!(protected.value, "Original Title");
    assert_eq!(protected.action, "kept_local");

    let missing_dec = enrich::FieldDecision {
        field: "album".into(),
        label: "专辑".into(),
        frame_id: "TALB".into(),
        value: "Filled Album".into(),
        previous_value: String::new(),
        source: "SpotAPI".into(),
        tier: "E2".into(),
        weight: 88,
        action: "added".into(),
        candidates: vec![],
    };
    let filled = enrich::apply_field_protection("album", missing_dec, "", &protect_cfg);
    assert_eq!(filled.value, "Filled Album");
    assert_eq!(filled.action, "added");

    // Locked empty field stays empty even when missing
    let locked_empty = enrich::FieldDecision {
        field: "genre".into(),
        label: "流派".into(),
        frame_id: "TCON".into(),
        value: "Pop".into(),
        previous_value: String::new(),
        source: "iTunes".into(),
        tier: "E2".into(),
        weight: 84,
        action: "added".into(),
        candidates: vec![],
    };
    let locked_res = enrich::apply_field_protection("genre", locked_empty, "", &protect_cfg);
    assert_eq!(locked_res.value, "");
    assert_eq!(locked_res.action, "kept_local");

    // 3. Real MP3 temp test: Save as New File + Subfolder (`artist_album`) + Auto Rename
    let probe_mp3 = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../third_party/shazamio-core-rust/tests/data/probe.mp3");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!("id3_custom_save_test_{nonce}"));
    let src_dir = tmp_dir.join("src");
    let out_dir = tmp_dir.join("out");
    std::fs::create_dir_all(&src_dir).unwrap();
    let src_mp3 = src_dir.join("messy_01.mp3");
    std::fs::copy(&probe_mp3, &src_mp3).unwrap();
    let orig_bytes = std::fs::read(&src_mp3).unwrap();

    let song = audio::scan_one(&src_mp3).unwrap();
    let mut res = Resolution {
        status: "matched".into(),
        tags: audio::Tags {
            title: "七里香".into(),
            artist: "周杰伦".into(),
            album: "七里香".into(),
            track: "2/10".into(),
            date: "2004".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let save_new_cfg = providers::Settings {
        country: "HK".into(),
        auto_write: true,
        id3_v23: true,
        auto_rename: true,
        rename_pattern: "{Artist} - {Title}".into(),
        save_as_new: true,
        save_output_dir: out_dir.to_string_lossy().to_string(),
        save_to_subfolder: true,
        subfolder_by: "artist_album".into(),
        ..Default::default()
    };
    let returned = desktop::apply_auto_write(&song, &mut res, None, 4, &save_new_cfg, None);
    assert!(returned.is_none(), "save_as_new must leave original workspace item intact");
    assert_eq!(
        std::fs::read(&src_mp3).unwrap(),
        orig_bytes,
        "original file must remain completely untouched in Save as New File mode"
    );
    let wr = res.write_receipt.as_ref().unwrap();
    assert!(wr.written);
    let expected_new = out_dir.join("周杰伦").join("七里香").join("周杰伦 - 七里香.mp3");
    assert!(expected_new.is_file(), "expected new saved file at {expected_new:?}");
    let rescanned_new = audio::scan_one(&expected_new).unwrap();
    assert_eq!(rescanned_new.tags.title, "七里香");
    assert_eq!(rescanned_new.tags.artist, "周杰伦");

    // 4. Real MP3 temp test: Overwrite + In-place Auto Rename preserves stable song.id
    let mut res2 = Resolution {
        status: "matched".into(),
        tags: audio::Tags {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let rename_cfg = providers::Settings {
        country: "HK".into(),
        auto_write: true,
        id3_v23: true,
        auto_rename: true,
        rename_pattern: "{Artist} - {Title}".into(),
        save_as_new: false,
        ..Default::default()
    };
    let refreshed = desktop::apply_auto_write(&song, &mut res2, None, 3, &rename_cfg, None)
        .expect("in-place write + rename should return refreshed song");
    assert_eq!(refreshed.id, song.id, "stable song.id must be preserved after in-place rename");
    assert_eq!(refreshed.name, "周杰伦 - 晴天.mp3");
    assert!(src_dir.join("周杰伦 - 晴天.mp3").is_file());
    assert!(!src_mp3.exists());
    assert_eq!(refreshed.tags.title, "晴天");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn manual_single_and_batch_edit_clears_fields_and_blocks_title_in_batch() {
    use std::collections::BTreeMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    let probe_mp3 = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../third_party/shazamio-core-rust/tests/data/probe.mp3");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!("id3_manual_edit_test_{nonce}"));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let mp3_a = tmp_dir.join("track_a.mp3");
    let mp3_b = tmp_dir.join("track_b.mp3");
    std::fs::copy(&probe_mp3, &mp3_a).unwrap();
    std::fs::copy(&probe_mp3, &mp3_b).unwrap();

    // Seed two tracks with distinct titles, initial cover & comment
    let png_a = minimal_png_bytes(b'X');
    let png_b = minimal_png_bytes(b'Y');
    audio::write_tags_atomic(
        &mp3_a,
        &audio::Tags {
            title: "Song Alpha".into(),
            artist: "Old Artist".into(),
            album: "".into(),
            comment: "to be cleared".into(),
            ..Default::default()
        },
        Some(&png_a),
        true,
        3,
    )
    .unwrap();
    audio::write_tags_atomic(
        &mp3_b,
        &audio::Tags {
            title: "Song Beta".into(),
            artist: "Another Artist".into(),
            album: "Existing Album".into(),
            ..Default::default()
        },
        None,
        true,
        3,
    )
    .unwrap();

    let mut song_a = audio::scan_one(&mp3_a).unwrap();
    let mut song_b = audio::scan_one(&mp3_b).unwrap();
    song_a.id = "id-a".into();
    song_b.id = "id-b".into();
    let db = std::sync::Mutex::new(desktop::cache(std::path::Path::new(":memory:")).unwrap());

    // 1. Single-track manual edit: edit title + bpm + clear comment + remove cover
    let mut single_patch = BTreeMap::new();
    single_patch.insert("title".into(), "Song Alpha (Manual)".into());
    single_patch.insert("bpm".into(), "128".into());
    single_patch.insert("comment".into(), String::new());
    single_patch.insert("lyrics".into(), "[00:01.00]Manual lyric line".into());
    let single_rep = desktop::apply_manual_edit_batch(
        std::slice::from_ref(&song_a),
        &single_patch,
        &audio::CoverEditAction::Remove,
        false,
        false,
        true,
        Some(&db),
    );
    assert_eq!(single_rep.updated, 1);
    assert_eq!(single_rep.failed, 0);
    let updated_a = single_rep.items[0].song.clone().unwrap();
    assert_eq!(updated_a.id, "id-a");
    assert_eq!(updated_a.tags.title, "Song Alpha (Manual)");
    assert_eq!(updated_a.tags.bpm, "128");
    assert_eq!(updated_a.tags.comment, "");
    assert_eq!(updated_a.tags.lyrics, "[00:01.00]Manual lyric line");
    assert!(!updated_a.cover.present, "cover must be removed");
    assert!(single_rep.items[0].receipt.backup_saved);

    // 2. Batch edit across 2 tracks: even if `title` is injected, backend MUST keep each song's own title,
    //    unify artist + genre + cover, and auto-number tracks 1/2 and 2/2.
    let mut batch_patch = BTreeMap::new();
    batch_patch.insert("title".into(), "FORBIDDEN_OVERWRITE".into());
    batch_patch.insert("artist".into(), "Unified Artist".into());
    batch_patch.insert("genre".into(), "Cantopop".into());
    let batch_rep = desktop::apply_manual_edit_batch(
        &[updated_a.clone(), song_b.clone()],
        &batch_patch,
        &audio::CoverEditAction::Replace(png_b.clone()),
        true,
        false,
        true,
        Some(&db),
    );
    assert_eq!(batch_rep.updated, 2);
    assert_eq!(batch_rep.failed, 0);
    let after_a = batch_rep.items[0].song.as_ref().unwrap();
    let after_b = batch_rep.items[1].song.as_ref().unwrap();
    assert_eq!(after_a.tags.title, "Song Alpha (Manual)");
    assert_eq!(after_b.tags.title, "Song Beta");
    assert_eq!(after_a.tags.artist, "Unified Artist");
    assert_eq!(after_b.tags.artist, "Unified Artist");
    assert_eq!(after_a.tags.genre, "Cantopop");
    assert_eq!(after_b.tags.genre, "Cantopop");
    assert_eq!(after_a.tags.track, "1/2");
    assert_eq!(after_b.tags.track, "2/2");
    assert_eq!(audio::read_front_cover_bytes(&mp3_a), Some(png_b.clone()));
    assert_eq!(audio::read_front_cover_bytes(&mp3_b), Some(png_b));

    // 3. Batch column edit with `only_fill_empty = true`: fills empty album on A without overwriting B's existing album
    let mut fill_patch = BTreeMap::new();
    fill_patch.insert("album".into(), "Filled Album".into());
    let fill_rep = desktop::apply_manual_edit_batch(
        &[after_a.clone(), after_b.clone()],
        &fill_patch,
        &audio::CoverEditAction::Keep,
        false,
        true,
        true,
        None,
    );
    assert_eq!(fill_rep.updated, 1);
    assert_eq!(fill_rep.items[0].song.as_ref().unwrap().tags.album, "Filled Album");
    assert_eq!(fill_rep.items[1].receipt.status, "unchanged");
    assert_eq!(audio::scan_one(&mp3_b).unwrap().tags.album, "Existing Album");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
