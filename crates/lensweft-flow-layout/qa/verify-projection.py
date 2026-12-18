#!/usr/bin/env python3
"""Prove the typed projection consumer uses actual pinned and repaired geometry.
Original exact inputs only; this is not a substitute for the original N-8 gate."""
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
    use projection::{ProjectionMode,SmartSelection,project};
    use smart::Lock;
    let opts=LayoutOpts{density:Density::Compact,..LayoutOpts::default()};
    let view=Size{w:1170.,h:720.};
    let before=body.clone();
    let explicit=project(&body,&opts,&OracleText,&positions,ProjectionMode::Selected{viewport:Some(view)}).unwrap();
    let locked=Lock{direction:Some(Direction::TopToBottom),density:Some(Density::Compact)};
    let adaptive=project(&body,&opts,&OracleText,&positions,ProjectionMode::Smart{
        viewport:view,identity:"authored exact flow",locked,previous:None,force:false
    }).unwrap();
    let Some(SmartSelection::Ranked{ref state,ref choice})=adaptive.smart else {panic!("a cold Smart entry ranks")};
    let reused=project(&body,&opts,&OracleText,&positions,ProjectionMode::Smart{
        viewport:Size{w:1200.,h:720.},identity:"authored exact flow",locked,previous:Some(state),force:false
    }).unwrap();
    assert_eq!(body,before);
    assert_eq!(adaptive.arrangement(),choice.selected);
    assert_eq!(adaptive.final_metrics.edge_node,0);
    assert_eq!(adaptive.final_metrics,explicit.final_metrics);
    assert!(adaptive.final_metrics.view.is_some());
    assert_eq!(explicit.smart,None);
    assert_eq!(explicit.geometry,adaptive.geometry);
    assert_eq!(explicit.geometry,reused.geometry);
    assert_eq!(explicit.route_repair,reused.route_repair);
    assert!(matches!(reused.smart,Some(SmartSelection::Reused{..})));
    assert_eq!(reused.final_metrics.edge_node,0);
    assert_eq!(explicit.geometry.pinned.len(),3);
    assert_eq!(reused.route_repair.unresolved.len(),0);
    assert_eq!(reused.smart.as_ref().unwrap().state().evaluated_view(),view);
    let m=adaptive.final_metrics;
    println!("[[{},{},{},{},{}],[{}]]",m.overlaps,m.crossings,m.edge_node,m.label_collisions,m.non_orthogonal,
        reused.route_repair.repaired.iter().map(|id|quoted(id)).collect::<Vec<_>>().join(","));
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
        subprocess.run([d/"unit","projection::"],check=True)
        (d/"main.rs").write_text(MAIN+"\nfn main(){\n"+"\n".join(map(pin_input,originals))+"\n}\n")
        subprocess.run([rustc,"--edition=2024","-C","opt-level=1",d/"main.rs","-o",d/"adapter"],check=True)
        results=[json.loads(ln) for ln in subprocess.check_output([d/"adapter"],text=True).splitlines()]
        assert len(results)==3
        expected_wires={"mixed-50":["e6"],"nested-100":["e78","e169"],"stress-200":["e4"]}
        for f,(got,actual_wires) in zip(originals,results):
            orig=f["expected"][-1]
            need=orig[:2]+[0]+orig[3:]
            assert need==got,(f["name"],first_diff(need,got))
            assert actual_wires==expected_wires[f["name"]],(f["name"],actual_wires)
            print(f["name"],"explicit == fixed-authorized Smart == reused rank geometry",got,actual_wires)
    print("Typed projection with real N-8 inputs: 3/3, correct route and cache dispositions; unchanged authored AST")

if __name__=="__main__":
    cli()
