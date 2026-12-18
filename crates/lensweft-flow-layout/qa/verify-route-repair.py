#!/usr/bin/env python3
"""Compare bounded pure-Rust N-8 routing to the original JS pin failure controls.
Verify actual corrected routes, retained defects and untouched layout identity."""
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import sys
from verify import items, string, first_diff

ENGINE_HASH="dcb0155659dc6d945aee2afaea235625f4a5b7098c3dcfdb2e772b2526522f0f"
PINS_HASH="b96e2a6e96741393d86934409aff4312697214c73d70f2a104df911022a6da83"
JS = r'''
const fs=require('node:fs'), sl=require(process.argv[1]);
const names=['overlaps','crossings','edgeNode','labelCollisions','nonOrthogonal'];
const rows=JSON.parse(fs.readFileSync(process.argv[2],'utf8')).map(f=>{
  const l=sl.layout(f.body,{...f.opt,positions:f.positions}), ms=sl.metrics(l),
    defects=names.map(n=>ms[n]), box=r=>[r.x,r.y,r.w,r.h];
  for (let i=0;i<names.length;i++) if (defects[i]!==f.baselineJsDefects[names[i]]) throw Error(f.name);
  const fixed=n=>l.nodes.filter(n).map(n=>n.id).sort(), edges=l.edges.filter(e=>e.rerouted).map(e=>e.id).sort();
  return { ...f, expected:[
    l.nodes.map(n=>[n.id,n.role,...box(n)]),
    l.edges.map(e=>[e.id,e.from,e.to,e.kind,e.label??null,e.pts,e.labelBox?box(e.labelBox):null]),
    l.scopes.map(s=>[s.id,s.kind,s.label,box(s),s.depth,s.members]),
    [l.width,l.height], fixed(n=>n.fixed), fixed(n=>n.pinned), edges, defects,
  ] };
});
process.stdout.write(JSON.stringify(rows));
'''
MAIN = r'''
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

fn pin(body:Vec<Step>,positions:std::collections::BTreeMap<String,pinned::FixedPosition>){
    let opts=LayoutOpts{density:Density::Compact,..LayoutOpts::default()};
    let original=layout(&body,&opts,&OracleText);
    let fixed=pinned::apply_fixed(original,&positions);
    let prior=fixed.clone();
    let mut changed=fixed;
    let report=routing::repair_obstructed_wires(&mut changed);
    let mut again=prior.clone();
    let repeat=routing::repair_obstructed_wires(&mut again);
    assert_eq!(report,repeat);
    assert_eq!(changed,again);
    assert_eq!(prior.fixed,changed.fixed);
    assert_eq!(prior.pinned,changed.pinned);
    assert_eq!(prior.origin_shift,changed.origin_shift);
    assert_eq!(prior.rerouted,changed.rerouted);
    assert_eq!(prior.layout.nodes,changed.layout.nodes);
    assert_eq!(prior.layout.scopes,changed.layout.scopes);
    assert_eq!(prior.layout.edges.len(),changed.layout.edges.len());
    assert!(!report.reached_search_limit);
    assert!(report.unresolved.is_empty());
    let directions=|a:Point,b:Point| ((a.x-b.x).signum(),(a.y-b.y).signum());
    let mut changed_edges=Vec::new();
    for (a,b) in prior.layout.edges.iter().zip(&changed.layout.edges) {
        assert_eq!((&a.id,&a.from,&a.to,a.kind,&a.label,a.label_box),
                   (&b.id,&b.from,&b.to,b.kind,&b.label,b.label_box));
        if a.points!=b.points {
            assert_eq!(a.points.first(),b.points.first());
            assert_eq!(a.points.last(),b.points.last());
            assert_eq!(directions(a.points[0],a.points[1]),directions(b.points[0],b.points[1]));
            let (al,bl)=(a.points.len()-1,b.points.len()-1);
            assert_eq!(directions(a.points[al],a.points[al-1]),directions(b.points[bl],b.points[bl-1]));
            changed_edges.push(a.id.clone());
        }
    }
    assert_eq!(changed_edges,report.repaired);
    assert!(!changed_edges.is_empty());
    assert!(changed.layout.edges.iter().flat_map(|e|e.points.iter()).all(|p|p.x<=changed.layout.size.w&&p.y<=changed.layout.size.h));
    let prior_m=metrics::metrics(&prior.layout,None,false);
    let after=metrics::metrics(&changed.layout,None,false);
    println!("[[{}, {}, {}, {}, {}],[{}, {}, {}, {}, {}],[{}]]",
        prior_m.overlaps,prior_m.crossings,prior_m.edge_node,prior_m.label_collisions,prior_m.non_orthogonal,
        after.overlaps,after.crossings,after.edge_node,after.label_collisions,after.non_orthogonal,
        changed_edges.iter().map(|s|quoted(s)).collect::<Vec<_>>().join(","));
}
'''

def pin_input(f):
    positions=[]
    for sid, fields in f["positions"].items():
        x,y=float(fields["x"]),float(fields["y"])
        positions.append(f'({string(sid)}.into(),pinned::FixedPosition{{point:Point{{x:{x},y:{y}}},pinned:{str(fields["pinned"]).lower()}}})')
    return "pin("+items(f["body"])+",std::collections::BTreeMap::from(["+",".join(positions)+"]));"

def cli():
    rustc,lib,engine,pins=map(lambda s:Path(s).resolve(),sys.argv[1:])
    assert hashlib.sha256(engine.read_bytes()).hexdigest()==ENGINE_HASH
    assert hashlib.sha256(pins.read_bytes()).hexdigest()==PINS_HASH
    originals=json.loads(subprocess.check_output(["node","-e",JS,engine,pins],text=True))
    assert len(originals)==3
    with tempfile.TemporaryDirectory(prefix="l5-pinned-r3-baseline-") as tmp:
        d=Path(tmp)
        for file in lib.parent.glob("*.rs"):
            (d/file.name).write_bytes(file.read_bytes())
        subprocess.run([rustc,"--edition=2024","--test","-D","warnings",lib,"-o",d/"unit"],check=True)
        subprocess.run([d/"unit"],check=True)
        (d/"main.rs").write_text(MAIN+"\nfn main(){\n"+"\n".join(map(pin_input,originals))+"\n}\n")
        subprocess.run([rustc,"--edition=2024","-C","opt-level=1",d/"main.rs","-o",d/"adapter"],check=True)
        results=[json.loads(ln) for ln in subprocess.check_output([d/"adapter"],text=True).splitlines()]
        assert len(results)==3
        expected_routes={
            "mixed-50":["e6"],
            "nested-100":["e78","e169"],
            "stress-200":["e4"],
        }
        for f,(before,after,changed) in zip(originals,results):
            want=f["expected"][-1]
            assert want==before,(f["name"],first_diff(want,before))
            assert after==want[:2]+[0]+want[3:],(f["name"],before,after)
            assert changed==expected_routes[f["name"]],(f["name"],changed)
            print(f["name"],before,"->",after,changed)
        assert sum(b[2] for b,_,_ in results)==5
    print("Exact original N-8 controlled scenarios: 3/3, five wire/node intersections removed across four wires. Other defects remain unchanged, not waived.")

if __name__=="__main__":
    cli()
