//! 通用工具。

use sha2::{Digest, Sha256};

/// 时间有序 ID（UUIDv7）。
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// 内容 Hash：规范化空白后 SHA-256。
pub fn content_hash(text: &str) -> String {
    let normalized: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut h = Sha256::new();
    h.update(normalized.as_bytes());
    hex::encode(h.finalize())
}

/// 粗略 Token 估算：CJK 每字约 1 token，其余约 4 字符 1 token。
pub fn estimate_tokens(text: &str) -> usize {
    let mut cjk = 0usize;
    let mut other = 0usize;
    for c in text.chars() {
        if is_cjk(c) {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    cjk + other.div_ceil(4)
}

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF |
        0xF900..=0xFAFF | 0x3040..=0x30FF | 0xAC00..=0xD7AF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_normalizes_whitespace() {
        assert_eq!(content_hash("a  b\n c"), content_hash("a b c"));
    }

    #[test]
    fn token_estimate() {
        assert_eq!(estimate_tokens("连接池"), 3);
        assert_eq!(estimate_tokens("abcdefgh"), 2);
    }
}
