/* The three exports a module needs, without any library. */
#include "pos.h"

static int clicks;

static int number(char *out, int n) {
  char digits[10];
  int count = 0, i;
  do digits[count++] = '0' + n % 10;
  while (n /= 10);
  for (i = 0; i < count; i++) out[i] = digits[count - 1 - i];
  return count;
}

void pos_init(void) {}

int pos_event(int kind, int a, int b, int c, int d) {
  if (kind == POS_MOUSE_DOWN) {
    clicks++;
    pos_redraw();
  }
  return 0;
}

void pos_draw(int width, int height) {
  char text[10];
  pos_fill(0, 0, width, height, 0xc3c7cb);
  pos_text(12, 12, "Clicks:", 7, 0, 0);
  pos_text(80, 12, text, number(text, clicks), 0, 0x0000aa);
}
