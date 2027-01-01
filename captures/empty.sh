# size lang theme out
S=$1; W=${S%x*}; H=${S#*x}
APP=/home/user/ui/bin/mm GAP=0.15 timeout 80 bash /home/user/ui/drive.sh /home/user/ui/s5/$4/ $S $3 $2 sleep:0.5 shot:a-home key:ctrl+n sleep:1.2 shot:b-empty key:Escape key:a sleep:0.6 shot:c-empty-a key:Escape file:/home/user/ui/s1/order-check.lwflow key:ctrl+o sleep:1.6 key:F5 sleep:2.5 shot:d-run sleep:0.2 key:Escape sleep:0.5 shot:e-closed 2>&1 | grep -i panic
