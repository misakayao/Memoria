#!/usr/bin/env python3
"""
知微 Memoria · Golden Benchmark & 检索质量量化评测脚本（Phase 3）

计算设计文档第 15 & 17 章核心指标：
- Recall@5
- Precision@5
- Abstention Rate（负样本正确拒答率）
- Version/Scope Isolation Pass Rate
- Latency P95 (ms)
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


def main() -> int:
    parser = argparse.ArgumentParser(description="Memoria Golden Benchmark Runner")
    parser.add_argument("--daemon-url", default="http://127.0.0.1:3721")
    parser.add_argument("--token", required=True)
    parser.add_argument(
        "--dataset",
        default=str(pathlib.Path(__file__).resolve().parent.parent / "datasets" / "golden_v1.json"),
    )
    parser.add_argument("--seed", action="store_true", help="Seed benchmark memories before evaluating")
    args = parser.parse_args()

    dataset = json.loads(pathlib.Path(args.dataset).read_text(encoding="utf-8"))
    base = args.daemon_url.rstrip("/")

    if args.seed:
        for m in dataset.get("seedMemories", []):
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
                "latencyMs": round(res.get("latencyMs", 0.0), 2),
            }
        )

    report = {
        "dataset": dataset["version"],
        "totalCases": len(dataset["cases"]),
        "recallAt5": round(recall_hits / recall_total, 4) if recall_total else 1.0,
        "precisionAt5": round(precision_sum / precision_n, 4) if precision_n else 1.0,
        "abstentionRate": round(neg_correct / neg_total, 4) if neg_total else 1.0,
        "isolationPassRate": round(iso_correct / iso_total, 4) if iso_total else 1.0,
        "latencyP95Ms": round(percentile(latencies, 0.95), 2),
        "details": details,
    }
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0 if all(d["passed"] for d in details) else 1


if __name__ == "__main__":
    sys.exit(main())
