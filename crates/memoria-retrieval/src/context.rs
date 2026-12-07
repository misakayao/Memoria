//! 四维检索上下文：空间 / 符号 / 异常 / 意图。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievalContext {
    /// 意图：用户 Query / Prompt。
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub repo_id: Option<String>,
    /// 空间：当前文件路径。
    #[serde(default)]
    pub file_path: Option<String>,
    /// 符号：函数 / 类 / 接口名。
    #[serde(default)]
    pub symbols: Vec<String>,
    /// 异常：错误信息或 Stack Trace。
    #[serde(default)]
    pub error_message: Option<String>,
    /// 错误码（未提供时由 error_message 自动抽取）。
    #[serde(default)]
    pub error_codes: Vec<String>,
    /// 技术栈与版本，例如 `rust`、`spring-boot@3`。
    #[serde(default)]
    pub tech_stack: Vec<String>,
    /// 返回条数上限。
    #[serde(default)]
    pub top_k: Option<usize>,
    /// Token 预算（默认 2048）。
    #[serde(default)]
    pub token_budget: Option<usize>,
}

impl RetrievalContext {
    /// BM25 / Dense 使用的综合查询文本。
    pub fn query_text(&self) -> String {
        let mut s = self.query.clone();
        if let Some(e) = &self.error_message {
            s.push('\n');
            // 错误信息只取前 600 字符，避免长堆栈稀释
            s.extend(e.chars().take(600));
        }
        for sym in &self.symbols {
            s.push(' ');
            s.push_str(sym);
        }
        for c in &self.error_codes {
            s.push(' ');
            s.push_str(c);
        }
        s
    }

    pub fn is_empty(&self) -> bool {
        self.query.trim().is_empty()
            && self.error_message.as_deref().unwrap_or("").trim().is_empty()
            && self.symbols.is_empty()
            && self.error_codes.is_empty()
            && self.file_path.is_none()
    }
}
