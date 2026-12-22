"""Require decodable kernel evidence before any WAL trials."""
from collections import Counter
import json
from pathlib import Path
import sys
from xml.etree import ElementTree as ET

def name(tag):
    return tag.rsplit("}", 1)[-1]

counts = Counter()
fields = set()
for _, event in ET.iterparse(sys.argv[1]):
    if name(event.tag) != "Event":
        continue
    system = next((child for child in event if name(child.tag) == "System"), None)
    if system is not None:
        header = {name(child.tag): child for child in system}
        if "Opcode" in header:
            counts[header["Opcode"].text] += 1
            fields.update(x.get("Name", name(x.tag)).lower() for x in event.iter() if x.text)
    event.clear()

required = {"11":"disk-write-end","13":"disk-write-start","14":"disk-flush-end","15":"disk-flush-start",
            "36":"cswitch","50":"readythread","68":"file-write","73":"file-flush","76":"file-op-end"}
missing = [label for op, label in required.items() if counts[op] == 0]
for label, names in {"IRP":{"irp","irpptr","irppointer"}, "file-object":{"fileobject","filekey"},
                     "old-tid":{"oldthreadid","oldtid"}, "new-tid":{"newthreadid","newtid"}}.items():
    if not fields & names:
        missing.append(label)
Path(sys.argv[2]).write_text(json.dumps({"opcodes":dict(counts),"fields":sorted(fields),"missing":missing},indent=2)+"\n")
if missing:
    raise SystemExit("ETL decoder preflight failed: " + ", ".join(missing))
