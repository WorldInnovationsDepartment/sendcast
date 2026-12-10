#!/usr/bin/env python3
"""Build tests/fixtures/linkedin-export.xlsx: LinkedIn's creator analytics export with the
structure of a real file from 2026-11 (design §5) and made-up values. No personal data: the
profile slug, post words and every number are invented.

Run from the repository root: python3 tests/fixtures/make_linkedin_export.py
"""
import zipfile
from xml.sax.saxutils import escape

OUT = "tests/fixtures/linkedin-export.xlsx"
U = "https://www.linkedin.com/posts/sample-creator_"

SHEETS = {}

SHEETS["DISCOVERY"] = [
    ["Overall Performance", "1/1/2027 - 1/14/2027"],
    ["Impressions", 12345],
    ["Members reached", 6789],
]

SHEETS["ENGAGEMENT"] = [["Date", "Impressions", "Engagements"]] + [
    [f"1/{d}/2027", 800 + d * 10, 40 + d] for d in range(1, 15)
]

RECENT_HEAD = [
    "Post URL", "Post publish date", "Post type", "Impressions",
    "Impressions from in-network (%)", "Impressions from out-of-network (%)", "Members reached",
    "Video views", "Watch time", "Average watch time", "Followers gained", "Profile viewers",
    "Reactions", "Comments", "Reposts", "Saves", "Sends", "Custom button engagements",
]
SHEETS["MOST RECENT POSTS"] = [RECENT_HEAD,
    # Published by Sendcast: its target's result is urn:li:share:7273001112223334445.
    [U + "launch-notes-share-7273001112223334445-aB1c", "1/12/2027", "Text", 4200, "62%", "38%", 3100,
     None, None, None, 12, 30, 150, 22, 9, 14, 5, None],
    # A video made on LinkedIn.
    [U + "studio-tour-ugcPost-7272000000000000001-Zz9x", "1/8/2027", "Video", 9800, "41%", "59%", 7000,
     2500, "12m 20s", "8s", 30, 55, 310, 41, 18, 25, 11, 3],
    # A post with an unreadable reactions value and an empty cell.
    [U + "weekly-roundup-share-7271000000000000002-Qq2w", "1/3/2027", "Text", 1500, "70%", "30%", 1200,
     None, None, None, 2, 8, "n/a", 4, None, 1, 0, None],
]

TOP_NOTICE = "Showing up to 50 posts from the selected period. Engagements and impressions are lifetime totals."
SHEETS["TOP POSTS"] = [
    [TOP_NOTICE],
    [],
    ["Post URL", "Post publish date", "Engagements", None, "Post URL", "Post publish date", "Impressions"],
    [U + "studio-tour-ugcPost-7272000000000000001-Zz9x", "1/8/2027", 405, None,
     U + "studio-tour-ugcPost-7272000000000000001-Zz9x", "1/8/2027", 9800],
    [U + "launch-notes-share-7273001112223334445-aB1c", "1/12/2027", 230, None,
     U + "older-thoughts-share-7260000000000000003-Ee3r", "11/20/2026", 5600],
    [U + "conference-recap-activity-7255000000000000004-Rr4t", "10/30/2026", 120, None, None, None, None],
]

SHEETS["FOLLOWERS"] = [
    ["Total followers on 1/14/2027:", 1500],
    [],
    ["Date", "New followers"],
] + [[f"1/{d}/2027", d % 4] for d in range(1, 15)]

SHEETS["AUDIENCE DEMOGRAPHICS"] = [
    ["Top Demographics", "Value", "Percentage"],
    ["Job titles", "Example Role", "12%"],
    ["Locations", "Example Region", "30%"],
]

SHEETS["CONTENT DEMOGRAPHICS"] = [
    ["Top Demographics", "Value", "Percentage"],
    ["Industries", "Example Industry", "18%"],
]

ORDER = ["DISCOVERY", "ENGAGEMENT", "MOST RECENT POSTS", "TOP POSTS", "FOLLOWERS",
         "AUDIENCE DEMOGRAPHICS", "CONTENT DEMOGRAPHICS"]

shared, index = [], {}


def sid(s):
    if s not in index:
        index[s] = len(shared)
        shared.append(s)
    return index[s]


def col(i):
    s = ""
    i += 1
    while i:
        i, r = divmod(i - 1, 26)
        s = chr(65 + r) + s
    return s


def sheet_xml(rows, inline_first=False):
    out = ['<?xml version="1.0" encoding="UTF-8" standalone="yes"?>',
           '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>']
    for r, row in enumerate(rows, start=1):
        if not row:
            continue  # LinkedIn leaves empty rows out; the reader keeps their place
        cells = []
        for c, v in enumerate(row):
            ref = f"{col(c)}{r}"
            if v is None:
                continue
            if isinstance(v, (int, float)):
                cells.append(f'<c r="{ref}"><v>{v}</v></c>')
            elif inline_first and r == 1 and c == 0:
                cells.append(f'<c r="{ref}" t="inlineStr"><is><t>{escape(v)}</t></is></c>')
            else:
                cells.append(f'<c r="{ref}" t="s"><v>{sid(v)}</v></c>')
        out.append(f'<row r="{r}">{"".join(cells)}</row>')
    out.append("</sheetData></worksheet>")
    return "".join(out)


def main():
    parts = {}
    for i, name in enumerate(ORDER, start=1):
        parts[f"xl/worksheets/sheet{i}.xml"] = sheet_xml(SHEETS[name], inline_first=(name == "DISCOVERY"))
    parts["xl/sharedStrings.xml"] = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        f'<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="{len(shared)}" uniqueCount="{len(shared)}">'
        + "".join(f"<si><t>{escape(s)}</t></si>" for s in shared) + "</sst>")
    parts["xl/workbook.xml"] = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>'
        + "".join(f'<sheet name="{escape(n)}" sheetId="{i}" r:id="rId{i}"/>' for i, n in enumerate(ORDER, start=1))
        + "</sheets></workbook>")
    parts["xl/_rels/workbook.xml.rels"] = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        + "".join(f'<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i}.xml"/>' for i in range(1, len(ORDER) + 1))
        + f'<Relationship Id="rId{len(ORDER) + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>'
        "</Relationships>")
    parts["[Content_Types].xml"] = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
        "</Types>")
    # Fixed timestamps so the file is the same on every run.
    with zipfile.ZipFile(OUT, "w", zipfile.ZIP_DEFLATED) as z:
        for name in sorted(parts):
            info = zipfile.ZipInfo(name, date_time=(2027, 1, 14, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, parts[name])


if __name__ == "__main__":
    main()
