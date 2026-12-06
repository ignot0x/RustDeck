//! Home Assistant REST API.

use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde_json::json;

use crate::model::HaAuth;

pub const HA_ACTIONS: [&str; 3] = ["toggle", "turn_on", "turn_off"];

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(6)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn base(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

pub fn test_connection(auth: &HaAuth) -> Result<()> {
    if auth.url.trim().is_empty() || auth.token.trim().is_empty() {
        bail!("URL und Token angeben");
    }
    let resp = agent()
        .get(format!("{}/api/", base(&auth.url)))
        .header("Authorization", format!("Bearer {}", auth.token.trim()))
        .call()?;
    match resp.status().as_u16() {
        200..=299 => Ok(()),
        401 | 403 => bail!("Token ungültig"),
        code => bail!("Server antwortet mit HTTP {code}"),
    }
}

pub fn call_service(auth: &HaAuth, entity_id: &str, action: &str) -> Result<()> {
    if auth.url.trim().is_empty() || auth.token.trim().is_empty() {
        bail!("Home Assistant ist nicht eingerichtet");
    }
    let (domain, _) = entity_id
        .split_once('.')
        .ok_or_else(|| anyhow!("Ungültige Entity-ID „{entity_id}“"))?;
    if !HA_ACTIONS.contains(&action) {
        bail!("Unbekannte Aktion „{action}“");
    }
    let resp = agent()
        .post(format!("{}/api/services/{domain}/{action}", base(&auth.url)))
        .header("Authorization", format!("Bearer {}", auth.token.trim()))
        .send_json(json!({ "entity_id": entity_id }))?;
    match resp.status().as_u16() {
        200..=299 => Ok(()),
        400 | 404 => bail!("Dienst {domain}.{action} gibt es nicht"),
        401 | 403 => bail!("Token ungültig"),
        code => bail!("HTTP {code}"),
    }
}

/// Entity ids look like `domain.object_id`.
pub fn valid_entity_id(id: &str) -> bool {
    let Some((domain, object)) = id.split_once('.') else { return false };
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    ok(domain) && ok(object)
}
