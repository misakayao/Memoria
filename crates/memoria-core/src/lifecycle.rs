//! 知识生命周期状态机（确定性治理）。
//!
//! ```text
//! CANDIDATE → VALIDATING → CANARY → ACTIVE
//!                                     ├── QUARANTINED
//!                                     ├── SUPERSEDED
//!                                     ├── EXPIRED
//!                                     └── ARCHIVED
//! ```

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LifecycleState {
    Candidate,
    Validating,
    Canary,
    Active,
    Quarantined,
    Superseded,
    Expired,
    Archived,
}

#[derive(Debug, Clone, Error, PartialEq, Eq)]
#[error("illegal lifecycle transition {from} -> {to}")]
pub struct TransitionError {
    pub from: LifecycleState,
    pub to: LifecycleState,
}

impl LifecycleState {
    pub const ALL: [LifecycleState; 8] = [
        LifecycleState::Candidate,
        LifecycleState::Validating,
        LifecycleState::Canary,
        LifecycleState::Active,
        LifecycleState::Quarantined,
        LifecycleState::Superseded,
        LifecycleState::Expired,
        LifecycleState::Archived,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LifecycleState::Candidate => "CANDIDATE",
            LifecycleState::Validating => "VALIDATING",
            LifecycleState::Canary => "CANARY",
            LifecycleState::Active => "ACTIVE",
            LifecycleState::Quarantined => "QUARANTINED",
            LifecycleState::Superseded => "SUPERSEDED",
            LifecycleState::Expired => "EXPIRED",
            LifecycleState::Archived => "ARCHIVED",
        }
    }

    /// 是否允许参与召回。CANARY 仅在灰度命中时参与（由检索层按比例决定）。
    pub fn is_retrievable(self) -> bool {
        matches!(self, LifecycleState::Active | LifecycleState::Canary)
    }

    /// 本地 L1 记忆允许的“候选可见”状态：个人记忆在 CANDIDATE 时也可被本人召回。
    pub fn is_retrievable_locally(self) -> bool {
        matches!(
            self,
            LifecycleState::Active | LifecycleState::Canary | LifecycleState::Candidate
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, LifecycleState::Superseded | LifecycleState::Archived)
    }

    /// 允许的状态转换表。
    pub fn allowed_next(self) -> &'static [LifecycleState] {
        use LifecycleState::*;
        match self {
            Candidate => &[Validating, Active, Quarantined, Archived],
            Validating => &[Canary, Active, Candidate, Quarantined, Archived],
            Canary => &[Active, Quarantined, Candidate, Archived],
            Active => &[Quarantined, Superseded, Expired, Archived],
            Quarantined => &[Active, Candidate, Archived],
            Expired => &[Validating, Active, Archived],
            Superseded => &[Archived],
            Archived => &[],
        }
    }

    pub fn can_transition_to(self, to: LifecycleState) -> bool {
        self.allowed_next().contains(&to)
    }

    pub fn transition(self, to: LifecycleState) -> Result<LifecycleState, TransitionError> {
        if self.can_transition_to(to) {
            Ok(to)
        } else {
            Err(TransitionError { from: self, to })
        }
    }
}

impl fmt::Display for LifecycleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LifecycleState {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        LifecycleState::ALL
            .into_iter()
            .find(|v| v.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| format!("unknown lifecycle state: {s}"))
    }
}

#[cfg(test)]
mod tests {
    use super::LifecycleState::*;

    #[test]
    fn happy_path() {
        let s = Candidate
            .transition(Validating)
            .and_then(|s| s.transition(Canary))
            .and_then(|s| s.transition(Active))
            .unwrap();
        assert_eq!(s, Active);
    }

    #[test]
    fn illegal_transitions() {
        assert!(Archived.transition(Active).is_err());
        assert!(Superseded.transition(Active).is_err());
        assert!(Candidate.transition(Superseded).is_err());
    }

    #[test]
    fn retrievability() {
        assert!(Active.is_retrievable());
        assert!(!Quarantined.is_retrievable());
        assert!(!Superseded.is_retrievable_locally());
    }
}
