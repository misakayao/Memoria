//! Exact Retrieval：路径 Glob、AST Symbol、错误码、技术栈。

use memoria_core::MemoryUnit;

use crate::context::RetrievalContext;

/// 精确匹配得分与原因。
pub fn exact_score(m: &MemoryUnit, ctx: &RetrievalContext) -> (f64, Vec<String>) {
    let mut score = 0.0;
    let mut reasons = Vec::new();

    if let Some(path) = &ctx.file_path {
        for g in &m.scope.path_globs {
            if path_matches(g, path) {
                score += 3.0;
                reasons.push(format!("路径匹配 {g}"));
                break;
            }
        }
    }

    let text = m.index_text();
    for sym in &ctx.symbols {
        if sym.len() < 2 {
            continue;
        }
        if m.scope.symbols.iter().any(|s| s == sym) {
            score += 2.5;
            reasons.push(format!("符号匹配 {sym}"));
        } else if contains_word(&text, sym) {
            score += 1.5;
            reasons.push(format!("内容提及符号 {sym}"));
        }
    }

    for code in &ctx.error_codes {
        if m.scope.error_codes.iter().any(|c| c.eq_ignore_ascii_case(code)) {
            score += 3.0;
            reasons.push(format!("错误码匹配 {code}"));
        } else if contains_word(&text, code) {
            score += 2.0;
            reasons.push(format!("内容提及错误码 {code}"));
        }
    }

    // 技术栈只做加分，不单独构成命中
    if score > 0.0 {
        for t in &ctx.tech_stack {
            let name = tech_name(t);
            if m.scope.tech_stack.iter().any(|x| tech_name(x) == name) {
                score += 0.5;
                reasons.push(format!("技术栈 {name}"));
            }
        }
    }
    (score, reasons)
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    let hay = haystack.to_lowercase();
    let n = needle.to_lowercase();
    let mut start = 0;
    while let Some(pos) = hay[start..].find(&n) {
        let abs = start + pos;
        let before = hay[..abs].chars().next_back();
        let after = hay[abs + n.len()..].chars().next();
        let is_boundary = |c: Option<char>| c.map(|c| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(true);
        if is_boundary(before) && is_boundary(after) {
            return true;
        }
        start = abs + n.len().max(1);
        if start >= hay.len() {
            break;
        }
    }
    false
}

/// `spring-boot@3.2` → `spring-boot`
pub fn tech_name(t: &str) -> String {
    t.split('@').next().unwrap_or(t).trim().to_lowercase()
}

/// `spring-boot@3.2` → `Some("3")`
pub fn tech_major(t: &str) -> Option<String> {
    let v = t.split('@').nth(1)?.trim();
    let major = v.trim_start_matches(['v', 'V']).split('.').next()?.to_string();
    if major.is_empty() {
        None
    } else {
        Some(major)
    }
}

/// 技术栈版本冲突：同名技术且主版本不同。
pub fn version_conflict(memory_stack: &[String], ctx_stack: &[String]) -> Option<String> {
    for m in memory_stack {
        let (Some(mm), mn) = (tech_major(m), tech_name(m)) else {
            continue;
        };
        for c in ctx_stack {
            if tech_name(c) == mn {
                if let Some(cm) = tech_major(c) {
                    if cm != mm {
                        return Some(format!("版本不匹配：记忆适用 {m}，当前 {c}"));
                    }
                }
            }
        }
    }
    None
}

/// Glob 匹配：`**` 匹配任意层级，`*` 匹配单段，`?` 匹配单字符。
/// 允许 glob 匹配路径的任意后缀（相对路径 vs 绝对路径）。
pub fn path_matches(glob: &str, path: &str) -> bool {
    let g = glob.replace('\\', "/");
    let p = path.replace('\\', "/");
    let g = g.trim_start_matches("./");
    if glob_match(g.as_bytes(), p.as_bytes()) {
        return true;
    }
    for (i, b) in p.bytes().enumerate() {
        if b == b'/' && glob_match(g.as_bytes(), &p.as_bytes()[i + 1..]) {
            return true;
        }
    }
    false
}

fn glob_match(g: &[u8], s: &[u8]) -> bool {
    if g.is_empty() {
        return s.is_empty();
    }
    if g.starts_with(b"**") {
        let rest = &g[2..];
        let rest = rest.strip_prefix(b"/").unwrap_or(rest);
        for i in 0..=s.len() {
            if glob_match(rest, &s[i..]) {
                return true;
            }
        }
        return false;
    }
    match g[0] {
        b'*' => {
            for i in 0..=s.len() {
                if i > 0 && s[i - 1] == b'/' {
                    break;
                }
                if glob_match(&g[1..], &s[i..]) {
                    return true;
                }
            }
            false
        }
        b'?' => !s.is_empty() && s[0] != b'/' && glob_match(&g[1..], &s[1..]),
        c => !s.is_empty() && s[0].eq_ignore_ascii_case(&c) && glob_match(&g[1..], &s[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(path_matches("src/db/**", "src/db/pool/conn.rs"));
        assert!(path_matches("src/db/**", "/home/x/repo/src/db/a.rs"));
        assert!(path_matches("**/*.sql", "migrations/001.sql"));
        assert!(path_matches("src/*.rs", r"C:\repo\src\main.rs"));
        assert!(!path_matches("src/*.rs", "src/a/main.rs"));
        assert!(!path_matches("src/db/**", "src/api/x.rs"));
    }

    #[test]
    fn versions() {
        assert!(version_conflict(&["spring-boot@3".into()], &["spring-boot@2.7".into()]).is_some());
        assert!(version_conflict(&["spring-boot@3".into()], &["spring-boot@3.1".into()]).is_none());
        assert!(version_conflict(&["spring-boot".into()], &["spring-boot@2".into()]).is_none());
    }

    #[test]
    fn word_boundary() {
        assert!(contains_word("fix E0382 now", "E0382"));
        assert!(!contains_word("fix E03821 now", "E0382"));
    }
}
