use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::domain::{AuthService, MediaMtxAuthRequest, SessionUser};
use crate::error::{AppError, AppResult};
use crate::infra::mediamtx::MEDIAMTX_INTERNAL_USER;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct HmacAuthService {
    admin_password_hash: [u8; 32],
    session_secret: Vec<u8>,
    internal_secret_hash: [u8; 32],
    session_ttl_secs: u64,
}

impl HmacAuthService {
    pub fn new(
        admin_password: &str,
        session_secret: &str,
        internal_secret: &str,
        session_ttl_secs: u64,
    ) -> Self {
        Self {
            admin_password_hash: sha256_bytes(admin_password.as_bytes()),
            session_secret: session_secret.as_bytes().to_vec(),
            internal_secret_hash: sha256_bytes(internal_secret.as_bytes()),
            session_ttl_secs: session_ttl_secs.max(300),
        }
    }

    fn sign_payload(&self, payload: &str) -> AppResult<String> {
        let mut mac = HmacSha256::new_from_slice(&self.session_secret)
            .map_err(|_| AppError::Internal("Gagal menginisialisasi HMAC signer".to_string()))?;
        mac.update(payload.as_bytes());
        let encoded = URL_SAFE_NO_PAD.encode(payload.as_bytes());
        let sig = hex::encode(mac.finalize().into_bytes());
        Ok(format!("{encoded}.{sig}"))
    }

    fn verify_and_decode(&self, token: &str) -> Option<String> {
        let (encoded, sig_hex) = token.split_once('.')?;
        let payload_bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
        let payload = String::from_utf8(payload_bytes).ok()?;
        let sig_bytes = hex::decode(sig_hex).ok()?;

        let mut mac = HmacSha256::new_from_slice(&self.session_secret).ok()?;
        mac.update(payload.as_bytes());
        let expected = mac.finalize().into_bytes();

        if expected.as_slice().ct_eq(sig_bytes.as_slice()).unwrap_u8() != 1 {
            return None;
        }
        Some(payload)
    }
}

fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(input);
    hasher.finalize().into()
}

fn random_nonce_hex() -> String {
    let mut bytes = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

impl AuthService for HmacAuthService {
    fn verify_admin_password(&self, candidate: &str) -> bool {
        let candidate_hash = sha256_bytes(candidate.as_bytes());
        candidate_hash.ct_eq(&self.admin_password_hash).unwrap_u8() == 1
    }

    fn create_session_token(&self) -> AppResult<(String, i64)> {
        let exp = Utc::now().timestamp() + self.session_ttl_secs as i64;
        let nonce = random_nonce_hex();
        let payload = format!("v1:admin:{exp}:{nonce}");
        let token = self.sign_payload(&payload)?;
        Ok((token, exp))
    }

    fn verify_session_token(&self, token: &str) -> Option<SessionUser> {
        let payload = self.verify_and_decode(token)?;
        let mut parts = payload.split(':');
        let version = parts.next()?;
        let username = parts.next()?;
        let exp: i64 = parts.next()?.parse().ok()?;
        let _nonce = parts.next()?;
        if parts.next().is_some() || version != "v1" || username.is_empty() {
            return None;
        }
        if exp <= Utc::now().timestamp() {
            return None;
        }
        Some(SessionUser {
            username: username.to_string(),
            expires_at: exp,
        })
    }

    fn create_stream_token(&self, path: &str, ttl_secs: u64) -> AppResult<String> {
        let exp = Utc::now().timestamp() + ttl_secs.max(10) as i64;
        let nonce = random_nonce_hex();
        let payload = format!("st1:{path}:{exp}:{nonce}");
        self.sign_payload(&payload)
    }

    fn verify_stream_token(&self, token: &str, expected_path: &str) -> bool {
        let Some(payload) = self.verify_and_decode(token) else {
            return false;
        };
        let mut parts = payload.split(':');
        let Some(version) = parts.next() else {
            return false;
        };
        let Some(path) = parts.next() else {
            return false;
        };
        let Some(exp_str) = parts.next() else {
            return false;
        };
        let Some(_nonce) = parts.next() else {
            return false;
        };
        if parts.next().is_some() || version != "st1" {
            return false;
        }
        let Ok(exp) = exp_str.parse::<i64>() else {
            return false;
        };
        if exp <= Utc::now().timestamp() {
            return false;
        }
        path.as_bytes().ct_eq(expected_path.as_bytes()).unwrap_u8() == 1
    }

    fn authorize_mediamtx(&self, req: &MediaMtxAuthRequest) -> bool {
        match req.action.as_str() {
            "api" => {
                if req.user != MEDIAMTX_INTERNAL_USER {
                    return false;
                }
                let candidate_hash = sha256_bytes(req.password.as_bytes());
                candidate_hash.ct_eq(&self.internal_secret_hash).unwrap_u8() == 1
            }
            "read" => {
                let candidate_token = if !req.token.is_empty() {
                    Some(req.token.clone())
                } else {
                    url::form_urlencoded::parse(req.query.as_bytes())
                        .find(|(k, _)| k == "token")
                        .map(|(_, v)| v.into_owned())
                };
                match candidate_token {
                    Some(tok) if !tok.is_empty() => self.verify_stream_token(&tok, &req.path),
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc() -> HmacAuthService {
        HmacAuthService::new("admin-secret", "session-key-123", "internal-key-456", 3600)
    }

    #[test]
    fn verifies_admin_password_constant_time() {
        let auth = svc();
        assert!(auth.verify_admin_password("admin-secret"));
        assert!(!auth.verify_admin_password("wrong"));
        assert!(!auth.verify_admin_password("admin-secret "));
    }

    #[test]
    fn signs_and_verifies_session_token() {
        let auth = svc();
        let (token, exp) = auth.create_session_token().unwrap();
        let user = auth.verify_session_token(&token).unwrap();
        assert_eq!(user.username, "admin");
        assert_eq!(user.expires_at, exp);

        let tampered = format!("{token}0");
        assert!(auth.verify_session_token(&tampered).is_none());
    }

    #[test]
    fn authorizes_mediamtx_api_read_and_blocks_publish() {
        let auth = svc();
        let stream_tok = auth.create_stream_token("cam_abc_sub", 60).unwrap();

        assert!(auth.authorize_mediamtx(&MediaMtxAuthRequest {
            user: MEDIAMTX_INTERNAL_USER.into(),
            password: "internal-key-456".into(),
            token: String::new(),
            ip: "172.18.0.3".into(),
            action: "api".into(),
            path: String::new(),
            protocol: String::new(),
            id: String::new(),
            query: String::new(),
        }));

        assert!(!auth.authorize_mediamtx(&MediaMtxAuthRequest {
            user: MEDIAMTX_INTERNAL_USER.into(),
            password: "wrong".into(),
            token: String::new(),
            ip: "172.18.0.3".into(),
            action: "api".into(),
            path: String::new(),
            protocol: String::new(),
            id: String::new(),
            query: String::new(),
        }));

        assert!(auth.authorize_mediamtx(&MediaMtxAuthRequest {
            user: String::new(),
            password: String::new(),
            token: String::new(),
            ip: "172.18.0.3".into(),
            action: "read".into(),
            path: "cam_abc_sub".into(),
            protocol: "webrtc".into(),
            id: String::new(),
            query: format!("token={stream_tok}"),
        }));

        // Token bound to cam_abc_sub must not grant access to cam_abc_main
        assert!(!auth.authorize_mediamtx(&MediaMtxAuthRequest {
            user: String::new(),
            password: String::new(),
            token: String::new(),
            ip: "172.18.0.3".into(),
            action: "read".into(),
            path: "cam_abc_main".into(),
            protocol: "webrtc".into(),
            id: String::new(),
            query: format!("token={stream_tok}"),
        }));

        // Publish is always denied
        assert!(!auth.authorize_mediamtx(&MediaMtxAuthRequest {
            user: String::new(),
            password: String::new(),
            token: stream_tok,
            ip: "172.18.0.3".into(),
            action: "publish".into(),
            path: "cam_abc_sub".into(),
            protocol: "rtsp".into(),
            id: String::new(),
            query: String::new(),
        }));
    }
}
