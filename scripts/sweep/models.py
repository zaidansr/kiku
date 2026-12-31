"""models.py <name> <model dir> <clips dir> <out.jsonl>: run another model on KotoBar's phrases."""
import json, pathlib, random, statistics, sys, time
import numpy as np, sherpa_onnx as so

name, d, clips, out = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]), sys.argv[4]
T = 4


def one(*patterns):
    for p in patterns:
        hits = sorted(x for x in d.rglob(p) if x.is_file())
        if hits:
            return str(hits[0])
    raise SystemExit(f"No {patterns} in {[str(x) for x in d.rglob('*')][:40]}")


R = so.OfflineRecognizer
tokens = lambda: one("tokens.txt")
if "parakeet" in name:
    r = R.from_nemo_ctc(model=one("model.int8.onnx"), tokens=tokens(), num_threads=T)
elif "sense" in name:
    r = R.from_sense_voice(model=one("model.int8.onnx"), tokens=tokens(), num_threads=T, language="ja", use_itn=True)
elif "moonshine" in name:
    r = R.from_moonshine_v2(encoder=one("encoder*.ort"), decoder=one("decoder*.ort"), tokens=tokens(), num_threads=T)
elif "qwen" in name:
    r = R.from_qwen3_asr(conv_frontend=one("conv_frontend*.onnx"), encoder=one("encoder*.onnx"), decoder=one("decoder*.onnx"),
                         tokenizer=str(pathlib.Path(one("vocab.json", "tokenizer*")).parent), num_threads=T)
else:
    if "haas15" in name:
        # Released sherpa-onnx can't pass the transcription mode yet, so fix it at
        # 0 (verbatim) inside the graph.
        import onnx

        path = one("decoder*int8.onnx")
        g = onnx.load(path)
        for i in [i for i in g.graph.input if i.name == "mode"]:
            g.graph.input.remove(i)
            g.graph.initializer.append(onnx.numpy_helper.from_array(np.zeros(1, dtype=np.int32), "mode"))
        onnx.save(g, path)
    kind = "nemo_transducer" if "haas" in name else "transducer"
    r = R.from_transducer(encoder=one("encoder*int4.onnx", "encoder*int8.onnx", "encoder*.onnx"), decoder=one("decoder*int8.onnx", "decoder*.onnx"),
                          joiner=one("joiner*int8.onnx", "joiner*.onnx"), tokens=tokens(), num_threads=T, model_type=kind)


def run(x):
    t = time.perf_counter()
    s = r.create_stream()
    s.accept_waveform(16000, x)
    r.decode_stream(s)
    return s.result.text, int((time.perf_counter() - t) * 1e6)


rows = [json.loads(l) for l in open(clips / "index.jsonl", encoding="utf8")]
drafts = [x for x in rows if not x["end"]]
drafts = random.Random(3).sample(drafts, min(200, len(drafts)))
load = lambda x: np.fromfile(clips / x["clip"], dtype="<f4")
run(load(rows[0]))
with open(out, "w", encoding="utf8") as f:
    for x in [x for x in rows if x["end"]] + drafts:
        a = load(x)
        text, us = run(a)
        f.write(json.dumps({"config": name, "file": x["file"], "end": x["end"], "at": x["at"], "audio_ms": len(a) // 16, "us": us, "text": text}, ensure_ascii=False) + "\n")
quiet = [run(np.random.default_rng(i).normal(0, 0.003, 32000).astype("float32"))[0] for i in range(10)]
print("invents text on hiss:", sum(bool(q.strip()) for q in quiet), "of 10", [q for q in quiet if q.strip()][:3])
