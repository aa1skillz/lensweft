"""Require decodable kernel evidence before any WAL trials."""
from collections import Counter
import json
from pathlib import Path
import sys
import struct
from xml.etree import ElementTree as ET

def name(tag):
    return tag.rsplit("}", 1)[-1]

counts = Counter()
fields = set()
cswitch_v5 = 0
for _, event in ET.iterparse(sys.argv[1]):
    if name(event.tag) != "Event":
        continue
    system = next((child for child in event if name(child.tag) == "System"), None)
    if system is not None:
        header = {name(child.tag): child for child in system}
        if "Opcode" in header:
            opcode = header["Opcode"].text
            counts[opcode] += 1
            if opcode == "36" and header.get("Version") is not None and header["Version"].text == "5":
                event_guid = next((x.text for x in event.iter() if name(x.tag) == "EventGuid"), "") or ""
                payload = next((x.text for x in event if name(x.tag) == "BinaryEventData"), None)
                if event_guid.lower() == "{3d6fa8d1-fe05-11d0-9dda-00c04fd7ba7c}" and payload:
                    data = bytes.fromhex(payload)
                    if len(data) == 28:
                        new_tid, old_tid = struct.unpack_from("<II", data)
                        if new_tid != old_tid and data[14] <= 7:
                            cswitch_v5 += 1
            fields.update(x.get("Name", name(x.tag)).lower() for x in event.iter() if x.text)
    event.clear()

required = {"11":"disk-write-end","13":"disk-write-start","14":"disk-flush-end","15":"disk-flush-start",
            "36":"cswitch","50":"readythread","68":"file-write","73":"file-flush","76":"file-op-end"}
missing = [label for op, label in required.items() if counts[op] == 0]
for label, names in {"IRP":{"irp","irpptr","irppointer"}, "file-object":{"fileobject","filekey"},
                     "old-tid":{"oldthreadid","oldtid"}, "new-tid":{"newthreadid","newtid"}}.items():
    if not fields & names and not (label in ("old-tid", "new-tid") and cswitch_v5):
        missing.append(label)
Path(sys.argv[2]).write_text(json.dumps({"opcodes":dict(counts),"decoded_cswitch_v5":cswitch_v5,"fields":sorted(fields),"missing":missing},indent=2)+"\n")
if missing:
    raise SystemExit("ETL decoder preflight failed: " + ", ".join(missing))
