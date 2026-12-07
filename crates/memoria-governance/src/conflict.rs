//! 冲突裁决：约束优先级 P0 > P1 > ... > P5，其次可信度，再次时间新旧。

use std::collections::{HashMap, HashSet};

use memoria_core::{LifecycleState, MemoryUnit};
use serde::Serialize;

/// 参与裁决的候选。
#[derive(Debug, Clone)]
pub struct Contender<'a> {
    pub memory: &'a MemoryUnit,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictOutcome {
    pub dropped_id: String,
    pub winner_id: String,
    pub reason: String,
}

/// 根据 CONTRADICTS / SUPERSEDES 关系与内容 Hash 做裁决。
///
/// 返回 (保留的 id 列表，按输入顺序) 和被淘汰的原因。
pub fn resolve_conflicts(
    contenders: &[Contender<'_>],
    contradicts: &[(String, String)],
    supersedes: &[(String, String)],
) -> (Vec<String>, Vec<ConflictOutcome>) {
    let by_id: HashMap<&str, &Contender> =
        contenders.iter().map(|c| (c.memory.id.as_str(), c)).collect();
    let mut dropped: HashMap<String, ConflictOutcome> = HashMap::new();

    // 1. 已被取代（SUPERSEDES: from 取代 to）
    for (newer, older) in supersedes {
        if by_id.contains_key(older.as_str()) {
            dropped.entry(older.clone()).or_insert(ConflictOutcome {
                dropped_id: older.clone(),
                winner_id: newer.clone(),
                reason: "已被新版本取代（SUPERSEDES）".into(),
            });
        }
    }
    for c in contenders {
        if c.memory.state == LifecycleState::Superseded {
            dropped.entry(c.memory.id.clone()).or_insert(ConflictOutcome {
                dropped_id: c.memory.id.clone(),
                winner_id: String::new(),
                reason: "状态为 SUPERSEDED".into(),
            });
        }
    }

    // 2. 内容重复（同 Hash 保留优先级更高者）
    let mut seen_hash: HashMap<&str, &Contender> = HashMap::new();
    for c in contenders {
        if dropped.contains_key(&c.memory.id) {
            continue;
        }
        match seen_hash.get(c.memory.content_hash.as_str()) {
            Some(prev) => {
                let (win, lose) = if better(c, prev) { (c, *prev) } else { (*prev, c) };
                dropped.insert(
                    lose.memory.id.clone(),
                    ConflictOutcome {
                        dropped_id: lose.memory.id.clone(),
                        winner_id: win.memory.id.clone(),
                        reason: "内容重复".into(),
                    },
                );
                seen_hash.insert(c.memory.content_hash.as_str(), win);
            }
            None => {
                seen_hash.insert(c.memory.content_hash.as_str(), c);
            }
        }
    }

    // 3. 显式矛盾
    for (a, b) in contradicts {
        let (Some(ca), Some(cb)) = (by_id.get(a.as_str()), by_id.get(b.as_str())) else {
            continue;
        };
        if dropped.contains_key(a) || dropped.contains_key(b) {
            continue;
        }
        let (win, lose) = if better(ca, cb) { (ca, cb) } else { (cb, ca) };
        dropped.insert(
            lose.memory.id.clone(),
            ConflictOutcome {
                dropped_id: lose.memory.id.clone(),
                winner_id: win.memory.id.clone(),
                reason: format!(
                    "与 {} 矛盾：{}/{} 优先于 {}/{}",
                    win.memory.id,
                    win.memory.priority.as_str(),
                    win.memory.trust.as_str(),
                    lose.memory.priority.as_str(),
                    lose.memory.trust.as_str()
                ),
            },
        );
    }

    let dropped_ids: HashSet<&String> = dropped.keys().collect();
    let kept = contenders
        .iter()
        .filter(|c| !dropped_ids.contains(&c.memory.id))
        .map(|c| c.memory.id.clone())
        .collect();
    (kept, dropped.into_values().collect())
}

fn better(a: &Contender, b: &Contender) -> bool {
    let ka = (a.memory.priority.rank(), std::cmp::Reverse(a.memory.trust));
    let kb = (b.memory.priority.rank(), std::cmp::Reverse(b.memory.trust));
    if ka != kb {
        return ka < kb;
    }
    if a.memory.updated_at != b.memory.updated_at {
        return a.memory.updated_at > b.memory.updated_at;
    }
    a.score >= b.score
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_core::{MemoryDraft, Priority};

    fn m(title: &str, p: Priority) -> MemoryUnit {
        MemoryDraft {
            title: title.into(),
            problem: title.into(),
            solution: format!("solution {title}"),
            priority: Some(p),
            ..Default::default()
        }
        .into_unit("u")
        .unwrap()
    }

    #[test]
    fn higher_priority_wins_contradiction() {
        let a = m("a", Priority::P1);
        let b = m("b", Priority::P4);
        let cs = vec![
            Contender { memory: &b, score: 0.9 },
            Contender { memory: &a, score: 0.1 },
        ];
        let (kept, dropped) = resolve_conflicts(&cs, &[(a.id.clone(), b.id.clone())], &[]);
        assert_eq!(kept, vec![a.id.clone()]);
        assert_eq!(dropped[0].dropped_id, b.id);
    }

    #[test]
    fn duplicate_hash_dedup() {
        let a = m("same", Priority::P3);
        let mut b = a.clone();
        b.id = "dup".into();
        let cs = vec![Contender { memory: &a, score: 1.0 }, Contender { memory: &b, score: 0.5 }];
        let (kept, _) = resolve_conflicts(&cs, &[], &[]);
        assert_eq!(kept.len(), 1);
    }
}
