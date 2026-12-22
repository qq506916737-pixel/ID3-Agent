use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

use crate::errors::ShazamError;

/// Device profile sent in the recognition route segment.
/// Note: `track_about` always uses the `iphone` profile, matching upstream ShazamIO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    #[default]
    Iphone,
    Android,
    Web,
}

impl Device {
    pub const fn as_str(self) -> &'static str {
        match self {
            Device::Iphone => "iphone",
            Device::Android => "android",
            Device::Web => "web",
        }
    }
}

impl fmt::Display for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Device {
    type Err = ShazamError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "iphone" => Ok(Device::Iphone),
            "android" => Ok(Device::Android),
            "web" => Ok(Device::Web),
            other => Err(ShazamError::InvalidArgument(format!(
                "{other:?} is not a valid Device"
            ))),
        }
    }
}

/// All Shazam chart music genres supported by the CSV chart endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GenreMusic {
    #[serde(rename = "pop")]
    Pop,
    #[serde(rename = "hip-hop-rap")]
    HipHopRap,
    #[serde(rename = "dance")]
    Dance,
    #[serde(rename = "electronic")]
    Electronic,
    #[serde(rename = "randb-soul")]
    RnbSoul,
    #[serde(rename = "alternative")]
    Alternative,
    #[serde(rename = "rock")]
    Rock,
    #[serde(rename = "latin")]
    Latin,
    #[serde(rename = "film-tv-and-stage")]
    FilmTvStage,
    #[serde(rename = "country")]
    Country,
    #[serde(rename = "afrobeats")]
    AfroBeats,
    #[serde(rename = "worldwide")]
    Worldwide,
    #[serde(rename = "reggae-dancehall")]
    ReggaeDanceHall,
    #[serde(rename = "house")]
    House,
    #[serde(rename = "k-pop")]
    KPop,
    #[serde(rename = "french-pop")]
    FrenchPop,
    #[serde(rename = "singer-songwriter")]
    SingerSongwriter,
}

impl GenreMusic {
    pub const ALL: &'static [GenreMusic] = &[
        GenreMusic::Pop,
        GenreMusic::HipHopRap,
        GenreMusic::Dance,
        GenreMusic::Electronic,
        GenreMusic::RnbSoul,
        GenreMusic::Alternative,
        GenreMusic::Rock,
        GenreMusic::Latin,
        GenreMusic::FilmTvStage,
        GenreMusic::Country,
        GenreMusic::AfroBeats,
        GenreMusic::Worldwide,
        GenreMusic::ReggaeDanceHall,
        GenreMusic::House,
        GenreMusic::KPop,
        GenreMusic::FrenchPop,
        GenreMusic::SingerSongwriter,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            GenreMusic::Pop => "pop",
            GenreMusic::HipHopRap => "hip-hop-rap",
            GenreMusic::Dance => "dance",
            GenreMusic::Electronic => "electronic",
            GenreMusic::RnbSoul => "randb-soul",
            GenreMusic::Alternative => "alternative",
            GenreMusic::Rock => "rock",
            GenreMusic::Latin => "latin",
            GenreMusic::FilmTvStage => "film-tv-and-stage",
            GenreMusic::Country => "country",
            GenreMusic::AfroBeats => "afrobeats",
            GenreMusic::Worldwide => "worldwide",
            GenreMusic::ReggaeDanceHall => "reggae-dancehall",
            GenreMusic::House => "house",
            GenreMusic::KPop => "k-pop",
            GenreMusic::FrenchPop => "french-pop",
            GenreMusic::SingerSongwriter => "singer-songwriter",
        }
    }
}

impl fmt::Display for GenreMusic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for GenreMusic {
    type Err = ShazamError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let key = s.trim().to_ascii_lowercase();
        for &g in Self::ALL {
            if g.as_str() == key {
                return Ok(g);
            }
        }
        Err(ShazamError::InvalidArgument(format!(
            "{s:?} is not a valid GenreMusic"
        )))
    }
}
