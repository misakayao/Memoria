//! 晋升门禁：问题相似 ∧ 解法一致 ∧ 独立证据 ∧ 工程验证 ∧ 适用范围明确 ∧ 冲突检查 ∧ 安全检查。

use std::collections::HashSet;

use chrono::Utc;
use memoria_core::{
    EvidenceRecord, LifecycleState, MemoryType, MemoryUnit, Pool, TrustLevel, VerificationStatus,
};
use memoria_security::DlpReport;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckItem {
    pub code: &'static str,
    pub title: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

/// 本地提交（L1 → 服务端候选）与服务端晋升（共识）使用不同门槛。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PromotionStage {
    LocalSubmission,
    ServerPromotion,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionPolicy {
    /// L1-Repo → L2-Repo / L1-Personal → L2-Team：独立贡献者数
    pub min_contributors_l1_to_l2: usize,
    /// L2-Repo → L2-Team：独立仓库数
    pub min_repos_l2_repo_to_team: usize,
    /// L2-Team → L3-Org：独立团队数
    pub min_teams_l2_to_l3: usize,
    /// 是否要求非 TRACE 的工程验证证据（CI/PR/Review/DTS/ADR）
    pub require_engineering_validation: bool,
}

impl Default for PromotionPolicy {
    fn default() -> Self {
        Self {
            min_contributors_l1_to_l2: 2,
            min_repos_l2_repo_to_team: 2,
            min_teams_l2_to_l3: 3,
            require_engineering_validation: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionReport {
    pub memory_id: String,
    pub source_pool: Pool,
    pub target_pool: Pool,
    pub stage: PromotionStage,
    pub eligible: bool,
    pub requires_owner_approval: bool,
    pub independent_evidence: usize,
    pub checks: Vec<CheckItem>,
}

fn item(code: &'static str, title: &'static str, status: CheckStatus, detail: impl Into<String>) -> CheckItem {
    CheckItem {
        code,
        title,
        status,
        detail: detail.into(),
    }
}

/// 评估晋升资格。
pub fn evaluate_promotion(
    memory: &MemoryUnit,
    evidences: &[EvidenceRecord],
    target: Pool,
    dlp: &DlpReport,
    has_unresolved_conflict: bool,
    stage: PromotionStage,
    policy: &PromotionPolicy,
) -> PromotionReport {
    let mut checks = Vec::new();

    // 1. 类型可晋升
    if memory.memory_type == MemoryType::Preference || !memory.promotable {
        checks.push(item("TYPE", "类型可晋升", CheckStatus::Fail, "个人偏好（PREFERENCE）永不晋升"));
    } else {
        checks.push(item("TYPE", "类型可晋升", CheckStatus::Pass, memory.memory_type.as_str()));
    }

    // 2. 双轴晋升路径
    if memory.pool.can_promote_to(target) {
        checks.push(item(
            "PATH",
            "晋升路径合法",
            CheckStatus::Pass,
            format!("{} → {}", memory.pool, target),
        ));
    } else {
        checks.push(item(
            "PATH",
            "晋升路径合法",
            CheckStatus::Fail,
            format!(
                "{} 不能晋升到 {}，合法目标：{:?}",
                memory.pool,
                target,
                memory.pool.promotion_targets().iter().map(|p| p.as_str()).collect::<Vec<_>>()
            ),
        ));
    }

    // 3. 生命周期状态
    let now = Utc::now();
    if memory.is_expired_at(now) {
        checks.push(item("STATE", "生命周期状态", CheckStatus::Fail, "记忆已过期"));
    } else if matches!(memory.state, LifecycleState::Active | LifecycleState::Canary) {
        checks.push(item("STATE", "生命周期状态", CheckStatus::Pass, memory.state.as_str()));
    } else {
        checks.push(item(
            "STATE",
            "生命周期状态",
            CheckStatus::Fail,
            format!("{} 状态不允许晋升", memory.state),
        ));
    }

    // 4. 可信度
    if memory.trust >= TrustLevel::Observed {
        checks.push(item("TRUST", "可信度", CheckStatus::Pass, memory.trust.as_str()));
    } else {
        checks.push(item(
            "TRUST",
            "可信度",
            CheckStatus::Fail,
            "UNVERIFIED：仅模型总结或单次观察，需要真实工程事件支持",
        ));
    }

    // 5. 证据与工程验证
    let passed: Vec<&EvidenceRecord> = evidences
        .iter()
        .filter(|e| e.verification_status == VerificationStatus::Pass)
        .collect();
    let has_engineering = passed.iter().any(|e| e.source_type.is_engineering_validation());
    if passed.is_empty() {
        checks.push(item("EVIDENCE", "工程验证证据", CheckStatus::Fail, "没有 PASS 的验证证据"));
    } else if policy.require_engineering_validation && !has_engineering {
        checks.push(item(
            "EVIDENCE",
            "工程验证证据",
            CheckStatus::Fail,
            "策略要求 CI / PR / Review / DTS / ADR 证据，当前仅有执行轨迹",
        ));
    } else if !has_engineering {
        checks.push(item(
            "EVIDENCE",
            "工程验证证据",
            CheckStatus::Warn,
            format!("{} 条执行轨迹证据，建议补充 CI / Review 证据", passed.len()),
        ));
    } else {
        checks.push(item(
            "EVIDENCE",
            "工程验证证据",
            CheckStatus::Pass,
            format!("{} 条 PASS 证据", passed.len()),
        ));
    }

    // 6. 证据独立性
    let independent: HashSet<&str> = passed.iter().map(|e| e.independence_key.as_str()).collect();
    let contributors: HashSet<&str> = passed.iter().map(|e| e.contributor_hash.as_str()).collect();
    let repos: HashSet<&str> = passed.iter().filter_map(|e| e.repo_id.as_deref()).collect();
    let teams: HashSet<&str> = passed.iter().filter_map(|e| e.team_id.as_deref()).collect();
    match stage {
        PromotionStage::LocalSubmission => {
            if independent.is_empty() {
                checks.push(item("INDEPENDENCE", "独立证据", CheckStatus::Fail, "无独立证据"));
            } else {
                checks.push(item(
                    "INDEPENDENCE",
                    "独立证据",
                    CheckStatus::Pass,
                    format!(
                        "本地独立证据 {} 份；服务端将与其他成员贡献进行共识聚类",
                        independent.len()
                    ),
                ));
            }
        }
        PromotionStage::ServerPromotion => {
            let (have, need, unit) = match (memory.pool, target) {
                (Pool::L1Repo, Pool::L2Repo) | (Pool::L1Personal, Pool::L2Team) => {
                    (contributors.len(), policy.min_contributors_l1_to_l2, "独立贡献者")
                }
                (Pool::L2Repo, Pool::L2Team) => (repos.len(), policy.min_repos_l2_repo_to_team, "仓库"),
                (Pool::L2Team, Pool::L3Org) => (teams.len(), policy.min_teams_l2_to_l3, "团队"),
                _ => (0, 1, "来源"),
            };
            let status = if have >= need { CheckStatus::Pass } else { CheckStatus::Fail };
            checks.push(item(
                "INDEPENDENCE",
                "独立证据",
                status,
                format!("{unit} {have}/{need}"),
            ));
        }
    }

    // 7. 适用范围
    let has_scope = !memory.applicability.is_empty()
        || !memory.scope.tech_stack.is_empty()
        || !memory.scope.path_globs.is_empty();
    checks.push(if has_scope {
        item("SCOPE", "适用范围明确", CheckStatus::Pass, "已声明适用范围")
    } else {
        item("SCOPE", "适用范围明确", CheckStatus::Warn, "未声明技术栈 / 版本 / 路径适用范围")
    });

    // 8. 冲突
    checks.push(if has_unresolved_conflict {
        item("CONFLICT", "冲突检查", CheckStatus::Fail, "存在未解决的 CONTRADICTS 关系")
    } else {
        item("CONFLICT", "冲突检查", CheckStatus::Pass, "无冲突")
    });

    // 9. 安全
    checks.push(if dlp.has_blocking() {
        item(
            "DLP",
            "敏感信息检测",
            CheckStatus::Warn,
            format!("发现 {} 处敏感信息，晋升包将使用脱敏版本，请确认预览", dlp.findings.len()),
        )
    } else if !dlp.is_clean() {
        item(
            "DLP",
            "敏感信息检测",
            CheckStatus::Warn,
            format!("发现 {} 处内部/个人信息，已脱敏", dlp.findings.len()),
        )
    } else {
        item("DLP", "敏感信息检测", CheckStatus::Pass, "未发现敏感信息")
    });

    let eligible = checks.iter().all(|c| c.status != CheckStatus::Fail);
    PromotionReport {
        memory_id: memory.id.clone(),
        source_pool: memory.pool,
        target_pool: target,
        stage,
        eligible,
        requires_owner_approval: memory.memory_type.requires_owner_approval()
            || target == Pool::L3Org,
        independent_evidence: independent.len(),
        checks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_core::evidence::independence_key;
    use memoria_core::{EvidenceSource, MemoryDraft};

    fn mem() -> MemoryUnit {
        let mut m = MemoryDraft {
            title: "连接池耗尽".into(),
            problem: "获取连接超时".into(),
            solution: "finally 关闭连接".into(),
            repo_id: Some("r1".into()),
            tech_stack: vec!["spring-boot@3".into()],
            ..Default::default()
        }
        .into_unit("u1")
        .unwrap();
        m.trust = TrustLevel::Observed;
        m
    }

    fn ev(contrib: &str, task: &str, src: EvidenceSource) -> EvidenceRecord {
        EvidenceRecord {
            id: format!("{contrib}-{task}"),
            memory_id: "m".into(),
            organization_id: None,
            team_id: None,
            repo_id: Some("r1".into()),
            contributor_hash: contrib.into(),
            task_id: task.into(),
            source_type: src,
            source_id: task.into(),
            source_version: None,
            independence_key: independence_key(contrib, task, src, task),
            verification_status: VerificationStatus::Pass,
            summary: None,
            verified_at: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn local_submission_ok() {
        let r = evaluate_promotion(
            &mem(),
            &[ev("c1", "t1", EvidenceSource::Ci)],
            Pool::L2Repo,
            &DlpReport::default(),
            false,
            PromotionStage::LocalSubmission,
            &PromotionPolicy::default(),
        );
        assert!(r.eligible, "{:?}", r.checks);
    }

    #[test]
    fn server_needs_two_contributors() {
        let m = mem();
        let p = PromotionPolicy::default();
        let one = evaluate_promotion(
            &m,
            &[ev("c1", "t1", EvidenceSource::Ci), ev("c1", "t1", EvidenceSource::Ci)],
            Pool::L2Repo,
            &DlpReport::default(),
            false,
            PromotionStage::ServerPromotion,
            &p,
        );
        assert!(!one.eligible);
        let two = evaluate_promotion(
            &m,
            &[ev("c1", "t1", EvidenceSource::Ci), ev("c2", "t2", EvidenceSource::Review)],
            Pool::L2Repo,
            &DlpReport::default(),
            false,
            PromotionStage::ServerPromotion,
            &p,
        );
        assert!(two.eligible, "{:?}", two.checks);
    }

    #[test]
    fn preference_and_bad_path_fail() {
        let mut m = mem();
        let r = evaluate_promotion(
            &m,
            &[ev("c1", "t1", EvidenceSource::Ci)],
            Pool::L3Org,
            &DlpReport::default(),
            false,
            PromotionStage::LocalSubmission,
            &PromotionPolicy::default(),
        );
        assert!(!r.eligible);
        m.memory_type = MemoryType::Preference;
        m.promotable = false;
        let r = evaluate_promotion(
            &m,
            &[ev("c1", "t1", EvidenceSource::Ci)],
            Pool::L2Repo,
            &DlpReport::default(),
            false,
            PromotionStage::LocalSubmission,
            &PromotionPolicy::default(),
        );
        assert!(!r.eligible);
    }
}
