#!/usr/bin/env python3
"""Pack the public domain X11 misc-fixed 7x13 strike in code page 437 order.

Terminal draws bulletin boards with this face. The input is 7x13.bdf from the
X.Org font-misc-misc package. The output holds 256 glyphs of 13 row bytes,
most significant bit at the left. Codes 0 to 31 stay blank because Terminal
treats those bytes as controls.
"""
import sys

ROWS, ASCENT = 13, 11


def glyphs(path):
    table, code, box, rows = {}, None, None, None
    for line in open(path, encoding="latin-1"):
        word = line.split()
        if not word:
            continue
        if word[0] == "ENCODING":
            code = int(word[1])
        elif word[0] == "BBX":
            box = [int(n) for n in word[1:]]
        elif word[0] == "BITMAP":
            rows = []
        elif word[0] == "ENDCHAR":
            out = bytearray(ROWS)
            top = ASCENT - box[3] - box[1]
            for y, bits in enumerate(rows):
                if 0 <= top + y < ROWS:
                    out[top + y] = (bits >> box[2]) & 0xFE
            table[code], rows = bytes(out), None
        elif rows is not None:
            rows.append(int(word[0][:2], 16))
    return table


def main():
    source, target = sys.argv[1:]
    table = glyphs(source)
    data = bytearray()
    for byte in range(256):
        if byte < 32 or byte == 127:
            data += bytes(ROWS)
        else:
            data += table[ord(bytes([byte]).decode("cp437"))]
    open(target, "wb").write(data)


if __name__ == "__main__":
    main()
