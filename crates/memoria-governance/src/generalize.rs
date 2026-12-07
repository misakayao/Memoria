//! Phase 3：跨团队知识泛化（L2-Team → L3-Org）与派生记忆级联回滚。

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use memoria_core::text::tokenize_for_query;
use memoria_core::util::content_hash;
use memoria_core::{
    LifecycleState, MemoryRelation, MemoryType, MemoryUnit, Pool, RelationKind, TrustLevel,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralizationCandidate {
    pub cluster_key: String,
    pub suggested_title: String,
    pub problem: String,
    pub root_cause: Option<String>,
    pub solution: String,
    pub anti_pattern: Option<String>,
    pub memory_type: MemoryType,
    pub source_memory_ids: Vec<String>,
    pub source_team_ids: Vec<String>,
    pub merged_tech_stack: Vec<String>,
    pub merged_applicability: Vec<String>,
    /// L3-Org 始终需要组织知识管理员/责任人确认。
    pub requires_owner_approval: bool,
}

fn fp(text: &str) -> String {
    let mut toks = tokenize_for_query(text);
    toks.sort();
    toks.dedup();
    let key = toks.into_iter().take(12).collect::<Vec<_>>().join(" ");
    content_hash(&key)[..16].to_string()
}

/// 扫描组织内所有 L2-Team 记忆，识别达到跨团队独立验证门槛（默认 >= 3 个团队）的 L3-Org 泛化候选。
pub fn find_l3_candidates(
    memories: &[MemoryUnit],
    min_teams: usize,
) -> Vec<GeneralizationCandidate> {
    let min_teams = min_teams.max(2);
    let mut groups: HashMap<String, Vec<&MemoryUnit>> = HashMap::new();

    for m in memories {
        if m.pool != Pool::L2Team {
            continue;
        }
        if !matches!(m.state, LifecycleState::Active | LifecycleState::Canary) {
            continue;
        }
        if m.trust < TrustLevel::Verified {
            continue;
        }
        if m.memory_type == MemoryType::Preference {
            continue;
        }
        let key = format!("{}:{}", fp(&m.problem), fp(&m.solution));
        groups.entry(key).or_default().push(m);
    }

    let mut out = Vec::new();
    for (cluster_key, items) in groups {
        let teams: BTreeSet<String> = items
            .iter()
            .filter_map(|m| m.scope.team_id.clone())
            .collect();
        if teams.len() < min_teams {
            continue;
        }
        // 选择优先级最高、最近更新的一条作为代表模板
        let mut sorted = items.clone();
        sorted.sort_by(|a, b| {
            a.priority
                .rank()
                .cmp(&b.priority.rank())
                .then(b.updated_at.cmp(&a.updated_at))
        });
        let rep = sorted[0];

        let mut tech = BTreeSet::new();
        let mut app = BTreeSet::new();
        let mut mem_ids = Vec::new();
        for m in &sorted {
            mem_ids.push(m.id.clone());
            for t in &m.scope.tech_stack {
                tech.insert(t.clone());
            }
            for a in &m.applicability {
                app.insert(a.clone());
            }
        }

        out.push(GeneralizationCandidate {
            cluster_key,
            suggested_title: format!("[组织通用] {}", rep.title),
            problem: rep.problem.clone(),
            root_cause: rep.root_cause.clone(),
            solution: rep.solution.clone(),
            anti_pattern: rep.anti_pattern.clone(),
            memory_type: rep.memory_type,
            source_memory_ids: mem_ids,
            source_team_ids: teams.into_iter().collect(),
            merged_tech_stack: tech.into_iter().collect(),
            merged_applicability: app.into_iter().collect(),
            requires_owner_approval: true,
        });
    }
    out.sort_by(|a, b| b.source_team_ids.len().cmp(&a.source_team_ids.len()));
    out
}

/// 派生记忆级联回滚：从 `root_id` 出发，沿 `DERIVED_FROM`（from 派生自 to）找出所有受影响的派生记忆 ID（含自身）。
pub fn cascade_rollback_ids(root_id: &str, relations: &[MemoryRelation]) -> Vec<String> {
    // 邻接表：source(to_id) -> derived(from_id)
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for r in relations {
        if r.kind == RelationKind::DerivedFrom {
            children
                .entry(r.to_id.as_str())
                .or_default()
                .push(r.from_id.as_str());
        }
    }

    let mut visited = HashSet::new();
    let mut order = Vec::new();
    let mut q = VecDeque::new();
    visited.insert(root_id.to_string());
    q.push_back(root_id.to_string());

    while let Some(cur) = q.pop_front() {
        order.push(cur.clone());
        if let Some(nexts) = children.get(cur.as_str()) {
            for &nxt in nexts {
                if visited.insert(nxt.to_string()) {
                    q.push_back(nxt.to_string());
                }
            }
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use memoria_core::{MemoryScope, Priority, SourceKind};

    fn team_mem(id: &str, team: &str, problem: &str, solution: &str) -> MemoryUnit {
        let now = Utc::now();
        MemoryUnit {
            id: id.into(),
            pool: Pool::L2Team,
            memory_type: MemoryType::Troubleshooting,
            title: "数据库连接泄漏修复".into(),
            problem: problem.into(),
            root_cause: Some("连接未关闭".into()),
            solution: solution.into(),
            anti_pattern: None,
            applicability: vec!["backend".into()],
            limitations: vec![],
            tags: vec![],
            scope: MemoryScope {
                user_id: "sys".into(),
                repo_id: None,
                team_id: Some(team.into()),
                organization_id: Some("org-1".into()),
                path_globs: vec![],
                symbols: vec![],
                error_codes: vec![],
                tech_stack: vec!["spring-boot@3".into()],
            },
            trust: TrustLevel::Verified,
            state: LifecycleState::Active,
            priority: Priority::P3,
            source_kind: SourceKind::Experience,
            version: 1,
            content_hash: id.into(),
            evidence_refs: vec![],
            hit_count: 10,
            positive_feedback: 5,
            negative_feedback: 0,
            promotable: true,
            created_at: now,
            updated_at: now,
            last_hit_at: None,
            valid_until: None,
        }
    }

    #[test]
    fn generalizes_when_three_teams_agree() {
        let mems = vec![
            team_mem("m1", "team-a", "HikariPool 连接池 超时", "try-with-resources 关闭连接"),
            team_mem("m2", "team-b", "连接池 超时 HikariPool", "关闭连接 try-with-resources"),
            team_mem("m3", "team-c", "HikariPool 超时 连接池", "try-with-resources 关闭连接"),
        ];
        let cands = find_l3_candidates(&mems, 3);
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].source_team_ids.len(), 3);
        assert!(cands[0].requires_owner_approval);
    }

    #[test]
    fn cascades_derived_rollback() {
        let now = Utc::now();
        let rels = vec![
            MemoryRelation {
                id: "r1".into(),
                from_id: "l2-team".into(),
                to_id: "l2-repo".into(),
                kind: RelationKind::DerivedFrom,
                evidence_ref: None,
                created_at: now,
            },
            MemoryRelation {
                id: "r2".into(),
                from_id: "l3-org".into(),
                to_id: "l2-team".into(),
                kind: RelationKind::DerivedFrom,
                evidence_ref: None,
                created_at: now,
            },
        ];
        let affected = cascade_rollback_ids("l2-repo", &rels);
        assert_eq!(affected, vec!["l2-repo", "l2-team", "l3-org"]);
    }
}
