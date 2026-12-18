#!/usr/bin/env python3
"""Measure frozen JS pinned geometry in Rust; never regenerate/modify pins or route them in Rust."""
from pathlib import Path
import hashlib
import json
import sys
import subprocess
import tempfile

EXPECTED_ENGINE = "dcb0155659dc6d945aee2afaea235625f4a5b7098c3dcfdb2e772b2526522f0f"
SOURCE = r'''
const fs=require('node:fs');
const sl=require(process.argv[1]), payload=JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const names=['overlaps','crossings','edgeNode','labelCollisions','nonOrthogonal'];
const selected=payload.map(f=>{
    const l=sl.layout(f.body,{...f.opt,positions:f.positions});
    const ms=sl.metrics(l);
    const raw=names.map(k=>ms[k]);
    if(raw.some((n,i)=>n!==f.baselineJsDefects[names[i]]))throw Error(f.name+' original pinned mismatch');
    return {name:f.name,layout:l, defects:raw};
});
process.stdout.write(JSON.stringify(selected));
'''
MAIN = r'''
#[path="lib.rs"]
mod engine;
use engine::*;
fn measure(case:&str,layout:Layout) {
    let m=metrics::metrics(&layout,None,false);
    println!("{case} [{},{},{},{},{}]",m.overlaps,m.crossings,m.edge_node,m.label_collisions,m.non_orthogonal);
}
'''

def s(txt):
    assert all(ord(c)>=32 for c in txt),txt
    return json.dumps(txt,ensure_ascii=False)+".into()"

def n(x):
    assert isinstance(x,(int,float))
    return repr(float(x))

def r(rect):
    return "Rect{"+",".join(k+":"+n(rect[k]) for k in ("x","y","w","h"))+"}"

def node(item):
    return ("PlacedNode{id:"+s(item["id"])+",role:Role::"+item["role"].title()+",kind:\"action\",label:None,bounds:"+r(item)+",depth:0,block:None}")

def edge(item):
    pts=",".join("Point{x:"+n(x)+",y:"+n(y)+"}" for x,y in item["pts"])
    box="Some("+r(item["labelBox"])+")" if "labelBox" in item else "None"
    return "Edge{id:"+s(item["id"])+",from:"+s(item["from"])+",to:"+s(item["to"])+",kind:\"seq\",label:None,points:vec!["+pts+"],label_box:"+box+"}"

def fixture(value):
    layout=value["layout"]
    return ("measure("+json.dumps(value["name"])+",Layout{direction:Direction::TopToBottom,density:Density::Compact,hierarchical:false,size:Size{w:"+n(layout["width"])+",h:"+n(layout["height"])+"},nodes:vec!["+
        ",".join(node(x) for x in layout["nodes"])+"],edges:vec!["+",".join(edge(x) for x in layout["edges"])+"],scopes:vec![]});")

def cli():
    rustc, lib, engine, pinned = map(lambda s:Path(s).resolve(),sys.argv[1:])
    assert hashlib.sha256(engine.read_bytes()).hexdigest()==EXPECTED_ENGINE
    cases=json.loads(subprocess.check_output(["node","-e",SOURCE,engine,pinned],text=True))
    assert len(cases)==3
    with tempfile.TemporaryDirectory(prefix="l5-b-pins-metrics-") as temp:
        d=Path(temp)
        for f in (lib,lib.with_name("metrics.rs")):
            (d/f.name).write_bytes(f.read_bytes())
        (d/"main.rs").write_text(MAIN+"\nfn main(){\n"+"\n".join(fixture(c) for c in cases)+"\n}\n")
        subprocess.run([rustc,"--edition=2024","-C","opt-level=1",d/"main.rs","-o",d/"run"],check=True)
        log=subprocess.check_output([d/"run"],text=True)
        result={key:json.loads(report) for key,report in (line.split(" ",1) for line in log.splitlines())}
        for f in cases:
            out=result[f["name"]]
            print(f["name"],out,"expected unchanged",f["defects"])
            assert out==f["defects"],f["name"]
        assert any(result[key][2]>0 for key in result), "original N-8 positive RED controls must stay"
    print("exact pinned JS geometry measured in Rust: 3/3; no Rust pin or routing gate claimed")

if __name__=="__main__":
    cli()
