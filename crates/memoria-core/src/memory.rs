//! MemoryUnit：知微统一记忆单元。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

use crate::error::{CoreError, CoreResult};
use crate::lifecycle::LifecycleState;
use crate::pool::Pool;
use crate::util::{content_hash, new_id};

/// 记忆类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MemoryType {
    /// 个人偏好：永不晋升。
    Preference,
    /// 通用技术经验。
    Experience,
    /// 排障经验（问题-根因-解法）。
    Troubleshooting,
    /// 约束（路径约束、模块边界）。
    Constraint,
    /// 约定 / 规范。
    Convention,
    /// 架构决策记录。
    Adr,
    /// 安全规范。
    Security,
}

impl MemoryType {
    pub const ALL: [MemoryType; 7] = [
        MemoryType::Preference,
        MemoryType::Experience,
        MemoryType::Troubleshooting,
        MemoryType::Constraint,
        MemoryType::Convention,
        MemoryType::Adr,
        MemoryType::Security,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            MemoryType::Preference => "PREFERENCE",
            MemoryType::Experience => "EXPERIENCE",
            MemoryType::Troubleshooting => "TROUBLESHOOTING",
            MemoryType::Constraint => "CONSTRAINT",
            MemoryType::Convention => "CONVENTION",
            MemoryType::Adr => "ADR",
            MemoryType::Security => "SECURITY",
        }
    }

    pub fn is_promotable(self) -> bool {
        !matches!(self, MemoryType::Preference)
    }

    /// 高风险类型的晋升 / 转正必须由责任人确认。
    pub fn requires_owner_approval(self) -> bool {
        matches!(self, MemoryType::Security | MemoryType::Adr)
    }

    /// 默认约束优先级（P0~P5）。
    pub fn default_priority(self, pool: Pool) -> Priority {
        match (self, pool) {
            (MemoryType::Security, Pool::L3Org) => Priority::P0,
            (MemoryType::Convention | MemoryType::Constraint | MemoryType::Security, Pool::L2Team | Pool::L3Org) => {
                Priority::P1
            }
            (MemoryType::Adr, _) => Priority::P2,
            (MemoryType::Constraint, Pool::L2Repo) => Priority::P2,
            (MemoryType::Preference, _) => Priority::P5,
            (MemoryType::Troubleshooting | MemoryType::Experience, _) => Priority::P3,
            _ => Priority::P4,
        }
    }
}

impl FromStr for MemoryType {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        MemoryType::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| format!("unknown memory type: {s}"))
    }
}

/// 知识可信度。AUTHORITATIVE 必须有正式来源，不能由模型设置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TrustLevel {
    Unverified,
    Observed,
    Verified,
    Authoritative,
}

impl TrustLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            TrustLevel::Unverified => "UNVERIFIED",
            TrustLevel::Observed => "OBSERVED",
            TrustLevel::Verified => "VERIFIED",
            TrustLevel::Authoritative => "AUTHORITATIVE",
        }
    }

    pub fn weight(self) -> f64 {
        match self {
            TrustLevel::Unverified => 0.4,
            TrustLevel::Observed => 0.7,
            TrustLevel::Verified => 0.9,
            TrustLevel::Authoritative => 1.0,
        }
    }
}

impl FromStr for TrustLevel {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().as_str() {
            "UNVERIFIED" => Ok(TrustLevel::Unverified),
            "OBSERVED" => Ok(TrustLevel::Observed),
            "VERIFIED" => Ok(TrustLevel::Verified),
            "AUTHORITATIVE" => Ok(TrustLevel::Authoritative),
            _ => Err(format!("unknown trust level: {s}")),
        }
    }
}

/// 约束优先级：数值越小越强。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Priority {
    /// 组织安全红线
    P0,
    /// 团队强制规范
    P1,
    /// 已批准仓库 ADR
    P2,
    /// 验证过的技术经验
    P3,
    /// 普通技术建议
    P4,
    /// 个人偏好
    P5,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Priority::P0 => "P0",
            Priority::P1 => "P1",
            Priority::P2 => "P2",
            Priority::P3 => "P3",
            Priority::P4 => "P4",
            Priority::P5 => "P5",
        }
    }

    pub fn rank(self) -> u8 {
        self as u8
    }
}

impl FromStr for Priority {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().as_str() {
            "P0" => Ok(Priority::P0),
            "P1" => Ok(Priority::P1),
            "P2" => Ok(Priority::P2),
            "P3" => Ok(Priority::P3),
            "P4" => Ok(Priority::P4),
            "P5" => Ok(Priority::P5),
            _ => Err(format!("unknown priority: {s}")),
        }
    }
}

/// 知识内容组织方式（与五池正交）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SourceKind {
    Manual,
    Case,
    Trajectory,
    Experience,
    Imported,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Manual => "MANUAL",
            SourceKind::Case => "CASE",
            SourceKind::Trajectory => "TRAJECTORY",
            SourceKind::Experience => "EXPERIENCE",
            SourceKind::Imported => "IMPORTED",
        }
    }
}

impl FromStr for SourceKind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().as_str() {
            "MANUAL" => Ok(SourceKind::Manual),
            "CASE" => Ok(SourceKind::Case),
            "TRAJECTORY" => Ok(SourceKind::Trajectory),
            "EXPERIENCE" => Ok(SourceKind::Experience),
            "IMPORTED" => Ok(SourceKind::Imported),
            _ => Err(format!("unknown source kind: {s}")),
        }
    }
}

/// 适用范围。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryScope {
    pub user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization_id: Option<String>,
    /// 路径 Glob，例如 `src/db/**`。
    #[serde(default)]
    pub path_globs: Vec<String>,
    /// AST 符号 / 类名 / 函数名。
    #[serde(default)]
    pub symbols: Vec<String>,
    /// 错误码，例如 `E0382`、`ORA-01017`。
    #[serde(default)]
    pub error_codes: Vec<String>,
    /// 技术栈与版本，例如 `rust`、`spring-boot@3`。
    #[serde(default)]
    pub tech_stack: Vec<String>,
}

/// 统一记忆单元。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryUnit {
    pub id: String,
    pub pool: Pool,
    pub memory_type: MemoryType,
    pub title: String,
    pub problem: String,
    #[serde(default)]
    pub root_cause: Option<String>,
    pub solution: String,
    #[serde(default)]
    pub anti_pattern: Option<String>,
    #[serde(default)]
    pub applicability: Vec<String>,
    #[serde(default)]
    pub limitations: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub scope: MemoryScope,
    pub trust: TrustLevel,
    pub state: LifecycleState,
    pub priority: Priority,
    pub source_kind: SourceKind,
    pub version: i64,
    pub content_hash: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    pub hit_count: i64,
    pub positive_feedback: i64,
    pub negative_feedback: i64,
    pub promotable: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub last_hit_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub valid_until: Option<DateTime<Utc>>,
}

impl MemoryUnit {
    /// 用于 Hash、BM25 与 Embedding 的结构化文本。
    pub fn canonical_text(&self) -> String {
        canonical_text(
            &self.title,
            &self.problem,
            self.root_cause.as_deref(),
            &self.solution,
            self.anti_pattern.as_deref(),
            &self.applicability,
        )
    }

    /// 检索索引文本：结构化文本 + 标签 + 作用域标识。
    pub fn index_text(&self) -> String {
        let mut s = self.canonical_text();
        for part in self
            .tags
            .iter()
            .chain(self.scope.symbols.iter())
            .chain(self.scope.error_codes.iter())
            .chain(self.scope.tech_stack.iter())
            .chain(self.scope.path_globs.iter())
            .chain(self.limitations.iter())
        {
            s.push('\n');
            s.push_str(part);
        }
        s
    }

    pub fn recompute_hash(&mut self) {
        self.content_hash = content_hash(&self.canonical_text());
    }

    pub fn is_expired_at(&self, now: DateTime<Utc>) -> bool {
        self.valid_until.map(|t| t <= now).unwrap_or(false)
    }

    /// 应用补丁，返回内容是否发生变化（需要重算 Hash/Embedding、升版本）。
    pub fn apply_patch(&mut self, patch: MemoryPatch) -> CoreResult<bool> {
        let before = self.content_hash.clone();
        if let Some(v) = patch.title {
            self.title = v;
        }
        if let Some(v) = patch.problem {
            self.problem = v;
        }
        if let Some(v) = patch.root_cause {
            self.root_cause = Some(v).filter(|s| !s.trim().is_empty());
        }
        if let Some(v) = patch.solution {
            self.solution = v;
        }
        if let Some(v) = patch.anti_pattern {
            self.anti_pattern = Some(v).filter(|s| !s.trim().is_empty());
        }
        if let Some(v) = patch.applicability {
            self.applicability = v;
        }
        if let Some(v) = patch.limitations {
            self.limitations = v;
        }
        if let Some(v) = patch.tags {
            self.tags = v;
        }
        if let Some(v) = patch.path_globs {
            self.scope.path_globs = v;
        }
        if let Some(v) = patch.symbols {
            self.scope.symbols = v;
        }
        if let Some(v) = patch.error_codes {
            self.scope.error_codes = v;
        }
        if let Some(v) = patch.tech_stack {
            self.scope.tech_stack = v;
        }
        if let Some(v) = patch.priority {
            self.priority = v;
        }
        if let Some(v) = patch.trust {
            if v == TrustLevel::Authoritative {
                return Err(CoreError::Validation(
                    "AUTHORITATIVE requires a formal source and cannot be set manually".into(),
                ));
            }
            self.trust = v;
        }
        if let Some(v) = patch.state {
            self.state = self.state.transition(v)?;
        }
        if let Some(v) = patch.valid_until {
            self.valid_until = Some(v);
        }
        self.validate()?;
        self.recompute_hash();
        let changed = before != self.content_hash;
        if changed {
            self.version += 1;
        }
        self.updated_at = Utc::now();
        Ok(changed)
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.title.trim().is_empty() {
            return Err(CoreError::Validation("title must not be empty".into()));
        }
        if self.problem.trim().is_empty() && self.solution.trim().is_empty() {
            return Err(CoreError::Validation(
                "problem and solution must not both be empty".into(),
            ));
        }
        if self.pool.requires_repo() && self.scope.repo_id.as_deref().unwrap_or("").is_empty() {
            return Err(CoreError::Validation(format!(
                "{} memory must be bound to a repository",
                self.pool
            )));
        }
        if self.scope.user_id.trim().is_empty() && self.pool.is_local() {
            return Err(CoreError::Validation("local memory requires user_id".into()));
        }
        if self.memory_type == MemoryType::Preference && self.promotable {
            return Err(CoreError::Validation("PREFERENCE is never promotable".into()));
        }
        Ok(())
    }
}

pub fn canonical_text(
    title: &str,
    problem: &str,
    root_cause: Option<&str>,
    solution: &str,
    anti_pattern: Option<&str>,
    applicability: &[String],
) -> String {
    let mut s = String::new();
    s.push_str(title.trim());
    s.push('\n');
    s.push_str(problem.trim());
    if let Some(rc) = root_cause.filter(|v| !v.trim().is_empty()) {
        s.push('\n');
        s.push_str(rc.trim());
    }
    s.push('\n');
    s.push_str(solution.trim());
    if let Some(ap) = anti_pattern.filter(|v| !v.trim().is_empty()) {
        s.push('\n');
        s.push_str(ap.trim());
    }
    for a in applicability {
        s.push('\n');
        s.push_str(a.trim());
    }
    s
}

/// 新建记忆的输入。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDraft {
    pub pool: Option<Pool>,
    pub memory_type: Option<MemoryType>,
    pub title: String,
    #[serde(default)]
    pub problem: String,
    #[serde(default)]
    pub root_cause: Option<String>,
    #[serde(default)]
    pub solution: String,
    #[serde(default)]
    pub anti_pattern: Option<String>,
    #[serde(default)]
    pub applicability: Vec<String>,
    #[serde(default)]
    pub limitations: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub repo_id: Option<String>,
    #[serde(default)]
    pub path_globs: Vec<String>,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub error_codes: Vec<String>,
    #[serde(default)]
    pub tech_stack: Vec<String>,
    #[serde(default)]
    pub trust: Option<TrustLevel>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub source_kind: Option<SourceKind>,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub state: Option<LifecycleState>,
}

impl MemoryDraft {
    /// 由草稿生成本地 L1 记忆。服务端池由企业服务端创建。
    pub fn into_unit(self, user_id: &str) -> CoreResult<MemoryUnit> {
        let pool = self.pool.unwrap_or(if self.repo_id.is_some() {
            Pool::L1Repo
        } else {
            Pool::L1Personal
        });
        if !pool.is_local() {
            return Err(CoreError::Forbidden(format!(
                "{pool} is a server-side pool; local daemon only creates L1 memories"
            )));
        }
        let memory_type = self.memory_type.unwrap_or(MemoryType::Experience);
        let trust = self.trust.unwrap_or(TrustLevel::Unverified);
        if trust == TrustLevel::Authoritative {
            return Err(CoreError::Validation(
                "AUTHORITATIVE requires a formal source".into(),
            ));
        }
        let now = Utc::now();
        let repo_id = if pool == Pool::L1Personal {
            None
        } else {
            self.repo_id.filter(|s| !s.is_empty())
        };
        let mut unit = MemoryUnit {
            id: new_id(),
            pool,
            memory_type,
            title: self.title.trim().to_string(),
            problem: self.problem.trim().to_string(),
            root_cause: self.root_cause.filter(|s| !s.trim().is_empty()),
            solution: self.solution.trim().to_string(),
            anti_pattern: self.anti_pattern.filter(|s| !s.trim().is_empty()),
            applicability: self.applicability,
            limitations: self.limitations,
            tags: self.tags,
            scope: MemoryScope {
                user_id: user_id.to_string(),
                repo_id,
                team_id: None,
                organization_id: None,
                path_globs: self.path_globs,
                symbols: self.symbols,
                error_codes: self.error_codes,
                tech_stack: self.tech_stack,
            },
            trust,
            state: self.state.unwrap_or(LifecycleState::Active),
            priority: self
                .priority
                .unwrap_or_else(|| memory_type.default_priority(pool)),
            source_kind: self.source_kind.unwrap_or(SourceKind::Manual),
            version: 1,
            content_hash: String::new(),
            evidence_refs: self.evidence_refs,
            hit_count: 0,
            positive_feedback: 0,
            negative_feedback: 0,
            promotable: memory_type.is_promotable(),
            created_at: now,
            updated_at: now,
            last_hit_at: None,
            valid_until: None,
        };
        unit.recompute_hash();
        unit.validate()?;
        Ok(unit)
    }
}

/// 局部更新。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryPatch {
    pub title: Option<String>,
    pub problem: Option<String>,
    pub root_cause: Option<String>,
    pub solution: Option<String>,
    pub anti_pattern: Option<String>,
    pub applicability: Option<Vec<String>>,
    pub limitations: Option<Vec<String>>,
    pub tags: Option<Vec<String>>,
    pub path_globs: Option<Vec<String>>,
    pub symbols: Option<Vec<String>>,
    pub error_codes: Option<Vec<String>>,
    pub tech_stack: Option<Vec<String>>,
    pub priority: Option<Priority>,
    pub trust: Option<TrustLevel>,
    pub state: Option<LifecycleState>,
    pub valid_until: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> MemoryDraft {
        MemoryDraft {
            title: "连接池耗尽".into(),
            problem: "HikariPool 获取连接超时".into(),
            solution: "在 finally 中关闭连接".into(),
            repo_id: Some("repo-1".into()),
            ..Default::default()
        }
    }

    #[test]
    fn draft_defaults_to_l1_repo_when_repo_present() {
        let u = draft().into_unit("u1").unwrap();
        assert_eq!(u.pool, Pool::L1Repo);
        assert_eq!(u.priority, Priority::P3);
        assert!(!u.content_hash.is_empty());
    }

    #[test]
    fn preference_never_promotable() {
        let mut d = draft();
        d.memory_type = Some(MemoryType::Preference);
        d.pool = Some(Pool::L1Personal);
        let u = d.into_unit("u1").unwrap();
        assert!(!u.promotable);
        assert_eq!(u.scope.repo_id, None);
    }

    #[test]
    fn server_pool_rejected_locally() {
        let mut d = draft();
        d.pool = Some(Pool::L2Team);
        assert!(d.into_unit("u1").is_err());
    }

    #[test]
    fn patch_bumps_version_on_content_change() {
        let mut u = draft().into_unit("u1").unwrap();
        let changed = u
            .apply_patch(MemoryPatch {
                solution: Some("使用 try-with-resources".into()),
                ..Default::default()
            })
            .unwrap();
        assert!(changed);
        assert_eq!(u.version, 2);
        let changed = u
            .apply_patch(MemoryPatch {
                priority: Some(Priority::P4),
                ..Default::default()
            })
            .unwrap();
        assert!(!changed);
        assert_eq!(u.version, 2);
    }

    #[test]
    fn authoritative_cannot_be_set() {
        let mut u = draft().into_unit("u1").unwrap();
        assert!(u
            .apply_patch(MemoryPatch {
                trust: Some(TrustLevel::Authoritative),
                ..Default::default()
            })
            .is_err());
    }
}
