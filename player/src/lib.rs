//! Validation of the untrusted GearLab motion request.
use serde::Deserialize;

pub const MAX_SETTINGS_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MotionRequest {
    pub schema: u64,
    pub seq: u64,
    pub document_id: String,
    pub study: u64,
    pub name: String,
    pub origin: Origin,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Attached,
    Button,
}

/// Parse only the narrowly defined request; unrelated plugin settings are ignored.
pub fn parse_request(bytes: &[u8]) -> Result<MotionRequest, &'static str> {
    if bytes.len() > MAX_SETTINGS_BYTES {
        return Err("settings file too large");
    }
    // Deserialize the top-level map directly, so duplicate motion_request_v1 keys
    // cannot be silently collapsed by serde_json::Value.
    #[derive(Deserialize)]
    struct Settings {
        motion_request_v1: MotionRequest,
    }
    let settings: Settings = serde_json::from_slice(bytes).map_err(|_| "invalid request")?;
    let r = settings.motion_request_v1;
    if r.schema != 1
        || r.name != "GearLab motion"
        || r.document_id.is_empty()
        || r.document_id.len() > 128
        || r.seq == 0
    {
        return Err("invalid request");
    }
    Ok(r)
}

mod bridge;
/// Handle a fresh request exactly once.
mod receipt;
pub fn handle() -> Result<(), String> {
    bridge::handle()
}

#[cfg(test)]
mod tests {
    use super::*;
    const VALID: &str = r#"{"motion_request_v1":{"schema":1,"seq":5,"document_id":"doc","study":2,"name":"GearLab motion","origin":"attached"}}"#;
    #[test]
    fn valid() {
        assert_eq!(parse_request(VALID.as_bytes()).unwrap().seq, 5);
    }
    #[test]
    fn invalid_fields() {
        for s in [
            VALID.replace("\"attached\"", "\"other\""),
            VALID.replace("\"schema\":1", "\"schema\":2"),
            VALID.replace("\"seq\":5", "\"seq\":-1"),
            VALID.replace("\"study\":2", "\"study\":2.0"),
            VALID.replace("\"doc\"", "\"\""),
            VALID.replace("\"schema\":1", "\"schema\":1,\"unexpected\":0"),
        ] {
            assert!(parse_request(s.as_bytes()).is_err());
        }
    }
    #[test]
    fn limits_and_duplicates() {
        assert!(parse_request(&vec![b' '; MAX_SETTINGS_BYTES + 1]).is_err());
        let duplicate = VALID.replace("\"schema\":1", "\"schema\":1,\"schema\":1");
        assert!(parse_request(duplicate.as_bytes()).is_err());
    }
}
