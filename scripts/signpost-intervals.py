#!/usr/bin/env python3
import subprocess
import sys
import xml.etree.ElementTree as ET

SUBSYSTEM = "app.whelk.Whelk"


def export(trace):
    query = '/trace-toc/run[@number="1"]/data/table[@schema="OSSignpostIntervals"]'
    return subprocess.run(
        ["xcrun", "xctrace", "export", "--input", trace, "--xpath", query],
        check=True, capture_output=True,
    ).stdout


def rows(document):
    seen = {}
    for row in ET.fromstring(document).iter("row"):
        cells = []
        for cell in row:
            if "ref" in cell.attrib:
                cell = seen[cell.attrib["ref"]]
            for element in cell.iter():
                if "id" in element.attrib:
                    seen[element.attrib["id"]] = element
            cells.append(cell)
        yield cells


def percentile(ordered, fraction):
    return ordered[min(len(ordered) - 1, int(len(ordered) * fraction))]


def main(trace):
    durations = {}
    for cells in rows(export(trace)):
        if len(cells) < 6 or cells[5].text != SUBSYSTEM:
            continue
        durations.setdefault(cells[3].text, []).append(int(cells[1].text) / 1e6)
    for name, values in sorted(durations.items()):
        values.sort()
        print(
            f"{name}: n={len(values)} p50={percentile(values, 0.5):.2f} ms "
            f"p90={percentile(values, 0.9):.2f} ms max={values[-1]:.2f} ms "
            f"total={sum(values):.1f} ms"
        )


if __name__ == "__main__":
    main(sys.argv[1])
