"""Independent read-only oracle. Pipe only the verified private synthetic pack.

No office application, archive extraction, CSV round trip or Calamine. The pin
is mandatory before ZIP or XML parsing. Never use this with user workbooks.
"""
import hashlib
import io
import sys
import xml.etree.ElementTree as ET
import zipfile


def require(condition):
    if not condition:
        raise ValueError("synthetic fixture does not match the reviewed profile")


def projection(workbook, rows, payment):
    # Independent, physical-coordinate interpretation of the complete sheet.
    ns = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
    with zipfile.ZipFile(io.BytesIO(workbook)) as book:
        require(len(book.infolist()) == 10)
        require(sum(p.file_size for p in book.infolist()) <= 16384)
        require(max(p.file_size for p in book.infolist()) <= 8192)
        sheet, = ET.fromstring(book.read("xl/workbook.xml")).find(ns + "sheets")
        require(sheet.get("name") == "Ledger" and sheet.get("state", "visible") == "visible")
        xml = ET.fromstring(book.read("xl/worksheets/sheet1.xml"))
        require(xml.find(".//" + ns + "mergeCells") is None)
        require(xml.find(".//" + ns + "f") is None)
        require(xml.find(ns + "cols") is None)
        strings = ET.fromstring(book.read("xl/sharedStrings.xml"))
        values = [item.findtext(ns + "t") for item in strings]
    data = xml.find(ns + "sheetData")
    require(len(data) == rows + 1)
    digest = hashlib.sha256()
    for row, element in enumerate(data, 1):
        require(element.get("r") == str(row) and "hidden" not in element.attrib)
        require(len(element) == 2)
        for col, cell in enumerate(element, 1):
            require(cell.get("r") == "AB"[col - 1] + str(row))
            require(cell.get("t") == "s" and cell.get("s", "0") == "0")
            index = int(cell.findtext(ns + "v"))
            require(0 <= index < len(values))
            text = values[index]
            require(text.strip())
            if row == 1:
                require(text == ("invoice_id", "amount")[(col - 1) ^ payment])
            raw = text.encode("utf-8")
            digest.update(bytes((row, col)) + len(raw).to_bytes(4, "big") + raw)
    # Selection metadata comes from measured coordinates, not file names
    # or an unvalidated XLSX dimension hint.
    first = data[0]
    key, = (cell.get("r")[0] for cell in first
            if values[int(cell.findtext(ns + "v"))] == "invoice_id")
    extent = f"{first[0].get('r')}:{data[-1][-1].get('r')}"
    return digest.hexdigest(), sheet.get("name"), extent, key


def main():
    raw = sys.stdin.buffer.read(194813 + 1)
    require(len(raw) == 194813)
    require(hashlib.sha256(raw).hexdigest() ==
            "0aa638205b404585e36801883da264d4a36242faa23ababf47fababda29346bf")
    with zipfile.ZipFile(io.BytesIO(raw)) as pack:
        for case, rows in (("normal", 3), ("edge", 8), ("identity", 4)):
            for payment, side in enumerate(("invoices", "payments")):
                name = f"b02-{case}-{side}"
                workbook = pack.read(f"Lensweft-Office/evidence/fx/fixtures/{name}.xlsx")
                require(len(workbook) <= 5500)
                print(name, hashlib.sha256(workbook).hexdigest(),
                      *projection(workbook, rows, payment), sep="\t")


if __name__ == "__main__":
    main()
