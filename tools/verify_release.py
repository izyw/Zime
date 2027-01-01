#!/usr/bin/env python3
"""Windows 发布包校验：manifest/安装包大小与 SHA-256、可选 payload 必需文件与体积构成。

用法：
  python tools/verify_release.py --manifest release-2.1.1/manifest.txt \
      --setup release-2.1.1/Zime-2.1.1-setup.exe --version 2.1.1 \
      [--payload dist/payload-2.1.1.zip]
"""
import argparse
import hashlib
import sys
import zipfile
from pathlib import Path

REQUIRED_PAYLOAD = (
    "zime-server.exe",
    "zime_tsf_probe.dll",
    "x86/zime_tsf_probe.dll",
    "zime-ctl.exe",
    "zime-settings.exe",
    "engine/data/manifest.bin",
)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def parse_manifest(path: Path) -> dict[str, str]:
    out: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.lstrip().startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        out[k.strip()] = v.strip()
    return out


def group_name(name: str) -> str:
    if name.startswith("engine/data/"):
        base = name.rsplit("/", 1)[-1]
        if base == "pinyin.full.lex":
            return "dict"
        if base == "abbrev.bin":
            return "abbrev"
        if base.startswith("rerank"):
            return "rerank"
        if base.startswith("ctx"):
            return "ctx"
        if base.startswith("short-word"):
            return "short"
        return "data_small"
    if name.startswith("engine/host/"):
        return "yaml"
    if name.startswith("x86/"):
        return "x86"
    return "app"


def check_payload(path: Path) -> int:
    z = zipfile.ZipFile(path)
    names = {i.filename for i in z.infolist()}
    missing = [n for n in REQUIRED_PAYLOAD if n not in names]
    if missing:
        print(f"[FAIL] payload 缺少必需文件: {missing}")
        return 1
    groups: dict[str, list[int]] = {}
    for i in z.infolist():
        g = groups.setdefault(group_name(i.filename), [0, 0])
        g[0] += i.file_size
        g[1] += i.compress_size
    total_raw = sum(v[0] for v in groups.values())
    total_comp = sum(v[1] for v in groups.values())
    print(f"[OK] payload: {len(names)} 个条目，原始 {total_raw:,} B，压缩 {total_comp:,} B")
    for k, (raw, comp) in sorted(groups.items(), key=lambda kv: -kv[1][1]):
        print(f"  {k:10s} raw={raw:>12,} comp={comp:>12,} ({comp * 100.0 / max(total_comp, 1):.1f}%)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--manifest", required=True, type=Path)
    ap.add_argument("--setup", required=True, type=Path)
    ap.add_argument("--version", required=True)
    ap.add_argument("--payload", type=Path)
    args = ap.parse_args()

    if not args.setup.is_file():
        print(f"[FAIL] 安装包不存在: {args.setup}")
        return 1
    m = parse_manifest(args.manifest)
    errors = []
    if m.get("version") != args.version:
        errors.append(f"manifest version={m.get('version')} != {args.version}")
    if m.get("file") and m["file"] != args.setup.name:
        errors.append(f"manifest file={m.get('file')} != {args.setup.name}")
    size = args.setup.stat().st_size
    digest = sha256(args.setup)
    if m.get("size") and int(m["size"]) != size:
        errors.append(f"size {size} != manifest {m['size']}")
    if m.get("sha256") and m["sha256"].lower() != digest.lower():
        errors.append(f"sha256 {digest} != manifest {m['sha256']}")
    for e in errors:
        print(f"[FAIL] {e}")
    if errors:
        return 1
    print(f"[OK] {args.setup.name}: version={args.version} size={size:,} sha256={digest}")
    if args.payload:
        return check_payload(args.payload)
    return 0


if __name__ == "__main__":
    sys.exit(main())
