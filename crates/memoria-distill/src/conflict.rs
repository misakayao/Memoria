//! P1：近邻冲突自动检测（同问题、异解法 → 自动标记 CONTRADICTS 候选关系）。

use std::collections::HashSet;

use chrono::Utc;
use memoria_core::text::tokenize_for_query;
use memoria_core::util::new_id;
use memoria_core::{LifecycleState, MemoryRelation, MemoryUnit, RelationKind};

fn jaccard(a: &str, b: &str) -> f64 {
    let sa: HashSet<String> = tokenize_for_query(a).into_iter().collect();
    let sb: HashSet<String> = tokenize_for_query(b).into_iter().collect();
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(&sb).count() as f64;
    let union = sa.union(&sb).count().max(1) as f64;
    inter / union
}

/// 扫描已有活跃记忆：若问题高度相似（≥0.55）但解法明显不同（<0.35），自动生成 `CONTRADICTS` 关系。
pub fn detect_near_conflicts(candidate: &MemoryUnit, existing: &[MemoryUnit]) -> Vec<MemoryRelation> {
    let mut out = Vec::new();
    for m in existing {
        if m.id == candidate.id || m.scope.repo_id != candidate.scope.repo_id {
            continue;
        }
        if !matches!(m.state, LifecycleState::Active | LifecycleState::Canary | LifecycleState::Candidate) {
            continue;
        }
        let prob_sim = jaccard(&candidate.problem, &m.problem);
        if prob_sim < 0.55 {
            continue;
        }
        let sol_sim = jaccard(&candidate.solution, &m.solution);
        if sol_sim < 0.35 {
            out.push(MemoryRelation {
                id: new_id(),
                from_id: candidate.id.clone(),
                to_id: m.id.clone(),
                kind: RelationKind::Contradicts,
                evidence_ref: Some(format!(
                    "auto-conflict-detector(problem={prob_sim:.2},solution={sol_sim:.2})"
                )),
                created_at: Utc::now(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_core::MemoryDraft;

    #[test]
    fn detects_conflicting_solutions_for_same_problem() {
        let a = MemoryDraft {
            title: "连接池超时方案 A".into(),
            problem: "HikariPool 高并发下获取数据库连接超时".into(),
            solution: "使用 try-with-resources 确保业务路径关闭连接".into(),
            repo_id: Some("r1".into()),
            ..Default::default()
        }
        .into_unit("u1")
        .unwrap();
        let b = MemoryDraft {
            title: "连接池超时方案 B".into(),
            problem: "HikariPool 获取数据库连接超时 高并发".into(),
            solution: "将 maximumPoolSize 直接调大到 500 忽略泄漏".into(),
            repo_id: Some("r1".into()),
            ..Default::default()
        }
        .into_unit("u1")
        .unwrap();

        let rels = detect_near_conflicts(&b, &[a.clone()]);
        assert_eq!(rels.len(), 1);
        assert_eq!(rels[0].kind, RelationKind::Contradicts);
        assert_eq!(rels[0].to_id, a.id);
    }
}
