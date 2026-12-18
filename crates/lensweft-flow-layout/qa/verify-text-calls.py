from pathlib import Path
import hashlib,json,sys,tempfile,subprocess
sys.path.insert(0,'qa')
from verify import items
src=Path('src').resolve(); corpus=Path(sys.argv[2]); rustc=sys.argv[1]
expected={'stress-200':'9a2190526f3c76c2cc7a92a96695c42ce3b8c18afdf4d71f236460caa85fd58b','scale-1000':'30e952220e61b155a83da6317f6e36266173edd690ea697d4606ca57f2c035ef'}
assert all(hashlib.sha256((corpus/f'{name}.json').read_bytes()).hexdigest()==digest for name,digest in expected.items())
main=r'''
#[path="lib.rs"] mod engine;
use engine::*; use std::{cell::Cell,collections::BTreeMap};
#[derive(Default)] struct Instrument {w:Cell<usize>,s:Cell<usize>,b:Cell<usize>}
impl Instrument {fn reads(&self)->[usize;3]{[self.w.get(),self.s.get(),self.b.get()]}}
impl TextMeasure for Instrument {
 fn width(&self,l:&str)->f64{self.w.set(self.w.get()+1);OracleText.width(l)}
 fn size_of(&self,_:&Step,_:Role,_:Size)->Option<Size>{self.s.set(self.s.get()+1);None}
 fn branch_label(&self,_:&Step,_:&str,value:&str)->String{self.b.set(self.b.get()+1);value.into()}
}
fn node(id:&str,label:&str,kind:Kind)->Step{Step{id:id.into(),label:label.into(),kind}}
fn probe(name:&str, body:Vec<Step>){
 let opts=LayoutOpts::default();let view=Size{w:1170.,h:720.};let lock=smart::Lock::default();
 let rank=Instrument::default();let choice=smart::choose(&body,view,&opts,lock,None,&rank);
 let only=Instrument::default();let layout=layout(&body,&LayoutOpts{dir:choice.selected.direction,density:choice.selected.density,..opts.clone()},&only);
 let all=Instrument::default();let actual=projection::project(&body,&opts,&all,&BTreeMap::new(),projection::ProjectionMode::Smart{viewport:view,identity:name,locked:lock,previous:None,force:false}).unwrap();
 assert_eq!(actual.arrangement(),choice.selected); assert_eq!(actual.geometry.layout,layout);
 let state=actual.smart.as_ref().unwrap().state();
 let reuse=Instrument::default();let again=projection::project(&body,&opts,&reuse,&BTreeMap::new(),projection::ProjectionMode::Smart{viewport:Size{w:1190.,h:720.},identity:name,locked:lock,previous:Some(state),force:false}).unwrap();
 assert!(matches!(again.smart,Some(projection::SmartSelection::Reused{..})));
 assert_eq!(again.geometry.layout,layout);
 let [r,o,a,u]=[rank.reads(),only.reads(),all.reads(),reuse.reads()];
 println!("{name}: [width,measure,branch] choose={r:?} winning_layout={o:?} cold_project={a:?} reused_rank_project={u:?}");
 assert!(o[1]>0); assert_eq!(r,std::array::from_fn(|i|4*o[i])); assert_eq!(a,r); assert_eq!(u,o);
}'''
with tempfile.TemporaryDirectory(prefix='l5f-read-count-') as td:
 d=Path(td)
 for p in src.glob('*.rs'): (d/p.name).write_bytes(p.read_bytes())
 cases=['stress-200','scale-1000']; calls='\n'.join(f'probe("{n}",{items(json.loads((corpus/f"{n}.json").read_text())["body"])});' for n in cases)
 (d/'main.rs').write_text(main+'\nfn main(){\n'+calls+'\n}\n')
 subprocess.run([rustc,'--edition=2024','-A','dead_code','-C','opt-level=1',d/'main.rs','-o',d/'probe'],check=True)
 subprocess.run([d/'probe'],check=True)
