"""Independently check the finite relation/trust mapping and replay its Boolean encoding."""
import csv,hashlib,json,sys
from pathlib import Path
import tarskian as t
p=Path(sys.argv[1])
def ck(b):
    if not b: raise ValueError("invalid verdict receipt")
rows=list(csv.reader(p.open()))
expected_ids={(i,j,k,s,d,c) for i in range(10) for j in range(10) for k in range(10) for s in range(2) for d in range(2) for c in range(2)}
got=set();a_vals=[];b_vals=[];outputs=[]
def valid(i):return 3<=i<=7
for row in rows:
    i,j,k,s,d,c,code=map(int,row[:7])
    key=(i,j,k,s,d,c);ck(key in expected_ids and key not in got);got.add(key)
    ck(code==2*s+d)
    a_vals.append(s);b_vals.append(d);outputs.append(code)
    r="undetermined" if not (valid(i) and valid(j) and valid(k) and i>=k and j>=k) else ["divergent","decl_exceeds","decl_specialises","equivalent"][code]
    rung="warrant:entailed" if r=="equivalent" or (r=="decl_specialises" and c==1) else "warrant:targeted"
    defect={"divergent":"unsupported","decl_exceeds":"overclaimed","decl_specialises":"understated" if c==0 else ""}.get(r,"")
    ck(row[7:]==[r,rung,defect])
ck(got==expected_ids)
ck(t.abi_version()==1 and t.backend_flags()==0)
ctx=t.context_new();N=len(rows);a,b,o=(t.alloc(ctx,N) for _ in range(3));prog=t.program_new(ctx)
ck(all((ctx,a,b,o,prog)))
for op,arg in ((1,0),(3,2),(5,0),(2,0),(4,0)):ck(t.program_push(ctx,prog,op,arg)==0)
ck(t.program_seal(ctx,prog)==0)
for i,(x,y) in enumerate(zip(a_vals,b_vals)):ck(t.set(ctx,a,i,x)==t.set(ctx,b,i,y)==0)
ck(t.wait(ctx,t.submit(ctx,prog,a,b,o))==0)
for i,y in enumerate(outputs):ck(t.get(ctx,o,i)==y)
for h in (a,b,o):ck(t.free(ctx,h)==0)
ck(t.program_drop(ctx,prog)==t.context_drop(ctx)==0)
print(json.dumps(dict(schema="proofsense-verdict-certificate-v1",receipt_sha256=hashlib.sha256(p.read_bytes()).hexdigest(),finite_cases=N,tarskian_checked_lanes=N,scope="Finite native verdict mapping and Boolean arithmetic only; no verification of model-judged entailment."),indent=2))
