# go.sh <name> steps... : run from order-check at 1366x768, sheet of the shots in order
N=$1; shift; mkdir -p /home/user/ui/s4/$N; rm -f /home/user/ui/s4/$N/*.png
APP=${APP:-/home/user/ui/bin/mw} GAP=0.15 timeout 80 bash /home/user/ui/drive.sh /home/user/ui/s4/$N/ 1366x768 ${TH:-light} ${LA:-en} file:${F:-/home/user/ui/s1/order-check.lwflow} key:ctrl+o sleep:1.6 "$@" 2>&1 | grep -i panic
python3 - $N "$@" <<'P'
import sys,os
from PIL import Image
n=sys.argv[1]; s=[a[5:] for a in sys.argv[2:] if a.startswith('shot:')]
x0=int(os.environ.get('X0','846')); h=int(os.environ.get('H','500')); y0=int(os.environ.get('Y0','40')); w=1366-x0
S=Image.new('RGB',(min(4,len(s))*w,(len(s)+3)//4*h),'white')
for i,f in enumerate(s): S.paste(Image.open(f'/home/user/ui/s4/{n}/-{f}.png').convert('RGB').crop((x0,y0,1366,y0+h)),((i%4)*w,(i//4)*h))
S.save(f'/home/user/ui/s4/{n}.png'); print(S.size)
P
