# 企业用户系统与认证扩展指南（IdentityProvider）

知微企业服务端（`memoria-server`）采用可插拔的 **`IdentityProvider` 认证链**（[auth.rs](../../apps/memoria-server/src/auth.rs)），支持同时开启多个身份提供方并在首次登录时自动执行 **JIT（Just-In-Time）用户同步**，无需改造核心业务即可对接任意企业 IAM / SSO / 统一网关。

## 内置 4 种认证提供方（按优先级排序）

| 提供方 | 适用场景 | 启动参数 / 环境变量 |
|---|---|---|
| **1. `trusted-header`** | 已有企业 API 网关 / 反向代理统一认证（Kong / APISIX / Nginx / Envoy / 自研网关） | `--trust-auth-header --auth-user-header x-auth-user --gateway-secret <密钥>` |
| **2. `oidc-jwks`** | 标准 OIDC / OAuth2（Keycloak / Azure AD / Okta / Authing / Casdoor） | `--oidc-issuer <URL>` 或 `--oidc-jwks-url <URL>` + `--oidc-audience <AUD>` |
| **3. `introspection-webhook`** | 任意非标企业用户系统（企微 / 钉钉 / 飞书 / LDAP / 自研 SSO Token 校验服务） | `--auth-introspect-url <HTTP_POST_URL>` + `--auth-introspect-secret <密钥>` |
| **4. `hs256-jwt`** | 本地开发或内部共享密钥服务间调用 | `--jwt-secret <密钥>`（`--dev-auth=false` 可在生产关闭） |

## 对接自定义企业用户中心（Introspection Webhook 协议）

只需在你的企业用户侧提供一个轻量 HTTP 接口，`memoria-server` 会将请求中的 Bearer Token 转发给它：

```http
POST https://iam.corp.internal/memoria/introspect
Authorization: Bearer <MEMORIA_AUTH_INTROSPECT_SECRET>
Content-Type: application/json

{ "token": "<用户携带的 Bearer Token>" }
```

返回：

```json
{
  "active": true,
  "sub": "emp-10086",
  "email": "zhangsan@corp.internal",
  "displayName": "张三",
  "groups": ["platform-team", "order-team"]
}
```

校验通过后，`memoria-server` 自动将其映射为内部 `Identity` 并完成 JIT 用户落库与 RBAC + ABAC 资源级授权。
