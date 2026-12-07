//! 可插拔企业身份认证架构（IdentityProvider Chain）。
//!
//! 为方便未来对接任意企业用户系统（OIDC / LDAP / 企微 / 钉钉 / 飞书 / 自研统一认证网关），
//! 所有认证方式均实现统一 [`IdentityProvider`] Trait，通过 [`AuthChain`] 按优先级顺序尝试：
//!
//! 1. [`TrustedHeaderProvider`]：企业 API 网关 / 反向代理统一认证透传（`X-Auth-User` + 网关共享密钥校验）；
//! 2. [`OidcJwksProvider`]：标准 OIDC RS256 JWKS 自动发现；
//! 3. [`IntrospectionProvider`]：通用 HTTP Token Introspection / Webhook（对接任意自研用户中心，无需改 Rust 代码）；
//! 4. [`Hs256JwtProvider`]：共享密钥 / 开发模式 HS256 JWT。

use std::sync::Arc;
use std::time::Duration;

use axum::http::{header, HeaderMap};
use serde::{Deserialize, Serialize};

use crate::jwt::{self, OidcJwksVerifier};

/// 认证后的统一外部身份，供服务端执行 JIT 用户同步与 RBAC/ABAC 授权。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub user_id: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    /// 外部用户组/部门列表（可用于后续自动映射 Team / Role）
    pub external_groups: Vec<String>,
    pub provider: String,
}

/// 可插拔认证提供方抽象。
pub trait IdentityProvider: Send + Sync {
    fn name(&self) -> &'static str;
    /// - `Ok(Some(id))`：认证成功
    /// - `Ok(None)`：当前请求不适用本提供方，交给链中下一个提供方
    /// - `Err(msg)`：凭证无效或过期
    fn authenticate(&self, headers: &HeaderMap) -> Result<Option<Identity>, String>;
}

/// 1. 网关信任头认证（适配 Kong / APISIX / Nginx / Envoy / 企业 SSO 网关）。
pub struct TrustedHeaderProvider {
    pub user_header: String,
    pub email_header: String,
    pub groups_header: String,
    /// 可选网关共享密钥（校验 `X-Memoria-Gateway-Secret`，防止内网伪造）
    pub gateway_secret: Option<String>,
}

impl IdentityProvider for TrustedHeaderProvider {
    fn name(&self) -> &'static str {
        "trusted-header"
    }

    fn authenticate(&self, headers: &HeaderMap) -> Result<Option<Identity>, String> {
        let Some(user) = headers
            .get(&self.user_header)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(None);
        };
        if let Some(expected) = self.gateway_secret.as_deref().filter(|s| !s.is_empty()) {
            let got = headers
                .get("x-memoria-gateway-secret")
                .and_then(|v| v.to_str().ok());
            if got != Some(expected) {
                return Err("invalid gateway secret".into());
            }
        }
        let email = headers
            .get(&self.email_header)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let groups = headers
            .get(&self.groups_header)
            .and_then(|v| v.to_str().ok())
            .map(|s| {
                s.split(',')
                    .map(|g| g.trim().to_string())
                    .filter(|g| !g.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Ok(Some(Identity {
            user_id: user.to_string(),
            email,
            display_name: None,
            external_groups: groups,
            provider: self.name().into(),
        }))
    }
}

/// 2. 标准 OIDC RS256 JWKS 提供方。
pub struct OidcJwksProvider {
    pub verifier: Arc<OidcJwksVerifier>,
}

impl IdentityProvider for OidcJwksProvider {
    fn name(&self) -> &'static str {
        "oidc-jwks"
    }

    fn authenticate(&self, headers: &HeaderMap) -> Result<Option<Identity>, String> {
        let Some(tok) = extract_bearer(headers) else {
            return Ok(None);
        };
        let claims = self.verifier.verify_rs256(tok)?;
        Ok(Some(Identity {
            user_id: claims.sub,
            email: claims.email,
            display_name: None,
            external_groups: Vec::new(),
            provider: self.name().into(),
        }))
    }
}

/// 3. 通用企业用户中心 Webhook / OAuth2 Token Introspection 提供方。
///
/// 协议：`POST <endpoint>`，Body `{ "token": "<bearer>" }`，
/// 返回 `{ "active": true, "sub": "u123", "email": "...", "displayName": "...", "groups": ["team-a"] }`。
pub struct IntrospectionProvider {
    pub endpoint: String,
    pub client_secret: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IntrospectionResp {
    active: bool,
    #[serde(default)]
    sub: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    groups: Vec<String>,
}

impl IdentityProvider for IntrospectionProvider {
    fn name(&self) -> &'static str {
        "introspection-webhook"
    }

    fn authenticate(&self, headers: &HeaderMap) -> Result<Option<Identity>, String> {
        let Some(tok) = extract_bearer(headers) else {
            return Ok(None);
        };
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build();
        let mut req = agent
            .post(&self.endpoint)
            .set("Content-Type", "application/json");
        if let Some(sec) = self.client_secret.as_deref().filter(|s| !s.is_empty()) {
            req = req.set("Authorization", &format!("Bearer {sec}"));
        }
        let resp = req
            .send_json(serde_json::json!({ "token": tok }))
            .map_err(|e| format!("introspection call failed: {e}"))?;
        let parsed: IntrospectionResp = resp
            .into_json()
            .map_err(|e| format!("invalid introspection json: {e}"))?;
        if !parsed.active {
            return Err("token inactive".into());
        }
        let sub = parsed
            .sub
            .filter(|s| !s.trim().is_empty())
            .ok_or("introspection missing sub")?;
        Ok(Some(Identity {
            user_id: sub,
            email: parsed.email,
            display_name: parsed.display_name,
            external_groups: parsed.groups,
            provider: self.name().into(),
        }))
    }
}

/// 4. HS256 JWT 提供方（共享密钥 / 开发模式）。
pub struct Hs256JwtProvider {
    pub secret: String,
}

impl IdentityProvider for Hs256JwtProvider {
    fn name(&self) -> &'static str {
        "hs256-jwt"
    }

    fn authenticate(&self, headers: &HeaderMap) -> Result<Option<Identity>, String> {
        let Some(tok) = extract_bearer(headers) else {
            return Ok(None);
        };
        let claims = jwt::verify_hs256(tok, &self.secret)?;
        Ok(Some(Identity {
            user_id: claims.sub,
            email: claims.email,
            display_name: None,
            external_groups: Vec::new(),
            provider: self.name().into(),
        }))
    }
}

/// 组合认证链：依次尝试所有已启用的 [`IdentityProvider`]。
pub struct AuthChain {
    providers: Vec<Arc<dyn IdentityProvider>>,
}

impl AuthChain {
    pub fn new(providers: Vec<Arc<dyn IdentityProvider>>) -> Self {
        Self { providers }
    }

    pub fn provider_names(&self) -> Vec<&'static str> {
        self.providers.iter().map(|p| p.name()).collect()
    }

    pub fn authenticate(&self, headers: &HeaderMap) -> Result<Identity, String> {
        let mut last_err = None;
        for p in &self.providers {
            match p.authenticate(headers) {
                Ok(Some(id)) => return Ok(id),
                Ok(None) => continue,
                Err(e) => last_err = Some(format!("{}: {e}", p.name())),
            }
        }
        Err(last_err.unwrap_or_else(|| "no valid credentials provided".into()))
    }
}

fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn trusted_header_requires_gateway_secret() {
        let p = TrustedHeaderProvider {
            user_header: "x-auth-user".into(),
            email_header: "x-auth-email".into(),
            groups_header: "x-auth-groups".into(),
            gateway_secret: Some("gw-sec".into()),
        };
        let mut h = HeaderMap::new();
        h.insert("x-auth-user", HeaderValue::from_static("zhangsan"));
        assert!(p.authenticate(&h).is_err());

        h.insert("x-memoria-gateway-secret", HeaderValue::from_static("gw-sec"));
        h.insert("x-auth-groups", HeaderValue::from_static("team-a, team-b"));
        let id = p.authenticate(&h).unwrap().unwrap();
        assert_eq!(id.user_id, "zhangsan");
        assert_eq!(id.external_groups, vec!["team-a", "team-b"]);
    }

    #[test]
    fn chain_falls_back_across_providers() {
        let chain = AuthChain::new(vec![
            Arc::new(TrustedHeaderProvider {
                user_header: "x-auth-user".into(),
                email_header: "x-auth-email".into(),
                groups_header: "x-auth-groups".into(),
                gateway_secret: None,
            }),
            Arc::new(Hs256JwtProvider {
                secret: "s1".into(),
            }),
        ]);
        let now = chrono::Utc::now().timestamp();
        let tok = jwt::sign_hs256(
            &jwt::Claims {
                sub: "alice".into(),
                email: None,
                iss: None,
                aud: None,
                iat: now,
                exp: now + 60,
            },
            "s1",
        )
        .unwrap();
        let mut h = HeaderMap::new();
        h.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {tok}")).unwrap(),
        );
        let id = chain.authenticate(&h).unwrap();
        assert_eq!(id.user_id, "alice");
        assert_eq!(id.provider, "hs256-jwt");
    }
}
