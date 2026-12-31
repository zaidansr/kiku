import json,sys,unicodedata,random,statistics as st
sys.stdout.reconfigure(encoding='utf8')
# score.py <refs.json> <results.jsonl>...; the first config is the baseline.
refs=json.load(open(sys.argv[1],encoding='utf8'))
def norm(s): return ''.join(c for c in unicodedata.normalize('NFKC',s).lower() if unicodedata.category(c)[0] in 'LN')
def ed(a,b):
    p=list(range(len(b)+1))
    for i,x in enumerate(a,1):
        q=[i]
        for j,y in enumerate(b,1): q.append(min(p[j]+1,q[-1]+1,p[j-1]+(x!=y)))
        p=q
    return p[-1]
rows=[json.loads(l) for f in sys.argv[2:] for l in open(f,encoding='utf8')]
cfg={}
for r in rows: cfg.setdefault(r['config'],{}).setdefault(r['file'].split('/')[-1],[]).append(r)
base=None
for name,files in cfg.items():
    e={}
    for f,rs in files.items():
        ref,tune=refs[f]; h=norm(''.join(r['text'] for r in rs if r['end'])); n=norm(ref)
        e[f]=(ed(n,h),len(n),tune)
    cer=lambda sel:100*sum(v[0] for v in sel)/max(1,sum(v[1] for v in sel))
    vals=list(e.values()); fin=sorted(r['us']/1000 for rs in files.values() for r in rs if r['end']); dr=sorted(r['us']/1000 for rs in files.values() for r in rs if not r['end'])
    empt=sum(1 for rs in files.values() for r in rs if r['end'] and not r['text'])
    line=f"{name:14} CER {cer(vals):6.2f} tune {cer([v for v in vals if v[2]]):6.2f} held {cer([v for v in vals if not v[2]]):6.2f} finals {len(fin)} empty {empt} ms p50 {st.median(fin):.0f} p95 {fin[int(len(fin)*.95)]:.0f}"
    if dr: line+=f" drafts p50 {st.median(dr):.0f} p95 {dr[int(len(dr)*.95)]:.0f}"
    if base is None: base=e
    else:
        k=[f for f in e if f in base]; random.seed(1); d=[]
        for _ in range(1000):
            s=random.choices(k,k=len(k)); d.append(100*(sum(e[f][0]-base[f][0] for f in s))/sum(e[f][1] for f in s))
        d.sort(); line+=f" Δ[{d[25]:+.2f},{d[975]:+.2f}]"
    print(line)
