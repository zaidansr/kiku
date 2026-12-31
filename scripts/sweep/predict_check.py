"""predict_check.py <predict.rs> <subtitle text>: how often each set phrase is right.

A prediction counts as right when a real line that begins with the prefix goes
on to say the predicted ending. Counts only; no corpus text is kept.
"""
import collections, re, sys

table = re.findall(r'\("([^"]+)", "([^"]+)"\)', open(sys.argv[1], encoding="utf8").read())
strip = lambda s: re.sub(r"[\s。、！？!?…・「」『』〜~♪]+", "", s)
lines = [strip(l.rstrip("\n").split("\t")[-1]) for l in open(sys.argv[2], encoding="utf8", errors="ignore")]
lines = [l for l in lines if re.search("[ぁ-ん]", l)]
print(len(lines), "lines")
lines.sort()
import bisect


def starting(p):
    return lines[bisect.bisect_left(lines, p) : bisect.bisect_left(lines, p + "\U0010ffff")]


print("\nCURRENT TABLE")
for prefix, full in table:
    hits = [l for l in starting(prefix) if l != prefix]
    ok = sum(l.startswith(strip(full)) for l in hits)
    print(f"{ok / max(1, len(hits)):6.1%} of {len(hits):6}  {prefix} -> {full}")

print("\nCANDIDATES (whole lines, 95%+ sure, 3+ characters heard)")
whole = collections.Counter(lines)
seen = set()
for full, n in whole.most_common(1500):
    if len(full) < 5:
        continue
    for cut in range(3, len(full)):
        hits = [l for l in starting(full[:cut]) if l != full[:cut]]
        if len(hits) >= 100 and sum(l.startswith(full) for l in hits) / len(hits) >= 0.95:
            if (full[:cut]) not in seen and len(full) - cut >= 1:
                seen.add(full[:cut])
                print(f"{len(hits):6}  {full[:cut]} -> {full}")
            break
