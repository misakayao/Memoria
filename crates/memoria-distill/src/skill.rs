//! Phase 3：Memory → Knowledge → Capability / Skill 转化（设计文档第 18 章）。
//!
//! 将经过验证的高价值工程知识固化为可执行的 Skill / Workflow 候选（标准 `SKILL.md` 格式）。

use chrono::{DateTime, Utc};
use memoria_core::util::new_id;
use memoria_core::{MemoryUnit, Pool};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStep {
    pub order: usize,
    pub title: String,
    pub instruction: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillAsset {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub source_memory_id: String,
    pub source_pool: Pool,
    #[serde(default)]
    pub organization_id: Option<String>,
    #[serde(default)]
    pub team_id: Option<String>,
    /// `CANDIDATE` | `PUBLISHED` | `DEPRECATED`
    pub status: String,
    pub trigger_patterns: Vec<String>,
    pub steps: Vec<WorkflowStep>,
    pub markdown: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// 从已验证的记忆单元自动合成可执行 Skill 候选。
pub fn synthesize_skill(m: &MemoryUnit) -> SkillAsset {
    let slug = make_slug(&m.title, &m.id);
    let mut triggers: Vec<String> = Vec::new();
    triggers.extend(m.scope.error_codes.iter().cloned());
    triggers.extend(m.scope.symbols.iter().cloned());
    triggers.extend(m.scope.path_globs.iter().cloned());
    triggers.extend(m.scope.tech_stack.iter().cloned());
    if triggers.is_empty() {
        triggers.push(m.title.clone());
    }

    let mut steps = Vec::new();
    steps.push(WorkflowStep {
        order: 1,
        title: "定位问题与适用范围".into(),
        instruction: format!(
            "确认当前症状符合「{}」{}。",
            m.problem.trim(),
            if m.scope.tech_stack.is_empty() {
                String::new()
            } else {
                format!("，且技术栈属于 {}", m.scope.tech_stack.join(" / "))
            }
        ),
        verification: m.root_cause.as_ref().map(|rc| format!("核对根因：{rc}")),
    });
    steps.push(WorkflowStep {
        order: 2,
        title: "执行标准修复方案".into(),
        instruction: m.solution.trim().to_string(),
        verification: m.anti_pattern.as_ref().map(|ap| format!("确认未采用反模式：{ap}")),
    });
    steps.push(WorkflowStep {
        order: 3,
        title: "回归验证与证据回流".into(),
        instruction: "运行相关单元测试与构建检查，确保编译与测试全部 PASS，并将验证结果回流至知微记忆系统。".into(),
        verification: Some("测试退出码为 0，无新增告警或回退。".into()),
    });

    let markdown = render_skill_markdown(&slug, m, &triggers, &steps);
    let now = Utc::now();
    SkillAsset {
        id: new_id(),
        slug,
        name: m.title.clone(),
        description: format!("由知微记忆 [{}] 自动固化的可执行工程能力：{}", m.pool.as_str(), m.problem),
        source_memory_id: m.id.clone(),
        source_pool: m.pool,
        organization_id: m.scope.organization_id.clone(),
        team_id: m.scope.team_id.clone(),
        status: "CANDIDATE".into(),
        trigger_patterns: triggers,
        steps,
        markdown,
        created_at: now,
        updated_at: now,
    }
}

fn render_skill_markdown(
    slug: &str,
    m: &MemoryUnit,
    triggers: &[String],
    steps: &[WorkflowStep],
) -> String {
    let mut s = format!(
        "---\nname: {slug}\ndescription: \"{}\"\nsource_memory_id: {}\nsource_pool: {}\npriority: {}\ntrust: {}\n---\n\n# {}\n\n> 由 **知微（Memoria）** 从工程知识自动固化生成。\n\n## 触发条件\n\n{}\n\n## 执行步骤\n\n",
        m.title.replace('"', "'"),
        m.id,
        m.pool.as_str(),
        m.priority.as_str(),
        m.trust.as_str(),
        m.title,
        triggers.iter().map(|t| format!("- `{t}`")).collect::<Vec<_>>().join("\n")
    );
    for st in steps {
        s.push_str(&format!("### {}. {}\n{}\n", st.order, st.title, st.instruction));
        if let Some(v) = &st.verification {
            s.push_str(&format!("- **检查点**：{v}\n"));
        }
        s.push('\n');
    }
    if let Some(ap) = &m.anti_pattern {
        s.push_str(&format!("## 禁止反模式\n\n- {ap}\n\n"));
    }
    s
}

fn make_slug(title: &str, id: &str) -> String {
    let ascii: String = title
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let compact: String = ascii
        .split('-')
        .filter(|p| !p.is_empty())
        .take(5)
        .collect::<Vec<_>>()
        .join("-");
    let suffix: String = id.chars().take(6).collect();
    if compact.is_empty() {
        format!("memoria-skill-{suffix}")
    } else {
        format!("{compact}-{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_core::MemoryDraft;

    #[test]
    fn synthesizes_executable_skill_markdown() {
        let m = MemoryDraft {
            title: "HikariPool 连接池耗尽排查".into(),
            problem: "高并发下获取数据库连接超时".into(),
            root_cause: Some("业务路径未关闭连接".into()),
            solution: "使用 try-with-resources 确保连接关闭".into(),
            anti_pattern: Some("盲目调大 maximumPoolSize".into()),
            error_codes: vec!["SQLTransientConnectionException".into()],
            tech_stack: vec!["spring-boot@3".into()],
            ..Default::default()
        }
        .into_unit("u1")
        .unwrap();

        let skill = synthesize_skill(&m);
        assert_eq!(skill.status, "CANDIDATE");
        assert_eq!(skill.steps.len(), 3);
        assert!(skill.markdown.contains("SQLTransientConnectionException"));
        assert!(skill.markdown.contains("禁止反模式"));
    }
}
