pub mod fingerprinting;

use fingerprinting::algorithm::{
    fingerprint_bytes, fingerprint_file, fingerprint_windows_bytes, fingerprint_windows_file,
    SampledWindow,
};
use std::{
    error::Error,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub const DEFAULT_SEGMENT_SECONDS: u32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchParams {
    pub segment_duration_seconds: u32,
}

impl Default for SearchParams {
    fn default() -> Self {
        Self {
            segment_duration_seconds: DEFAULT_SEGMENT_SECONDS,
        }
    }
}

impl SearchParams {
    pub fn new(segment_duration_seconds: u32) -> Result<Self, Box<dyn Error + Send + Sync>> {
        if segment_duration_seconds == 0 {
            return Err("segment_duration_seconds must be at least 1 and at most 4294967295".into());
        }
        Ok(Self {
            segment_duration_seconds,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureSong {
    pub samples: u32,
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub uri: String,
    pub samples_ms: u32,
    pub timestamp: u64,
    pub timezone: String,
}

impl Signature {
    pub fn song(&self) -> SignatureSong {
        SignatureSong {
            samples: self.samples_ms,
            uri: self.uri.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WindowSignature {
    pub signature: Signature,
    pub offset_ms: u32,
    pub total_duration_ms: u32,
    pub window_index: usize,
    pub rms: f32,
}

#[derive(Debug, Clone)]
pub struct Recognizer {
    segment_duration_seconds: u32,
}

impl Default for Recognizer {
    fn default() -> Self {
        Self {
            segment_duration_seconds: DEFAULT_SEGMENT_SECONDS,
        }
    }
}

impl Recognizer {
    pub fn new(segment_duration_seconds: u32) -> Result<Self, Box<dyn Error + Send + Sync>> {
        if segment_duration_seconds == 0 {
            return Err("segment duration must be positive".into());
        }
        Ok(Self {
            segment_duration_seconds,
        })
    }

    pub fn segment_duration_seconds(&self) -> u32 {
        self.segment_duration_seconds
    }

    pub fn set_segment_duration_seconds(
        &mut self,
        segment_duration_seconds: u32,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        if segment_duration_seconds == 0 {
            return Err("segment duration must be positive".into());
        }
        self.segment_duration_seconds = segment_duration_seconds;
        Ok(())
    }

    pub fn recognize_path(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<Signature, Box<dyn Error + Send + Sync>> {
        self.recognize_path_with_params(path, None)
    }

    pub fn recognize_path_with_params(
        &self,
        path: impl AsRef<Path>,
        options: Option<&SearchParams>,
    ) -> Result<Signature, Box<dyn Error + Send + Sync>> {
        let p = path.as_ref();
        let secs = options
            .map(|o| o.segment_duration_seconds)
            .unwrap_or(self.segment_duration_seconds);
        let fp = fingerprint_file(p, Some(secs)).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(Self::signature(fp))
    }

    pub fn recognize_bytes(
        &self,
        bytes: Vec<u8>,
    ) -> Result<Signature, Box<dyn Error + Send + Sync>> {
        self.recognize_bytes_with_params(bytes, None)
    }

    pub fn recognize_bytes_with_params(
        &self,
        bytes: Vec<u8>,
        options: Option<&SearchParams>,
    ) -> Result<Signature, Box<dyn Error + Send + Sync>> {
        let secs = options
            .map(|o| o.segment_duration_seconds)
            .unwrap_or(self.segment_duration_seconds);
        let fp = fingerprint_bytes(bytes, Some(secs))
            .map_err(|e| format!("the byte payload: {e}"))?;
        Ok(Self::signature(fp))
    }

    pub fn recognize_windows_path(
        &self,
        path: impl AsRef<Path>,
        options: Option<&SearchParams>,
        max_windows: usize,
    ) -> Result<Vec<WindowSignature>, Box<dyn Error + Send + Sync>> {
        self.recognize_windows_path_with_hint(path, None, options, max_windows)
    }

    pub fn recognize_windows_path_with_hint(
        &self,
        path: impl AsRef<Path>,
        duration_hint_ms: Option<u64>,
        options: Option<&SearchParams>,
        max_windows: usize,
    ) -> Result<Vec<WindowSignature>, Box<dyn Error + Send + Sync>> {
        let p = path.as_ref();
        let secs = options
            .map(|o| o.segment_duration_seconds)
            .unwrap_or(self.segment_duration_seconds);
        let windows = fingerprint_windows_file(p, duration_hint_ms, Some(secs), max_windows)
            .map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(windows.into_iter().map(Self::window_signature).collect())
    }

    pub fn recognize_windows_bytes(
        &self,
        bytes: Vec<u8>,
        options: Option<&SearchParams>,
        max_windows: usize,
    ) -> Result<Vec<WindowSignature>, Box<dyn Error + Send + Sync>> {
        let secs = options
            .map(|o| o.segment_duration_seconds)
            .unwrap_or(self.segment_duration_seconds);
        let windows = fingerprint_windows_bytes(bytes, Some(secs), max_windows)
            .map_err(|e| format!("the byte payload: {e}"))?;
        Ok(windows.into_iter().map(Self::window_signature).collect())
    }

    fn window_signature(w: SampledWindow) -> WindowSignature {
        WindowSignature {
            signature: Self::signature(w.fingerprint),
            offset_ms: w.offset_ms,
            total_duration_ms: w.total_duration_ms,
            window_index: w.window_index,
            rms: w.rms,
        }
    }

    fn signature(fp: fingerprinting::signature_format::Fingerprint) -> Signature {
        Signature {
            uri: fp.to_data_uri(),
            samples_ms: fp.duration_ms(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|x| x.as_millis() as u64)
                .unwrap_or_default(),
            timezone: "Europe/Paris".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fingerprinting::algorithm::{plan_window_offsets_ms, rms_i16};
    use fingerprinting::probe_path;

    #[test]
    fn rejects_zero() {
        assert!(Recognizer::new(0).is_err());
        assert!(SearchParams::new(0).is_err());
    }

    #[test]
    fn has_default() {
        assert_eq!(
            Recognizer::new(DEFAULT_SEGMENT_SECONDS)
                .unwrap()
                .segment_duration_seconds(),
            12
        );
        assert_eq!(Recognizer::default().segment_duration_seconds(), 12);
        assert_eq!(SearchParams::default().segment_duration_seconds, 12);
    }

    #[test]
    fn search_params_overrides_recognizer_default() {
        let rec = Recognizer::new(5).unwrap();
        let params = SearchParams::new(4).unwrap();
        let sig = rec
            .recognize_path_with_params(probe_path("probe.flac"), Some(&params))
            .unwrap();
        assert_eq!(sig.samples_ms, 4000);
    }

    #[test]
    fn window_zero_matches_recognize_path_exactly() {
        let rec = Recognizer::new(4).unwrap();
        let single = rec.recognize_path(probe_path("probe.flac")).unwrap();
        let windows = rec
            .recognize_windows_path(probe_path("probe.flac"), None, 3)
            .unwrap();
        assert!(windows.len() >= 2);
        assert_eq!(windows[0].window_index, 0);
        assert_eq!(windows[0].signature.uri, single.uri);
        assert_eq!(windows[0].signature.samples_ms, single.samples_ms);
        assert!(windows[0].rms > 0.05);
    }

    #[test]
    fn plan_window_offsets_center_first_and_bounded() {
        // Short clip (<= segment): single window at 0
        assert_eq!(plan_window_offsets_ms(8_000, 12, 3), vec![0]);

        // 30s short track with 12s window: center (9s) first, then early & late
        let short = plan_window_offsets_ms(30_000, 12, 3);
        assert_eq!(short.len(), 3);
        assert_eq!(short[0], 9_000);
        assert!(short.iter().all(|&o| o <= 18_000));

        // 4-minute standard track
        let std_track = plan_window_offsets_ms(240_000, 12, 3);
        assert_eq!(std_track.len(), 3);
        assert_eq!(std_track[0], 114_000);

        // 2-hour long mix
        let long_mix = plan_window_offsets_ms(7_200_000, 12, 5);
        assert_eq!(long_mix.len(), 5);
        assert_eq!(long_mix[0], (7_200_000 - 12_000) / 2);
    }

    #[test]
    fn rms_detects_silence_vs_signal() {
        assert_eq!(rms_i16(&[0; 1024]), 0.0);
        assert!(rms_i16(&[16384; 1024]) > 0.45);
    }

    #[test]
    fn seek_windows_work_on_mp3_fixture() {
        let rec = Recognizer::new(3).unwrap();
        let windows = rec
            .recognize_windows_path_with_hint(probe_path("probe.mp3"), Some(700_000), None, 2)
            .unwrap();
        assert!(!windows.is_empty());
        assert!(windows[0].signature.uri.starts_with("data:audio/vnd.shazam.sig;base64,"));
    }
}
