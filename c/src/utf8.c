#include "internal.h"
unsigned bs_width(uint8_t b) {
  return b < 128    ? 1
         : b < 194  ? 0
         : b < 224  ? 2
         : b < 240  ? 3
         : b <= 244 ? 4
                    : 0;
}
bool bs_scalar(const uint8_t *p, size_t n) {
  if (!n || bs_width(*p) != n)
    return false;
  for (size_t i = 1; i < n; i++)
    if ((p[i] & 192) != 128)
      return false;
  return !((*p == 224 && p[1] < 160) || (*p == 237 && p[1] >= 160) ||
           (*p == 240 && p[1] < 144) || (*p == 244 && p[1] >= 144));
}
bool bs_trim(const uint8_t *p, size_t n, size_t count) {
  if (count > n)
    return false;
  for (size_t i = 0; i < n;) {
    size_t w = bs_width(p[i]);
    if (w > n - i || !bs_scalar(p + i, w) || (i < count && i + w > count))
      return false;
    i += w;
  }
  return true;
}
bool bs_byte(bs_client_t *c, uint8_t b) {
  if (!c->utf_n)
    c->utf_need = bs_width(b);
  if (!c->utf_need)
    return false;
  c->utf[c->utf_n++] = b;
  if (c->utf_n < c->utf_need)
    return true;
  c->utf_n = 0;
  if (!bs_scalar(c->utf, c->utf_need))
    return false;
  if (!c->text) {
    if (!b || c->n + c->utf_need >= sizeof c->token)
      return false;
    memcpy(c->token + c->n, c->utf, c->utf_need);
    c->n += c->utf_need;
    return true;
  }
  if (c->skip)
    return true;
  if (!bs_chain_add(&c->chain, c->utf, c->utf_need))
    return false;
  for (unsigned i = 0; i < c->utf_need; i++) {
    c->ring[c->tail] = c->utf[i];
    c->tail = (c->tail + 1) % BS_RING;
    if (c->used < BS_RING)
      c->used++;
  }
  while (c->used &&
         (c->ring[(c->tail + BS_RING - c->used) % BS_RING] & 192) == 128)
    c->used--;
  return true;
}
