//! # memoria-core
//!
//! 知微（Memoria）领域核心。**不依赖任何数据库、模型或 Web 框架**，
//! 本地 Daemon 与企业服务端共享同一套领域模型与状态机。
//!
//! > 让经验沉淀，让知识流动，让智能进化。

pub mod brand;
pub mod error;
pub mod event;
pub mod evidence;
pub mod lifecycle;
pub mod memory;
pub mod pool;
pub mod relation;
pub mod text;
pub mod util;

pub use error::{CoreError, CoreResult};
pub use event::{AgentEvent, EventType};
pub use evidence::{EvidenceRecord, EvidenceSource, VerificationStatus};
pub use lifecycle::{LifecycleState, TransitionError};
pub use memory::{
    MemoryDraft, MemoryPatch, MemoryScope, MemoryType, MemoryUnit, Priority, SourceKind, TrustLevel,
};
pub use pool::{BrandDomain, Layer, Pool, StorageSite};
pub use relation::{MemoryRelation, RelationKind};
