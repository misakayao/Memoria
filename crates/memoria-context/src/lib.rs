//! # memoria-context
//!
//! 四维 Coding 上下文感知：空间（仓库/文件/Diff）、符号、异常（错误码/堆栈）、技术栈。

pub mod ast;
pub use ast::{parse_file_ast, parse_source_ast, AstSummary};

use std::collections::BTreeSet;
use std::path::Path;

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};

static RE_RUST_ERR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bE\d{4}\b").unwrap());
static RE_TS_ERR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bTS\d{4,5}\b").unwrap());
static RE_PREFIX_CODE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b(?:ORA|SQL|ERR|HTTP|GRPC|PG|MYSQL)-\d{3,6}\b").unwrap());
static RE_EXCEPTION: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b[A-Z][A-Za-z0-9]*(?:Exception|Error)\b").unwrap());
static RE_SYMBOL_DEF: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?m)^\+?\s*(?:pub\s+)?(?:async\s+)?(?:fn|def|func|class|struct|enum|interface|trait|function)\s+([A-Za-z_][A-Za-z0-9_]*)",
    )
    .unwrap()
});
static RE_GIT_REMOTE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?m)^\s*url\s*=\s*(.+?)\s*$"#).unwrap());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceContext {
    pub repo_id: Option<String>,
    pub tech_stack: Vec<String>,
    pub error_codes: Vec<String>,
    pub symbols: Vec<String>,
}

/// 从终端输出、堆栈或报错文本中提取错误码与异常类名。
pub fn extract_error_codes(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for re in [&*RE_RUST_ERR, &*RE_TS_ERR, &*RE_PREFIX_CODE, &*RE_EXCEPTION] {
        for m in re.find_iter(text) {
            let s = m.as_str();
            if s != "Error" && s != "Exception" {
                set.insert(s.to_string());
            }
        }
    }
    set.into_iter().take(16).collect()
}

/// 从源码片段或 Git Diff 中提取变更涉及的函数/类/结构符号名。
pub fn extract_symbols(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for caps in RE_SYMBOL_DEF.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let name = m.as_str();
            if name.len() >= 2 {
                set.insert(name.to_string());
            }
        }
    }
    set.into_iter().take(32).collect()
}

/// 识别工作区技术栈。
pub fn detect_tech_stack(dir: &Path) -> Vec<String> {
    let mut stack = BTreeSet::new();
    if dir.join("Cargo.toml").exists() {
        stack.insert("rust".to_string());
    }
    if dir.join("package.json").exists() {
        stack.insert("node".to_string());
        if let Ok(content) = std::fs::read_to_string(dir.join("package.json")) {
            let lower = content.to_lowercase();
            if lower.contains("\"typescript\"") {
                stack.insert("typescript".to_string());
            }
            if lower.contains("\"react\"") {
                stack.insert("react".to_string());
            }
            if lower.contains("\"next\"") {
                stack.insert("nextjs".to_string());
            }
            if lower.contains("\"vue\"") {
                stack.insert("vue".to_string());
            }
        }
    }
    if dir.join("go.mod").exists() {
        stack.insert("go".to_string());
    }
    if dir.join("pyproject.toml").exists() || dir.join("requirements.txt").exists() {
        stack.insert("python".to_string());
    }
    if dir.join("pom.xml").exists() || dir.join("build.gradle").exists() || dir.join("build.gradle.kts").exists() {
        stack.insert("java".to_string());
        if let Ok(content) = std::fs::read_to_string(dir.join("pom.xml")) {
            if content.contains("spring-boot") {
                if content.contains("<version>3.") {
                    stack.insert("spring-boot@3".to_string());
                } else if content.contains("<version>2.") {
                    stack.insert("spring-boot@2".to_string());
                } else {
                    stack.insert("spring-boot".to_string());
                }
            }
        }
    }
    stack.into_iter().collect()
}

/// 识别稳定仓库标识：优先解析 `.git/config` 中的 remote URL，否则回退目录名。
pub fn detect_repo_id(dir: &Path) -> Option<String> {
    // 向上查找 .git 目录
    let mut cur = Some(dir);
    while let Some(d) = cur {
        let git_cfg = d.join(".git").join("config");
        if git_cfg.is_file() {
            if let Ok(content) = std::fs::read_to_string(&git_cfg) {
                if let Some(caps) = RE_GIT_REMOTE.captures(&content) {
                    if let Some(url) = caps.get(1) {
                        if let Some(slug) = normalize_git_url(url.as_str()) {
                            return Some(slug);
                        }
                    }
                }
            }
            return d.file_name().and_then(|n| n.to_str()).map(|s| s.to_string());
        }
        cur = d.parent();
    }
    dir.file_name().and_then(|n| n.to_str()).map(|s| s.to_string())
}

/// `https://github.com/org/repo.git` or `git@github.com:org/repo.git` -> `github.com/org/repo`
pub fn normalize_git_url(raw: &str) -> Option<String> {
    let s = raw.trim().trim_end_matches('/').trim_end_matches(".git");
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix("git@") {
        return Some(rest.replacen(':', "/", 1).to_lowercase());
    }
    if let Some(idx) = s.find("://") {
        let after = &s[idx + 3..];
        let after = after.split('@').next_back().unwrap_or(after);
        return Some(after.to_lowercase());
    }
    Some(s.to_lowercase())
}

/// 一次性采集工作区上下文。
pub fn inspect_workspace(dir: &Path) -> WorkspaceContext {
    WorkspaceContext {
        repo_id: detect_repo_id(dir),
        tech_stack: detect_tech_stack(dir),
        error_codes: Vec::new(),
        symbols: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_codes_and_exceptions() {
        let log = "error[E0382]: borrow of moved value\nCaused by: SQLTransientConnectionException: ORA-01017";
        let codes = extract_error_codes(log);
        assert!(codes.contains(&"E0382".to_string()));
        assert!(codes.contains(&"ORA-01017".to_string()));
        assert!(codes.contains(&"SQLTransientConnectionException".to_string()));
    }

    #[test]
    fn extracts_symbols_from_diff() {
        let diff = "+pub async fn fetch_pool_conn() {}\n+class OrderService {";
        let syms = extract_symbols(diff);
        assert!(syms.contains(&"fetch_pool_conn".to_string()));
        assert!(syms.contains(&"OrderService".to_string()));
    }

    #[test]
    fn normalizes_git_urls() {
        assert_eq!(
            normalize_git_url("https://github.com/misakayao/Memoria.git").as_deref(),
            Some("github.com/misakayao/memoria")
        );
        assert_eq!(
            normalize_git_url("git@github.com:misakayao/Memoria.git").as_deref(),
            Some("github.com/misakayao/memoria")
        );
    }
}
