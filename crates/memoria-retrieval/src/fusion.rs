//! Reciprocal Rank Fusion：`RRF(d) = Σ 1 / (k + rank_i(d))`。

use std::collections::HashMap;

/// 输入多路已排序的 id 列表，输出 (id, rrf_score, 各路名次)。
pub fn rrf_fuse(channels: &[&[String]], k: f64) -> Vec<(String, f64, Vec<Option<usize>>)> {
    let mut acc: HashMap<&str, (f64, Vec<Option<usize>>)> = HashMap::new();
    for (ci, list) in channels.iter().enumerate() {
        for (rank0, id) in list.iter().enumerate() {
            let e = acc
                .entry(id.as_str())
                .or_insert_with(|| (0.0, vec![None; channels.len()]));
            let rank = rank0 + 1;
            e.0 += 1.0 / (k + rank as f64);
            if e.1[ci].is_none() {
                e.1[ci] = Some(rank);
            }
        }
    }
    let mut out: Vec<_> = acc
        .into_iter()
        .map(|(id, (s, r))| (id.to_string(), s, r))
        .collect();
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fused_order() {
        let a: Vec<String> = vec!["x".into(), "y".into(), "z".into()];
        let b: Vec<String> = vec!["y".into(), "x".into()];
        let c: Vec<String> = vec!["y".into()];
        let out = rrf_fuse(&[&a, &b, &c], 60.0);
        assert_eq!(out[0].0, "y");
        assert_eq!(out[0].2, vec![Some(2), Some(1), Some(1)]);
        assert_eq!(out.last().unwrap().0, "z");
    }
}
