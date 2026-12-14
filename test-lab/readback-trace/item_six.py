"""Offline consistency check for a six-item BeforeReadback refusal, never a run verdict."""
import json
import sys

from readback import inspect_events, require, stamp


def inspect_worker(record):
    require(record["quiescent"] is True and record["worker_diagnostic_status"] == "read_after_join")
    worker, = record["worker_diagnostics"]
    failure = worker["failure"]
    require(worker["role"] == "worker" and stamp(failure["ordinal"]) == 6)
    require(stamp(record["failure"]["ordinal"]) == 6)
    require(failure["phase"] == "uia_resolve" and failure["reason"] == "foreground_mismatch")
    foreground = failure["foreground"]
    require(foreground["resolve_point"] == "before_readback")
    refused, recheck = foreground["refused"], foreground["recheck"]
    relations = ("no_foreground", "other_fixture_window", "other_process", "owner_unavailable")
    require(refused["relation"] in relations and recheck["relation"] in (*relations, "expected_window"))
    require(stamp(refused["elapsed_us"]) <= stamp(recheck["elapsed_us"]))

    window = record["window_events"]
    controls = window["controls"]
    require(window["set_value_status"] == "read_after_join" and controls["incomplete"] is True)
    require(controls["worker_truncated"] is False)
    setters, readbacks = window["set_value"], controls["readbacks"]
    require(len(setters) == 18 and len(readbacks) == 6)
    previous = 0
    retry_count = 0
    last_match = None
    for index, row in enumerate(readbacks):
        previous_return = previous
        ordinal = index + 1
        for offset, field in enumerate(("employee_id", "amount", "receipt")):
            setter = setters[3 * index + offset]
            require(stamp(setter["ordinal"]) == ordinal and setter["field"] == field)
            require(previous <= stamp(setter["start_us"]) <= stamp(setter["return_us"]))
            previous = setter["return_us"]
        require(stamp(row["ordinal"]) == ordinal)
        start, sample = stamp(row["start_us"]), stamp(row["sample_us"])
        require(previous <= start <= sample)
        matched = row["matched"]
        retries = row["retries"]
        require(type(retries) is list and len(retries) <= 2)
        for attempt, retry in enumerate(retries, 2):
            require(matched is True and stamp(retry["ordinal"]) == ordinal)
            require(stamp(retry["attempt"]) == attempt)
            require(sample <= stamp(retry["retry_us"]) <= stamp(retry["sample_us"]))
            last_match = sample
            sample, matched = retry["sample_us"], retry["matched"]
            retry_count += 1
        if ordinal < 6:
            require(matched is True and sample <= stamp(row["return_us"]))
            previous = row["return_us"]
            last_match = sample
        else:
            require(matched is False and row["return_us"] is None)
            require(sample == refused["elapsed_us"])
            reported = stamp(foreground["last_match_us"])
            # The portable recorder only checks BeforeReadback. The adapter
            # also checks BeforeSave on five and BeforeSet on six, both
            # between these boundaries (allow equal microsecond stamps).
            # After a sixth-item retry the preceding sample is known exactly.
            first_set = setters[3 * index]["start_us"]
            require(reported == last_match or (not retries and previous_return <= reported <= first_set))

    def project(sample):
        return dict(elapsed_us=sample["elapsed_us"], relation=sample["relation"])

    return dict(start_us=readbacks[-1]["start_us"], return_us=None, rpc_retries=retry_count,
                refused=project(refused), recheck=project(recheck), incomplete=True)


def inspect_refusal(record):
    worker = inspect_worker(record)
    window = record["window_events"]
    require(window["controls"]["marks_truncated"] is False)
    # The recheck is not an end stamp. A delivery cannot establish a generation of origin.
    report = inspect_events(window, worker["start_us"], None)
    for delivery in report["deliveries"]:
        delivery["observed_interval"] = delivery.pop("lifetime")
    return dict(worker=worker, **report)


if __name__ == "__main__":
    try:
        data = sys.stdin.buffer.read(1024 * 1024 + 1)
        require(len(data) <= 1024 * 1024)
        record = json.loads(data)
        require(sys.argv[1:] in ([], ["--worker-only"]))
        report = inspect_worker(record) if sys.argv[1:] else inspect_refusal(record)
        print(json.dumps(report, indent=2))
    except (KeyError, TypeError, ValueError):
        sys.exit("Missing or inconsistent item-six refusal evidence")
