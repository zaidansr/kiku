"""compare.py <refs.json> <jsonl>...: written and spoken error rates, read speech and TV apart.
The first file is the baseline. Spoken rates compare readings, so 子供 and 子ども match."""
import json, random, re, statistics as st, sys, unicodedata
import fugashi

sys.stdout.reconfigure(encoding="utf8")
refs = json.load(open(sys.argv[1], encoding="utf8"))
tag = fugashi.Tagger()
D = "〇一二三四五六七八九"


def number(m):
    n = int(m.group())
    if n == 0 or n >= 10**8:
        return "".join(D[int(c)] for c in m.group()).replace("〇", "ゼロ")
    def small(v):
        s = ""
        for unit, c in ((1000, "千"), (100, "百"), (10, "十")):
            q, v = divmod(v, unit)
            s += ("" if q == 1 else D[q]) + c if q else ""
        return s + (D[v] if v else "")
    hi, lo = divmod(n, 10000)
    return (("一" if hi == 1 else small(hi)) + "万" if hi else "") + small(lo)


keep = lambda s: "".join(c for c in s if unicodedata.category(c)[0] in "LN")
written = lambda s: keep(unicodedata.normalize("NFKC", s).lower())


def spoken(s):
    s = unicodedata.normalize("NFKC", s).lower()
    s = re.sub(r"(?<=\d),(?=\d{3})", "", s)
    s = re.sub(r"\d+", number, re.sub(r"\s+", "", s))
    out = ""
    for w in tag(s):
        out += getattr(w.feature, "pron", None) or getattr(w.feature, "kana", None) or w.surface
    return keep("".join(chr(ord(c) + 96) if "ぁ" <= c <= "ゖ" else c for c in out)).replace("ー", "")


def ed(a, b):
    p = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        q = [i]
        for j, y in enumerate(b, 1):
            q.append(min(p[j] + 1, q[-1] + 1, p[j - 1] + (x != y)))
        p = q
    return p[-1]


base = {}
for path in sys.argv[2:]:
    rows = [json.loads(l) for l in open(path, encoding="utf8")]
    files = {}
    for r in rows:
        if r["end"]:
            files.setdefault(r["file"].split("/")[-1], []).append(r["text"])
    # A recording with no phrase still counts: every character was missed.
    line = f"{rows[0]['config']:22}"
    for part in ("read", "tv"):
        for how, f in (("written", written), ("spoken", spoken)):
            e = {k: (ed(f(refs[k][0]), f("".join(v))), len(f(refs[k][0]))) for k, v in files.items() if (k[:2] == "tv") == (part == "tv")}
            if not e:
                continue
            line += f" | {part} {how} {100 * sum(v[0] for v in e.values()) / sum(v[1] for v in e.values()):5.2f}"
            b = base.setdefault((part, how), e)
            if how == "spoken" and b is not e:
                k = [x for x in e if x in b]
                rnd, ds = random.Random(1), []
                for _ in range(1000):
                    s = rnd.choices(k, k=len(k))
                    ds.append(100 * sum(e[x][0] - b[x][0] for x in s) / sum(e[x][1] for x in s))
                ds.sort()
                line += f" [{ds[25]:+.1f},{ds[975]:+.1f}]"
    print(line)
