from pathlib import Path
import csv,json,argparse
p=argparse.ArgumentParser();p.add_argument('--out',type=Path,required=True);args=p.parse_args();args.out.mkdir(parents=True,exist_ok=False)
for n in (100,500,2000):
 w={'schema_version':1,'workflow_id':f'stress_{n}','name':f'Stress {n}','revision':0,'variables':[],'resources':[],'subflows':[],'body':[{'id':f'a{i:05d}','kind':'action','action':'system.log','version':1,'inputs':{'message':{'kind':'literal','value':{'type':'Text','value':f'Fixture {i}'}}},'outputs':{}} for i in range(n)],'layout':{'positions':{},'orientation':'vertical','preset':'structured'}};(args.out/f'workflow-{n}.lwflow').write_text(json.dumps(w,separators=(',',':'))+'\n')
with (args.out/'table-100000.csv').open('w',newline='',encoding='utf-8') as f:
 writer=csv.writer(f);writer.writerow(['employee_id','department','start_month','amount']);writer.writerows((f'{i:08d}',['Finance','HR','Operations'][i%3],'01/2026',f'{i%10000}.50') for i in range(100000))
with (args.out/'events-100000.jsonl').open('w') as f:
 for i in range(100000):f.write(json.dumps({'seq':i+1,'run_id':'stress_run','node_id':f'a{i%500:05d}','iteration':i//500,'attempt':1,'duration_ms':i%40+1,'state':'failed' if i%1000==999 else 'succeeded'},separators=(',',':'))+'\n')
print('Generated 100/500/2000 action inputs, 100000 data rows and 100000 event rows. No benchmark claimed.')
