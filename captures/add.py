import subprocess,sys,os
size,lang,theme,out,part=sys.argv[1:6]
a,b=map(int,part.split('/'))
L=open('/home/user/ui/s1/files/listed.txt').read().split()
L=[x for i,x in enumerate(L) if i%b==a]
W8=os.environ.get('W8','0.6')
W,H=map(int,size.split('x'))
s=['file:/home/user/ui/s1/order-check.lwflow','key:ctrl+o','sleep:2']
if len(sys.argv)>6: s+=sys.argv[6].split('|')
if len(sys.argv)>7: L=sys.argv[7].split(',')
for x in L:
    s+=['key:a','sleep:'+W8,'type:'+x,'sleep:0.6','key:Return','sleep:0.6','shot:add--'+x,'key:Escape','sleep:0.2','key:Escape','sleep:0.2']
    if x.startswith('control.'): s+=['key:ctrl+z','sleep:0.4']
env=dict(os.environ,APP=os.environ.get('APP','/home/user/ui/bin/mk'),GAP='0.15')
os.makedirs(os.path.dirname(out),exist_ok=True)
subprocess.run(['bash','/home/user/ui/drive.sh',out,size,theme,lang]+s,env=env)
