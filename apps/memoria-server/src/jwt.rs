//! 轻量 HS256 JWT 签发与校验（兼容 OIDC 标准 sub / email / exp 声明）。

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    pub iat: i64,
    pub exp: i64,
}

pub fn sign_hs256(claims: &Claims, secret: &str) -> Result<String, String> {
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256","typ":"JWT"}"#);
    let payload_json = serde_json::to_vec(claims).map_err(|e| e.to_string())?;
    let payload = URL_SAFE_NO_PAD.encode(payload_json);
    let signing_input = format!("{header}.{payload}");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| e.to_string())?;
    mac.update(signing_input.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    Ok(format!("{signing_input}.{sig}"))
}

pub fn verify_hs256(token: &str, secret: &str) -> Result<Claims, String> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err("malformed jwt".into());
    }
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(parts[2])
        .map_err(|_| "invalid signature encoding")?;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).map_err(|e| e.to_string())?;
    mac.update(signing_input.as_bytes());
    mac.verify_slice(&sig_bytes).map_err(|_| "invalid signature")?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|_| "invalid payload encoding")?;
    let claims: Claims =
        serde_json::from_slice(&payload_bytes).map_err(|_| "invalid claims json")?;
    if claims.exp < Utc::now().timestamp() {
        return Err("token expired".into());
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify() {
        let now = Utc::now().timestamp();
        let c = Claims {
            sub: "admin".into(),
            email: Some("admin@acme.dev".into()),
            iat: now,
            exp: now + 3600,
        };
        let tok = sign_hs256(&c, "secret-key").unwrap();
        let dec = verify_hs256(&tok, "secret-key").unwrap();
        assert_eq!(dec.sub, "admin");
        assert!(verify_hs256(&tok, "wrong-key").is_err());
    }
}
