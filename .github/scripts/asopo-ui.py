#!/usr/bin/env python3
"""asopo-ui.py <dump.xml> text|desc|id <regex>: centro "x y" del primer nodo que coincide (sale 1 si no hay)."""
import re, sys, xml.etree.ElementTree as ET
f, kind, pat = sys.argv[1], sys.argv[2], sys.argv[3]
attrs = {'text': ['text'], 'desc': ['content-desc'], 'id': ['resource-id'], 'any': ['text', 'content-desc']}[kind]
try:
    nodes = list(ET.parse(f).getroot().iter('node'))
except Exception:
    sys.exit(1)
rx = re.compile(pat, re.I)
for n in nodes:
    v = ' '.join(n.get(x) or '' for x in attrs).strip()
    if v and rx.search(v):
        m = re.match(r'\[(\d+),(\d+)\]\[(\d+),(\d+)\]', n.get('bounds', ''))
        if m:
            x1, y1, x2, y2 = map(int, m.groups())
            print((x1 + x2) // 2, (y1 + y2) // 2)
            sys.exit(0)
sys.exit(1)
