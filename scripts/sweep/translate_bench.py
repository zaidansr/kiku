"""translate_bench.py <refs.json> <name=exe>...: speed and output parity.

Versions run in rotating order on the same sentences, so drift on a shared
machine affects all of them. The first version is the baseline.
"""
import json, os, statistics, struct, subprocess, sys, time

LINES = """あんたたち何してるの？ 今日はとてもいい天気ですね。 私は日本語を勉強しています。 明日学校に行きます。 ありがとう！
この電車はどこに行くの？ ここで待っていてください。 彼は駅まで走った。 昨日の夜は何を食べたの？ 一緒に帰ろう。 君のことが好きです。
それ絶対に通さないでください 分かりません。 先週の土曜日に本を買いました。 これを見て！ 誰にも言わないでね。 彼女は友達と映画を見た。
どうしてそんなことを言うの？ 僕もそう思うよ。 すみません、道を教えてください。 猫は窓のそばで眠っています。 本当ですか？ 心配しないで。
もうすぐ雨が降りそうです。 それは私の傘です。 仕事が終わったら電話します。 どこにいるの？""".split()
refs = json.load(open(sys.argv[1], encoding="utf8"))
LINES += sorted({r[0] for r in refs.values() if len(r[0]) < 60})[:40]


class Engine:
    def __init__(self, exe):
        self.p = subprocess.Popen([os.path.abspath(exe)], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def ask(self, i, words):
        body = json.dumps({"id": i, "words": words}).encode()
        start = time.perf_counter()
        self.p.stdin.write(struct.pack("<I", len(body)) + body)
        self.p.stdin.flush()
        size = struct.unpack("<I", self.p.stdout.read(4))[0]
        parts = json.loads(self.p.stdout.read(size))["parts"]
        return (time.perf_counter() - start) * 1000, parts


engines = {}
for arg in sys.argv[2:]:
    name, exe = arg.split("=", 1)
    engines[name] = Engine(exe)
names = list(engines)
times = {n: [[] for _ in LINES] for n in names}
text = {n: {} for n in names}
colors = {n: {} for n in names}
for r in range(9):
    order = names[r % len(names):] + names[:r % len(names)]
    for i, line in enumerate(LINES):
        for n in order:
            ms, parts = engines[n].ask(i, [line])
            text[n][i] = parts
            if r:  # the first round warms up
                times[n][i].append(ms)
for n in names:
    if n != "lean":
        for i, line in enumerate(LINES):
            colors[n][i] = engines[n].ask(i, list(line))[1]
base = names[0]
for n in names:
    med = sorted(statistics.median(t) for t in times[n])
    ratio = statistics.median(
        statistics.median(a) / statistics.median(b) for a, b in zip(times[n], times[base])
    )
    same = sum(text[n][i] == text[base][i] for i in range(len(LINES)))
    line = f"{n:10} median {med[len(med)//2]:6.1f} ms  p95 {med[int(len(med)*.95)]:6.1f} ms  vs {base} x{ratio:.3f}  same text {same}/{len(LINES)}"
    if n != "lean":
        line += f"  same colours {sum(colors[n][i] == colors[base][i] for i in range(len(LINES)))}/{len(LINES)}"
    print(line)
