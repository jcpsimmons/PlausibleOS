/* PlausibleOS app ABI, version 1. docs/APPS.md describes every function.
 *
 * Build a module without a C library. rust-lld ships with Rust.
 *   clang --target=wasm32 -O2 -nostdlib -ffreestanding -c hello.c
 *   rust-lld -flavor wasm --no-entry --export=pos_init --export=pos_event \
 *     --export=pos_draw -o app.wasm hello.o
 */
#ifndef POS_H
#define POS_H

/* You define these three. pos_event returns 0, except that a nonzero answer
 * to POS_FILE_OPENED refuses the file. */
void pos_init(void);
int pos_event(int kind, int a, int b, int c, int d);
void pos_draw(int width, int height);

enum {
  POS_MOUSE_DOWN = 1, /* x, y, button, clicks */
  POS_MOUSE_UP,       /* x, y, button */
  POS_MOUSE_MOVE,     /* x, y */
  POS_SCROLL,         /* x, y, columns, lines */
  POS_KEY,            /* key code */
  POS_TEXT,           /* byte count, text in pos_data_read */
  POS_PASTE,          /* byte count, text in pos_data_read */
  POS_TICK,           /* milliseconds */
  POS_RESIZE,         /* width, height */
  POS_COMMAND,        /* menu item id */
  POS_BLUR,
  POS_FILE_NEW,
  POS_FILE_OPENED, /* byte count, contents in pos_data_read */
  POS_FILE_SAVE,   /* answer with pos_file_write */
  POS_FILE_SAVED,
  POS_SUSPEND, /* answer with pos_state_save */
  POS_RESTORE  /* byte count, state in pos_data_read */
};

/* Other keys use their Unicode value: 8, 9, 13, 27, 32 and 127 for
 * Backspace, Tab, Enter, Escape, Space and Delete. */
enum {
  POS_LEFT = 0x110001,
  POS_RIGHT,
  POS_UP,
  POS_DOWN,
  POS_HOME,
  POS_END,
  POS_PAGE_UP,
  POS_PAGE_DOWN,
  POS_INSERT,
  POS_F0 = 0x110100 /* F1 is POS_F0 + 1 */
};

#define POS_IMPORT(name) __attribute__((import_module("pos"), import_name(#name)))

/* Text is UTF-8 with a byte length. It needs no terminator. */
POS_IMPORT(fill) void pos_fill(int x, int y, int w, int h, int color);
POS_IMPORT(frame) void pos_frame(int x, int y, int w, int h, int color);
POS_IMPORT(line) void pos_line(int x0, int y0, int x1, int y1, int color);
POS_IMPORT(pixel) void pos_pixel(int x, int y, int color);
POS_IMPORT(ellipse) void pos_ellipse(int x, int y, int w, int h, int pen, int brush);
POS_IMPORT(polygon) void pos_polygon(const int *points, int count, int color);
POS_IMPORT(text) void pos_text(int x, int y, const char *ptr, int len, int font, int color);
POS_IMPORT(bevel) void pos_bevel(int x, int y, int w, int h, int pressed);
POS_IMPORT(button) void pos_button(int x, int y, int w, int h, const char *ptr, int len, int flags);
POS_IMPORT(bitmap) void pos_bitmap(int x, int y, int w, int h, const unsigned *pixels);
POS_IMPORT(bitmap16) void pos_bitmap16(int x, int y, int w, int h, const unsigned char *indices);
POS_IMPORT(invert) void pos_invert(int x, int y, int w, int h);
POS_IMPORT(clip_push) void pos_clip_push(int x, int y, int w, int h);
POS_IMPORT(clip_pop) void pos_clip_pop(void);
POS_IMPORT(text_width) int pos_text_width(int font, const char *ptr, int len);
POS_IMPORT(font_height) int pos_font_height(int font);
POS_IMPORT(sys_color) int pos_sys_color(int index);
POS_IMPORT(is_active) int pos_is_active(void);
POS_IMPORT(mods) int pos_mods(void);
POS_IMPORT(ticks) int pos_ticks(void);
POS_IMPORT(random) int pos_random(void);
POS_IMPORT(data_len) int pos_data_len(void);
POS_IMPORT(data_read) int pos_data_read(void *ptr, int cap);
POS_IMPORT(redraw) void pos_redraw(void);
POS_IMPORT(set_title) void pos_set_title(const char *ptr, int len);
POS_IMPORT(set_cursor) void pos_set_cursor(int cursor);
POS_IMPORT(set_timer) void pos_set_timer(int ms);
POS_IMPORT(menu_clear) void pos_menu_clear(void);
POS_IMPORT(menu_add) int pos_menu_add(const char *ptr, int len);
POS_IMPORT(menu_item) int pos_menu_item(int id, const char *ptr, int len, int flags);
POS_IMPORT(message) int pos_message(const char *ptr, int len);
POS_IMPORT(resize) int pos_resize(int w, int h);
POS_IMPORT(close) int pos_close(void);
POS_IMPORT(state_save) int pos_state_save(const void *ptr, int len);
POS_IMPORT(log) void pos_log(const char *ptr, int len);
POS_IMPORT(fail) void pos_fail(const char *ptr, int len);

/* Needs "files" in the manifest. */
POS_IMPORT(file_new) int pos_file_new(void);
POS_IMPORT(file_open) int pos_file_open(void);
POS_IMPORT(file_save) int pos_file_save(void);
POS_IMPORT(file_save_as) int pos_file_save_as(void);
POS_IMPORT(file_write) int pos_file_write(const void *ptr, int len);
POS_IMPORT(file_name) int pos_file_name(char *ptr, int cap);
POS_IMPORT(set_dirty) void pos_set_dirty(int dirty);

/* Needs "clipboard" in the manifest. */
POS_IMPORT(clipboard_copy) int pos_clipboard_copy(const char *ptr, int len);
POS_IMPORT(clipboard_paste) int pos_clipboard_paste(void);

/* Needs "clock" in the manifest. */
POS_IMPORT(local_time) int pos_local_time(int *ptr);

#endif
