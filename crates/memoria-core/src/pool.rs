//! 三层五池与四个品牌知识域。

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// 知识层级。L0 为原始事件，不属于五池。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Layer {
    L1,
    L2,
    L3,
}

/// 数据存储位置边界。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StorageSite {
    Local,
    Server,
}

/// 五池。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pool {
    #[serde(rename = "L1-Personal")]
    L1Personal,
    #[serde(rename = "L1-Repo")]
    L1Repo,
    #[serde(rename = "L2-Repo")]
    L2Repo,
    #[serde(rename = "L2-Team")]
    L2Team,
    #[serde(rename = "L3-Org")]
    L3Org,
}

/// 品牌知识域：Personal Memory / Repository Memory / Team Knowledge / Organization Wisdom。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BrandDomain {
    PersonalMemory,
    RepositoryMemory,
    TeamKnowledge,
    OrganizationWisdom,
}

impl BrandDomain {
    pub fn name_en(self) -> &'static str {
        match self {
            BrandDomain::PersonalMemory => "Personal Memory",
            BrandDomain::RepositoryMemory => "Repository Memory",
            BrandDomain::TeamKnowledge => "Team Knowledge",
            BrandDomain::OrganizationWisdom => "Organization Wisdom",
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            BrandDomain::PersonalMemory => "个人记忆",
            BrandDomain::RepositoryMemory => "仓库记忆",
            BrandDomain::TeamKnowledge => "团队知识",
            BrandDomain::OrganizationWisdom => "组织智慧",
        }
    }
}

impl Pool {
    pub const ALL: [Pool; 5] = [
        Pool::L1Personal,
        Pool::L1Repo,
        Pool::L2Repo,
        Pool::L2Team,
        Pool::L3Org,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Pool::L1Personal => "L1-Personal",
            Pool::L1Repo => "L1-Repo",
            Pool::L2Repo => "L2-Repo",
            Pool::L2Team => "L2-Team",
            Pool::L3Org => "L3-Org",
        }
    }

    pub fn layer(self) -> Layer {
        match self {
            Pool::L1Personal | Pool::L1Repo => Layer::L1,
            Pool::L2Repo | Pool::L2Team => Layer::L2,
            Pool::L3Org => Layer::L3,
        }
    }

    pub fn storage(self) -> StorageSite {
        match self.layer() {
            Layer::L1 => StorageSite::Local,
            _ => StorageSite::Server,
        }
    }

    pub fn is_local(self) -> bool {
        self.storage() == StorageSite::Local
    }

    pub fn domain(self) -> BrandDomain {
        match self {
            Pool::L1Personal => BrandDomain::PersonalMemory,
            Pool::L1Repo | Pool::L2Repo => BrandDomain::RepositoryMemory,
            Pool::L2Team => BrandDomain::TeamKnowledge,
            Pool::L3Org => BrandDomain::OrganizationWisdom,
        }
    }

    /// 是否必须绑定仓库。
    pub fn requires_repo(self) -> bool {
        matches!(self, Pool::L1Repo | Pool::L2Repo)
    }

    /// 合法的晋升目标（双轴晋升）。
    pub fn promotion_targets(self) -> &'static [Pool] {
        match self {
            Pool::L1Personal => &[Pool::L2Team],
            Pool::L1Repo => &[Pool::L2Repo],
            Pool::L2Repo => &[Pool::L2Team],
            Pool::L2Team => &[Pool::L3Org],
            Pool::L3Org => &[],
        }
    }

    pub fn can_promote_to(self, target: Pool) -> bool {
        self.promotion_targets().contains(&target)
    }
}

impl fmt::Display for Pool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Pool {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let norm = s.trim().to_ascii_lowercase().replace('_', "-");
        match norm.as_str() {
            "l1-personal" | "personal" => Ok(Pool::L1Personal),
            "l1-repo" | "repo" => Ok(Pool::L1Repo),
            "l2-repo" => Ok(Pool::L2Repo),
            "l2-team" | "team" => Ok(Pool::L2Team),
            "l3-org" | "org" => Ok(Pool::L3Org),
            _ => Err(format!("unknown pool: {s}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_roundtrip_and_domain() {
        for p in Pool::ALL {
            assert_eq!(p.as_str().parse::<Pool>().unwrap(), p);
        }
        assert_eq!(Pool::L2Repo.domain(), BrandDomain::RepositoryMemory);
        assert_eq!(Pool::L3Org.domain().name_zh(), "组织智慧");
        assert!(Pool::L1Repo.is_local());
        assert!(!Pool::L2Team.is_local());
    }

    #[test]
    fn dual_axis_promotion() {
        assert!(Pool::L1Personal.can_promote_to(Pool::L2Team));
        assert!(!Pool::L1Personal.can_promote_to(Pool::L2Repo));
        assert!(Pool::L1Repo.can_promote_to(Pool::L2Repo));
        assert!(Pool::L2Team.can_promote_to(Pool::L3Org));
        assert!(Pool::L3Org.promotion_targets().is_empty());
    }
}
