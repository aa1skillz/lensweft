#!/usr/bin/env python3
"""Compare the pure Rust port with authentic, frozen L0 golden JSON.
Requires pinned Rust and Python stdlib. Does not execute the JS or rewrite goldens.
A temporary Rust adapter projects the synthetic JSON to exact typed inputs.
"""
from pathlib import Path
import json
import subprocess
import tempfile
import sys

RUST_MAIN = r'''
#[path="lib.rs"]
mod engine;
use engine::*;

struct SizedText(bool);
impl TextMeasure for SizedText {
    fn width(&self, value: &str) -> f64 { OracleText.width(value) }
    fn size_of(&self, step: &Step, role: Role, base: Size) -> Option<Size> {
        if !self.0 || !matches!(role,Role::Action|Role::Head) { return None; }
        let hash = step.id.encode_utf16().fold(0u32, |h,c| h.wrapping_mul(31).wrapping_add(c.into()));
        Some(Size {w:base.w+f64::from(hash%5)*28.,h:base.h+f64::from((hash as i32>>3)%3)*12.})
    }
}
fn quoted(s: &str) -> String {
    let mut result = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => result.push_str("\\\""), '\\' => result.push_str("\\\\"),
            c if c < ' ' => result.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}
fn b(r: Rect) -> String { format!("[{},{},{},{}]",r.x,r.y,r.w,r.h) }
fn node(id:&str,label:&str,kind:Kind)->Step {Step{id:id.into(),label:label.into(),kind}}
fn data(body:Vec<Step>){
    for dir in [Direction::TopToBottom,Direction::LeftToRight] {
        for density in [Density::Compact,Density::Normal,Density::Spacious] {
            for hierarchical in [false,true] { for mixed in [false,true] {
                let opts=LayoutOpts{dir,density,hierarchical,..LayoutOpts::default()};
                let l=layout(&body,&opts,&SizedText(mixed));
                let nodes=l.nodes.iter().map(|n|format!("[{},{},{},{},{},{}]",
                    quoted(&n.id),quoted(n.role.name()),n.bounds.x,n.bounds.y,n.bounds.w,n.bounds.h)).collect::<Vec<_>>().join(",");
                let edges=l.edges.iter().map(|e|{
                    let points=e.points.iter().map(|p|format!("[{},{}]",p.x,p.y)).collect::<Vec<_>>().join(",");
                    format!("[{},{},{},{},{},[{}],{}]",quoted(&e.id),quoted(&e.from),quoted(&e.to),
                        quoted(e.kind),e.label.as_deref().map_or_else(||"null".into(),quoted),
                        points,e.label_box.map_or_else(||"null".into(),b))
                }).collect::<Vec<_>>().join(",");
                let scopes=l.scopes.iter().map(|s|format!("[{},{},{},{},{},[{}]]",quoted(&s.id),quoted(s.kind),
                    quoted(&s.label),b(s.bounds),s.depth,s.members.iter().map(|id|quoted(id)).collect::<Vec<_>>().join(",")))
                    .collect::<Vec<_>>().join(",");
                let m = engine::metrics::metrics(&l, Some(Size{w:802.,h:585.}), false);
                let defects=[m.overlaps,m.crossings,m.edge_node,m.label_collisions,m.non_orthogonal];
                println!("[[{nodes}],[{edges}],[{scopes}],{defects:?}]");
            } }
        }
    }
}
'''

def string(s):
    assert isinstance(s,str) and all(ord(c) >= 32 for c in s)
    return json.dumps(s,ensure_ascii=False)

def items(body):
    return "vec!["+",".join(step(n) for n in body)+"]"

def step(n):
    k=n["kind"]
    if k=="if":
        shape="Kind::If{then_body:"+items(n.get("then",[]))+",else_body:"+items(n.get("else",[]))+"}"
    elif k=="switch":
        cases=",".join("Case{id:"+string(c["id"])+".into(),label:"+string(str(c.get("value","Case")))+".into(),body:"+items(c.get("body",[]))+"}" for c in n.get("cases",[]))
        shape="Kind::Switch{cases:vec!["+cases+"],default_body:"+items(n.get("default",[]))+"}"
    elif k in ("while","for_each"):
        shape="Kind::"+("While" if k=="while" else "ForEach")+"("+items(n.get("body",[]))+")"
    elif k=="try":
        shape="Kind::Try{body:"+items(n.get("body",[]))+",catch:"+items(n.get("catch",[]))+",finally:"+items(n.get("finally",[]))+"}"
    else:
        assert k in ("action","call"),k
        shape="Kind::"+k.title()
    return "node("+string(n["id"])+","+string(n.get("label") or n.get("actionId") or k)+","+shape+")"

def as_box(record):
    return [record[k] for k in ["x","y","w","h"]]

def expected(config):
    l=config["expected"]
    return [l["nodes"],
        [[e["id"],e["from"],e["to"],e["kind"],e["label"],e["pts"],as_box(e["labelBox"]) if "labelBox" in e else None] for e in l["edges"]],
        [[s["id"],s["kind"],s["label"],as_box(s),s["depth"],s["members"]] for s in l["scopes"]],
        [config["defects"][key] for key in ("overlaps","crossings","edgeNode","labelCollisions","nonOrthogonal")]]

def first_diff(want,got,path="value"):
    if type(want)==list and type(got)==list:
        if len(want)!=len(got):
            return f"{path}: count {len(want)} != {len(got)}"
        for i,(w,g) in enumerate(zip(want,got)):
            if w!=g:
                return first_diff(w,g,f"{path}/{i}")
    return f"{path}: {want!r} != {got!r}"

def cli():
    if len(sys.argv)!=4:
        raise SystemExit("usage: verify.py <pinned-rustc> <module lib.rs> <L0 fixtures directory>")
    rustc=Path(sys.argv[1]).resolve()
    source=Path(sys.argv[2]).resolve()
    fixture_dir=Path(sys.argv[3]).resolve()
    paths=sorted(fixture_dir.glob("*.json"))
    assert len(paths)==12
    fixtures=[json.loads(f.read_bytes()) for f in paths]
    with tempfile.TemporaryDirectory(prefix="r3-flow-golden-") as dirname:
        d=Path(dirname)
        (d/"lib.rs").write_bytes(source.read_bytes())
        (d/"metrics.rs").write_bytes(source.with_name("metrics.rs").read_bytes())
        adapter=RUST_MAIN+"\nfn main(){\n"+"\n".join("data("+items(f["body"])+");" for f in fixtures)+"\n}\n"
        (d/"adapter.rs").write_text(adapter,encoding="utf-8")
        subprocess.run([rustc,"--edition=2024","--test","-D","warnings",source,"-o",d/"unit"],check=True)
        subprocess.run([d/"unit"],check=True)
        subprocess.run([rustc,"--edition=2024","-C","opt-level=1",d/"adapter.rs","-o",d/"adapter"],check=True)
        done=subprocess.run([d/"adapter"],check=True,capture_output=True,text=True,encoding="utf-8")
        outputs=iter(done.stdout.splitlines())
        wanted_count=equal_count=0
        failures=[]
        for f in fixtures:
            equal=0
            for cfg in f["configurations"]:
                wanted_count+=1
                got=json.loads(next(outputs))
                want=expected(cfg)
                if want!=got:
                    failures.append((f["name"],cfg["options"],cfg["sizeMode"],first_diff(want,got)))
                else:
                    equal+=1
            equal_count+=equal
            print(f["name"],f["stepCount"],f"{equal}/{len(f['configurations'])}",flush=True)
        assert next(outputs,None) is None, "unexpected extra Rust layouts"
        for line in failures[:20]:
            print("DIFF",*line)
        print(f"exact nodes, edges, scopes and 5 spatial defects: {equal_count}/{wanted_count}")
        assert wanted_count==288 and equal_count==288

if __name__=="__main__":
    cli()
