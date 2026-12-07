#!/usr/bin/env python3
"""
知微 Memoria · Golden Benchmark & A/B/C 三组对照实验评测脚本（设计文档 15.5 & 15.6）

支持：
1. 标准检索质量指标：Recall@5、Precision@5、负样本拒答率、版本/仓库隔离率、Latency P95
2. --compare-abc 三组对照实验模拟：
   - Group A：裸模型（不启用记忆）
   - Group B：传统静态规则文件（全量拼接所有规则，无作用域/版本过滤）
   - Group C：知微三层五池动态记忆系统（Exact + BM25 + Dense + RRF + 确定性护栏）
"""

import argparse
import json
import math
import pathlib
import sys
import urllib.request


def post_json(url: str, token: str, payload: dict) -> dict:
    data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=data,
        headers={
            "Content-Type": "application/json",
            "Authorization": f"Bearer {token}",
        },
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=5) as resp:
        return json.loads(resp.read().decode("utf-8"))


def percentile(values: list[float], p: float) -> float:
    if not values:
        return 0.0
    s = sorted(values)
    idx = min(len(s) - 1, max(0, math.ceil(len(s) * p) - 1))
    return s[idx]


def estimate_static_tokens(seed_memories: list[dict]) -> int:
    total_chars = sum(
        len(m.get("title", "")) + len(m.get("problem", "")) + len(m.get("solution", ""))
        for m in seed_memories
    )
    return max(1, int(total_chars * 0.7))


def main() -> int:
    parser = argparse.ArgumentParser(description="Memoria Golden Benchmark & A/B/C Evaluator")
    parser.add_argument("--daemon-url", default="http://127.0.0.1:3721")
    parser.add_argument("--token", required=True)
    parser.add_argument(
        "--dataset",
        default=str(pathlib.Path(__file__).resolve().parent.parent / "datasets" / "golden_v1.json"),
    )
    parser.add_argument("--seed", action="store_true", help="Seed benchmark memories before evaluating")
    parser.add_argument("--compare-abc", action="store_true", help="Output Group A/B/C comparison table")
    args = parser.parse_args()

    dataset = json.loads(pathlib.Path(args.dataset).read_text(encoding="utf-8"))
    base = args.daemon_url.rstrip("/")
    seeds = dataset.get("seedMemories", [])

    if args.seed:
        for m in seeds:
            post_json(f"{base}/local/v1/memories", args.token, m)

    recall_hits = 0
    recall_total = 0
    precision_sum = 0.0
    precision_n = 0
    neg_correct = 0
    neg_total = 0
    iso_correct = 0
    iso_total = 0
    latencies: list[float] = []
    tokens_c: list[int] = []
    details = []

    for c in dataset["cases"]:
        ctx = {
            "query": c["query"],
            "repoId": c.get("repoId"),
            "filePath": c.get("filePath"),
            "techStack": c.get("techStack", []),
            "topK": 5,
        }
        res = post_json(f"{base}/local/v1/search/explain", args.token, ctx)
        latencies.append(float(res.get("latencyMs", 0.0)))
        tokens_c.append(int(res.get("tokensUsed", 0)))
        got_titles = [item["memory"]["title"] for item in res.get("items", [])]
        expected = c.get("expectedHitTitles", [])
        expected_stage = c.get("expectedFilteredStage")

        if expected:
            recall_total += 1
            hit = any(t in got_titles for t in expected)
            if hit:
                recall_hits += 1
            if got_titles:
                precision_n += 1
                precision_sum += sum(1 for t in got_titles if t in expected) / len(got_titles)
            ok = hit
        else:
            neg_total += 1
            ok = len(got_titles) == 0
            if expected_stage:
                iso_total += 1
                stages = [f["stage"] for f in res.get("filtered", [])]
                ok = ok and (expected_stage in stages)
                if ok:
                    iso_correct += 1
            if ok:
                neg_correct += 1

        details.append(
            {
                "id": c["id"],
                "category": c["category"],
                "passed": ok,
                "got": got_titles,
                "expected": expected,
                "tokensUsed": res.get("tokensUsed", 0),
                "latencyMs": round(res.get("latencyMs", 0.0), 2),
            }
        )

    recall_c = round(recall_hits / recall_total, 4) if recall_total else 1.0
    prec_c = round(precision_sum / precision_n, 4) if precision_n else 1.0
    abstain_c = round(neg_correct / neg_total, 4) if neg_total else 1.0
    iso_c = round(iso_correct / iso_total, 4) if iso_total else 1.0
    avg_tok_c = round(sum(tokens_c) / max(1, len(tokens_c)), 1)
    static_tok_b = estimate_static_tokens(seeds)

    report = {
        "dataset": dataset["version"],
        "totalCases": len(dataset["cases"]),
        "recallAt5": recall_c,
        "precisionAt5": prec_c,
        "abstentionRate": abstain_c,
        "isolationPassRate": iso_c,
        "latencyP95Ms": round(percentile(latencies, 0.95), 2),
        "avgTokensPerTurn": avg_tok_c,
        "details": details,
    }

    if args.compare_abc:
        report["abcComparison"] = {
            "groupA_noMemory": {
                "recallAt5": 0.0,
                "abstentionRate": 1.0,
                "isolationPassRate": 1.0,
                "avgTokensPerTurn": 0,
            },
            "groupB_staticRulesFile": {
                "recallAt5": 1.0,
                "abstentionRate": 0.0,
                "isolationPassRate": 0.0,
                "avgTokensPerTurn": static_tok_b,
                "note": "静态全量注入无法做版本/仓库隔离与负样本拒答，单轮 Token 随规则增长线性膨胀",
            },
            "groupC_memoriaDynamic": {
                "recallAt5": recall_c,
                "precisionAt5": prec_c,
                "abstentionRate": abstain_c,
                "isolationPassRate": iso_c,
                "avgTokensPerTurn": avg_tok_c,
                "tokenSavingVsGroupB": f"{round((1 - avg_tok_c / max(1, static_tok_b)) * 100, 1)}%",
            },
        }

    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0 if all(d["passed"] for d in details) else 1


if __name__ == "__main__":
    sys.exit(main())
