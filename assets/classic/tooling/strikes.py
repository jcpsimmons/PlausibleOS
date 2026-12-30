"""Repack off-screen Win16 TrueType exports from GLYPHS.EXE.

Usage: python3 assets/classic/tooling/strikes.py /path/to/GLYPHS
These files contain individual glyph masks, advances and no screen data.
"""
from pathlib import Path
import struct
import sys


def repack(raw: bytes, height: int, ascent: int, margin: int, pitch: int) -> bytes:
    if len(raw) != 528 + 224 * 512 or struct.unpack_from("<HH", raw) != (height, ascent):
        raise ValueError("Wrong font or size")
    output = bytearray()
    for idx, advance in enumerate(struct.unpack_from("<224H", raw, 80)):
        output.append(advance)
        origin = 528 + 512 * idx
        for row in range(64):
            bits = int.from_bytes(raw[origin + row * 8:origin + row * 8 + 8], "big")
            ink = ((1 << 64) - 1) ^ bits
            # Win16 emitted a monochrome 64x64 cell with x origin 8.
            # Retain horizontal overhang on both sides of the advance.
            shift = 64 - (8 - margin) - 8 * pitch
            chunk = ink >> shift
            if chunk << shift != ink or (row >= height and chunk):
                raise ValueError("Clipped glyph")
            if row < height:
                output.extend(chunk.to_bytes(pitch, "big"))
    return bytes(output)


if __name__ == "__main__":
    src = Path(sys.argv[1])
    for filename, height, ascent, margin, pitch in [
        ("SYMBOL", 13, 11, 2, 2),
        ("WINGDING", 14, 11, 1, 4),
        ("COURIER", 14, 11, 1, 2),
        ("COUR18", 20, 15, 1, 2),
        ("COUR25", 29, 22, 1, 4),
        ("TIMES21", 23, 18, 2, 4),
        ("TIMES29", 33, 26, 2, 4),
        ("TIMES", 14, 11, 1, 2),
        ("ARIAL", 14, 11, 1, 2),
        ("ARIALB", 14, 11, 1, 2),
        ("ARIAL13", 16, 13, 1, 2),
        ("ARIAL13B", 16, 13, 1, 2),
        ("ARIAL21", 24, 19, 1, 4),
        ("ARIAL28", 32, 26, 1, 4),
        ("TIMES13", 15, 12, 1, 2),
        ("ARIAL15B", 18, 14, 1, 4),
        ("ARIAL16B", 19, 15, 1, 4),
        ("ARIAL19", 22, 18, 1, 4),
        ("TIMES15", 17, 13, 1, 2),
        ("TIMES15I", 16, 13, 2, 4),
        ("ARIAL20", 23, 19, 1, 4),
        ("ARIAL27", 32, 26, 1, 4),
    ]:
        raw = (src / f"{filename}.RAW").read_bytes()
        name = next(
            face for prefix, face in [
                ("ARIAL", b"Arial"),
                ("TIMES", b"Times New Roman"),
                ("COUR", b"Courier New"),
                ("SYMBOL", b"Symbol"),
                ("WINGDING", b"Wingdings"),
            ] if filename.startswith(prefix)
        )
        if raw[16:80].split(b"\0")[0] != name:
            raise ValueError(f"Windows substituted a different face for {filename}")
        data = repack(raw, height, ascent, margin, pitch)
        (Path(__file__).parents[1] / 'fonts' / (filename.lower() + ".bin")).write_bytes(data)
