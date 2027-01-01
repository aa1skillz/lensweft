#!/bin/bash
# drive.sh outprefix WxH theme locale step...
O=$1; S=$2; T=$3; L=$4; shift 4
D=$(mktemp -d /home/user/ui/run.XXXX); mkdir -p $D/Lensweft
[ -n "$SEED" ] && cp $SEED/* $D/Lensweft/ 2>/dev/null
echo "{\"version\":1,\"theme\":\"$T\",\"locale\":\"$L\",\"window\":{\"x\":0,\"y\":0,\"width\":${S%x*},\"height\":${S#*x}}}" > $D/Lensweft/ui-prefs.json
export XDG_DATA_HOME=$D VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json RUST_BACKTRACE=1 O D NEXT=$D/next
printf '%s\n' "$@" > $D/steps
xvfb-run -a -s "-screen 0 ${S}x24" dbus-run-session -- bash /home/user/ui/inner.sh
grep -i "panic\|error" $D/log | head -5; cat $D/portal.log | tail -5
