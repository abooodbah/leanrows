"""Write the files the Microsoft Store screenshots open.

Usage: python make-store-samples.py OUTPUT_DIRECTORY

- coffee-orders.csv: 200,001 rows of made-up shop orders (a header and
  200,000 records), computed from the row number.
- shop-budget.xlsx: a made-up two-sheet workbook.

Neither file holds real people, shops or measurements.
"""

import os
import sys
import zipfile
from datetime import date, timedelta

CITIES = ["Lisbon", "Osaka", "Toronto", "Berlin", "Nairobi", "Santiago", "Oslo", "Chennai"]
ITEMS = [("Espresso beans 1 kg", 24), ("Milk jug", 18), ("Hand grinder", 65), ("Paper filters", 6),
         ("Espresso machine", 899), ("Cup set", 32), ("Kettle", 79), ("Digital scale", 41)]


def mix(value):
    value = (value * 2654435761) & 0xFFFFFFFF
    value ^= value >> 15
    value = (value * 2246822519) & 0xFFFFFFFF
    return value ^ (value >> 13)


def orders(path):
    with open(path, "w", encoding="utf-8", newline="\r\n") as out:
        out.write("order,date,city,item,quantity,total_usd\n")
        for row in range(1, 200_001):
            h = mix(row)
            item, price = ITEMS[(h >> 3) % 8]
            count = 1 + (h >> 9) % 6
            total = price * count + (h >> 14) % 100 / 100
            out.write(f"{100000 + row},{date(2026, 1, 1) + timedelta(days=row // 560)},{CITIES[(h >> 21) % 8]},{item},{count},{total:.2f}\n")


def sheet(rows):
    body = []
    for r, row in enumerate(rows, 1):
        cells = "".join(
            f'<c r="{chr(65 + c)}{r}"><v>{v}</v></c>' if isinstance(v, (int, float))
            else f'<c r="{chr(65 + c)}{r}" t="inlineStr"><is><t>{v}</t></is></c>'
            for c, v in enumerate(row))
        body.append(f'<row r="{r}">{cells}</row>')
    return ('<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            f'<sheetData>{"".join(body)}</sheetData></worksheet>')


def workbook(path):
    months = ["January", "February", "March", "April", "May", "June", "July", "August",
              "September", "October", "November", "December"]
    spending = [["Month", "Rent", "Wages", "Beans", "Repairs", "Total"]]
    for i, month in enumerate(months):
        row = [2400, 9800 + 150 * i, 3100 + (mix(i + 1) % 900), 120 + mix(i + 40) % 600]
        spending.append([month, *row, sum(row)])
    staff = [["Role", "Hours per week"], ["Barista", 38], ["Baker", 30], ["Manager", 40]]
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    kind = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                   '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>'
                   f'<Override PartName="/xl/workbook.xml" ContentType="{kind}.sheet.main+xml"/>'
                   + "".join(f'<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="{kind}.worksheet+xml"/>' for n in (1, 2)) + "</Types>")
        z.writestr("_rels/.rels", '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   f'<Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
        z.writestr("xl/workbook.xml", f'<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{main}" xmlns:r="{rel}"><sheets>'
                   '<sheet name="Spending 2026" sheetId="1" r:id="rId1"/><sheet name="Staff" sheetId="2" r:id="rId2"/></sheets></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   + "".join(f'<Relationship Id="rId{n}" Type="{rel}/worksheet" Target="worksheets/sheet{n}.xml"/>' for n in (1, 2)) + "</Relationships>")
        z.writestr("xl/worksheets/sheet1.xml", sheet(spending))
        z.writestr("xl/worksheets/sheet2.xml", sheet(staff))


if __name__ == "__main__":
    os.makedirs(sys.argv[1], exist_ok=True)
    orders(os.path.join(sys.argv[1], "coffee-orders.csv"))
    workbook(os.path.join(sys.argv[1], "shop-budget.xlsx"))
