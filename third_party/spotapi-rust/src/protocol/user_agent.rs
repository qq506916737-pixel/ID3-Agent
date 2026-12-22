//! Browser User-Agent metadata used by `clienttoken` and Spotify Connect device registration.

pub const WEB_PLAYER_MODEL: &str = "web_player";

pub const DEFAULT_CHROME_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserAgentInfo {
    pub raw: String,
    pub os: String,
    pub os_version: String,
    pub browser: String,
    pub browser_version: String,
    pub platform_identifier: String,
}

impl UserAgentInfo {
    pub fn parse(ua: &str) -> Self {
        let lower = ua.to_ascii_lowercase();
        let (os, os_version) = if let Some(idx) = lower.find("windows nt ") {
            let rest = &ua[idx + "windows nt ".len()..];
            let ver: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            (
                "windows".to_string(),
                if ver.is_empty() { "10".to_string() } else { ver },
            )
        } else if lower.contains("mac os x") {
            ("osx".to_string(), "10_15_7".to_string())
        } else if lower.contains("linux") {
            ("linux".to_string(), "x86_64".to_string())
        } else {
            ("windows".to_string(), "10".to_string())
        };

        let (browser, browser_version) = if let Some(idx) = lower.find("chrome/") {
            let rest = &ua[idx + "chrome/".len()..];
            let ver: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            ("chrome".to_string(), ver)
        } else if let Some(idx) = lower.find("firefox/") {
            let rest = &ua[idx + "firefox/".len()..];
            let ver: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            ("firefox".to_string(), ver)
        } else {
            ("chrome".to_string(), "136.0.0.0".to_string())
        };

        let platform_identifier = format!("web_player;{os};{browser};{browser_version};desktop");
        Self {
            raw: ua.to_string(),
            os,
            os_version,
            browser,
            browser_version,
            platform_identifier,
        }
    }
}

impl Default for UserAgentInfo {
    fn default() -> Self {
        Self::parse(DEFAULT_CHROME_UA)
    }
}
