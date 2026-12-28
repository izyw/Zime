#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""引擎验收门禁编排（docs/engine/acceptance.md §8）。

用法：
  python engine/scripts/accept.py [--stage p1|p2|p3] [--skip-real]
         [--out E:\\test\\engine\\accept-<ts>] [--data <dir>] [--source <dir>]
         [--target-dir <dir>] [--fuzz-steps N] [--warmup N] [--iters N]
         [--repeats N] [--rebuild-data] [--with-zime | --skip-zime] [--verbose]

顺序与门禁（与 acceptance.md §8 一致）：
  1. cargo build --release（engine workspace：engine-compiler / engine-cli / engine-testkit）
  2. 数据产物准备（manifest.bin 存在则 `engine-compiler inspect`；缺失或 --rebuild-data 时构建）
  3. cargo test --release（engine workspace；注入 ZIME_ENGINE_DATA 使 contract.rs 真正运行）
  4. cargo test --release --workspace（Zime workspace，141 项）
  5. 隐私 / 依赖静态检查（engine-core 无网络/进程/Win32，fs 仅 data.rs 的 Workspace 打开入口）
  6. engine-fuzz（默认 ≥10 万步）
  7. engine-replay（query + session；离线 `--old snapshot docs/engine/baseline/quality-v1.6.7.json`）
  7b. engine-compiler migrate 冒烟（隔离目录 `E:/test/engine/migrate/`：fixture 迁移 + 只读校验 + 空/坏输入退出码）
  8. engine-bench --gate（对照冻结预算 docs/engine/baseline/perf-v1.6.7.json）
  9. Zime 侧回归（zime-bench / zime-sim --bench / tools/regress.py / tools/rare_words_test.py）
     —— 仅 `--with-zime` 或 `--stage p3` 时执行；P1/P2 默认跳过（宿主尚未接入新引擎）
 10. `--stage p3` 额外检查「无旧引擎残留」
 11. 真机清单 checklist.md（G4，用户执行，脚本不代签）

门禁适用性（acceptance.md §1）：
  G1 功能正确：P1/P2/P3 必须；G2 质量不退化：P2/P3 必须，P1 仅报告（失败记为 warn）；
  G3 性能达标：P1/P2/P3 必须；G4 真机可用：P3 切换前由用户确认（脚本只输出清单，状态 pending）。

输出：<out>/summary.json、<out>/summary.md、<out>/logs/*.log 与各步骤产物；
退出码：0 全过（含 warn）；1 有门禁失败。
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Dict, List, Optional

# ---------------------------------------------------------------- 路径与常量

SCRIPT = Path(__file__).resolve()
ENGINE_DIR = SCRIPT.parent.parent            # zime/engine（或独立仓库根目录）
if (ENGINE_DIR / "docs" / "acceptance.md").is_file():
    # 独立仓库布局（prepare_split.py 产物）：engine/ 即仓库根，docs/ 在仓库根
    REPO = ENGINE_DIR
    DOCS = ENGINE_DIR / "docs"
else:
    REPO = ENGINE_DIR.parent                 # zime
    DOCS = REPO / "docs" / "engine"
CASES_DIR = DOCS / "cases"
BASELINE_QUALITY = DOCS / "baseline" / "quality-v1.6.7.json"
BASELINE_PERF = DOCS / "baseline" / "perf-v1.6.7.json"
DEFAULT_SOURCE = Path("C:/Program Files/Zime") / ("r" + "ime") / "shared"
ZIME_INSTALL = Path(r"C:\Program Files\Zime")
ZIME_TARGET_DEFAULT = REPO / "target"
PIPE_NAME = r"\\.\pipe\zime-server"

GATES = ["G1", "G2", "G3", "G4"]
GATE_TITLES = {
    "G1": "功能正确",
    "G2": "质量不退化",
    "G3": "性能达标",
    "G4": "真机可用",
}
GATE_POLICY = {
    "p1": {"G1": "required", "G2": "report", "G3": "required", "G4": "user"},
    "p2": {"G1": "required", "G2": "required", "G3": "required", "G4": "user"},
    "p3": {"G1": "required", "G2": "required", "G3": "required", "G4": "user"},
}

REAL_CHECKLIST = [
    "四套方案切换即时生效、记忆选择；无“部署中/候选暂不可用/需重启”。",
    "每页 3/5/7/9、单栏/双栏/折行/面板显示正确，首选项对齐光标、不透明异常、不折行破损。",
    "长句（≥10 字）整句一次上屏，候选排序主观不差于现版；不认可的用例记入 `feedback.md` 并转语料。",
    "简拼、模糊音、纠错、生僻字逐字选、英文/中英混输、简繁、Emoji 与精确符号码、`v` 面板、自定义短语、日期、标点（含 `punct_map` 与成对符号居中）。",
    "用户词：选几次后词序前移、置顶/删除生效；导入导出往返；重开服务后保留。",
    "记事本 / Word / Windows Terminal / 浏览器输入框至少各打一段；无丢字、无残留拼音、无候选窗错位；`Shift`/`CapsLock`/中英切换正常。",
    "开关 `learn`、模糊音、每页数后立刻生效；服务空闲内存与 CPU 正常（任务管理器）。",
    "旧数据迁移后：常打词仍在首页；设置里可看到并管理迁入的词与短语。",
    "回退到 V1.6.7 安装包可正常输入、原配置/词库未丢。",
    "用户总体结论：“比现版好用或至少一样好用”。不通过则不开 P3 切换。",
]

TESTS_RESULT_RE = re.compile(
    r"test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored"
)


# ---------------------------------------------------------------- 数据结构


@dataclass
class Step:
    id: str
    gates: List[str]
    title: str
    status: str = "skip"        # pass | warn | fail | skip
    exit_code: Optional[int] = None
    duration_ms: int = 0
    cmd: str = ""
    detail: str = ""
    log: str = ""
    artifact: str = ""

    def to_json(self) -> dict:
        return asdict(self)


@dataclass
class Ctx:
    args: argparse.Namespace
    out_dir: Path
    logs_dir: Path
    data_dir: Path
    target_dir: Optional[Path]
    zime_target_dir: Path
    cargo: str
    fuzz_steps: int
    verbose: bool = False


# ---------------------------------------------------------------- 基础工具


def eprint(*a):
    print(*a, file=sys.stderr, flush=True)


def log_line(ctx: Ctx, msg: str):
    print(msg, flush=True)
    try:
        with open(ctx.out_dir / "accept.log", "a", encoding="utf-8") as f:
            f.write(msg + "\n")
    except OSError:
        pass


def which_cargo() -> str:
    found = shutil.which("cargo")
    if found:
        return found
    home = Path.home() / ".cargo" / "bin"
    for name in ("cargo.exe", "cargo"):
        p = home / name
        if p.exists():
            return str(p)
    return "cargo"


def run_subprocess(argv: List[str], cwd: Path, env: Dict[str, str],
                   log_path: Optional[Path], timeout: int):
    """运行子进程（stdout+stderr 合并），写日志；返回 (exit_code, text, timed_out, ms)。"""
    t0 = time.time()
    timed_out = False
    rc: Optional[int] = None
    out: bytes = b""
    try:
        proc = subprocess.run(
            argv,
            cwd=str(cwd),
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=timeout,
        )
        rc = proc.returncode
        out = proc.stdout or b""
    except subprocess.TimeoutExpired as e:
        timed_out = True
        out = e.stdout or b""
        rc = None
    except FileNotFoundError as e:
        out = f"找不到可执行文件：{e}".encode("utf-8")
        rc = 127
    except OSError as e:
        out = f"启动失败：{e}".encode("utf-8")
        rc = 126
    ms = int((time.time() - t0) * 1000)
    text = out.decode("utf-8", "replace")
    if log_path is not None:
        try:
            log_path.parent.mkdir(parents=True, exist_ok=True)
            with open(log_path, "w", encoding="utf-8", newline="\n") as f:
                f.write("$ " + cmdline_str(argv) + "\n")
                f.write(f"# cwd: {cwd}\n")
                f.write(f"# started: {time.strftime('%Y-%m-%d %H:%M:%S')}\n")
                f.write("# ---- output ----\n")
                f.write(text)
                if not text.endswith("\n"):
                    f.write("\n")
                f.write("# ---- end ----\n")
                f.write(f"# exit: {rc}  timed_out: {timed_out}  duration_ms: {ms}\n")
        except OSError as e:
            eprint(f"写日志失败 {log_path}: {e}")
    return rc, text, timed_out, ms


def cmdline_str(argv: List[str]) -> str:
    return " ".join(f'"{a}"' if any(c in a for c in ' \t"') else a for a in argv)


def default_env(extra: Optional[Dict[str, str]] = None,
                remove: Optional[List[str]] = None) -> Dict[str, str]:
    env = os.environ.copy()
    env["PYTHONUTF8"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    for k in remove or []:
        env.pop(k, None)
    for k, v in (extra or {}).items():
        env[k] = v
    return env


def read_json(path: Path):
    try:
        with open(path, "r", encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return None


def tail_lines(text: str, n: int = 8) -> str:
    lines = [ln for ln in text.strip().splitlines() if ln.strip()]
    return " | ".join(lines[-n:]) if lines else ""


def parse_cargo_tests(text: str) -> Dict[str, int]:
    passed = failed = ignored = bins = 0
    for m in TESTS_RESULT_RE.finditer(text):
        bins += 1
        passed += int(m.group(2))
        failed += int(m.group(3))
        ignored += int(m.group(4))
    return {"passed": passed, "failed": failed, "ignored": ignored, "bins": bins}


def make_step(ctx: Ctx, step_id: str, gates: List[str], title: str,
              argv: Optional[List[str]] = None, cwd: Optional[Path] = None,
              env: Optional[Dict[str, str]] = None, timeout: int = 600,
              detail: str = "", log_name: Optional[str] = None) -> Step:
    """运行一条命令并记录基础字段；调用方按退出码/产物重写 status 与 detail。"""
    log_path = ctx.logs_dir / f"{log_name or step_id}.log"
    if argv is None:
        return Step(id=step_id, gates=gates, title=title, status="skip", detail=detail)
    rc, text, timed_out, ms = run_subprocess(
        argv, cwd or REPO, env or default_env(), log_path, timeout
    )
    st = Step(
        id=step_id,
        gates=gates,
        title=title,
        status="pass" if rc == 0 and not timed_out else "fail",
        exit_code=rc,
        duration_ms=ms,
        cmd=cmdline_str(argv),
        detail=detail,
        log=str(log_path),
    )
    if timed_out:
        st.detail = f"超时（{timeout}s）；{tail_lines(text, 4)}"
    st.__dict__["_text"] = text  # 运行时附带，不写入 JSON
    return st


def finish(st: Step, ctx: Ctx):
    text = st.__dict__.pop("_text", "")
    if not ctx.verbose and text and st.status != "pass":
        eprint(f"  ── {st.id} 输出尾部：{tail_lines(text, 6)}")
    return st


# ---------------------------------------------------------------- 步骤实现


def step_build(ctx: Ctx) -> Step:
    argv = [
        ctx.cargo, "build", "--offline", "--release",
        "-p", "engine-compiler", "-p", "engine-cli", "-p", "engine-testkit",
    ]
    env = default_env({"CARGO_TARGET_DIR": str(ctx.target_dir)} if ctx.target_dir else None)
    st = make_step(ctx, "build", ["G1"], "构建引擎产物（release）", argv,
                   cwd=ENGINE_DIR, env=env, timeout=900)
    finish(st, ctx)
    if st.status == "pass":
        missing = [n for n in ("engine-compiler", "engine-cli", "engine-fuzz",
                               "engine-replay", "engine-bench")
                   if not (ctx.target_dir / "release" / f"{n}.exe").exists()] if ctx.target_dir else []
        if missing:
            st.status = "fail"
            st.detail = "构建返回 0 但缺少产物：" + ", ".join(missing)
        else:
            st.detail = "engine-compiler / engine-cli / engine-fuzz / engine-replay / engine-bench 就绪"
    elif not st.detail:
        st.detail = f"退出 {st.exit_code}"
    return st


def step_data(ctx: Ctx) -> Step:
    compiler = (ctx.target_dir / "release" / "engine-compiler.exe") if ctx.target_dir else None
    manifest = ctx.data_dir / "manifest.bin"
    need_build = ctx.args.rebuild_data or not manifest.exists()
    argv: List[str]
    if need_build:
        source = Path(ctx.args.source) if ctx.args.source else Path(
            os.environ.get("ZIME_WORDLIST_SRC", str(DEFAULT_SOURCE)))
        if not source.is_dir():
            return Step(id="data", gates=["G1"],
                        title="准备数据产物（engine-compiler build / inspect）",
                        status="fail",
                        detail=f"数据源目录不存在：{source}（用 --source 指定词库源目录）")
        if compiler is None or not compiler.exists():
            return Step(id="data", gates=["G1"],
                        title="准备数据产物（engine-compiler build / inspect）",
                        status="fail", detail="缺少 engine-compiler 产物（build 步骤未通过）")
        argv = [str(compiler), "build", "--source", str(source), "--out", str(ctx.data_dir)]
    else:
        if compiler is None or not compiler.exists():
            return Step(id="data", gates=["G1"],
                        title="准备数据产物（engine-compiler build / inspect）",
                        status="fail", detail="缺少 engine-compiler 产物（build 步骤未通过）")
        argv = [str(compiler), "inspect", "--out", str(ctx.data_dir)]
    st = make_step(ctx, "data", ["G1"], "准备数据产物（engine-compiler build / inspect）",
                   argv, cwd=ENGINE_DIR, env=default_env(), timeout=900)
    text = st.__dict__.get("_text", "")
    finish(st, ctx)
    if st.status == "pass":
        m = re.search(r"方案\s+([A-Za-z0-9_.\-]+)[^\n：]*：\s*(\d+)\s+条目", text)
        if m:
            st.detail = f"{m.group(1)}：{m.group(2)} 条目（{ctx.data_dir}）"
        else:
            st.detail = f"数据目录就绪：{ctx.data_dir}"
    else:
        st.detail = "数据准备失败：" + tail_lines(text, 3)
    return st


def step_tests_engine(ctx: Ctx) -> Step:
    argv = [ctx.cargo, "test", "--offline", "--release"]
    env = default_env({
        "ZIME_ENGINE_DATA": str(ctx.data_dir),
        "ZIME_MIGRATE_TEST_ROOT": str(migrate_root(ctx)),
        **({"CARGO_TARGET_DIR": str(ctx.target_dir)} if ctx.target_dir else {}),
    })
    st = make_step(ctx, "tests.engine", ["G1"], "cargo test --release（engine workspace）",
                   argv, cwd=ENGINE_DIR, env=env, timeout=900)
    text = st.__dict__.get("_text", "")
    finish(st, ctx)
    if st.status == "pass":
        r = parse_cargo_tests(text)
        st.detail = f"{r['passed']} 通过 / {r['failed']} 失败 / {r['ignored']} 忽略（{r['bins']} 个测试程序）"
        if r["passed"] == 0:
            st.status = "fail"
            st.detail = "没有任何测试运行（0 passed）"
    elif not st.detail:
        st.detail = f"退出 {st.exit_code}"
    return st


def step_tests_zime(ctx: Ctx) -> Step:
    env = default_env({"CARGO_TARGET_DIR": str(ctx.zime_target_dir)})
    argv = [ctx.cargo, "test", "--offline", "--release", "--workspace"]
    st = make_step(ctx, "tests.zime", ["G1"], "cargo test --release --workspace（Zime）",
                   argv, cwd=REPO, env=env, timeout=1200)
    text = st.__dict__.get("_text", "")
    finish(st, ctx)
    if st.status == "pass":
        r = parse_cargo_tests(text)
        st.detail = f"{r['passed']} 通过 / {r['failed']} 失败 / {r['ignored']} 忽略（{r['bins']} 个测试程序）"
    elif not st.detail:
        st.detail = f"退出 {st.exit_code}"
    return st


PRIVACY_FORBIDDEN = ["std::net", "std::process", "std::os::windows",
                     "winapi::", "windows::", "windows_sys"]
PRIVACY_FS_NAMES = ["std::fs", "File::", "OpenOptions"]
UNSAFE_PAT = re.compile(r"\bunsafe\s*(\{|fn|impl|trait)")


def step_privacy(ctx: Ctx) -> Step:
    core = ENGINE_DIR / "crates" / "engine-core"
    src = core / "src"
    problems: List[str] = []
    fs_hits: List[str] = []
    unsafe_hits: List[str] = []
    for f in sorted(src.rglob("*.rs")):
        rel = f.relative_to(core).as_posix()
        try:
            lines = f.read_text(encoding="utf-8").splitlines()
        except OSError as e:
            problems.append(f"{rel}: 无法读取（{e}）")
            continue
        for no, raw in enumerate(lines, 1):
            code = raw.split("//", 1)[0]
            if not code.strip():
                continue
            for bad in PRIVACY_FORBIDDEN:
                if bad in code:
                    problems.append(f"{rel}:{no} 出现禁用调用 `{bad}`：{code.strip()}")
            if any(n in code for n in PRIVACY_FS_NAMES):
                fs_hits.append(f"{rel}:{no}")
                if rel != "src/data.rs":
                    problems.append(f"{rel}:{no} 在 data.rs 之外使用文件 IO：{code.strip()}")
            if UNSAFE_PAT.search(code) and rel != "src/data.rs":
                unsafe_hits.append(f"{rel}:{no}")
                problems.append(f"{rel}:{no} 在 data.rs 之外出现 unsafe：{code.strip()}")
    # 依赖白名单：engine-core 仅允许 memmap2
    tok = core / "Cargo.toml"
    deps: List[str] = []
    try:
        in_deps = False
        for raw in tok.read_text(encoding="utf-8").splitlines():
            t = raw.split("#", 1)[0].strip()
            if t.startswith("["):
                in_deps = t == "[dependencies]"
                continue
            if in_deps and t:
                deps.append(t.split("=", 1)[0].strip())
    except OSError as e:
        problems.append(f"无法读取 {tok}: {e}")
    for d in deps:
        if d != "memmap2":
            problems.append(f"engine-core 依赖白名单外条目：{d}")
    # 没有 net / process / Windows crate
    for bad in ("reqwest", "ureq", "hyper", "tokio", "winapi", "windows", "windows-sys"):
        if bad in deps:
            problems.append(f"engine-core 依赖含禁用 crate：{bad}")

    log_dir = ctx.logs_dir
    log_dir.mkdir(parents=True, exist_ok=True)
    log_path = log_dir / "privacy.log"
    status = "pass" if not problems else "fail"
    with open(log_path, "w", encoding="utf-8", newline="\n") as f:
        f.write("# engine-core 隐私/依赖静态检查（acceptance.md §6）\n")
        f.write("# 口径：Workspace::open 是唯一文件入口（data.rs）；其余模块不得出现 IO/网络/进程/Win32/unsafe\n")
        f.write(f"# 扫描文件：{sum(1 for _ in src.rglob('*.rs'))} 个；fs 命中：{len(fs_hits)} 处（全部在 data.rs）\n")
        f.write(f"# dependencies: {', '.join(deps) if deps else '(无)'}\n")
        for h in fs_hits:
            f.write(f"fs  {h}\n")
        for p in problems:
            f.write(f"FAIL {p}\n")
        f.write(f"# result: {status}\n")
    return Step(
        id="privacy", gates=["G1"], title="隐私/依赖静态检查（engine-core 无 IO/网络/Win32）",
        status=status, exit_code=0 if status == "pass" else 1,
        detail=("engine-core 仅 data.rs 使用 std::fs/File（Workspace::open 入口）；无网络/进程/Win32；"
                f"依赖仅 {', '.join(deps) if deps else '(无)'}") if status == "pass"
        else "；".join(problems[:4]),
        log=str(log_path),
    )


def step_fuzz(ctx: Ctx) -> Step:
    exe = ctx.target_dir / "release" / "engine-fuzz.exe" if ctx.target_dir else None
    if exe is None or not exe.exists():
        return Step(id="fuzz", gates=["G1"], title=f"engine-fuzz（{ctx.fuzz_steps} 步）",
                    status="fail", detail="缺少 engine-fuzz 产物")
    out_json = ctx.out_dir / "fuzz.json"
    argv = [str(exe), "--data", str(ctx.data_dir), "--schema", "pinyin.full",
            "--steps", str(ctx.fuzz_steps), "--seed", "1", "--out", str(out_json)]
    st = make_step(ctx, "fuzz", ["G1"], f"engine-fuzz（{ctx.fuzz_steps} 步）",
                   argv, cwd=ENGINE_DIR, env=default_env(), timeout=900)
    finish(st, ctx)
    j = read_json(out_json)
    if st.status == "pass" and j is None:
        st.status = "fail"
        st.detail = "未生成 fuzz.json"
    elif st.status == "pass":
        ok = bool(j.get("ok"))
        inv = j.get("invariant_failures", [])
        errs = j.get("unexpected_errors", [])
        st.status = "pass" if ok else "fail"
        st.detail = (f"{j.get('steps')} 步 / {j.get('events')} 事件；提交 {j.get('commit_steps')} 步"
                     f" / {j.get('commit_chars')} 字；panic {j.get('panics')}，不变量 {len(inv)}，"
                     f"error {len(errs)}（seed={j.get('seed')}）")
        if not ok:
            st.detail += "；" + "；".join([str(x) for x in (inv[:2] + errs[:2])])
    elif not st.detail:
        st.detail = f"退出 {st.exit_code}"
    st.artifact = str(out_json)
    return st


def migrate_root(ctx: Ctx) -> Path:
    """迁移测试隔离根目录：优先 `E:\\test\\engine\\migrate`（acceptance.md §5），否则放到本次输出目录下。"""
    drive = Path(r"E:\test\engine\migrate")
    if Path("E:/").exists():
        drive.mkdir(parents=True, exist_ok=True)
        return drive
    fallback = ctx.out_dir / "migrate"
    fallback.mkdir(parents=True, exist_ok=True)
    return fallback


def tree_digest(root: Path) -> Dict[str, str]:
    out: Dict[str, str] = {}
    for p in sorted(root.rglob("*")):
        if p.is_file():
            out[p.relative_to(root).as_posix()] = hashlib.sha256(p.read_bytes()).hexdigest()
    return out


def step_migrate(ctx: Ctx) -> Step:
    """旧数据迁移冒烟（acceptance.md §5）：fixture 复制到隔离目录后运行 migrate，验证只读与退出码。"""
    compiler = ctx.target_dir / "release" / "engine-compiler.exe" if ctx.target_dir else None
    title = "engine-compiler migrate（隔离目录旧数据迁移冒烟）"
    if compiler is None or not compiler.exists():
        return Step(id="migrate", gates=["G1"], title=title,
                    status="fail", detail="缺少 engine-compiler 产物（build 步骤未通过）")
    work = migrate_root(ctx) / "accept-smoke"
    if work.exists():
        shutil.rmtree(work, ignore_errors=True)
    fixtures = CASES_DIR / "fixtures" / "migrate"
    if not fixtures.is_dir():
        return Step(id="migrate", gates=["G1"], title=title,
                    status="fail", detail=f"缺少迁移 fixture：{fixtures}")
    legacies = work / "legacy"
    try:
        shutil.copytree(fixtures, legacies)
    except OSError as e:
        return Step(id="migrate", gates=["G1"], title=title,
                    status="fail", detail=f"复制 fixture 失败：{e}")
    before = tree_digest(legacies)
    env = default_env()
    logs: List[str] = []
    total_ms = 0
    last_cmd = ""

    def run_one(tag: str, argv: List[str], expect_rc: int):
        nonlocal total_ms, last_cmd
        last_cmd = cmdline_str(argv)
        rc, text, timed_out, ms = run_subprocess(argv, ENGINE_DIR, env, None, 300)
        total_ms += ms
        logs.append(f"$ [{tag}] {last_cmd}\n# exit={rc} timed_out={timed_out} duration_ms={ms}\n{text}\n")
        return rc, text, timed_out

    log_path = ctx.logs_dir / "migrate.log"
    problems: List[str] = []

    # 1) 正常 fixture：build 词典源 → migrate --data → 校验产物与只读
    data_dir = work / "data"
    out_dir = work / "out"
    rc, text, to = run_one("build", [str(compiler), "build", "--source",
                                     str(legacies / "dict_source"), "--out", str(data_dir)], 0)
    if rc != 0 or to:
        problems.append(f"fixture build 失败（退出 {rc}）：{tail_lines(text, 2)}")
    rc, text, to = run_one("migrate", [str(compiler), "migrate", "--legacy-user", str(legacies),
                                       "--out", str(out_dir), "--data", str(data_dir)], 0)
    summary = ""
    if rc != 0 or to:
        problems.append(f"migrate 失败（退出 {rc}）：{tail_lines(text, 2)}")
    else:
        summary = next((ln.strip() for ln in text.splitlines() if ln.startswith("OK migrate")), "")
    report = read_json(out_dir / "migrate-report.json")
    counts = (report or {}).get("counts") or {}
    sc = (report or {}).get("self_check") or {}
    if not summary or not (out_dir / "user.tsv").is_file():
        problems.append("缺少 OK 摘要或 user.tsv")
    if not report or report.get("status") != "ok" or not sc.get("ok"):
        problems.append(f"报告状态异常：status={(report or {}).get('status')} self_check={sc.get('ok')}")
    if counts.get("imported") != 12 or counts.get("unmapped") != 1:
        problems.append(f"计数不符：imported={counts.get('imported')} unmapped={counts.get('unmapped')}")
    if tree_digest(legacies) != before:
        problems.append("旧数据文件被修改（违反只读导入）")

    # 2) 空输入：退出码 2 + 结构化 empty-input
    empty_in = work / "empty"
    empty_in.mkdir(parents=True, exist_ok=True)
    empty_out = work / "out-empty"
    rc, text, to = run_one("empty", [str(compiler), "migrate", "--legacy-user", str(empty_in),
                                     "--out", str(empty_out)], 2)
    rep = read_json(empty_out / "migrate-report.json")
    if rc != 2 or to or not rep or rep.get("status") != "empty":
        problems.append(f"空输入应退出 2 且 status=empty（实际 rc={rc} status={(rep or {}).get('status')}）")
    if (empty_out / "user.tsv").exists():
        problems.append("空输入不应产出 user.tsv")

    # 3) 损坏输入：退出码 3 + 结构化错误
    bad_in = work / "bad"
    bad_in.mkdir(parents=True, exist_ok=True)
    (bad_in / "userfreq.tsv").write_bytes(b"\xff\xfea\t1")
    bad_out = work / "out-bad"
    rc, text, to = run_one("corrupt", [str(compiler), "migrate", "--legacy-user", str(bad_in),
                                       "--out", str(bad_out)], 3)
    rep = read_json(bad_out / "migrate-report.json")
    if rc != 3 or to or not rep or rep.get("status") != "error":
        problems.append(f"损坏输入应退出 3 且 status=error（实际 rc={rc} status={(rep or {}).get('status')}）")
    if (bad_out / "user.tsv").exists():
        problems.append("错误输入不应产出 user.tsv")

    try:
        with open(log_path, "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(logs))
    except OSError:
        pass

    if problems:
        return Step(id="migrate", gates=["G1"], title=title, status="fail",
                    exit_code=1, duration_ms=total_ms, cmd=last_cmd,
                    detail="；".join(problems), log=str(log_path), artifact=str(work))
    return Step(
        id="migrate", gates=["G1"], title=title, status="pass", exit_code=0,
        duration_ms=total_ms, cmd=last_cmd,
        detail=(f"fixture 迁移 {summary.replace('OK migrate ', '')}；"
                f"空/坏输入退出码 2/3；旧文件只读未改（{work}）"),
        log=str(log_path), artifact=str(work),
    )


def step_replay(ctx: Ctx) -> Step:
    exe = ctx.target_dir / "release" / "engine-replay.exe" if ctx.target_dir else None
    cli = ctx.target_dir / "release" / "engine-cli.exe" if ctx.target_dir else None
    if exe is None or not exe.exists() or cli is None or not cli.exists():
        return Step(id="replay", gates=["G1", "G2"], title="engine-replay（query + session 对拍）",
                    status="fail", detail="缺少 engine-replay / engine-cli 产物")
    replay_out = ctx.out_dir / "replay"
    replay_out.mkdir(parents=True, exist_ok=True)
    new_cmd = f'"{cli.as_posix()}" --data "{ctx.data_dir.as_posix()}"'
    if getattr(ctx.args, "live_old", False):
        # 现网旧服务实时对拍：快照/还原配置，不发送 COMMIT；基线取本次 live 旧端结果
        argv = [str(exe), "--cases", str(CASES_DIR), "--old", "pipe",
                "--new", new_cmd, "--modes", "query,session", "--out", str(replay_out)]
    else:
        argv = [str(exe), "--cases", str(CASES_DIR), "--old", "snapshot", str(BASELINE_QUALITY),
                "--new", new_cmd, "--modes", "query,session", "--out", str(replay_out),
                "--baseline", str(BASELINE_QUALITY)]
    st = make_step(ctx, "replay", ["G1", "G2"], "engine-replay（query + session 对拍）",
                   argv, cwd=REPO, env=default_env(), timeout=900,
                   log_name="replay")
    text = st.__dict__.get("_text", "")
    finish(st, ctx)
    st.artifact = str(replay_out)
    q = read_json(replay_out / "quality.json")
    rc = st.exit_code
    if q is None:
        st.status = "fail"
        st.detail = f"缺少/无法解析 {replay_out / 'quality.json'}（退出 {rc}）；{tail_lines(text, 3)}"
        return st
    overall = q.get("overall") or {}
    summ = q.get("summary") or {}
    sess = q.get("session") or {}
    gates = q.get("gates") or []
    failed_ids = [g.get("id", "?") for g in gates if not g.get("pass", False)]
    summary_txt = (
        f"会话脚本 {sess.get('passed', '?')}/{sess.get('total', '?')}"
        f"（EXPECT_COMMIT {sess.get('commit_ok', '?')}/{sess.get('commit_total', '?')}）；"
        f"整体 top1 {overall.get('top1_pct', '?')}%（{overall.get('top1_hit', '?')}/{overall.get('n', '?')}）；"
        f"C1 top1 {summ.get('C1', {}).get('top1_pct', '?')}%；"
        f"C2 top1 {summ.get('C2', {}).get('top1_pct', '?')}%"
    )
    if rc == 0 and q.get("passed") is True:
        st.status = "pass"
        st.detail = summary_txt
    elif rc == 10:
        # 退出 10 = 质量门槛或脚本不过。P1 阶段仅 quality.* 失败记为 warn（G2 仅报告），
        # 其余（session 脚本、旧端快照缺失等）仍按 G1 失败处理。
        only_quality = bool(failed_ids) and all(x.startswith("quality.") for x in failed_ids)
        if only_quality and ctx.args.stage == "p1":
            st.status = "warn"
            st.detail = f"质量门槛未过（P1 仅报告，不影响退出码）：{'、'.join(failed_ids)}；{summary_txt}"
        else:
            st.status = "fail"
            st.detail = f"门禁失败：{'、'.join(failed_ids) or '未知'}；{summary_txt}"
    elif rc == 20:
        st.status = "fail"
        st.detail = f"旧端不可用（退出 20）：{tail_lines(text, 2)}"
    elif rc == 30:
        st.status = "fail"
        st.detail = f"新端异常/输出格式坏（退出 30）：{tail_lines(text, 2)}"
    else:
        st.status = "fail"
        st.detail = f"退出 {rc}；{tail_lines(text, 3)}"
    return st


def step_bench(ctx: Ctx) -> Step:
    exe = ctx.target_dir / "release" / "engine-bench.exe" if ctx.target_dir else None
    if exe is None or not exe.exists():
        return Step(id="bench", gates=["G3"], title="engine-bench --gate（冻结预算）",
                    status="fail", detail="缺少 engine-bench 产物")
    bench_out = ctx.out_dir / "bench"
    bench_out.mkdir(parents=True, exist_ok=True)
    argv = [str(exe), "--data", str(ctx.data_dir), "--cases", str(CASES_DIR / "query.tsv"),
            "--schema", "pinyin.full", "--warmup", str(ctx.args.warmup),
            "--iters", str(ctx.args.iters), "--gate", str(BASELINE_PERF),
            "--out", str(bench_out)]
    if ctx.args.repeats and ctx.args.repeats != 1:
        argv += ["--repeats", str(ctx.args.repeats)]
    st = make_step(ctx, "bench", ["G3"], "engine-bench --gate（冻结预算）",
                   argv, cwd=ENGINE_DIR, env=default_env(), timeout=900)
    text = st.__dict__.get("_text", "")
    finish(st, ctx)
    st.artifact = str(bench_out)
    b = read_json(bench_out / "bench.json")
    rc = st.exit_code
    if b is None:
        st.status = "fail"
        st.detail = f"缺少/无法解析 {bench_out / 'bench.json'}（退出 {rc}）；{tail_lines(text, 3)}"
        return st
    gate = b.get("gate") or {}
    checks = b.get("checks") or []
    evaluated = [c for c in checks if c.get("evaluated", True)]
    within = [c for c in checks if c.get("evaluated", True) and c.get("within_budget", c.get("pass", False))]
    mem = b.get("memory") or {}
    pss = (mem.get("after_bench") or {}).get("pss_mb")
    pss10k = (mem.get("user_entries_10k") or {}).get("pss_mb")
    budget_txt = ""
    for c in checks:
        if c.get("id") == "memory.pss_max_mb":
            budget_txt = f"（预算 {c.get('budget')} MB）"
    if rc == 0 and gate.get("passed") is True:
        st.status = "pass"
        extra = ""
        if len(within) < len(evaluated):
            over = [c.get("id") for c in evaluated if c not in within]
            extra = f"；注意：{'、'.join(str(x) for x in over)} 超出原始预算但在 1.2× 容差内"
        st.detail = (f"{len(within)}/{len(evaluated)} 项预算内；PSS {pss} MB{budget_txt}；"
                     f"用户 1 万词 PSS {pss10k} MB（预算 35 MB）{extra}")
    elif rc == 40:
        st.status = "fail"
        st.detail = f"超出预算（退出 40）：{'、'.join(str(x) for x in gate.get('failed', []))}"
    elif rc == 41:
        st.status = "fail"
        st.detail = f"测量无效（退出 41）：{tail_lines(text, 3)}"
    else:
        st.status = "fail"
        st.detail = f"退出 {rc}；{tail_lines(text, 3)}"
    return st


def pipe_hello(timeout_s: float = 3.0) -> bool:
    """向运行中的 Zime 服务发 HELLO 5；仅 Windows 命名管道可用。"""
    if os.name != "nt":
        return False
    try:
        import io
        f = io.open(PIPE_NAME, "r+b", buffering=0)
    except OSError:
        return False
    try:
        f.write(b"HELLO 5\n")
        buf = b""
        t0 = time.time()
        while not buf.endswith(b"\n") and time.time() - t0 < timeout_s:
            c = f.read(1)
            if not c:
                break
            buf += c
        return buf.startswith(b"OK")
    except OSError:
        return False
    finally:
        try:
            f.close()
        except OSError:
            pass


def zime_steps(ctx: Ctx) -> List[Step]:
    want = (ctx.args.with_zime or ctx.args.stage == "p3") and not ctx.args.skip_zime
    if not want:
        why = "P1/P2 阶段宿主未接入新引擎；加 --with-zime 或 --stage p3 时执行"
        titles = [
            ("zime.bench", "zime-bench 协议/词库体检"),
            ("zime.sim", "zime-sim --bench 实机端到端"),
            ("zime.regress", "tools/regress.py（--no-ui）"),
            ("zime.rare_words", "tools/rare_words_test.py"),
        ]
        return [Step(id=i, gates=["G1"], title=t, status="skip", detail=why) for i, t in titles]

    steps: List[Step] = []
    alive = pipe_hello()
    svc = Step(
        id="zime.service", gates=["G1"], title="Zime 服务在线（HELLO 5）",
        status="pass" if alive else "fail",
        detail="命名管道 \\\\.\\pipe\\zime-server 可用" if alive else
               "服务未运行（\\\\.\\pipe\\zime-server 不可用）；请先启动/安装 Zime 服务再重跑",
    )
    steps.append(svc)
    if not alive:
        for i, t in [("zime.bench", "zime-bench 协议/词库体检"),
                     ("zime.sim", "zime-sim --bench 实机端到端"),
                     ("zime.regress", "tools/regress.py（--no-ui）"),
                     ("zime.rare_words", "tools/rare_words_test.py")]:
            steps.append(Step(id=i, gates=["G1"], title=t, status="fail",
                              detail="前置失败：Zime 服务未运行"))
        return steps
    zime_out = ctx.out_dir / "zime"
    zime_out.mkdir(parents=True, exist_ok=True)

    # 1) zime-bench（不重启服务；结束时脚本自行恢复方案/Emoji）
    exe = ctx.zime_target_dir / "release" / "zime-bench.exe"
    if exe.exists():
        md = zime_out / "zime-bench.md"
        st = make_step(ctx, "zime.bench", ["G1"], "zime-bench 协议/词库体检",
                       [str(exe), "--trials", "100", "--md", str(md)],
                       cwd=REPO, env=default_env(), timeout=900, log_name="zime.bench")
        text = st.__dict__.get("_text", "")
        finish(st, ctx)
        st.artifact = str(md)
        if st.status == "pass":
            fails = text.count("[FAIL]")
            st.detail = f"退出 0；协议/词库报告已写入；报告中 [FAIL] 项 {fails} 条（含现版既有缺陷，逐项见报告）"
        else:
            st.detail = f"退出 {st.exit_code}；{tail_lines(text, 3)}"
        steps.append(st)
    else:
        steps.append(Step(id="zime.bench", gates=["G1"], title="zime-bench 协议/词库体检",
                          status="fail", detail=f"缺少 {exe}（先构建 zime-bench）"))

    # 2) zime-sim --bench（注入真实按键；只在显式 --with-zime / p3 时运行）
    sim = ctx.zime_target_dir / "release" / "zime-sim.exe"
    if sim.exists():
        md = zime_out / "zime-sim.md"
        st = make_step(ctx, "zime.sim", ["G1"], "zime-sim --bench 实机端到端",
                       [str(sim), "--bench", "--md", str(md)],
                       cwd=REPO, env=default_env(), timeout=1200, log_name="zime.sim")
        text = st.__dict__.get("_text", "")
        finish(st, ctx)
        st.artifact = str(md)
        if st.status == "pass":
            st.detail = f"退出 0；报告已写入（PASS {text.count('PASS')} / FAIL {text.count('FAIL')} 计数，逐项见报告）"
        else:
            st.detail = f"退出 {st.exit_code}；{tail_lines(text, 3)}"
        steps.append(st)
    else:
        steps.append(Step(id="zime.sim", gates=["G1"], title="zime-sim --bench 实机端到端",
                          status="fail", detail=f"缺少 {sim}（先构建 zime-sim）"))

    # 3) tools/regress.py --no-ui
    regress = REPO / "tools" / "regress.py"
    st = make_step(ctx, "zime.regress", ["G1"], "tools/regress.py（--no-ui）",
                   [sys.executable, str(regress), "--no-ui"], cwd=REPO,
                   env=default_env(), timeout=1800, log_name="zime.regress")
    text = st.__dict__.get("_text", "")
    finish(st, ctx)
    if st.status == "pass":
        st.detail = "退出 0；" + (tail_lines(text, 1) or "全部通过")
    else:
        st.detail = f"退出 {st.exit_code}；{tail_lines(text, 3)}"
    steps.append(st)

    # 4) tools/rare_words_test.py（脚本自行备份并复原 userfreq）
    rare = REPO / "tools" / "rare_words_test.py"
    st = make_step(ctx, "zime.rare_words", ["G1"], "tools/rare_words_test.py",
                   [sys.executable, str(rare)], cwd=REPO,
                   env=default_env(), timeout=1800, log_name="zime.rare_words")
    text = st.__dict__.get("_text", "")
    finish(st, ctx)
    if st.status == "pass":
        st.detail = "退出 0；" + (tail_lines(text, 1) or "全部通过")
    else:
        st.detail = f"退出 {st.exit_code}；{tail_lines(text, 3)}"
    steps.append(st)
    return steps


def step_p3_residue(ctx: Ctx) -> Step:
    if ctx.args.stage != "p3":
        return Step(
            id="p3.no_legacy_engine", gates=["G4"], title="无旧引擎残留检查",
            status="skip", detail="仅 --stage p3 检查（P1/P2 现版仍使用旧引擎）",
        )
    legacy = "r" + "ime"
    libr = "libr" + "ime"
    problems: List[str] = []
    checked: List[str] = []
    # a) 仓库工具与源码
    opt = REPO / "tools" / f"optimize_{legacy}.py"
    checked.append(str(opt))
    if opt.exists():
        problems.append(f"仓库仍存在 {opt}")
    residue_patterns = (legacy + ".dll", libr, "R" + "imeDeployer", legacy + "_deployer")
    legacy_dlls = (legacy + ".dll", libr + ".dll")
    for cr in sorted((REPO / "crates").rglob("*")):
        if cr.is_dir():
            continue
        if cr.suffix.lower() == ".rs" and cr.stat().st_size < 2_000_000:
            try:
                t = cr.read_text(encoding="utf-8", errors="ignore")
            except OSError:
                continue
            for pat in residue_patterns:
                if pat in t:
                    problems.append(f"源码仍引用 {pat}：{cr.relative_to(REPO)}")
        if cr.name.lower() in legacy_dlls or legacy in cr.name.lower() and cr.suffix.lower() in (".dll", ".exe"):
            problems.append(f"仓库产物含旧引擎文件：{cr.relative_to(REPO)}")
    # b) 安装目录
    checked.append(str(ZIME_INSTALL))
    if ZIME_INSTALL.is_dir():
        for p in sorted(ZIME_INSTALL.rglob("*")):
            name = p.name.lower()
            if name in (legacy + ".dll", libr + ".dll", legacy + ".exe", legacy + "_deployer.exe"):
                problems.append(f"安装目录含旧引擎文件：{p}")
            elif p.is_dir() and name == legacy:
                problems.append(f"安装目录含旧引擎目录：{p}")
            elif p.is_file() and legacy in name and p.suffix.lower() in (".yaml", ".dict", ".bin", ".txt"):
                problems.append(f"安装目录含旧引擎数据：{p}")
    # c) 运行中的 zime-server 是否加载含旧引擎名的模块
    if os.name == "nt":
        ps_cmd = ("Get-Process zime-server -ErrorAction SilentlyContinue | "
                  "ForEach-Object { $_.Modules | Where-Object { $_.ModuleName -like '*" + legacy + "*' } | "
                  "ForEach-Object { $_.ModuleName } }")
        try:
            r = subprocess.run(["powershell", "-NoProfile", "-Command", ps_cmd],
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=30)
            out = (r.stdout or b"").decode("utf-8", "replace").strip()
            if out:
                problems.append("运行中的 zime-server 仍加载：" + ", ".join(out.splitlines()))
            else:
                checked.append("进程模块：zime-server 未加载旧引擎模块（或服务未运行）")
        except (OSError, subprocess.TimeoutExpired) as e:
            checked.append(f"进程模块检查跳过（{e}）")
    log_path = ctx.logs_dir / "p3.no_legacy_engine.log"
    with open(log_path, "w", encoding="utf-8", newline="\n") as f:
        f.write("# 无旧引擎残留检查（acceptance.md §6，P3 退出检查）\n")
        for c in checked:
            f.write(f"check {c}\n")
        for p in problems:
            f.write(f"FAIL {p}\n")
        f.write(f"# result: {'pass' if not problems else 'fail'}\n")
    return Step(
        id="p3.no_legacy_engine", gates=["G4"], title="无旧引擎残留检查",
        status="pass" if not problems else "fail",
        exit_code=0 if not problems else 1,
        detail=("仓库/安装目录/进程均未发现旧引擎或旧数据残留") if not problems
        else "；".join(problems[:5]),
        log=str(log_path),
    )


def write_checklist(ctx: Ctx) -> Step:
    path = ctx.out_dir / "checklist.md"
    lines = [
        "# 真机验收清单（G4，用户执行/确认）",
        "",
        "> 来源：docs/engine/acceptance.md §7。脚本不代签；每项请勾选并记录备注（不通过项写入 feedback.md 并转语料）。",
        "",
    ]
    for i, item in enumerate(REAL_CHECKLIST, 1):
        lines.append(f"- [ ] {i}. {item}")
    lines.append("")
    try:
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(lines))
    except OSError as e:
        return Step(id="real.checklist", gates=["G4"], title="真机验收清单（G4，用户执行）",
                    status="fail", detail=f"写入 checklist.md 失败：{e}")
    return Step(
        id="real.checklist", gates=["G4"], title="真机验收清单（G4，用户执行）",
        status="skip",
        detail=("--skip-real：仅输出清单，不代签" if ctx.args.skip_real
                else "待用户执行确认（10 项，见 checklist.md）"),
        artifact=str(path),
    )


# ---------------------------------------------------------------- 汇总


def evaluate_gates(steps: List[Step], stage: str) -> Dict[str, dict]:
    res: Dict[str, dict] = {}
    for g in GATES:
        rel = [s for s in steps if g in s.gates]
        if not rel:
            status = "skip"
        elif any(s.status == "fail" for s in rel):
            status = "fail"
        elif g == "G4":
            status = "pending"
        elif any(s.status == "warn" for s in rel):
            status = "warn"
        elif all(s.status == "skip" for s in rel):
            status = "skip"
        else:
            status = "pass"
        cnt = {k: sum(1 for s in rel if s.status == k) for k in ("pass", "warn", "fail", "skip")}
        res[g] = {
            "title": GATE_TITLES[g],
            "policy": GATE_POLICY[stage][g],
            "status": status,
            "counts": cnt,
            "steps": [s.id for s in rel],
        }
    return res


STATUS_ICON = {"pass": "通过", "warn": "警告", "fail": "失败", "skip": "跳过",
               "pending": "待确认"}


def write_summary(ctx: Ctx, steps: List[Step], gates: Dict[str, dict],
                  started: float, finished: float, exit_code: int) -> dict:
    passed = exit_code == 0
    failed_steps = [s for s in steps if s.status == "fail"]
    summary = {
        "schema": "zime-engine-accept-v1",
        "tool": "accept.py",
        "stage": ctx.args.stage,
        "skip_real": bool(ctx.args.skip_real),
        "started_unix": int(started),
        "finished_unix": int(finished),
        "duration_ms": int((finished - started) * 1000),
        "repo": str(REPO),
        "out_dir": str(ctx.out_dir),
        "data_dir": str(ctx.data_dir),
        "source_dir": str(ctx.args.source) if ctx.args.source else None,
        "target_dir": str(ctx.target_dir) if ctx.target_dir else None,
        "fuzz_steps": ctx.fuzz_steps,
        "bench": {"warmup": ctx.args.warmup, "iters": ctx.args.iters, "repeats": ctx.args.repeats},
        "zime_regression": bool((ctx.args.with_zime or ctx.args.stage == "p3") and not ctx.args.skip_zime),
        "passed": passed,
        "exit_code": exit_code,
        "failed_steps": [s.id for s in failed_steps],
        "gates": gates,
        "steps": [s.to_json() for s in steps],
    }
    with open(ctx.out_dir / "summary.json", "w", encoding="utf-8", newline="\n") as f:
        json.dump(summary, f, ensure_ascii=False, indent=2)
        f.write("\n")

    md: List[str] = []
    md.append(f"# 引擎验收报告（stage={ctx.args.stage}）")
    md.append("")
    md.append(f"- 结论：**{'通过' if passed else '未通过'}**（退出码 {exit_code}）")
    if failed_steps:
        md.append("- 失败项：" + "、".join(f"`{s.id}`" for s in failed_steps))
    md.append(f"- 时间：{time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(started))} → "
              f"{time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(finished))}"
              f"（{int((finished - started) * 1000)} ms）")
    md.append(f"- 阶段：`{ctx.args.stage}`；`--skip-real`：{'是' if ctx.args.skip_real else '否'}")
    md.append(f"- 输出目录：`{ctx.out_dir}`")
    md.append(f"- 数据目录：`{ctx.data_dir}`；构建目录：`{ctx.target_dir}`")
    md.append(f"- fuzz 步数：{ctx.fuzz_steps}；bench：warmup {ctx.args.warmup} / iters {ctx.args.iters} / repeats {ctx.args.repeats}")
    md.append("")
    md.append("## 门禁")
    md.append("")
    md.append("| 门禁 | 适用 | 状态 | 步骤统计 | 说明 |")
    md.append("|---|---|---|---|---|")
    policy_txt = {"required": "必须", "report": "仅报告（失败不影响退出码）", "user": "用户真机确认"}
    for g in GATES:
        info = gates[g]
        c = info["counts"]
        cnt_txt = f"通过 {c['pass']} / 警告 {c['warn']} / 失败 {c['fail']} / 跳过 {c['skip']}"
        note = ""
        if g == "G4":
            note = "真机清单见 checklist.md；--stage p3 才附带残留检查"
        elif g == "G2" and ctx.args.stage == "p1":
            note = "P1 阶段质量门槛仅报告；P2 起为必须"
        md.append(f"| {g} {info['title']} | {policy_txt.get(info['policy'], info['policy'])} | "
                  f"{STATUS_ICON.get(info['status'], info['status'])} | {cnt_txt} | {note} |")
    md.append("")
    md.append("## 步骤")
    md.append("")
    md.append("| 步骤 | 门禁 | 结果 | 退出 | 耗时 | 摘要 | 日志/产物 |")
    md.append("|---|---|---|---:|---:|---|---|")
    for s in steps:
        ev = []
        if s.log:
            rel = os.path.relpath(s.log, ctx.out_dir).replace(os.sep, "/")
            ev.append(f"[{rel}]({rel})")
        if s.artifact:
            a = s.artifact
            rel = (os.path.relpath(a, ctx.out_dir).replace(os.sep, "/")
                   if str(a).startswith(str(ctx.out_dir)) else a)
            ev.append(f"`{rel}`")
        detail = (s.detail or "").replace("|", "\\|").replace("\n", " ")
        md.append(f"| {s.title}（`{s.id}`） | {'+'.join(s.gates)} | "
                  f"{STATUS_ICON.get(s.status, s.status)} | {s.exit_code if s.exit_code is not None else '-'} | "
                  f"{s.duration_ms} ms | {detail} | {' '.join(ev)} |")
    md.append("")
    if failed_steps:
        md.append("## 失败项")
        md.append("")
        for s in failed_steps:
            md.append(f"- `{s.id}`（{'/'.join(s.gates)}）：{s.detail}")
        md.append("")
    md.append("## 产物")
    md.append("")
    md.append(f"- `summary.json` / `summary.md`（本文件）")
    md.append(f"- `logs/*.log`（各步骤完整输出）")
    if (ctx.out_dir / "fuzz.json").exists():
        md.append(f"- `fuzz.json`")
    if (ctx.out_dir / "replay" / "quality.json").exists():
        md.append(f"- `replay/quality.json`、`replay/quality.md`、`replay/diff-cases.tsv`")
    if (ctx.out_dir / "bench" / "bench.json").exists():
        md.append(f"- `bench/bench.json`、`bench/bench.md`")
    md.append(f"- `checklist.md`（G4 真机清单，用户执行确认）")
    md.append("")
    md.append("## 真机验收（G4）")
    md.append("")
    md.append("- 状态：待用户确认（脚本不代签）。请按 `checklist.md` 逐项测试并勾选；"
              "不通过项写入 `feedback.md` 并转入语料。")
    md.append("")
    with open(ctx.out_dir / "summary.md", "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(md))
    return summary


# ---------------------------------------------------------------- 主流程


def parse_args(argv: List[str]) -> argparse.Namespace:
    ap = argparse.ArgumentParser(
        description="Zime 拼音引擎验收门禁编排（docs/engine/acceptance.md §8）")
    ap.add_argument("--stage", choices=["p1", "p2", "p3"], default="p1")
    ap.add_argument("--skip-real", action="store_true",
                    help="跳过真机人工项（本脚本只输出清单，不代签）")
    ap.add_argument("--out", default="", help="输出目录；默认 E:\\test\\engine\\accept-<时间戳>")
    ap.add_argument("--data", default="", help="编译数据产物目录；默认取 ZIME_ENGINE_DATA 或 E:\\test\\engine\\data")
    ap.add_argument("--source", default="", help="词库源目录；默认取 ZIME_WORDLIST_SRC 或安装目录下的共享词库目录")
    ap.add_argument("--target-dir", default="", help="engine workspace 的 CARGO_TARGET_DIR")
    ap.add_argument("--zime-target-dir", default="", help="Zime workspace 的 target 目录（默认 zime/target）")
    ap.add_argument("--fuzz-steps", type=int, default=100000)
    ap.add_argument("--warmup", type=int, default=500)
    ap.add_argument("--iters", type=int, default=5000)
    ap.add_argument("--repeats", type=int, default=1)
    ap.add_argument("--rebuild-data", action="store_true", help="强制 engine-compiler build 重建数据产物")
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--with-zime", action="store_true", help="执行 Zime 侧回归（需在线服务与可执行产物）")
    g.add_argument("--skip-zime", action="store_true", help="强制跳过 Zime 侧回归（即使 --stage p3）")
    ap.add_argument("--live-old", action="store_true",
                    help="engine-replay 用 --old pipe 对现网旧服务实时对拍（需服务在线；快照/还原配置，不发 COMMIT；默认用离线基线快照）")
    ap.add_argument("--verbose", action="store_true", help="失败步骤也完整透传输出")
    return ap.parse_args(argv)


def resolve_dirs(args: argparse.Namespace):
    ts = time.strftime("%Y%m%d-%H%M%S")
    if args.out:
        out_dir = Path(args.out)
    else:
        base = Path(r"E:\test\engine") if os.path.isdir(r"E:\test") else (REPO / "engine" / ".accept" if (REPO / "engine").is_dir() else REPO / ".accept")
        out_dir = base / f"accept-{ts}"
    out_dir = out_dir.resolve()

    # engine target 目录
    target_dir: Optional[Path] = None
    if args.target_dir:
        target_dir = Path(args.target_dir).resolve()
    elif os.environ.get("CARGO_TARGET_DIR"):
        target_dir = Path(os.environ["CARGO_TARGET_DIR"]).resolve()
    else:
        default = Path(r"E:\test\cargo-target\engine")
        target_dir = default if default.is_dir() else (ENGINE_DIR / "target")

    # data 目录
    if args.data:
        data_dir = Path(args.data).resolve()
    elif os.environ.get("ZIME_ENGINE_DATA", "").strip():
        data_dir = Path(os.environ["ZIME_ENGINE_DATA"].strip()).resolve()
    elif (Path(r"E:\test\engine\data") / "manifest.bin").exists():
        data_dir = Path(r"E:\test\engine\data")
    elif (out_dir / "data" / "manifest.bin").exists():
        data_dir = out_dir / "data"
    else:
        data_dir = out_dir / "data"

    zime_target = Path(args.zime_target_dir).resolve() if args.zime_target_dir else ZIME_TARGET_DEFAULT
    return out_dir, data_dir, target_dir, zime_target


def main(argv: List[str]) -> int:
    for s in (sys.stdout, sys.stderr):
        try:
            if (s.encoding or "").lower().replace("-", "") != "utf8":
                s.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass
    args = parse_args(argv)
    if args.fuzz_steps < 1:
        eprint("--fuzz-steps 必须 ≥ 1")
        return 2
    if args.iters < 1 or args.warmup < 0:
        eprint("--iters 必须 ≥ 1，--warmup 必须 ≥ 0")
        return 2
    out_dir, data_dir, target_dir, zime_target = resolve_dirs(args)
    out_dir.mkdir(parents=True, exist_ok=True)
    logs_dir = out_dir / "logs"
    logs_dir.mkdir(parents=True, exist_ok=True)
    ctx = Ctx(args=args, out_dir=out_dir, logs_dir=logs_dir, data_dir=data_dir,
              target_dir=target_dir, zime_target_dir=zime_target,
              cargo=which_cargo(), fuzz_steps=args.fuzz_steps, verbose=args.verbose)

    started = time.time()
    log_line(ctx, f"== 引擎验收 stage={args.stage} ==")
    log_line(ctx, f"输出：{out_dir}")
    log_line(ctx, f"数据：{data_dir}；target：{target_dir}；cargo：{ctx.cargo}")

    steps: List[Step] = []

    def record(st: Step):
        steps.append(st)
        log_line(ctx, f"[{st.status:>4}] {st.id:<16} {st.duration_ms:>6} ms  "
                      f"{'+'.join(st.gates):<6} {st.title} — {st.detail}")
        return st

    # 1-2. 构建 + 数据
    build = record(step_build(ctx))
    data = record(step_data(ctx))
    have_bins = build.status == "pass"
    # 3. 引擎测试（即便 build 失败也尝试，cargo test 会自己构建）
    record(step_tests_engine(ctx))
    # 4. Zime workspace 测试
    record(step_tests_zime(ctx))
    # 5. 隐私/依赖静态检查
    record(step_privacy(ctx))
    # 6. fuzz
    if have_bins:
        record(step_fuzz(ctx))
    else:
        record(Step(id="fuzz", gates=["G1"], title=f"engine-fuzz（{ctx.fuzz_steps} 步）",
                    status="fail", detail="前置失败：构建未通过"))
    # 7. 对拍
    if have_bins:
        record(step_replay(ctx))
    else:
        record(Step(id="replay", gates=["G1", "G2"], title="engine-replay（query + session 对拍）",
                    status="fail", detail="前置失败：构建未通过"))
    # 7b. 旧数据迁移冒烟
    if have_bins:
        record(step_migrate(ctx))
    else:
        record(Step(id="migrate", gates=["G1"], title="engine-compiler migrate（隔离目录旧数据迁移冒烟）",
                    status="fail", detail="前置失败：构建未通过"))
    # 8. 性能
    if have_bins:
        record(step_bench(ctx))
    else:
        record(Step(id="bench", gates=["G3"], title="engine-bench --gate（冻结预算）",
                    status="fail", detail="前置失败：构建未通过"))
    # 9. Zime 侧回归（条件执行）
    for st in zime_steps(ctx):
        record(st)
    # 10. P3 残留检查
    record(step_p3_residue(ctx))
    # 11. 真机清单
    record(write_checklist(ctx))

    finished = time.time()
    gates = evaluate_gates(steps, args.stage)
    exit_code = 0 if not any(s.status == "fail" for s in steps) else 1
    summary = write_summary(ctx, steps, gates, started, finished, exit_code)

    log_line(ctx, f"== 结论：{'通过' if exit_code == 0 else '未通过'}（退出码 {exit_code}）==")
    for g in GATES:
        info = gates[g]
        log_line(ctx, f"   {g} {info['title']}：{STATUS_ICON.get(info['status'], info['status'])}"
                      f"（{info['policy']}；通过 {info['counts']['pass']} / 失败 {info['counts']['fail']}"
                      f" / 警告 {info['counts']['warn']} / 跳过 {info['counts']['skip']}）")
    if exit_code != 0:
        for s in summary["steps"]:
            if s["status"] == "fail":
                log_line(ctx, f"   失败：{s['id']} — {s['detail']}")
    log_line(ctx, f"报告：{out_dir / 'summary.md'}")
    return exit_code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
