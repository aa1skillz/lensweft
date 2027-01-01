import subprocess,sys,os
size,lang,theme,out=sys.argv[1:5]
W,H=map(int,size.split('x'))
cx=(256+W-376)//2
R=lambda x,y:'sh:xdotool mousemove %d %d click 3'%(x,y)
esc=['key:Escape','sleep:0.3']
s=['file:/home/user/ui/s1/order-check.lwflow','key:ctrl+o','sleep:2','shot:m00-start']
def shot(n,*steps,end=esc):
    global s
    s+=list(steps)+['sleep:0.6','shot:'+n]+list(end)
shot('m01-workflow','click:182,24')
shot('m02-run','click:%d,24'%(W-20))
shot('m03-filter','click:228,116')
Y1=282 if W==1920 else 168
c1=(cx,Y1)
s+=['click:%d,%d'%c1,'sleep:0.6']
shot('m04-step-menu',R(cx+60,Y1))
shot('m05-panel-menu','click:%d,70'%(W-66))
shot('m06-canvas-menu',R(cx-300,150) )
shot('m07-zoom','click:%d,%d'%(W-431,H-28))
shot('m08-commands','key:ctrl+k')
s+=['click:%d,%d'%(cx-300,150)]
shot('m09-add-search','key:a')
shot('m10-data','click:152,70',end=['click:86,70'])
shot('m11-steps','click:%d,24'%(W//2+58),end=[])
shot('m12-steps-chosen','click:%d,200'%(cx),end=[])
env=dict(os.environ,APP=os.environ.get('APP','/home/user/ui/bin/mk'),GAP='0.2')
os.makedirs(os.path.dirname(out),exist_ok=True)
subprocess.run(['bash','/home/user/ui/drive.sh',out,size,theme,lang]+s,env=env)
