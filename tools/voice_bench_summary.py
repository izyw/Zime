# 汇总语音基准 json：总 CER / 分类 CER / 延迟分位。用法：python tools/voice_bench_summary.py out.json [...]
import io
import json
import sys


def pct(vals, p):
    if not vals:
        return float("nan")
    s = sorted(vals)
    k = min(len(s) - 1, max(0, int(round((len(s) - 1) * p))))
    return s[k]


def main():
    for path in sys.argv[1:]:
        try:
            doc = json.load(io.open(path, encoding="utf-8"))
        except Exception as e:
            print(path, "ERR", e)
            continue
        items = doc.get("items", [])
        summ = doc.get("summary", {})
        cats = {}
        for it in items:
            c = cats.setdefault(it["category"], [0, 0, 0])
            c[0] += it["errors"]
            c[1] += it["ref_len"]
            c[2] += 1
        print("==", path, json.dumps(summ, ensure_ascii=False))
        for c, (e, n, cnt) in sorted(cats.items()):
            print("   %-8s n=%d CER=%.2f%%" % (c, cnt, 100.0 * e / max(1, n)))
        firsts = [it["first_onset_ms"] for it in items if it.get("first_onset_ms", -1) >= 0]
        raw = [it["first_ms"] for it in items if it.get("first_ms", -1) >= 0]
        if firsts:
            print(
                "   first_onset ms: p50=%.0f p90=%.0f min=%.0f max=%.0f | raw_first p50=%.0f p90=%.0f"
                % (pct(firsts, 0.5), pct(firsts, 0.9), min(firsts), max(firsts), pct(raw, 0.5), pct(raw, 0.9))
            )
        finals = [it["final_ms"] for it in items]
        dts = [it["decode_ms"] / max(1.0, it["audio_ms"]) for it in items]
        print(
            "   final ms: p50=%.1f p90=%.1f | RTF p50=%.3f p90=%.3f"
            % (pct(finals, 0.5), pct(finals, 0.9), pct(dts, 0.5), pct(dts, 0.9))
        )


if __name__ == "__main__":
    main()
