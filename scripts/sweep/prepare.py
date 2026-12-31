"""prepare.py <dev.tsv> <audio dir> <out dir>: one recording list plus references."""
import json, pathlib, sys

tsv, audio, out = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
rows = [l.rstrip("\n").split("\t") for l in open(tsv, encoding="utf8")]
ids = sorted({r[0] for r in rows})
# Alternate sentences between tuning and held-out so settings are never
# judged only on the sentences that picked them.
tune = set(ids[::2])
refs = {r[1]: [r[2], r[0] in tune] for r in rows}
(out / "refs.json").write_text(json.dumps(refs, ensure_ascii=False), encoding="utf8")
(out / "all.txt").write_text("\n".join(f"{audio}/{r[1]}" for r in rows))
seen, one = set(), []
for r in rows:
    if r[0] not in seen:
        seen.add(r[0])
        one.append(f"{audio}/{r[1]}")
(out / "one.txt").write_text("\n".join(one))
print(len(rows), "recordings,", len(one), "sentences")
