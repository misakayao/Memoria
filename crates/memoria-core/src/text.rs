//! 中英文 + 代码标识符分词（BM25 预分词与轻量向量共用）。
//!
//! - 代码标识符：保留完整小写形式，并按 `snake_case` / `camelCase` 拆分；
//! - CJK：索引侧输出单字 + 双字 gram，查询侧输出双字 gram（单字片段保留单字）；
//! - 其它符号均视为分隔符。

use crate::util::is_cjk;

const STOPWORDS: &[&str] = &[
    "the", "a", "an", "and", "or", "to", "of", "in", "is", "are", "for", "on", "with", "at", "by",
    "be", "it", "this", "that", "as", "from", "how", "what", "why", "do", "does",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Index,
    Query,
}

/// 索引侧分词。
pub fn tokenize_for_index(text: &str) -> Vec<String> {
    tokenize(text, Mode::Index)
}

/// 查询侧分词（去重，保持顺序）。
pub fn tokenize_for_query(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in tokenize(text, Mode::Query) {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

fn tokenize(text: &str, mode: Mode) -> Vec<String> {
    let mut out = Vec::new();
    let mut ident = String::new();
    let mut cjk: Vec<char> = Vec::new();

    let flush_ident = |ident: &mut String, out: &mut Vec<String>| {
        if !ident.is_empty() {
            emit_identifier(ident, out);
            ident.clear();
        }
    };
    let flush_cjk = |cjk: &mut Vec<char>, out: &mut Vec<String>| {
        if !cjk.is_empty() {
            emit_cjk(cjk, out, mode);
            cjk.clear();
        }
    };

    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            flush_cjk(&mut cjk, &mut out);
            ident.push(c);
        } else if is_cjk(c) {
            flush_ident(&mut ident, &mut out);
            cjk.push(c);
        } else if c.is_alphanumeric() {
            // 其它语言字母（如带重音拉丁字母）按标识符处理
            flush_cjk(&mut cjk, &mut out);
            ident.push(c);
        } else {
            flush_ident(&mut ident, &mut out);
            flush_cjk(&mut cjk, &mut out);
        }
    }
    flush_ident(&mut ident, &mut out);
    flush_cjk(&mut cjk, &mut out);
    out
}

fn emit_identifier(raw: &str, out: &mut Vec<String>) {
    let lower = raw.to_lowercase();
    let trimmed = lower.trim_matches('_');
    if trimmed.is_empty() {
        return;
    }
    let parts = split_identifier(raw);
    let keep_full = trimmed.chars().count() >= 2 || trimmed.chars().any(|c| c.is_ascii_digit());
    if keep_full && !STOPWORDS.contains(&trimmed) {
        out.push(trimmed.to_string());
    }
    if parts.len() > 1 {
        for p in parts {
            if p.chars().count() >= 2 && p != trimmed && !STOPWORDS.contains(&p.as_str()) {
                out.push(p);
            }
        }
    }
}

/// `HikariPoolTimeout_ms` → [hikari, pool, timeout, ms]
fn split_identifier(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for seg in raw.split('_').filter(|s| !s.is_empty()) {
        let chars: Vec<char> = seg.chars().collect();
        let mut cur = String::new();
        for i in 0..chars.len() {
            let c = chars[i];
            if i > 0 && !cur.is_empty() {
                let prev = chars[i - 1];
                let next_lower = chars.get(i + 1).map(|n| n.is_lowercase()).unwrap_or(false);
                let boundary = (c.is_uppercase() && prev.is_lowercase())
                    || (c.is_uppercase() && prev.is_uppercase() && next_lower);
                if boundary {
                    parts.push(cur.to_lowercase());
                    cur.clear();
                }
            }
            cur.push(c);
        }
        if !cur.is_empty() {
            parts.push(cur.to_lowercase());
        }
    }
    parts
}

fn emit_cjk(run: &[char], out: &mut Vec<String>, mode: Mode) {
    if run.len() == 1 {
        out.push(run[0].to_string());
        return;
    }
    if mode == Mode::Index {
        for c in run {
            out.push(c.to_string());
        }
    }
    for w in run.windows(2) {
        out.push(w.iter().collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_split() {
        let t = tokenize_for_query("HikariPool getConnection timeout_ms");
        assert!(t.contains(&"hikaripool".to_string()));
        assert!(t.contains(&"hikari".to_string()));
        assert!(t.contains(&"pool".to_string()));
        assert!(t.contains(&"getconnection".to_string()));
        assert!(t.contains(&"connection".to_string()));
        assert!(t.contains(&"timeout".to_string()));
    }

    #[test]
    fn error_codes_kept() {
        let t = tokenize_for_query("error[E0382]: borrow of moved value");
        assert!(t.contains(&"e0382".to_string()));
        assert!(t.contains(&"borrow".to_string()));
    }

    #[test]
    fn cjk_bigrams() {
        let q = tokenize_for_query("连接池超时");
        assert_eq!(q, vec!["连接", "接池", "池超", "超时"]);
        let i = tokenize_for_index("连接池");
        assert!(i.contains(&"池".to_string()));
        assert!(i.contains(&"连接".to_string()));
    }

    #[test]
    fn mixed() {
        let q = tokenize_for_query("Spring Boot 连接池耗尽");
        assert!(q.contains(&"spring".to_string()));
        assert!(q.contains(&"连接".to_string()));
    }
}
