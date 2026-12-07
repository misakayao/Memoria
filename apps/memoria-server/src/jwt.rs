//! JWT 认证模块：
//! - 开发/共享密钥模式：HS256 (`sign_hs256` / `verify_hs256`)
//! - 生产 OIDC 模式：RS256 + JWKS 自动发现与缓存 (`OidcJwksVerifier`)

use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, Mac};
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::signature::Verifier;
use rsa::{BigUint, RsaPublicKey};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub iss: Option<String>,
    #[serde(default)]
    pub aud: Option<serde_json::Value>,
    pub iat: i64,
    pub exp: i64,
}

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
    #[serde(default)]
    kid: Option<String>,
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

#[derive(Deserialize)]
struct OidcDiscovery {
    jwks_uri: String,
}

#[derive(Deserialize)]
struct JwksDoc {
    keys: Vec<JwkEntry>,
}

#[derive(Deserialize)]
struct JwkEntry {
    #[serde(default)]
    kid: Option<String>,
    kty: String,
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    e: Option<String>,
}

struct JwksCache {
    keys: HashMap<String, RsaPublicKey>,
    fetched_at: Option<Instant>,
}

/// 生产级 OIDC RS256 JWKS 校验器（支持 `/.well-known/openid-configuration` 自动发现）。
pub struct OidcJwksVerifier {
    issuer: Option<String>,
    jwks_url: String,
    audience: Option<String>,
    cache: RwLock<JwksCache>,
}

impl OidcJwksVerifier {
    pub fn from_config(
        issuer: Option<String>,
        jwks_url: Option<String>,
        audience: Option<String>,
    ) -> Result<Self, String> {
        let resolved_jwks = match (jwks_url, issuer.as_deref()) {
            (Some(u), _) if !u.trim().is_empty() => u,
            (_, Some(iss)) if !iss.trim().is_empty() => discover_jwks_uri(iss)?,
            _ => return Err("either oidc_issuer or oidc_jwks_url must be provided".into()),
        };
        Ok(Self {
            issuer,
            jwks_url: resolved_jwks,
            audience,
            cache: RwLock::new(JwksCache {
                keys: HashMap::new(),
                fetched_at: None,
            }),
        })
    }

    pub fn verify_rs256(&self, token: &str) -> Result<Claims, String> {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 3 {
            return Err("malformed jwt".into());
        }
        let header_bytes = URL_SAFE_NO_PAD
            .decode(parts[0])
            .map_err(|_| "invalid header encoding")?;
        let hdr: JwtHeader = serde_json::from_slice(&header_bytes).map_err(|_| "invalid header")?;
        if hdr.alg != "RS256" {
            return Err(format!("unsupported alg: {}", hdr.alg));
        }

        let key = self.resolve_key(hdr.kid.as_deref())?;
        let verifying_key = VerifyingKey::<Sha256>::new(key);
        let sig_bytes = URL_SAFE_NO_PAD
            .decode(parts[2])
            .map_err(|_| "invalid signature encoding")?;
        let sig = Signature::try_from(sig_bytes.as_slice()).map_err(|_| "invalid rsa signature")?;
        let signing_input = format!("{}.{}", parts[0], parts[1]);
        verifying_key
            .verify(signing_input.as_bytes(), &sig)
            .map_err(|_| "rs256 signature verification failed")?;

        let payload_bytes = URL_SAFE_NO_PAD
            .decode(parts[1])
            .map_err(|_| "invalid payload encoding")?;
        let claims: Claims =
            serde_json::from_slice(&payload_bytes).map_err(|_| "invalid claims json")?;
        if claims.exp < Utc::now().timestamp() {
            return Err("token expired".into());
        }
        if let Some(expected_iss) = &self.issuer {
            if claims.iss.as_deref() != Some(expected_iss.as_str()) {
                return Err("issuer mismatch".into());
            }
        }
        if let Some(expected_aud) = &self.audience {
            let aud_ok = match &claims.aud {
                Some(serde_json::Value::String(s)) => s == expected_aud,
                Some(serde_json::Value::Array(arr)) => {
                    arr.iter().any(|v| v.as_str() == Some(expected_aud.as_str()))
                }
                _ => false,
            };
            if !aud_ok {
                return Err("audience mismatch".into());
            }
        }
        Ok(claims)
    }

    fn resolve_key(&self, kid: Option<&str>) -> Result<RsaPublicKey, String> {
        let needs_refresh = {
            let c = self.cache.read().map_err(|_| "jwks lock poisoned")?;
            let expired = c
                .fetched_at
                .map(|t| t.elapsed() > Duration::from_secs(300))
                .unwrap_or(true);
            let missing = kid.map(|k| !c.keys.contains_key(k)).unwrap_or(c.keys.is_empty());
            expired || missing
        };
        if needs_refresh {
            let fresh = fetch_jwks(&self.jwks_url)?;
            let mut c = self.cache.write().map_err(|_| "jwks lock poisoned")?;
            c.keys = fresh;
            c.fetched_at = Some(Instant::now());
        }
        let c = self.cache.read().map_err(|_| "jwks lock poisoned")?;
        if let Some(k) = kid {
            c.keys
                .get(k)
                .cloned()
                .ok_or_else(|| format!("unknown jwks kid: {k}"))
        } else {
            c.keys
                .values()
                .next()
                .cloned()
                .ok_or_else(|| "jwks contains no RSA keys".into())
        }
    }
}

fn discover_jwks_uri(issuer: &str) -> Result<String, String> {
    let url = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
    let resp = ureq::get(&url)
        .timeout(Duration::from_secs(5))
        .call()
        .map_err(|e| format!("oidc discovery failed: {e}"))?;
    let doc: OidcDiscovery = resp.into_json().map_err(|e| e.to_string())?;
    Ok(doc.jwks_uri)
}

fn fetch_jwks(jwks_url: &str) -> Result<HashMap<String, RsaPublicKey>, String> {
    let resp = ureq::get(jwks_url)
        .timeout(Duration::from_secs(5))
        .call()
        .map_err(|e| format!("jwks fetch failed: {e}"))?;
    let doc: JwksDoc = resp.into_json().map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    for (idx, k) in doc.keys.into_iter().enumerate() {
        if k.kty != "RSA" {
            continue;
        }
        let (Some(n_b64), Some(e_b64)) = (k.n, k.e) else { continue };
        let (Ok(n_bytes), Ok(e_bytes)) = (URL_SAFE_NO_PAD.decode(n_b64), URL_SAFE_NO_PAD.decode(e_b64)) else {
            continue;
        };
        let n = BigUint::from_bytes_be(&n_bytes);
        let e = BigUint::from_bytes_be(&e_bytes);
        if let Ok(pub_key) = RsaPublicKey::new(n, e) {
            let kid = k.kid.unwrap_or_else(|| format!("key-{idx}"));
            map.insert(kid, pub_key);
        }
    }
    Ok(map)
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
            iss: None,
            aud: None,
            iat: now,
            exp: now + 3600,
        };
        let tok = sign_hs256(&c, "secret-key").unwrap();
        let dec = verify_hs256(&tok, "secret-key").unwrap();
        assert_eq!(dec.sub, "admin");
        assert!(verify_hs256(&tok, "wrong-key").is_err());
    }
}
