# 用 Windows SAPI TTS 合成语音测试集（16kHz 16-bit 单声道 WAV）。
# 用法：python tools/voice_make_tts.py [tsv] [--force]
import io
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import sapi_tts  # noqa: E402


def main():
    tsv = sys.argv[1] if len(sys.argv) > 1 and not sys.argv[1].startswith("--") else os.path.join(
        HERE, "..", "output", "voice", "testset", "sentences.tsv"
    )
    force = "--force" in sys.argv
    base = os.path.dirname(os.path.abspath(tsv))
    rows = []
    for ln in io.open(tsv, encoding="utf-8").read().splitlines():
        if not ln.strip() or ln.startswith("#"):
            continue
        p = ln.split("\t")
        if len(p) >= 4:
            rows.append(p)
    t0 = time.time()
    made = 0
    for i, (sid, cat, text, wavrel) in enumerate(rows, 1):
        wav = os.path.join(base, wavrel)
        if os.path.exists(wav) and not force:
            continue
        os.makedirs(os.path.dirname(wav), exist_ok=True)
        sapi_tts.synth(text, wav)
        made += 1
        if i % 10 == 0 or i == len(rows):
            print("progress %d/%d made=%d elapsed=%.1fs" % (i, len(rows), made, time.time() - t0), flush=True)
    print("done rows=%d made=%d elapsed=%.1fs" % (len(rows), made, time.time() - t0))


if __name__ == "__main__":
    main()
