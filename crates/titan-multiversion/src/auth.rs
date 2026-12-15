//! Mojang session check (`hasJoined`) over wasi:http.

use crate::proto::buf::uuid_from_str;

#[derive(Debug, Clone)]
pub struct Property {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub id: u128,
    pub name: String,
    pub properties: Vec<Property>,
}

const CONNECT_TIMEOUT_NS: u64 = 5_000_000_000;
const RESPONSE_TIMEOUT_NS: u64 = 10_000_000_000;

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Result of a finished session check.
pub enum AuthOutcome {
    /// Mojang confirmed the session.
    Ok(Profile),
    /// 204 / no content: the player has no valid session for this server.
    InvalidSession,
    /// Something else went wrong (network, 5xx, bad JSON).
    Error(String),
}

/// The address to ask: `{session_server}/session/minecraft/hasJoined?username=..&serverId=..[&ip=..]`.
pub fn check_url(session_server: &str, username: &str, server_hash: &str, ip: Option<&str>) -> String {
    let mut url = format!("{}/session/minecraft/hasJoined?username={}&serverId={}", session_server.trim_end_matches('/'), url_encode(username), url_encode(server_hash));
    if let Some(ip) = ip {
        url.push_str("&ip=");
        url.push_str(&url_encode(ip));
    }
    url
}

/// Reads the session server's answer: its status code and body.
pub fn outcome(status: u16, body: &[u8]) -> AuthOutcome {
    match status {
        204 | 404 => AuthOutcome::InvalidSession,
        200 => parse_profile(body),
        other => AuthOutcome::Error(format!("session server returned {other}")),
    }
}

pub fn parse_profile(json: &[u8]) -> AuthOutcome {
    let v: serde_json::Value = match serde_json::from_slice(json) {
        Ok(v) => v,
        Err(e) => return AuthOutcome::Error(format!("bad json: {e}")),
    };
    let Some(id) = v.get("id").and_then(|i| i.as_str()).and_then(uuid_from_str) else {
        return AuthOutcome::Error("profile without id".into());
    };
    let name = v.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
    let properties = v
        .get("properties")
        .and_then(|p| p.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    Some(Property {
                        name: p.get("name")?.as_str()?.to_string(),
                        value: p.get("value")?.as_str()?.to_string(),
                        signature: p.get("signature").and_then(|s| s.as_str()).map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    AuthOutcome::Ok(Profile { id, name, properties })
}
