//! # memoria-organization
//!
//! 多租户组织模型（Platform → Organization → Team → Repository）、
//! RBAC + ABAC 授权引擎、策略继承与审计记录模型。

pub mod authz;
pub mod model;
pub mod policy;

pub use authz::{Action, Principal, ResourceRef, authorize};
pub use model::{
    AuditLog, EntityStatus, Membership, MembershipStatus, Organization, Repository, ResourceGrant,
    Role, RoleBinding, ScopeKind, Team, User,
};
pub use policy::{EffectivePolicy, PolicyDocument, resolve_policy};
