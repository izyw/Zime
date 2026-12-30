#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把本地离线语音模型目录打成 Zime 语音包（zip + manifest.txt + sha256）。

用法：
  python tools/make_voice_pack.py --src <模型目录> --id <包id> --kind streaming|refine \
      --name <显示名> --version <版本> [--license Apache-2.0] [--out dist/voice] \
      [--runtime-dir <运行库目录>] [--vad <silero_vad.onnx>]

包结构（zip 内）：
  <id>/manifest.txt
  <id>/tokens.txt
  <id>/<model files...>
  <id>/runtime/sherpa-onnx-c-api.dll   （传 --runtime-dir 时）
  <id>/runtime/onnxruntime.dll
  <id>/runtime/onnxruntime_providers_shared.dll（存在则带）
  <id>/runtime/silero_vad.onnx         （传 --vad 时）

自 2.0.5 起语音运行库随语音包分发（不再打进主安装包）：安装后位于
`%LOCALAPPDATA%\Zime\voice\models\<id>\runtime\`，zime-server 启动语音时按此查找。

manifest.txt 为纯文本（与 crates/zime-voice/src/pack.rs 的 parse_manifest 对应）：
  id=...           包唯一 id（也是安装后的目录名）
  kind=streaming   streaming（实时草稿）| refine（松手整句精修）
  name=...         设置页显示名
  version=...
  license=...
  file=<相对路径>\t<字节数>\t<sha256>   每个模型文件一行

只收顶层 `*.onnx` 与 `tokens.txt`（跳过 test_wavs / README 等无关文件）。
"""
import argparse
import hashlib
import json
import os
import sys
import time
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while True:
            b = f.read(1024 * 1024)
            if not b:
                break
            h.update(b)
    return h.hexdigest()


def pick_files(src, kind):
    out = []
    for name in sorted(os.listdir(src)):
        p = os.path.join(src, name)
        if not os.path.isfile(p):
            continue
        if name == "tokens.txt" or name.endswith(".onnx"):
            out.append(name)
    if "tokens.txt" not in out:
        raise SystemExit("模型目录缺少 tokens.txt: %s" % src)
    onnx = [n for n in out if n.endswith(".onnx")]
    if kind == "refine":
        if not any(n.startswith("model") and n.endswith(".onnx") for n in onnx):
            raise SystemExit("refine 包需要 model*.onnx: %s" % src)
    else:
        if not onnx:
            raise SystemExit("streaming 包需要 *.onnx: %s" % src)
    return out


def pick_runtime(runtime_dir):
    """运行库目录里要打进包 runtime/ 的文件：c-api 与 onnxruntime 必需，providers_shared 可选。"""
    if not runtime_dir:
        return []
    out = []
    for name in ("sherpa-onnx-c-api.dll", "onnxruntime.dll", "onnxruntime_providers_shared.dll"):
        p = os.path.join(runtime_dir, name)
        if os.path.isfile(p):
            out.append(("runtime/" + name, p))
        elif name != "onnxruntime_providers_shared.dll":
            raise SystemExit("运行库目录缺少 %s: %s" % (name, runtime_dir))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", required=True, help="模型目录（含 tokens.txt 与 *.onnx）")
    ap.add_argument("--id", required=True, help="包 id（安装目录名，只能用字母数字 - _ .）")
    ap.add_argument("--kind", required=True, choices=["streaming", "refine"])
    ap.add_argument("--name", default="")
    ap.add_argument("--version", required=True)
    ap.add_argument("--license", default="Apache-2.0")
    ap.add_argument("--out", default=os.path.join(ROOT, "dist", "voice"))
    ap.add_argument("--runtime-dir", default=None, help="语音运行库目录（sherpa-onnx-c-api.dll / onnxruntime.dll 等），打进包内 runtime/")
    ap.add_argument("--vad", default=None, help="silero_vad.onnx 路径，打进包内 runtime/silero_vad.onnx")
    args = ap.parse_args()

    src = os.path.abspath(args.src)
    files = pick_files(src, args.kind)
    # (包内相对路径, 源文件绝对路径)：模型文件在顶层，运行库与 VAD 在 runtime/ 子目录
    entries = [(n, os.path.join(src, n)) for n in files]
    entries += pick_runtime(os.path.abspath(args.runtime_dir) if args.runtime_dir else None)
    if args.vad:
        vad = os.path.abspath(args.vad)
        if not os.path.isfile(vad):
            raise SystemExit("缺少 VAD 模型: %s" % vad)
        entries.append(("runtime/silero_vad.onnx", vad))
    os.makedirs(args.out, exist_ok=True)
    out_name = "Zime-voicepack-%s-%s.zip" % (args.kind, args.version)
    out_path = os.path.join(args.out, out_name)

    t0 = time.time()
    rows = []
    for rel, p in entries:
        rows.append((rel, os.path.getsize(p), sha256_file(p)))
    manifest = [
        "# Zime voice pack manifest v1",
        "id=%s" % args.id,
        "kind=%s" % args.kind,
        "name=%s" % (args.name or args.id),
        "version=%s" % args.version,
        "license=%s" % args.license,
    ]
    for rel, size, h in rows:
        manifest.append("file=%s\t%d\t%s" % (rel, size, h))
    manifest_text = "\n".join(manifest) + "\n"

    tmp_path = out_path + ".tmp"
    with zipfile.ZipFile(tmp_path, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as z:
        z.writestr("%s/manifest.txt" % args.id, manifest_text.encode("utf-8"))
        for rel, p in entries:
            z.write(p, "%s/%s" % (args.id, rel))
    os.replace(tmp_path, out_path)
    zip_size = os.path.getsize(out_path)
    info = {
        "pack": out_path,
        "id": args.id,
        "kind": args.kind,
        "version": args.version,
        "files": [{"name": n, "size": s, "sha256": h} for n, s, h in rows],
        "raw_bytes": sum(s for _, s, _ in rows),
        "zip_bytes": zip_size,
        "zip_sha256": sha256_file(out_path),
        "seconds": round(time.time() - t0, 1),
    }
    print(json.dumps(info, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
