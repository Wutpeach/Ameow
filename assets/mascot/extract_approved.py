"""Extract approved One Cat 04 vectors without copying its demonstration controls.

Usage: python assets/mascot/extract_approved.py <Ameow-One-Cat-04.html>
"""
from pathlib import Path
import json
import sys
import xml.etree.ElementTree as ET

ET.register_namespace("", "http://www.w3.org/2000/svg")
ET.register_namespace("xlink", "http://www.w3.org/1999/xlink")
source = Path(sys.argv[1]).read_text(encoding="utf8")
drawings = json.JSONDecoder().raw_decode(source.split("const drawings=", 1)[1])[0]
for index, coat in enumerate(("light", "night", "blue", "apricot")):
    for part, art in zip(("compact", "corner"), drawings[index]):
        if part == "corner":
            root = ET.fromstring(art)
            body = root[0]
            paws = list(body)[1:]
            left = ET.SubElement(body, "{http://www.w3.org/2000/svg}g", {"id": "paw0"})
            right = ET.SubElement(body, "{http://www.w3.org/2000/svg}g", {"id": "paw1"})
            for i, node in enumerate(paws):
                body.remove(node)
                is_left = i % 2 == 0 if len(paws) == 4 else i in (0, 1, 2, 6)
                (left if is_left else right).append(node)
            art = ET.tostring(root, encoding="unicode")
        Path(__file__).with_name(f"{coat}-02-{part}.svg").write_text(art, encoding="utf8")
