use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::OnceCell;

use crate::endpoints::Endpoints;
use crate::errors::ShazamError;
use crate::http::{HeaderList, ShazamHttpClient};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationCity {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(alias = "urlName")]
    pub url_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationCountry {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, alias = "urlName")]
    pub url_name: String,
    #[serde(default)]
    pub cities: Vec<LocationCity>,
}

#[derive(Debug, Clone, Deserialize)]
struct LocationsPayload {
    countries: Vec<LocationCountry>,
}

/// Resolves Shazam chart country and city URL slugs from `/services/charts/locations`.
#[derive(Clone)]
pub struct GeoService {
    http: Arc<ShazamHttpClient>,
    endpoints: Arc<Endpoints>,
    language: String,
    cache: Arc<OnceCell<Vec<LocationCountry>>>,
}

impl GeoService {
    pub fn new(http: Arc<ShazamHttpClient>, endpoints: Arc<Endpoints>, language: String) -> Self {
        Self {
            http,
            endpoints,
            language,
            cache: Arc::new(OnceCell::new()),
        }
    }

    pub async fn countries(
        &self,
        headers: &HeaderList,
        proxy: Option<&str>,
    ) -> Result<Vec<LocationCountry>, ShazamError> {
        let countries = self
            .cache
            .get_or_try_init(|| async {
                let doc = self
                    .http
                    .request_json("GET", &self.endpoints.locations, headers, None, proxy)
                    .await?;
                let parsed: LocationsPayload = serde_json::from_value(doc).map_err(|e| {
                    ShazamError::BadParseData(format!("Invalid Shazam locations payload: {e}"))
                })?;
                Ok::<_, ShazamError>(parsed.countries)
            })
            .await?;
        Ok(countries.clone())
    }

    /// Returns a country's chart URL slug (e.g. `"RU"` -> `"russia"`).
    pub async fn country_url_name(
        &self,
        country_code: &str,
        headers: &HeaderList,
        proxy: Option<&str>,
    ) -> Result<String, ShazamError> {
        let target = country_code.trim();
        for entry in self.countries(headers, proxy).await? {
            if entry.id == target && !entry.url_name.is_empty() {
                return Ok(entry.url_name);
            }
        }
        Err(ShazamError::BadCountryName(format!(
            "Country not found, check the country code: {target}"
        )))
    }

    /// Returns a city's chart URL slug within the given country (e.g. `"RU"`, `"Moscow"` -> `"moscow"`).
    pub async fn city_url_name(
        &self,
        country_code: &str,
        city: &str,
        headers: &HeaderList,
        proxy: Option<&str>,
    ) -> Result<String, ShazamError> {
        let target_country = country_code.trim();
        let target_city = city.trim();
        for entry in self.countries(headers, proxy).await? {
            if entry.id == target_country {
                for city_entry in entry.cities {
                    if city_entry.name == target_city {
                        return Ok(city_entry.url_name);
                    }
                }
            }
        }
        Err(ShazamError::BadCityName(format!(
            "City not found, check the city name: {target_city}"
        )))
    }

    pub fn language(&self) -> &str {
        &self.language
    }
}
