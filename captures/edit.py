import subprocess,sys,os,glob,json
size,lang,theme,out,part=sys.argv[1:6]
a,b=map(int,part.split('/'))
F=sorted(glob.glob('/home/user/ui/s1/files/*.lwflow')); F=[f for i,f in enumerate(F) if i%b==a]
Y={'1366x768':(626,363,510),'1920x1080':(904,519,666)}[size]
s=['sleep:1']
for f in F:
    n=len(json.load(open(f))['body'])
    s+=['file:'+f,'key:ctrl+o','sleep:1.1','click:%d,%d'%(Y[0],Y[1] if n==1 else Y[2]),'move:%d,%d'%((620,690) if size[0]=='1' and size[1]=='3' else (900,985)),'sleep:0.7','shot:edit--'+os.path.basename(f)[4:-7]]
env=dict(os.environ,APP=os.environ.get('APP','/home/user/ui/bin/mk'),GAP='0.15')
os.makedirs(os.path.dirname(out),exist_ok=True)
subprocess.run(['bash','/home/user/ui/drive.sh',out,size,theme,lang]+s,env=env)
