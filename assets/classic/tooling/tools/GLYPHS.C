/*
 * Offline reference tool for a stock Win16 VGA session.
 * Draw each character in a private memory DC, then export the advance
 * and monochrome bits. The Rust application embeds only repacked masks.
 */
#include <windows.h>

static unsigned char bitmap[512];
static int widths[224];

static BOOL extract(HDC dc, LPSTR name, int size, int weight, BYTE italic, LPSTR dst)
{
    HFILE out;
    HFONT font, prev;
    HBITMAP bmp, prevbmp;
    TEXTMETRIC tm;
    int i;
    WORD header[8];
    char letter;
    RECT bounds;
    char text[64];
    BOOL ok = FALSE;

    out = _lcreat(dst, 0);
    if (out == HFILE_ERROR)
        return FALSE;
    font = CreateFont(size, 0, 0, 0, weight, italic, 0, 0,
                      DEFAULT_CHARSET, 0, 0, 0, 0, name);
    if (!font)
        goto close;
    prev = SelectObject(dc, font);
    bmp = CreateBitmap(64, 64, 1, 1, NULL);
    if (!bmp)
        goto release;
    for (i = 0; i < 64; i++)
        text[i] = 0;
    if (!GetTextMetrics(dc, &tm) || !GetTextFace(dc, 64, text) ||
        lstrcmp(name, text) || !GetCharWidth(dc, 32, 255, widths))
        goto cleanup;
    header[0] = tm.tmHeight;
    header[1] = tm.tmAscent;
    header[2] = tm.tmDescent;
    header[3] = tm.tmMaxCharWidth;
    header[4] = tm.tmCharSet;
    header[5] = tm.tmExternalLeading;
    header[6] = tm.tmOverhang;
    header[7] = tm.tmInternalLeading;
    if (_lwrite(out, (LPSTR)header, 16) != 16 ||
        _lwrite(out, text, 64) != 64 ||
        _lwrite(out, (LPSTR)widths, sizeof(widths)) != sizeof(widths))
        goto cleanup;

    bounds.left = bounds.top = 0;
    bounds.right = bounds.bottom = 64;
    SetBkColor(dc, RGB(255, 255, 255));
    SetTextColor(dc, RGB(0, 0, 0));
    SetBkMode(dc, OPAQUE);
    for (i = 32; i <= 255; i++) {
        BOOL drawn;
        letter = (char)i;
        prevbmp = SelectObject(dc, bmp);
        drawn = ExtTextOut(dc, 8, 0, ETO_CLIPPED | ETO_OPAQUE,
                           &bounds, &letter, 1, NULL);
        SelectObject(dc, prevbmp);
        if (!drawn || GetBitmapBits(bmp, 512L, bitmap) != 512L ||
            _lwrite(out, (LPSTR)bitmap, 512) != 512)
            goto cleanup;
    }
    ok = TRUE;
cleanup:
    DeleteObject(bmp);
release:
    SelectObject(dc, prev);
    DeleteObject(font);
close:
    _lclose(out);
    return ok;
}

static BOOL desktop_faces(HDC dc)
{
    BOOL ok;
    ok = TRUE;
    ok &= extract(dc, "Arial", -13, 0, 0, "C:\\GLYPHS\\ARIAL13.RAW");
    ok &= extract(dc, "Arial", -13, 700, 0, "C:\\GLYPHS\\ARIAL13B.RAW");
    ok &= extract(dc, "Arial", -15, 700, 0, "C:\\GLYPHS\\ARIAL15B.RAW");
    ok &= extract(dc, "Arial", -16, 700, 0, "C:\\GLYPHS\\ARIAL16B.RAW");
    ok &= extract(dc, "Arial", -19, 0, 0, "C:\\GLYPHS\\ARIAL19.RAW");
    ok &= extract(dc, "Arial", -20, 0, 0, "C:\\GLYPHS\\ARIAL20.RAW");
    ok &= extract(dc, "Arial", -21, 0, 0, "C:\\GLYPHS\\ARIAL21.RAW");
    ok &= extract(dc, "Arial", -27, 0, 0, "C:\\GLYPHS\\ARIAL27.RAW");
    ok &= extract(dc, "Arial", -28, 0, 0, "C:\\GLYPHS\\ARIAL28.RAW");
    ok &= extract(dc, "Arial", 14, 0, 0, "C:\\GLYPHS\\ARIAL.RAW");
    ok &= extract(dc, "Arial", 14, 700, 0, "C:\\GLYPHS\\ARIALB.RAW");
    ok &= extract(dc, "Courier New", -18, 0, 0, "C:\\GLYPHS\\COUR18.RAW");
    ok &= extract(dc, "Courier New", -25, 0, 0, "C:\\GLYPHS\\COUR25.RAW");
    ok &= extract(dc, "Times New Roman", -21, 0, 0, "C:\\GLYPHS\\TIMES21.RAW");
    ok &= extract(dc, "Times New Roman", -29, 0, 0, "C:\\GLYPHS\\TIMES29.RAW");
    ok &= extract(dc, "Courier New", 14, 0, 0, "C:\\GLYPHS\\COURIER.RAW");
    ok &= extract(dc, "Symbol", 14, 0, 0, "C:\\GLYPHS\\SYMBOL.RAW");
    ok &= extract(dc, "Times New Roman", -13, 0, 0, "C:\\GLYPHS\\TIMES13.RAW");
    ok &= extract(dc, "Times New Roman", -15, 0, 0, "C:\\GLYPHS\\TIMES15.RAW");
    ok &= extract(dc, "Times New Roman", -15, 0, 1, "C:\\GLYPHS\\TIMES15I.RAW");
    ok &= extract(dc, "Times New Roman", 14, 0, 0, "C:\\GLYPHS\\TIMES.RAW");
    ok &= extract(dc, "Wingdings", 14, 0, 0, "C:\\GLYPHS\\WINGDING.RAW");
    return ok;
}

/* Write stores the three faces by family, style bits, then pixel size. */
static BOOL write_faces(HDC dc)
{
    static char *names[] = { "Arial", "Times New Roman", "Courier New" };
    static short sizes[] = { 11, 13, 15, 16, 19, 24, 32 };
    int f, s, i;
    char file[40];
    for (f = 0; f < 3; f++) {
        for (s = 0; s < 4; s++) {
            for (i = 0; i < 7; i++) {
                wsprintf(file, "C:\\GLYPHS\\W%d%d%d.RAW", f, s, sizes[i]);
                if (!extract(dc, names[f], -sizes[i], (s & 1) ? 700 : 0,
                             (BYTE)((s & 2) != 0), file))
                    return FALSE;
            }
        }
    }
    return TRUE;
}

int PASCAL WinMain(HINSTANCE h, HINSTANCE p, LPSTR cmd, int mode)
{
    HDC screen, dc;
    BOOL ok;
    screen = GetDC(NULL);
    if (!screen)
        return 1;
    dc = CreateCompatibleDC(screen);
    ReleaseDC(NULL, screen);
    if (!dc)
        return 1;
    ok = (lstrcmpi(cmd, "/WRITE") == 0) ? write_faces(dc) : desktop_faces(dc);
    DeleteDC(dc);
    return ok ? 0 : 1;
}
