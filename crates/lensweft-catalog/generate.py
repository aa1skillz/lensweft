"""Emit only allowlisted descriptor data from the approved external archive."""
import hashlib
import json
from pathlib import Path
import sys
import zipfile

EXPECTED = "7cf6a39fba449d1e3649fe24f39b2a82c8c58dc815078e8f5ee94e8a49a2a512"


# Owner-approved CVI-DATE-BOUNDARY-WIRE-PROPOSAL. The pinned R3 archive
# still owns the field shape and initial metadata; only this choice set advances.
DATE_BOUNDARY_CHOICES = (
    ("DATE_BOUNDARY_START_OF_MONTH", "start_of_month"),
    ("DATE_BOUNDARY_END_OF_MONTH", "end_of_month"),
)

# Owner-approved authoring-only file.write_text v1 vocabulary. The source archive
# still owns every directed field, effect and capability. Do not export adapter
# proposals ("fail", "skip", "replace") or the source's suggested default.
FILE_WRITE_TEXT_CHOICES = (
    ("FILE_WRITE_TEXT_FAIL_IF_EXISTS", "fail_if_exists"),
    ("FILE_WRITE_TEXT_UTF8", "utf-8"),
)


def quote(value):
    return json.dumps(value, ensure_ascii=False)


def strings(values):
    return "&[" + ", ".join(map(quote, values)) + "]"


def localized(value):
    return f"Titles {{ en: {quote(value['en-US'])}, vi: {quote(value['vi-VN'])} }}"


def indexed(items):
    result = {item["id"]: item for item in items}
    assert len(items) == len(result)
    return result


def fields(action, definition, conditions):
    expected = {(side, key): value for side in ("inputs", "outputs")
                for key, value in action[side].items()}
    for field in definition["fields"]:
        side, key = field["direction"], field["key"]
        spec = expected.pop((side, key))
        assert spec == {k: field[k] for k in ("type", "required")}
        validation = field["validation"]
        assert spec.items() <= validation.items()
        modes = tuple(field["binding_modes"])
        if side == "outputs":
            assert modes == ("variable",)
            role = "Output"
        elif modes == ("variable",):
            role = "VariableInput"
        elif spec["type"] == "CredentialRef":
            assert modes == ("resource", "variable")
            role = "CredentialInput"
        else:
            assert modes == ("literal", "variable", "resource", "expression")
            role = "Input"
        choices = "Choices::Unspecified"
        if (action["id"], action["version"], side, key) == ("date.boundary", 1, "inputs", "which"):
            assert spec == {"type": "Text", "required": True}
            assert role == "Input" and field["control"] == "text" and "enum" not in validation
            names = ", ".join(name for name, _ in DATE_BOUNDARY_CHOICES)
            choices = f"Choices::Known(&[{names}])"
        elif (action["id"], action["version"], side, key) in (
                ("file.write_text", 1, "inputs", "collision"),
                ("file.write_text", 1, "inputs", "encoding")):
            collision = key == "collision"
            assert action["effect"] == "conditional" and action["capabilities"] == ["file.write"]
            assert spec == {"type": "Text", "required": collision}
            assert role == "Input" and "enum" not in validation
            assert field["control"] == ("enum" if collision else "text")
            if collision:
                assert field["choices"] == ["fail", "skip", "replace"]
                assert field["choice_status"] == "proposed; confirm adapter contract"
            name, _ = FILE_WRITE_TEXT_CHOICES[0 if collision else 1]
            choices = f"Choices::Known(&[{name}])"
        elif "enum" in validation:
            assert key == "condition" and action["id"] in ("desktop.wait", "browser.wait")
            assert set(validation["enum"]) <= conditions
            choices = f'Choices::Known({strings(validation["enum"])})'
        elif field["control"] == "enum":
            # No adapter confirmation. Never export proposed choices or defaults.
            choices = "Choices::Unconfirmed"
        required = quote(spec["required"])
        yield (f'Field {{ key: {quote(key)}, role: Role::{role}, '
               f'ty: FieldType::{spec["type"]}, required: {required}, choices: {choices} }}')
    assert not expected


def generate(read):
    catalog = read("contracts/action-catalog")
    definitions = read("action-definitions/definitions")
    schema = read("contracts/workflow.schema")["$defs"]
    taxonomy = read("ux-r3/contracts/action-taxonomy")
    conditions = set(read("contracts/wait-policy.schema")["properties"]["condition"]["enum"])
    assert taxonomy["version"] == 3
    actions = indexed(catalog["actions"])
    defs = indexed(definitions["actions"])
    controls = {"control." + item["kind"]: item["kind"] for item in definitions["structural_items"]}
    assert len(actions) == 152 and len(controls) == 10
    assert actions.keys() == defs.keys()
    assert set(controls.values()) == set(catalog["control_nodes"])
    for name, kinds in [("node", {"action", *controls.values()}),
                        ("binding", {"literal", "variable", "resource", "expression", "field"})]:
        assert {v["properties"]["kind"]["const"] for v in schema[name]["oneOf"]} == kinds
    assert set(catalog["types"]) == {"Any", *schema["variable"]["properties"]["type"]["enum"]}
    entries = indexed(taxonomy["entries"])
    assert entries.keys() == actions.keys() | controls.keys()
    groups = indexed(taxonomy["groups"])
    yield "// Generated by generate.py. Do not edit."
    yield "use super::*;"
    for name, value in DATE_BOUNDARY_CHOICES + FILE_WRITE_TEXT_CHOICES:
        yield f"pub const {name}: &str = {quote(value)};"
    for group_id, group in groups.items():
        yield f'const GROUP_{group_id.upper()}: Group = Group {{ id: {quote(group_id)}, title: {localized(group["title"])}, section: {quote(group["section"])}, icon: {quote(group["icon"])} }};'
    yield "pub static ENTRIES: &[Entry] = &["
    # Owner V36: admit only the exact additive Text Case profile.
    assert "text.case" not in entries
    assert "text.compare" not in entries
    for key in sorted(entries.keys() | {"text.case", "text.compare"}):
        if key == "text.case":
            yield from (
                '    Entry { id: "text.case", title: Titles { en: "Change text case", vi: "Đổi kiểu chữ" },',
                '        group: &GROUP_TEXT, subgroup: "text", subgroup_title: Some("Text"), icon: "text",',
                '        aliases: &["text.case", "Change text case", "Đổi kiểu chữ"],',
                '        kind: Kind::Action(Action { version: 1, effect: Effect::Pure,',
                '            capabilities: &[], fields: &[',
                '                Field { key: "text", role: Role::Input, ty: FieldType::Text, required: true, choices: Choices::Unspecified },',
                '                Field { key: "mode", role: Role::Input, ty: FieldType::Text, required: true, choices: Choices::Known(TEXT_CASE_MODES) },',
                '                Field { key: "text", role: Role::Output, ty: FieldType::Text, required: true, choices: Choices::Unspecified },',
                '            ] }) },',
            )
            continue
        if key == "text.compare":
            yield from (
                '    Entry { id: "text.compare", title: Titles { en: "Compare text", vi: "So sánh văn bản" },',
                '        group: &GROUP_TEXT, subgroup: "text", subgroup_title: Some("Text"), icon: "validate",',
                '        aliases: &["text.compare", "Compare text", "So sánh văn bản"],',
                '        kind: Kind::Action(Action { version: 1, effect: Effect::Pure,',
                '            capabilities: &[], fields: &[',
                '                Field { key: "left", role: Role::Input, ty: FieldType::Text, required: true, choices: Choices::Unspecified },',
                '                Field { key: "right", role: Role::Input, ty: FieldType::Text, required: true, choices: Choices::Unspecified },',
                '                Field { key: "operator", role: Role::Input, ty: FieldType::Text, required: true, choices: Choices::Known(TEXT_COMPARE_OPERATORS) },',
                '                Field { key: "result", role: Role::Output, ty: FieldType::Boolean, required: true, choices: Choices::Unspecified },',
                '            ] }) },',
            )
            continue
        entry = entries[key]
        group, sub = entry["group"], entry["subgroup"]
        assert group in groups
        label = f'Some({quote(taxonomy["subgroups"][sub])})' if sub in taxonomy["subgroups"] else "None"
        yield f'    Entry {{ id: {quote(key)}, title: {localized(entry["title"])},'
        yield f'        group: &GROUP_{group.upper()}, subgroup: {quote(sub)}, subgroup_title: {label}, icon: {quote(entry["icon"])},'
        yield f'        aliases: {strings(entry["aliases"])},'
        if key in controls:
            assert controls[key] == entry["kind"]
            yield f'        kind: Kind::Control({quote(entry["kind"])}) }},'
            continue
        action, definition = actions[key], defs[key]
        assert entry["kind"] == "action"
        assert action["version"] == definition["version"]
        for attr in ("effect", "capabilities"):
            assert action[attr] == definition[attr] == entry[attr]
        yield f'        kind: Kind::Action(Action {{ version: {action["version"]}, effect: Effect::{action["effect"].capitalize()},'
        yield f'            capabilities: {strings(action["capabilities"])}, fields: &['
        for field in fields(action, definition, conditions):
            yield f"                {field},"
        yield "            ] }) },"
    yield "];"

    # Owner option B: a new exact action version; retain the original R3 row
    # and legacy lookup unchanged. Gate this draft profile before enrollment.
    wait = "system.wait"
    action = actions[wait]
    metadata = entries[wait]
    assert action["version"] == 1 and action["effect"] == "pure" and not action["capabilities"]
    assert action["inputs"] == {"duration": {"type": "Duration", "required": True}}
    assert not action["outputs"]
    [row] = fields(action, defs[wait], conditions)
    assert row == 'Field { key: "duration", role: Role::Input, ty: FieldType::Duration, required: true, choices: Choices::Unspecified }'
    group, sub = metadata["group"], metadata["subgroup"]
    label = f'Some({quote(taxonomy["subgroups"][sub])})' if sub in taxonomy["subgroups"] else "None"
    yield f'pub(super) static SYSTEM_WAIT_MILLISECONDS_ENTRY: Entry = Entry {{ id: {quote(wait)}, title: {localized(metadata["title"])},'
    yield f'    group: &GROUP_{group.upper()}, subgroup: {quote(sub)}, subgroup_title: {label}, icon: {quote(metadata["icon"])},'
    yield f'    aliases: {strings(metadata["aliases"])},'
    yield '    kind: Kind::Action(Action { version: SYSTEM_WAIT_MILLISECONDS_VERSION, effect: Effect::Pure,'
    yield '        capabilities: &[], fields: &['
    yield f'            {row},'
    yield '        ] }) };'


if __name__ == "__main__":
    archive = Path(sys.argv[1])
    if not __debug__ or hashlib.sha256(archive.read_bytes()).hexdigest() != EXPECTED:
        raise SystemExit("Require approved original R3 ZIP and enabled assertions")
    with zipfile.ZipFile(archive) as source:
        data = "\n".join(generate(lambda name: json.loads(
            source.read(f"Lensweft_Production_R3/{name}.json")))) + "\n"
    Path(__file__).with_name("src").joinpath("generated.rs").write_text(data, encoding="utf-8", newline="\n")
