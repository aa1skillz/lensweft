"""Export only time, event type and numeric fields for the timed writer."""
import datetime as dt
import json
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET

xml, evidence = Path(sys.argv[1]), Path(sys.argv[2])
pattern = re.compile(r"etw,pid=(\d+),writer_tid=Some\((\d+)\).*unix_before_us=(\d+)")
windows = {}
for path in evidence.glob("traced-*.tsv"):
    first, second = path.read_text(encoding="utf-8-sig").splitlines()
    match = pattern.search(first)
    if not match:
        continue
    pid, tid, start = map(int, match.groups())
    duration = float(re.search(r"bounded40_ms=([0-9.]+)", second)[1])
    windows[tid] = (path.stem, pid, start, duration)

def name(tag):
    return tag.rsplit("}", 1)[-1]

def number(text):
    try:
        return int(text or "", 0)
    except ValueError:
        return None

keys = {"threadid", "newthreadid", "oldthreadid", "tthreadid", "issuingthreadid",
        "targetthreadid", "ttid", "readiedthreadid"}
safe = keys | {"transfersize", "iosize", "waitreason", "oldthreadwaitreason",
               "newthreadwaittime", "response time", "disknumber", "irpflags", "flags",
               "iopriority", "operationend", "opcode"}
counts = {}
stack = []
for stage, element in ET.iterparse(xml, events=("start", "end")):
    if stage == "start":
        stack.append(element)
        continue
    if name(element.tag) == "Event":
        fields = {x.get("Name", name(x.tag)).lower(): number(x.text)
                  for x in element.iter() if x.text}
        system = next((v for v in element if name(v.tag) == "System"), None)
        if system is not None:
            header = {name(v.tag): v for v in system}
            execution = header.get("Execution")
            provider = header.get("Provider")
            stamp = header.get("TimeCreated")
            tids = {fields[k] for k in keys & fields.keys()}
            if execution is not None:
                tids.add(number(execution.get("ThreadID")))
            for tid in tids & windows.keys():
                trial, pid, anchor, duration = windows[tid]
                timestamp = stamp.get("SystemTime") if stamp is not None else None
                if not timestamp:
                    continue
                when = dt.datetime.fromisoformat(timestamp.replace("Z", "+00:00"))
                offset = (when.timestamp() * 1e6 - anchor) / 1000
                if not -2 <= offset <= duration + 2:
                    continue
                event = {"trial": trial, "pid": pid, "writer_tid": tid,
                         "offset_ms": round(offset, 3),
                         "provider": provider.get("Name", provider.get("Guid")) if provider is not None else None,
                         "event": header["EventID"].text if "EventID" in header else None,
                         "task": header["Task"].text if "Task" in header else None,
                         "opcode": header["Opcode"].text if "Opcode" in header else None,
                         "fields": {k: fields[k] for k in sorted(safe & fields.keys()) if fields[k] is not None}}
                print(json.dumps(event))
                counts[trial] = counts.get(trial, 0) + 1
        if len(stack) >= 2:
            stack[-2].remove(element)
    stack.pop()
(evidence / "etw-filter-summary.json").write_text(json.dumps(
    {"timed_trials": sorted(v[0] for v in windows.values()), "events": counts}, indent=2))
