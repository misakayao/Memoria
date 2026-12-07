//! 记忆价值：
//!
//! ```text
//! Memory Value = Evidence Strength + Independent Contributions + Reuse Frequency
//!              + Validation Quality - Negative Feedback - Staleness
//! ```
//!
//! 命中次数不能单独决定晋升；长期未命中仅降低召回优先级，不删除架构规范。

use chrono::{DateTime, Utc};
use memoria_core::{MemoryType, MemoryUnit};

/// 返回 0.0 ~ 1.0 的价值分，用于召回排序的轻量加权。
pub fn memory_value(m: &MemoryUnit, independent_evidence: usize, now: DateTime<Utc>) -> f64 {
    let evidence_strength = m.trust.weight() * 0.35;
    let independent = (independent_evidence as f64).min(5.0) / 5.0 * 0.2;
    let reuse = ((m.hit_count as f64 + 1.0).ln() / 50f64.ln()).min(1.0) * 0.15;
    let validation = (m.positive_feedback as f64 / (m.positive_feedback + m.negative_feedback + 1) as f64) * 0.15;
    let negative = (m.negative_feedback as f64).min(5.0) / 5.0 * 0.2;

    let last = m.last_hit_at.unwrap_or(m.updated_at);
    let idle_days = (now - last).num_days().max(0) as f64;
    // 架构规范类知识不随时间衰减
    let staleness = if matches!(
        m.memory_type,
        MemoryType::Adr | MemoryType::Convention | MemoryType::Constraint | MemoryType::Security
    ) {
        0.0
    } else {
        (idle_days / 180.0).min(1.0) * 0.15
    };

    (0.15 + evidence_strength + independent + reuse + validation - negative - staleness).clamp(0.0, 1.0)
}
