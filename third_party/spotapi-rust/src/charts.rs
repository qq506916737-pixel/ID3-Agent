//! Editorial Spotify chart playlist shortcuts.

use crate::errors::{Result, SpotApiError};
use crate::models::discovery::Chart;

const CHARTS: &[Chart] = &[
    Chart {
        key: "top-50-global",
        name: "Top 50 - Global",
        playlist_id: "37i9dQZEVXbMDoHDwVN2tF",
    },
    Chart {
        key: "top-50-usa",
        name: "Top 50 - USA",
        playlist_id: "37i9dQZEVXbLRQDuF5jeBp",
    },
    Chart {
        key: "top-songs-global",
        name: "Top Songs - Global",
        playlist_id: "37i9dQZEVXbNG2KDcFcKOF",
    },
    Chart {
        key: "todays-top-hits",
        name: "Today's Top Hits",
        playlist_id: "37i9dQZF1DXcBWIGoYBM5M",
    },
];

pub fn list_charts() -> &'static [Chart] {
    CHARTS
}

pub fn chart(key: &str) -> Result<Chart> {
    CHARTS
        .iter()
        .copied()
        .find(|c| c.key == key)
        .ok_or_else(|| {
            let keys: Vec<&str> = CHARTS.iter().map(|c| c.key).collect();
            SpotApiError::invalid(format!(
                "Unknown chart '{key}'; choose one of {}",
                keys.join(", ")
            ))
        })
}
