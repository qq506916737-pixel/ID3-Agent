use crate::errors::ShazamError;
use crate::models::ChartTrack;

pub const CHART_CONTENT_TYPE: &str = "text/csv";

/// Parses a Shazam CSV chart body.
/// Matches upstream `shazamio.charts.parse_chart_csv`:
/// - Skips UTF-8 BOM, blank lines, and the date/caption preamble until the `Rank,Artist,Title` header.
/// - Returns `BadParseData` if no `Rank,Artist,Title` header row is found.
/// - Skips rows whose column count differs from 3 (such as occasional 4-column rows on `film-tv-and-stage`).
pub fn parse_chart_csv(payload: &str) -> Result<Vec<ChartTrack>, ShazamError> {
    let clean = payload.trim_start_matches('\u{feff}');
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(clean.as_bytes());

    let mut found_header = false;
    let mut tracks = Vec::new();

    for rec in rdr.records() {
        let row = rec.map_err(|e| ShazamError::BadParseData(format!("Chart CSV parse error: {e}")))?;
        if !found_header {
            if row.len() == 3
                && row.get(0).map(|s| s.trim_start_matches('\u{feff}')) == Some("Rank")
                && row.get(1) == Some("Artist")
                && row.get(2) == Some("Title")
            {
                found_header = true;
            }
            continue;
        }
        if row.len() != 3 {
            continue;
        }
        let rank: u32 = row[0].trim().parse().map_err(|e| {
            ShazamError::BadParseData(format!("Invalid chart rank {:?}: {e}", &row[0]))
        })?;
        tracks.push(ChartTrack {
            rank,
            artist: row[1].to_string(),
            title: row[2].to_string(),
        });
    }

    if !found_header {
        return Err(ShazamError::BadParseData(
            "Chart CSV carries no Rank,Artist,Title header".into(),
        ));
    }

    Ok(tracks)
}
