"""Optional offline conversion of VGA strikes to row-oriented masks.

Usage: python3 assets/classic/tooling/repack.py /path/to/WIN31.7z
Also accepts the path to an unpacked WIN31 directory. The archive path
uses macOS bsdtar. The application and build do not use this script.
"""
from pathlib import Path
import struct
import subprocess
import sys


def repack(fnt: bytes, height: int, *, bold: bool = False) -> bytes:
    # Windows 2.x FNT stores all rows of the leftmost eight columns,
    # followed by all rows of the next eight if present.
    version, size = struct.unpack_from("<HI", fnt)
    start, end, default = fnt[95:98]
    if (version, size, fnt[88]) != (0x200, len(fnt), height):
        raise ValueError("Unexpected strike format")
    output = bytearray()
    for code in range(32, 256):
        index = code - start if start <= code <= end else default
        width, offset = struct.unpack_from("<HH", fnt, 118 + index * 4)
        if width == 0:  # The Symbol strike has unassigned slots.
            output.extend(bytes(1 + 2 * height))
            continue
        if not 1 <= width + bold <= 16:
            raise ValueError("Invalid glyph width")
        output.append(width + bold)
        for row in range(offset, offset + height):
            mask = fnt[row] << 8
            if width > 8:
                mask |= fnt[row + height]
            # 4PLANE/STRBLT.ASM simulated bold adds a one-dot overstrike.
            if bold:
                mask |= mask >> 1
            output.extend(mask.to_bytes(2, "big"))
    return bytes(output)


if __name__ == "__main__":
    source = Path(sys.argv[1])
    for path, output, height in [
        ("SYSTEM/VGA/VGASYS", "system", 16),
        ("SSERIF/HELVE08", "normal", 13),
        ("SSERIF/HELVE08", "normal-bold", 13),
        ("SSERIF/HELVE10", "sans10", 16),
        ("SERIF/TMSRE08", "serif", 13),
        ("SERIF/TMSRE10", "serif10", 16),
        ("SERIF/TMSRE12", "serif12", 19),
        ("SYMBOL/SYME08", "symbol-vga", 13),
        ("FIXED/VGA/VGAFIX", "fixed", 15),
        ("COUR/COURE08", "courier-vga", 13),
        ("COUR/COURE10", "courier-vga10", 16),
        ("COUR/COURE12", "courier-vga12", 20),
    ]:
        filename = f"CORE/FONTS/{path}.FNT"
        if source.is_dir():
            fnt = (source / filename).read_bytes()
        else:
            fnt = subprocess.check_output(
                ["tar", "-xOf", source, f"WIN31/{filename}"]
            )
        data = repack(fnt, height, bold=output == "normal-bold")
        (Path(__file__).parents[1] / 'fonts' / (output + ".bin")).write_bytes(data)
