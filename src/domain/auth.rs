use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

fn null_as_empty_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(|opt| opt.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionUser {
    pub username: String,
    pub expires_at: i64,
}

#[derive(Clone, Deserialize)]
pub struct MediaMtxAuthRequest {
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub user: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub password: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub token: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub ip: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub action: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub path: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub protocol: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub id: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    pub query: String,
}

impl fmt::Debug for MediaMtxAuthRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaMtxAuthRequest")
            .field("user", &self.user)
            .field("password", &if self.password.is_empty() { "" } else { "***" })
            .field("token", &if self.token.is_empty() { "" } else { "***" })
            .field("ip", &self.ip)
            .field("action", &self.action)
            .field("path", &self.path)
            .field("protocol", &self.protocol)
            .field("id", &self.id)
            .field("query", &if self.query.is_empty() { "" } else { "***" })
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_mediamtx_payload_with_null_fields() {
        let raw = r#"{"user":"rusteye-internal","password":"secret","token":null,"ip":"172.18.0.3","action":"api","path":null,"protocol":null,"id":null,"query":null}"#;
        let req: MediaMtxAuthRequest = serde_json::from_str(raw).unwrap();
        assert_eq!(req.user, "rusteye-internal");
        assert_eq!(req.action, "api");
        assert_eq!(req.id, "");
        assert_eq!(req.token, "");
        assert_eq!(req.path, "");
    }
}
