"""Rebuild Write's Win16 glyph records from a private VGA reference session.

Run the offline helper in assets/classic/tooling/tools with the /WRITE argument.
Then run python3 src/write/repack.py /path/to/GLYPHS on the Mac.
"""
from pathlib import Path
from struct import pack, unpack_from
import sys


def encode_glyph(cell: bytes, advance: int, ascent: int) -> bytes:
    # A Win16 memory bitmap is white on reset. Set bits indicate ink here.
    rows = [
        int.from_bytes(cell[y:y + 8], 'big') ^ 0xffffffffffffffff
        for y in range(0, 512, 8)
    ]
    ink = [y for y, row in enumerate(rows) if row]
    if not ink:
        return pack('<BbbBB', advance, 0, 0, 0, 0)
    top = ink[0]
    bottom = ink[-1] + 1
    left = 64 - max(row.bit_length() for row in rows)
    right = 65 - min((row & -row).bit_length() for row in rows if row)
    width = right - left
    stride = (width + 7) // 8
    if left == 0 or right == 64 or bottom == 64:
        raise ValueError('Unexpected ink at cell edge, check font settings')
    # ExtTextOut uses origin (8, 0). Retain negative side bearings.
    result = bytearray(pack('<BbbBB', advance, left - 8, ascent - top,
                            width, bottom - top))
    for row in rows[top:bottom]:
        shifted = (row >> (64 - right)) << (8 * stride - width)
        result.extend(shifted.to_bytes(stride, 'big'))
    return result


def build(source: Path) -> bytes:
    offsets = []
    glyphs = bytearray()
    metrics = bytearray()
    for family, face in enumerate([b'Arial', b'Times New Roman', b'Courier New']):
        for style in range(4):
            for em in (11, 13, 15, 16, 19, 24, 32):
                path = source / f'W{family}{style}{em}.RAW'
                data = path.read_bytes()
                if len(data) != 528 + 224 * 512 or data[16:80].split(b'\0')[0] != face:
                    raise ValueError(f'Unexpected face or short export in {path}')
                height, ascent, descent, _, _, external, _, internal = unpack_from('<8H', data)
                if height != ascent + descent or height - internal != em:
                    raise ValueError(f'Unexpected metrics in {path}')
                metrics.extend([ascent, descent, external])
                for i, advance in enumerate(unpack_from('<224H', data, 80)):
                    offsets.append(len(glyphs))
                    start = 528 + 512 * i
                    glyphs.extend(encode_glyph(data[start:start + 512], advance, ascent))
    return pack(f'<{len(offsets)}I', *offsets) + glyphs + metrics


if __name__ == '__main__':
    (Path(__file__).parents[2] / 'assets/classic/write/strikes.bin').write_bytes(build(Path(sys.argv[1])))
