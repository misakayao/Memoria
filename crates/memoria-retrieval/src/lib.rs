//! # memoria-retrieval
//!
//! ```text
//!               Context
//!        ┌─────────┼─────────┐
//!      Exact      BM25     Dense
//!        └─────────┼─────────┘
//!           RRF Candidate Fusion
//!           Scope / ACL / Version Filter
//!           Conflict Resolution
//!           Token Budget Assembler → <memoria-context>
//! ```

pub mod assemble;
pub mod context;
pub mod engine;
pub mod exact;
pub mod fusion;

pub use assemble::{render_injection, Zone};
pub use context::RetrievalContext;
pub use engine::{
    ChannelHit, CorpusError, FilteredHit, FusedHit, MemoryCorpus, PackedMemory, RetrievalConfig,
    RetrievalEngine, RetrievalResult,
};
pub use fusion::rrf_fuse;
