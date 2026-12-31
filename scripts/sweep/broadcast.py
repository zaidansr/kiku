"""broadcast.py <parquet> <kit dir> <count>: add TV recordings to the test set."""
import io, json, pathlib, random, sys
import pyarrow.parquet as pq, soundfile as sf

src, kit, count = sys.argv[1], pathlib.Path(sys.argv[2]), int(sys.argv[3])
rows = pq.read_table(src).to_pylist()
random.Random(7).shuffle(rows)
refs = json.loads((kit / "refs.json").read_text(encoding="utf8"))
(kit / "tv").mkdir(exist_ok=True)
names = []
for r in rows:
    x, rate = sf.read(io.BytesIO(r["audio"]["bytes"]), dtype="float32")
    if rate != 16000 or x.ndim != 1 or len(x) < 16000:
        continue
    name = f"tv{len(names):04}.wav"
    sf.write(kit / "tv" / name, x, 16000, subtype="PCM_16")
    refs[name] = [r["transcription"], len(names) % 2 == 0]
    names.append(f"kit/tv/{name}")
    if len(names) == count:
        break
(kit / "refs.json").write_text(json.dumps(refs, ensure_ascii=False), encoding="utf8")
one = (kit / "one.txt").read_text().split("\n")
(kit / "mixed.txt").write_text("\n".join(one + names))
(kit / "timing.txt").write_text("\n".join(one[:8] + names[:12]))
print(len(names), "broadcast recordings")
