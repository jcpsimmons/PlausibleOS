# VGA font strikes

These are the original Windows 3.1 strikes, used when the classic pack is selected. Each face has
224 records in Windows character order from 0x20 through 0xff. A record starts
with one byte of advance, followed by the top-to-bottom monochrome rows, most
significant bit at the left. `src/gdi/text.rs` defines the number of bytes per
row, negative left bearing allowance, ascent, height and leading for each
strike. The Metal presentation path only sees the final RGB canvas.

The following tools rebuild these assets offline. The default PDL pack
does not use them.

## Bitmap fonts

From the repository root, run either command with your original source path.

```sh
python3 assets/classic/tooling/repack.py /path/to/WIN31
python3 assets/classic/tooling/repack.py /path/to/WIN31.7z
```

The converter reads the FNT character table, transposes the eight-pixel-wide
column strips into rows and synthesizes the VGA one-dot bold overstrike on
MS Sans Serif. The archive path uses macOS bsdtar.

## Extended glyphs

`extended.bin` holds characters that the original strikes lack, drawn once by CoreText for hosts that do not have it. The Mac app does not read it. Rebuild it on a Mac.

```sh
EXTENDED_GLYPHS=$PWD/assets/extended.bin cargo test --lib rebuild_extended -- --ignored
```

## TrueType strikes

`tools/GLYPHS.C` is a small reference exporter written for this project.
It requests each LOGFONT size from Windows 3.1, renders one character at a
time in a 64 by 64 monochrome memory DC and records its pixels and metrics.
Rendering offscreen keeps the original TrueType hinting, including negative
side bearings. No screenshot or screen pixels enter the output.

Use a scratch Windows 3.1 VGA installation with the stock TrueType faces
installed and enabled. Copy GLYPHS.C and GLYPHS.DEF to an empty
`C:\GLYPHS` directory with DOS line endings. Supply WINSTUB.EXE from the SDK
beside them. With the Win16 compiler, include and library paths configured,
run the following commands in that directory.

```bat
cl -c -AM -Gsw -Zpe -Os -W3 glyphs.c
link4 /NOD /NOE /align:16 glyphs,glyphs.exe,,libw mlibcew,glyphs.def
rc glyphs.exe
win C:\GLYPHS\GLYPHS.EXE
```

Each output file contains eight little-endian metric words, a 64-byte face
name, 224 two-byte advances and 224 monochrome bitmaps. The glyph origin is
eight pixels from the left edge of each cell. Run the converter on the Mac
and verify that rendering reconstructs the original GetBitmapBits digests.

```sh
python3 assets/classic/tooling/strikes.py /path/to/GLYPHS
cargo test --lib gdi
```

## Write

Run the exporter a second time with the `/WRITE` argument for the document
renderer. It records Arial, Times New Roman and Courier New in regular, bold,
italic and bold italic at seven em sizes. `src/write/repack.py` trims empty
rows and columns, preserves the advance and baseline offsets, then appends
the original ascent, descent and external leading for each strike.

```bat
win C:\GLYPHS\GLYPHS.EXE /WRITE
```

```sh
python3 src/write/repack.py /path/to/GLYPHS
cargo test --lib write
```
