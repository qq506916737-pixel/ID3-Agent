//! Account settings, plan card, validation errors, and profile update challenges.

use crate::errors::{Result, SpotApiError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileValidationError {
    pub field: String,
    pub errors: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AccountProfile {
    pub username: String,
    pub email: String,
    pub gender: String,
    pub birthdate: Option<String>,
    pub country: String,
    pub third_party_email: bool,
    pub editable_fields: Vec<String>,
    pub available_countries: Vec<String>,
    pub available_genders: Vec<String>,
    pub password_required_for_email_change: bool,
}

impl std::fmt::Debug for AccountProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountProfile")
            .field("username", &self.username)
            .field("country", &self.country)
            .field("gender", &self.gender)
            .finish()
    }
}

fn str_vec(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

impl AccountProfile {
    pub fn from_value(body: &Value) -> Result<Self> {
        let profile = body
            .get("profile")
            .ok_or_else(|| SpotApiError::base("Spotify returned no account profile"))?;
        let options = body.get("options");
        let username = profile
            .get("username")
            .and_then(Value::as_str)
            .ok_or_else(|| SpotApiError::base("Spotify account profile missing username"))?
            .to_string();
        let email = profile
            .get("email")
            .and_then(Value::as_str)
            .ok_or_else(|| SpotApiError::base("Spotify account profile missing email"))?
            .to_string();
        Ok(Self {
            username,
            email,
            gender: profile
                .get("gender")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            birthdate: profile
                .get("birthdate")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            country: profile
                .get("country")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            third_party_email: profile
                .get("third_party_email")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            editable_fields: str_vec(options.and_then(|o| o.get("editable_fields"))),
            available_countries: str_vec(options.and_then(|o| o.get("available_countries"))),
            available_genders: str_vec(options.and_then(|o| o.get("available_genders"))),
            password_required_for_email_change: options
                .and_then(|o| o.get("is_password_required_on_email_change"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountPlan {
    pub name: String,
    pub description: String,
    pub sub_description: String,
    pub is_premium: Option<bool>,
}

impl AccountPlan {
    pub fn from_next_data(data: &Value) -> Result<Self> {
        let plans = data
            .pointer("/props/pageProps/dynamicWidgets/PlanCard")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no subscription plan card"))?;
        let plan = plans
            .first()
            .and_then(|p| p.get("props"))
            .ok_or_else(|| SpotApiError::base("Spotify returned no subscription plan card"))?;
        let name = plan
            .get("planName")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::base("Spotify returned empty plan name"))?
            .to_string();
        let lower = name.to_ascii_lowercase();
        let is_premium = if lower.contains("premium") {
            Some(true)
        } else if lower.contains("free") {
            Some(false)
        } else {
            None
        };
        Ok(Self {
            name,
            description: plan
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            sub_description: plan
                .get("subDescription")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            is_premium,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AccountChallenge {
    pub url: String,
    pub session_id: String,
    pub server_nonce: String,
}

impl std::fmt::Debug for AccountChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountChallenge")
            .field("url", &self.url)
            .finish()
    }
}
