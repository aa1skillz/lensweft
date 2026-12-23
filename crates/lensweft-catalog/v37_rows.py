"""Owner V37 additive pure descriptors. Existing pinned R3 and V35/V36 rows remain unchanged."""
import json

# Family, English/Vietnamese, directed fields (key, role, type, optional enum constant).
ROWS = {
    "text.substring": ("text", "Substring", "Cắt đoạn văn bản", [("text","Input","Text"),("start","Input","Integer"),("count","Input","Integer"),("text","Output","Text")]),
    "text.index_of": ("text", "Find text position", "Tìm vị trí văn bản", [("text","Input","Text"),("needle","Input","Text"),("index","Output","Integer")]),
    "text.repeat": ("text", "Repeat text", "Lặp văn bản", [("text","Input","Text"),("count","Input","Integer"),("text","Output","Text")]),
    "text.pad": ("text", "Pad text", "Đệm văn bản", [("text","Input","Text"),("width","Input","Integer"),("pad","Input","Text"),("side","Input","Text","TEXT_PAD_SIDES"),("text","Output","Text")]),
    "text.count": ("text", "Count text matches", "Đếm lần khớp văn bản", [("text","Input","Text"),("needle","Input","Text"),("count","Output","Integer")]),
    "number.remainder": ("data", "Integer remainder", "Số dư phép chia", [("left","Input","Integer"),("right","Input","Integer"),("result","Output","Integer")]),
    "number.abs": ("data", "Absolute integer", "Giá trị tuyệt đối", [("value","Input","Integer"),("result","Output","Integer")]),
    "number.min": ("data", "Minimum integer", "Số nguyên nhỏ nhất", [("left","Input","Integer"),("right","Input","Integer"),("result","Output","Integer")]),
    "number.max": ("data", "Maximum integer", "Số nguyên lớn nhất", [("left","Input","Integer"),("right","Input","Integer"),("result","Output","Integer")]),
    "number.negate": ("data", "Negate integer", "Đổi dấu số nguyên", [("value","Input","Integer"),("result","Output","Integer")]),
    "number.clamp": ("data", "Clamp integer", "Giới hạn số nguyên", [("value","Input","Integer"),("min","Input","Integer"),("max","Input","Integer"),("result","Output","Integer")]),
    "date.difference": ("date", "Date difference", "Chênh lệch ngày", [("left","Input","Date"),("right","Input","Date"),("days","Output","Integer")]),
    "date.compare": ("date", "Compare dates", "So sánh ngày", [("left","Input","Date"),("right","Input","Date"),("operator","Input","Text","NUMBER_COMPARE_OPERATORS"),("result","Output","Boolean")]),
    "date.weekday": ("date", "ISO weekday", "Ngày trong tuần ISO", [("value","Input","Date"),("day","Output","Integer")]),
    "date.components": ("date", "Date components", "Thành phần ngày", [("value","Input","Date"),("year","Output","Integer"),("month","Output","Integer"),("day","Output","Integer")]),
    "list.length": ("data", "List length", "Độ dài danh sách", [("parts","VariableInput","List"),("length","Output","Integer")]),
    "list.get": ("data", "Get list item", "Lấy mục danh sách", [("parts","VariableInput","List"),("index","Input","Integer"),("text","Output","Text")]),
    "list.contains": ("data", "List contains text", "Danh sách chứa văn bản", [("parts","VariableInput","List"),("text","Input","Text"),("result","Output","Boolean")]),
    "list.slice": ("data", "Slice list", "Cắt đoạn danh sách", [("parts","VariableInput","List"),("start","Input","Integer"),("count","Input","Integer"),("parts","Output","List")]),
    "list.reverse": ("data", "Reverse list", "Đảo thứ tự danh sách", [("parts","VariableInput","List"),("parts","Output","List")]),
}

def quote(v):
    return json.dumps(v, ensure_ascii=False)

def make_row(id, row):
    family,en,vi,fields = row
    group,sub,label,icon = {
        "text": ("TEXT","text","Text","text"),
        "data": ("DATA","var","Variables","validate"),
        "date": ("TEXT","date","Date & time","calendar"),
    }[family]
    result = [
        f'    Entry {{ id: {quote(id)}, title: Titles {{ en: {quote(en)}, vi: {quote(vi)} }},',
        f'        group: &GROUP_{group}, subgroup: {quote(sub)}, subgroup_title: Some({quote(label)}), icon: {quote(icon)},',
        f'        aliases: &[{quote(id)}, {quote(en)}, {quote(vi)}],',
        '        kind: Kind::Action(Action { version: 1, effect: Effect::Pure,',
        '            capabilities: &[], fields: &[',
    ]
    for key, role, ty, *choice in fields:
        choices = f"Choices::Known({choice[0]})" if choice else "Choices::Unspecified"
        result.append(f'                Field {{ key: {quote(key)}, role: Role::{role}, ty: FieldType::{ty}, required: true, choices: {choices} }},')
    result.append('            ] }) },')
    return tuple(result)

V37_ROWS = {id: make_row(id, row) for id,row in ROWS.items()}
