"""Extract named lead sheets and their linked cells from an Excel workbook."""

import json
import posixpath
import re
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

REL = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
SHEETS = {"Professors": "Full name", "Startup Outreach": "Company"}


def relationships(archive, part):
    directory, name = posixpath.split(part)
    path = posixpath.join(directory, "_rels", name + ".rels")
    if path not in archive.namelist():
        return {}
    return {item.get("Id"): item.get("Target")
            for item in ET.fromstring(archive.read(path))}


def text_value(element):
    return "".join(node.text or "" for node in element.iterfind(".//{*}t"))


def read_sheet(archive, path, shared, first_header):
    sheet = ET.fromstring(archive.read(path))
    targets = relationships(archive, path)
    links = {link.get("ref"): targets[link.get(REL)]
             for link in sheet.findall(".//{*}hyperlink") if link.get(REL) in targets}
    headers = None
    output = []
    for row in sheet.findall("./{*}sheetData/{*}row"):
        cells = {}
        for cell in row.findall("{*}c"):
            address = cell.get("r")
            column = re.match(r"[A-Z]+", address).group()
            value = cell.findtext("{*}v", "")
            if cell.get("t") == "s":
                value = shared[int(value)]
            elif cell.get("t") == "inlineStr":
                value = text_value(cell)
            target = links.get(address, "")
            if target.startswith(("https://", "http://")):
                value = target
            elif target.startswith("mailto:") and "@" not in value:
                value = target.removeprefix("mailto:").split("?", 1)[0]
            cells[column] = value.strip()
        if headers is not None:
            if any(cells.values()):
                output.append({header: cells.get(column, "") for column, header in headers.items() if header})
        elif cells.get("A") == first_header:
            headers = cells
    if headers is None or not output:
        raise ValueError(f"No rows found below the {first_header} header")
    return output


def read_workbook(filename):
    with ZipFile(filename) as archive:
        workbook = "xl/workbook.xml"
        targets = relationships(archive, workbook)
        shared_path = "xl/sharedStrings.xml"
        shared = ([text_value(item) for item in ET.fromstring(archive.read(shared_path))]
                  if shared_path in archive.namelist() else [])
        root = ET.fromstring(archive.read(workbook))
        sheets = {sheet.get("name"): targets[sheet.get(REL)]
                  for sheet in root.findall("./{*}sheets/{*}sheet")}
        return {
            name: read_sheet(
                archive, posixpath.normpath(posixpath.join("xl", sheets[name])).lstrip("/"),
                shared, header,
            )
            for name, header in SHEETS.items()
        }


if __name__ == "__main__":
    json.dump(read_workbook(sys.argv[1]), sys.stdout)
