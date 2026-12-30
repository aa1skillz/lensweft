"""Single-use CPython adapter. Only the host enforces limits and lifetime."""
import json
import sys


def unpack(tagged):
    kind, value = next(iter(tagged.items()))
    if kind == "Table":
        value["rows"] = [[unpack(cell) for cell in row] for row in value["rows"]]
    if kind == "Json":
        return json.loads(value)
    return value


def cell(value):
    return {{str: "Text", int: "Whole", bool: "YesNo"}[type(value)]: value}


def check_json(value):
    if type(value) is dict:
        for key, item in value.items():
            if type(key) is not str:
                raise TypeError
            check_json(item)
    elif type(value) is list:
        for item in value:
            check_json(item)
    elif value is not None and type(value) not in (str, int, bool, float):
        raise TypeError


def pack(kind, value):
    expected = {"Text": str, "Date": str, "Whole": int, "YesNo": bool,
                "Table": dict, "List": list}
    if kind == "Json":
        check_json(value)
        return json.dumps(value, allow_nan=False, ensure_ascii=False, separators=(",", ":"))
    if type(value) is not expected[kind]:
        raise TypeError
    if kind == "Table":
        if set(value) != {"columns", "rows"}:
            raise ValueError
        columns, rows = value["columns"], value["rows"]
        if (type(columns) is not list or type(rows) is not list
                or any(type(c) is not str for c in columns)
                or any(type(row) is not list for row in rows)):
            raise TypeError
        return {"columns": columns, "rows": [[cell(v) for v in row] for row in rows]}
    if kind == "List" and any(type(item) is not str for item in value):
        raise TypeError
    return value


def source_line(code, line):
    # Tracebacks can invent an in-range line. It is a hint only. Use the
    # physical lines Python recognizes, including CRLF and bare CR.
    lf, cr = chr(10), chr(13)
    source = code.replace(cr + lf, lf).replace(cr, lf)
    count = source.count(lf) + int(bool(source) and not source.endswith(lf))
    return line if type(line) is int and 1 <= line <= count else None


def execute(request):
    scope = {"__name__": "__main__", "__file__": "step.py",
             "input": {k: unpack(v) for k, v in request["inputs"]}, "output": {}}
    try:
        source = compile(request["code"], "step.py", "exec")
    except MemoryError:
        return {"Err": "MemoryLimit"}
    except SyntaxError as error:
        line = source_line(request["code"], error.lineno)
        return {"Err": {"Syntax": {"message": "SyntaxError", "line": line}}}
    try:
        exec(source, scope)
    except MemoryError:
        return {"Err": "MemoryLimit"}
    except BaseException as error:
        line = None
        frame = error.__traceback__
        while frame:
            if frame.tb_frame.f_code is source:
                line = frame.tb_lineno
            frame = frame.tb_next
        # Custom exception names and computed result keys may contain input data.
        known = (ValueError, TypeError, KeyError, IndexError, NameError, ZeroDivisionError)
        name = next((t.__name__ for t in known if type(error) is t), "Exception")
        line = source_line(request["code"], line)
        return {"Err": {"Threw": {"message": name, "line": line}}}
    values = scope.get("output")
    if type(values) is not dict:
        return {"Err": "NoResults"}
    declared = dict(request["results"])
    for key in values:
        if type(key) is not str:
            return {"Err": "NoResults"}
        if key not in declared:
            return {"Err": "NoResults"}
    results = []
    for name, kind in request["results"]:
        if name not in values:
            return {"Err": {"MissingResult": name}}
        try:
            results.append([name, {kind: pack(kind, values[name])}])
        except (ValueError, TypeError, KeyError, OverflowError, RecursionError):
            return {"Err": {"WrongKind": name}}
    return {"Ok": results}


wire = sys.stdout.buffer
sys.stdout = sys.stderr
if sys.implementation.name != "cpython" or sys.version_info < (3, 11) or sys.maxsize <= 2**32:
    sys.exit(2)
try:
    version, request = json.load(sys.stdin)
    if (not sys.flags.isolated or not sys.flags.no_site or "site" in sys.modules
            or (version is not None and version != list(sys.version_info[:3]))):
        reply = {"Err": "CannotStart"}
    else:
        reply = execute(request)
    payload = json.dumps(reply, ensure_ascii=False, allow_nan=False,
                         separators=(",", ":")).encode("utf-8")
except MemoryError:
    payload = b'{"Err":"MemoryLimit"}'
except UnicodeEncodeError:
    payload = b'{"Err":"HalfCharacter"}'
except (OverflowError, ValueError):
    payload = b'{"Err":"TooMuchData"}'
wire.write(payload)
