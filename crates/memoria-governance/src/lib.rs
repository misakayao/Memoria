//! # memoria-governance
//!
//! 确定性治理引擎：模型只负责提议，所有正式状态变更由这里的规则裁决。

pub mod conflict;
pub mod generalize;
pub mod promotion;
pub mod value;

pub use conflict::{resolve_conflicts, ConflictOutcome, Contender};
pub use generalize::{cascade_rollback_ids, find_l3_candidates, GeneralizationCandidate};
pub use promotion::{
    evaluate_promotion, CheckItem, CheckStatus, PromotionPolicy, PromotionReport, PromotionStage,
};
pub use value::memory_value;
