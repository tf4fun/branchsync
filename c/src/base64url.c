#include "internal.h"
static const char digits[] =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
void bs_encode(const uint8_t *p, size_t n, char *out) {
  unsigned v = 0, bits = 0;
  while (n--) {
    v = v << 8 | *p++;
    bits += 8;
    while (bits >= 6) {
      bits -= 6;
      *out++ = digits[(v >> bits) & 63];
    }
  }
  if (bits)
    *out++ = digits[(v << (6 - bits)) & 63];
  *out = 0;
}
bool bs_decode(const char *s, size_t n, uint8_t *out) {
  if (strlen(s) != (8 * n + 5) / 6)
    return false;
  unsigned v = 0, bits = 0;
  while (*s) {
    const char *p = strchr(digits, *s++);
    if (!p)
      return false;
    v = v << 6 | (unsigned)(p - digits);
    bits += 6;
    if (bits >= 8) {
      bits -= 8;
      *out++ = v >> bits;
    }
  }
  return !(v & ((1u << bits) - 1));
}
