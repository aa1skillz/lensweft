"""Offline inspection of W44's one-item projection. No native or dispatch APIs."""
import hashlib
import json
import sys

W44 = "1b44a4ee8b134a852c9c26e39f46cf314139a253e74406af7cf263941ebf0a32"
BUILD = "8e915e1f20200adb8f4046b7662a18b1bc528134"


def require(condition):
    if not condition:
        raise ValueError("inconsistent or unsupported observation")


def stamp(value):
    require(type(value) is int and 0 < value < 2**63)
    return value


def inspect_trace(window):
    controls = window["controls"]
    # This build only has one resolve pair. Never infer an ordinal from proximity.
    setters = window["set_value"]
    require(len(setters) == 3 and window["set_value_status"] == "read_after_join")
    previous = 0
    for field, row in zip(("employee_id", "amount", "receipt"), setters):
        require(row["ordinal"] == 1 and row["field"] == field)
        require(previous <= stamp(row["start_us"]) <= stamp(row["return_us"]))
        previous = row["return_us"]
    start = stamp(controls["readback_start_us"])
    end = controls["readback_return_us"]
    require(previous <= start and (end is None or start < stamp(end)))

    return inspect_events(window, start, end)


def inspect_events(window, start, end):
    controls, capture = window["controls"], window["capture"]
    marks, events = controls["marks"], capture["events"]
    require(0 < len(marks) <= 64 and len(events) <= 64)
    count = len(capture["aliases"])
    require(0 < count <= 16)
    for index, row in enumerate(capture["aliases"]):
        require(type(row["alias"]) is int and row["alias"] == index)
    require(capture["status"] == "captured" and capture["hooks_released"] is True)
    require(capture["truncated"] is False and all(
        type(capture[key]) is int and capture[key] == 0
        for key in ("dropped_events", "dropped_alias_events")))

    # A part and an alias must each have at most one open generation.
    active, generations, spans, unmapped = {}, {}, [], []
    previous = 0
    for mark in marks:
        part, generation, alias = mark["part"], mark["generation"], mark["alias"]
        change, at = mark["change"], stamp(mark["elapsed_us"])
        require(previous <= at and part in ("main", "employee", "amount", "receipt", "save"))
        previous = at
        require(type(generation) is int and generation >= 1)
        if alias is None:
            require(change in ("got_focus", "lost_focus", "text_changed"))
            unmapped.append(at)
            continue
        require(type(alias) is int and 0 <= alias < count)
        if change == "created":
            require(part not in active and generation == generations.get(part, 0) + 1)
            require(all(other != alias for other, _ in active.values()))
            generations[part] = generation
            active[part] = (alias, at)
        else:
            require(part in active and generations[part] == generation and active[part][0] == alias)
            if change == "destroyed":
                _, created = active.pop(part)
                require(created < at)
                spans.append((alias, created, at, part, generation))
            else:
                require(change in ("got_focus", "lost_focus", "text_changed"))
    require(spans and not active)

    deliveries = []
    for sequence, event in enumerate(events, 1):
        require(type(event["sequence"]) is int and event["sequence"] == sequence)
        alias = event["alias"]
        require(type(alias) is int and 0 <= alias < count)
        if event["kind"] != "foreground":
            continue
        at = stamp(event["observed_us"])
        lookup = event["lookup"]
        query = None if lookup is None else stamp(lookup["lookup_us"])
        require(query is None or at <= query)
        # Match delivery only. A later successful lookup cannot repair a gap.
        lifetime = next(((p, g) for a, lo, hi, p, g in spans
                         if a == alias and lo <= at < hi), None)
        during = None if end is None else start <= at < end
        deliveries.append(dict(sequence=sequence, observed_us=at, lookup_us=query,
                               lifetime=lifetime, during_resolve=during))
    return dict(resolve_us=(start, end), unmapped_us=unmapped, deliveries=deliveries,
                incomplete=controls["incomplete"] is not False or bool(unmapped)
                or end is None or any(d["lifetime"] is None or d["lookup_us"] is None
                                      for d in deliveries))


def replay(data):
    require(hashlib.sha256(data).hexdigest() == W44)
    record = json.loads(data)
    require(record["build_commit"] == BUILD and record["quiescent"] is True)
    window = record["window_events"]
    report = inspect_trace(window)
    require(window["controls"]["incomplete"] is True)
    deliveries = report["deliveries"]
    require(report["incomplete"] and report["unmapped_us"] == [3773108, 3774585])
    require(report["resolve_us"] == (2494005, 2770688) and len(deliveries) == 8)
    require(not any(d["during_resolve"] for d in deliveries))
    require([d["sequence"] for d in deliveries if d["lifetime"] is None] == [10])
    destroyed, = [m["elapsed_us"] for m in window["controls"]["marks"]
                  if m["part"] == "main" and m["alias"] == 0 and m["change"] == "destroyed"]
    outside = window["capture"]["events"][9]
    require(outside["alias"] == 0 and outside["observed_us"] - destroyed == 24850)
    report["delivery_after_main_destroyed_us"] = outside["observed_us"] - destroyed
    return report


if __name__ == "__main__":
    try:
        with open(sys.argv[1], "rb") as source:
            print(json.dumps(replay(source.read(1024 * 1024 + 1)), indent=2))
    except (IndexError, OSError, ValueError):
        sys.exit("Expected the pinned W44 observations.json (offline only)")
