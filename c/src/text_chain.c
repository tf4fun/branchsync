#include "internal.h"
static void begin(bs_chain *t) {
  bs_sha_init(&t->current);
  bs_sha_add(&t->current, t->before, 32);
  t->start = t->length;
}
void bs_chain_init(bs_chain *t, uint64_t offset, const uint8_t before[32]) {
  memset(t, 0, sizeof *t);
  t->length = offset;
  memcpy(t->before, before, 32);
  begin(t);
}
bool bs_chain_add(bs_chain *t, const uint8_t *p, size_t n) {
  if (!bs_scalar(p, n) || t->length + n > BS_MAX_INT)
    return false;
  if (t->length - t->start + n > BS_L) {
    bs_sha_final(&t->current, t->before);
    unsigned i = t->cursor++ % 4;
    t->cut[i].offset = t->length;
    memcpy(t->cut[i].hash, t->before, 32);
    begin(t);
  }
  bs_sha_add(&t->current, p, n);
  t->length += n;
  return true;
}
void bs_text_hash(const bs_chain *t, uint8_t out[32]) {
  bs_sha s;
  bs_sha_init(&s);
  bs_sha_add(&s, "t", 1);
  for (int i = 7; i >= 0; i--) {
    uint8_t b = t->length >> (8 * i);
    bs_sha_add(&s, &b, 1);
  }
  if (t->length == t->start)
    memcpy(out, t->before, 32);
  else
    bs_sha_final(&t->current, out);
  bs_sha_add(&s, out, 32);
  bs_sha_final(&s, out);
}
