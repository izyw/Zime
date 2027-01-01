#!/usr/bin/env python3
"""把 engine-data 拆成“基础包 core + 可选包 extras”。

核心约束：
- core 必须包含 manifest.bin 与全部词典方案文件（*.lex）；
- core 默认保留小型内建表（punct/symbols/emoji/english/traditional），
  把大而可降级的能力移入 extras：abbrev.bin、rerank-*、ctx-rerank.json、short-word-freq.bin；
- extras 缺失时用 `allow_missing_ext=true`（engine-ffi / engine-cli --allow-missing-ext）打开 core，
  引擎按能力不可用降级；core+extras 分层打开等价于完整数据目录。

用法：
  python3 scripts/build_data_layers.py --src ../../engine-data --out ../../dist/data-layers
  python3 scripts/build_data_layers.py --src ... --out ... --minimal  # core 连小型扩展也不带
"""
import argparse
import hashlib
import json
import os
import shutil
from pathlib import Path

OPTIONAL_PATTERNS = (
    "abbrev.bin",
    "rerank-char.bin",
    "rerank-char.json",
    "rerank-word.bin",
    "rerank-slot.bin",
    "rerank-slot.json",
    "ctx-rerank.json",
    "short-word-freq.bin",
)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def place(src: Path, dst: Path, copy: bool) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    if dst.exists():
        return
    if copy:
        shutil.copy2(src, dst)
        return
    try:
        os.link(src, dst)
    except OSError:
        shutil.copy2(src, dst)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--minimal", action="store_true", help="核心也只保留 manifest + 词典文件，不含小型扩展")
    ap.add_argument("--copy", action="store_true", help="复制而不是硬链接")
    args = ap.parse_args()

    src: Path = args.src
    out: Path = args.out
    if not (src / "manifest.bin").is_file():
        raise SystemExit(f"缺少 manifest：{src}")
    core = out / "core"
    extras = out / "extras"
    core.mkdir(parents=True, exist_ok=True)
    extras.mkdir(parents=True, exist_ok=True)

    report = {"format": 1, "core": {}, "extras": {}}
    for p in sorted(src.iterdir()):
        if not p.is_file():
            continue
        name = p.name
        is_manifest = name == "manifest.bin"
        is_lex = name.endswith(".lex")
        is_optional = name in OPTIONAL_PATTERNS or name.startswith("rerank-")
        if is_manifest or is_lex:
            layer = "core"
        elif is_optional:
            layer = "extras"
        else:
            layer = "extras" if args.minimal else "core"
        dst = (core if layer == "core" else extras) / name
        place(p, dst, args.copy)
        report[layer][name] = {"size": p.stat().st_size, "sha256": sha256(p)}

    report["totals"] = {
        "core_bytes": sum(v["size"] for v in report["core"].values()),
        "extras_bytes": sum(v["size"] for v in report["extras"].values()),
    }
    (out / "layers.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({
        "out": str(out),
        "core_files": len(report["core"]),
        "extras_files": len(report["extras"]),
        **report["totals"],
    }, ensure_ascii=False))


if __name__ == "__main__":
    main()
