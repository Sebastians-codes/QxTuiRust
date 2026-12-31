"""Packs the drawings of the signs, a text file for each size (icons-<px>.txt: `name U+XXXX width
height`, then a row of hex digits for each row of pixels), into the icons-<px>.bin beside this.

    python3 pack.py <the folder of the text files>

A sign is its width, its height, the first of its columns with anything in it and the one after
the last, a byte each, its character in two, the low one first, and then a byte of coverage for
each pixel, row after row. The order is the one ../icons.rs counts on."""

import pathlib
import sys

ORDER = """settings folder file search save warning info error git-branch terminal close add check
cross chevron-up chevron-down chevron-left chevron-right arrow-up arrow-down arrow-left
arrow-right enter split-left split-right split-bottom checkbox-off checkbox-on radio-off radio-on
switch-off switch-on spinner-0 spinner-1 spinner-2 spinner-3 spinner-4 spinner-5 spinner-6
spinner-7 spinner-8 spinner-9 bell edit delete play home picture film music archive code pdf
text download drive usb server clock arrow-up-right remove split grid list""".split()

for side in (16, 20, 22, 24, 28):
    drawn = pathlib.Path(sys.argv[1], f"icons-{side}.txt").read_text().splitlines()
    rows = iter(line for line in drawn if not line.startswith("#"))
    signs = {}
    for head in rows:
        name, char, width, height = head.split()
        width, height = int(width), int(height)
        lines = [bytes.fromhex(next(rows)) for _ in range(height)]
        assert all(len(line) == width for line in lines), (side, name)
        inked = [x for x in range(width) if any(line[x] for line in lines)]
        start = [width, height, inked[0], inked[-1] + 1]
        signs[name] = bytes(start) + int(char[2:], 16).to_bytes(2, "little") + b"".join(lines)
    assert sorted(signs) == sorted(ORDER), (side, set(signs) ^ set(ORDER))
    packed = b"".join(signs[name] for name in ORDER)
    pathlib.Path(__file__).with_name(f"icons-{side}.bin").write_bytes(packed)
    print(side, len(signs), "signs", len(packed), "bytes")
