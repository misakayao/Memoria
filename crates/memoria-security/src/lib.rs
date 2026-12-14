//! # memoria-security
//!
//! 本地敏感信息检测（DLP）与脱敏。所有晋升包在离开本机前必须通过 [`scan`] 与 [`sanitize`]。

use once_cell::sync::Lazy;
use regex::Regex;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Severity {
    /// 阻断：密钥、私钥、口令。
    Block,
    /// 警告：内部地址、邮箱、手机号等个人/内部信息，脱敏后可继续。
    Warn,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub kind: &'static str,
    pub severity: Severity,
    pub start: usize,
    pub end: usize,
    /// 已遮蔽的片段预览。
    pub preview: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DlpReport {
    pub findings: Vec<Finding>,
}

impl DlpReport {
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }
    pub fn has_blocking(&self) -> bool {
        self.findings.iter().any(|f| f.severity == Severity::Block)
    }
}

struct Rule {
    kind: &'static str,
    severity: Severity,
    re: Regex,
    /// 仅替换的捕获组（None 表示整体）。
    group: Option<usize>,
}

static RULES: Lazy<Vec<Rule>> = Lazy::new(|| {
    let r = |kind, severity, pat: &str, group| Rule {
        kind,
        severity,
        re: Regex::new(pat).expect("valid dlp regex"),
        group,
    };
    vec![
        r(
            "PRIVATE_KEY",
            Severity::Block,
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
            None,
        ),
        r("AWS_ACCESS_KEY", Severity::Block, r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", None),
        r("GITHUB_TOKEN", Severity::Block, r"\bgh[pousr]_[A-Za-z0-9]{36,}\b", None),
        r("OPENAI_KEY", Severity::Block, r"\bsk-[A-Za-z0-9_\-]{20,}\b", None),
        r(
            "JWT",
            Severity::Block,
            r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\b",
            None,
        ),
        r(
            "SECRET_ASSIGNMENT",
            Severity::Block,
            r#"(?i)\b(?:password|passwd|pwd|secret|api[_-]?key|access[_-]?token|auth[_-]?token|client[_-]?secret)\b\s*[:=]\s*["']?([^\s"',;]{4,})"#,
            Some(1),
        ),
        r(
            "ZH_PASSWORD",
            Severity::Block,
            r#"(?:密码|口令)(?:是|为|\s*[:：=]\s*)\s*([^\s,，。;；"']{4,})"#,
            Some(1),
        ),
        r(
            "CONNECTION_STRING_CREDENTIAL",
            Severity::Block,
            r"(?i)\b[a-z][a-z0-9+.\-]*://[^\s:/@]+:([^\s@/]+)@",
            Some(1),
        ),
        r(
            "EMAIL",
            Severity::Warn,
            r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b",
            None,
        ),
        r(
            "PRIVATE_IP",
            Severity::Warn,
            r"\b(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3})\b",
            None,
        ),
        r("CN_MOBILE", Severity::Warn, r"\b1[3-9]\d{9}\b", None),
        r(
            "USER_HOME_PATH",
            Severity::Warn,
            r"(?i)(?:[A-Z]:\\Users\\|/home/|/Users/)([^\\/\s]+)",
            Some(1),
        ),
    ]
});

fn mask(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 4 {
        return "****".into();
    }
    let head: String = chars.iter().take(2).collect();
    format!("{head}****")
}

/// 扫描文本中的敏感信息。
pub fn scan(text: &str) -> DlpReport {
    let mut findings = Vec::new();
    for rule in RULES.iter() {
        for caps in rule.re.captures_iter(text) {
            let m = match rule.group {
                Some(g) => caps.get(g),
                None => caps.get(0),
            };
            if let Some(m) = m {
                // 避免与已发现区间重叠的重复报告
                if findings
                    .iter()
                    .any(|f: &Finding| m.start() < f.end && f.start < m.end())
                {
                    continue;
                }
                findings.push(Finding {
                    kind: rule.kind,
                    severity: rule.severity,
                    start: m.start(),
                    end: m.end(),
                    preview: mask(m.as_str()),
                });
            }
        }
    }
    findings.sort_by_key(|f| f.start);
    DlpReport { findings }
}

/// 脱敏：将敏感片段替换为 `[REDACTED:KIND]`。
pub fn sanitize(text: &str) -> (String, DlpReport) {
    let report = scan(text);
    if report.is_clean() {
        return (text.to_string(), report);
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for f in &report.findings {
        if f.start < cursor {
            continue;
        }
        out.push_str(&text[cursor..f.start]);
        out.push_str(&format!("[REDACTED:{}]", f.kind));
        cursor = f.end;
    }
    out.push_str(&text[cursor..]);
    (out, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_secrets() {
        let r = scan("export AWS_KEY=AKIAABCDEFGHIJKLMNOP and password = hunter22");
        assert!(r.has_blocking());
        assert!(r.findings.iter().any(|f| f.kind == "AWS_ACCESS_KEY"));
        assert!(r.findings.iter().any(|f| f.kind == "SECRET_ASSIGNMENT"));
    }

    #[test]
    fn sanitizes_connection_string_and_email() {
        let (s, r) = sanitize("jdbc url postgres://admin:s3cretpw@10.1.2.3/db, owner a.b@corp.com");
        assert!(!r.is_clean());
        assert!(!s.contains("s3cretpw"));
        assert!(!s.contains("a.b@corp.com"));
        assert!(s.contains("[REDACTED:PRIVATE_IP]"));
    }

    #[test]
    fn clean_text_untouched() {
        let (s, r) = sanitize("在 finally 中关闭连接");
        assert!(r.is_clean());
        assert_eq!(s, "在 finally 中关闭连接");
    }

    #[test]
    fn user_path_redacted() {
        let (s, _) = sanitize(r"C:\Users\zhangsan\project\src");
        assert!(!s.contains("zhangsan"));
    }
}
