#!/usr/bin/env python3
"""Compare pure Rust Smart choice against 108 new configurations of the unchanged r3-3 oracle."""
from pathlib import Path
import hashlib
import json
import subprocess
import tempfile
import sys

sys.dont_write_bytecode = True
from verify import items
ENGINE = "dcb0155659dc6d945aee2afaea235625f4a5b7098c3dcfdb2e772b2526522f0f"
FIXTURES = "abf73f510670dfc4efac3cf5c48f1a949fedbca7bd2fbca0247fe01e1d84c641"
JS = r'''
const sl=require(process.argv[1]),{F}=require(process.argv[2]);
const sizes=(n,role,base)=>{
    if(role!=='action'&&role!=='head')return base;
    let h=0; for(const c of n.id)h=(h*31+c.charCodeAt(0))>>>0;
    return {w:base.w+(h%5)*28,h:base.h+((h>>3)%3)*12};
};
const all=[];
for(const [name,fn] of Object.entries(F)){
    const body=fn(),cases=[];
    for(const view of [{w:352,h:320},{w:802,h:585},{w:1440,h:900}]){
        const best=sl.choose(body,view);
        const previous=best.candidates.find((c,i)=>i&&c.score<=best.candidates[0].score*1.15+0.02)
          ||best.candidates.at(-1);
        for(const [mode,options,prev] of [
          ['auto',{},null],['previous',{},previous],
          ['locked',{dir:'LR',density:'spacious',sizeOf:sizes},previous]
        ]){
            const x=sl.choose(body,view,options,prev);
            cases.push({view,mode,prev:prev&&{dir:prev.dir,density:prev.density},
              expected:[x.dir,x.density,x.kept,x.candidates.map(c=>[c.dir,c.density,c.score,
                c.metrics.overlaps+c.metrics.crossings+c.metrics.edgeNode+c.metrics.labelCollisions])]});
        }
    }
    all.push({name,body,cases});
}
process.stdout.write(JSON.stringify(all));
'''
RUST = r'''
#[path="lib.rs"]
mod engine;
use engine::*;
use engine::smart::*;
fn node(id:&str,label:&str,kind:Kind)->Step {Step{id:id.into(),label:label.into(),kind}}
struct SizedText(bool);
impl TextMeasure for SizedText {
    fn width(&self,value:&str)->f64 {OracleText.width(value)}
    fn size_of(&self,step:&Step,role:Role,base:Size)->Option<Size> {
        if !self.0 || !matches!(role,Role::Action|Role::Head) {return None;}
        let hash=step.id.encode_utf16().fold(0u32,|h,c|h.wrapping_mul(31).wrapping_add(c.into()));
        Some(Size{w:base.w+f64::from(hash%5)*28.,h:base.h+f64::from((hash as i32>>3)%3)*12.})
    }
}
fn d(v:Direction)->&'static str {if v==Direction::TopToBottom{"TB"}else{"LR"}}
fn z(v:Density)->&'static str {match v{Density::Compact=>"compact",Density::Normal=>"normal",Density::Spacious=>"spacious"}}
fn run(body:&[Step],view:Size,locked:bool,prev:Option<Arrangement>){
   let lock=if locked{Lock{direction:Some(Direction::LeftToRight),density:Some(Density::Spacious)}}else{Lock::default()};
   let r=choose(body,view,&LayoutOpts::default(),lock,prev,&SizedText(locked));
   assert!(r.candidates.iter().any(|c|c.verified&&c.arrangement==r.selected));
   let candidates=r.candidates.iter().map(|r|{let m=r.metrics;format!("[\"{}\",\"{}\",{},{}]",d(r.arrangement.direction),z(r.arrangement.density),r.score.total(),m.overlaps+m.crossings+m.edge_node+m.label_collisions)}).collect::<Vec<_>>().join(",");
   println!("[\"{}\",\"{}\",{},[{}]]",d(r.selected.direction),z(r.selected.density),r.kept,candidates);
}
'''

def previous(p):
    if p is None:
        return "None"
    d={"TB":"TopToBottom","LR":"LeftToRight"}[p["dir"]]
    return f"Some(Arrangement{{direction:Direction::{d},density:Density::{p['density'].title()}}})"

def cli():
    rustc,lib,engine,fixtures=map(lambda x:Path(x).resolve(),sys.argv[1:])
    assert hashlib.sha256(engine.read_bytes()).hexdigest()==ENGINE
    assert hashlib.sha256(fixtures.read_bytes()).hexdigest()==FIXTURES
    cases=json.loads(subprocess.check_output(["node","-e",JS,engine,fixtures],text=True))
    with tempfile.TemporaryDirectory(prefix="r3-smart-choice-") as temp:
        p=Path(temp)
        for path in [lib,lib.with_name("metrics.rs"),lib.with_name("smart.rs")]:
            (p/path.name).write_bytes(path.read_bytes())
        adapter=RUST+"\nfn main(){\n"
        for f in cases:
            adapter+="let body="+items(f["body"])+";\n"
            for c in f["cases"]:
                view=c["view"]
                adapter+="run(&body,Size{w:"+str(view["w"])+".,h:"+str(view["h"])+".},"+str(c["mode"]=="locked").lower()+","+previous(c["prev"])+");\n"
        (p/"main.rs").write_text(adapter+"}\n",encoding="utf-8")
        subprocess.run([rustc,"--edition=2024","--test","-D","warnings",lib,"-o",p/"unit"],check=True)
        subprocess.run([p/"unit"],check=True)
        subprocess.run([rustc,"--edition=2024","-C","opt-level=1",p/"main.rs","-o",p/"check"],check=True)
        raw=subprocess.check_output([p/"check"],text=True).splitlines()
    total=equal=seen=kept=0
    mismatches=[]
    for f in cases:
        good=0
        for c in f["cases"]:
            actual=json.loads(raw[seen]);seen+=1
            wanted=c["expected"]
            if actual==wanted:good+=1
            else:mismatches.append((f["name"],c["mode"],c["view"],wanted,actual))
            kept+=actual[2]
        print(f["name"],f"{good}/{len(f['cases'])}")
        total+=len(f["cases"]);equal+=good
    for line in mismatches[:16]:
        print("DIFF",*line)
    print(f"Smart selected arrangement, retention, complete rank, 4-place scores and defects {equal}/{total}; retained cases {kept}")
    assert total==len(raw)==108 and equal==total and kept>0

if __name__=="__main__":
    cli()
