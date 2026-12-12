#include "internal.h"
void bs_init(bs_client_t *c) {
  memset(c, 0, sizeof *c);
  c->limit = BS_MAX_INT;
}
static bool consume(bs_client_t *c, uint8_t b) {
  if (c->overflow || ++c->frame > c->limit)
    return false;
  if (c->cr && b != '\n')
    return false;
  c->cr = b == '\r';
  if (c->cr)
    return true;
  if (!c->prefix && b == ':') {
    c->comment = true;
    c->prefix = 5;
    return true;
  }
  if (c->prefix < 5)
    return b == "data:"[c->prefix++];
  if (c->prefix == 5) {
    if (b != '\n')
      return c->comment || bs_json(c, b);
    if (!c->comment && (!c->done || c->lex))
      return false;
    c->prefix++;
    return true;
  }
  if (b != '\n')
    return false;
  if (!c->comment) {
    if (c->mode == OVERFLOW) {
      c->overflow = true;
      c->overflow_count++;
    } else
      memcpy(c->versions, c->next, sizeof c->versions);
    c->hello = true;
  }
  if (c->frame > c->max_wire_event_bytes)
    c->max_wire_event_bytes = c->frame;
  c->frame = c->prefix = c->pc = c->seen = 0;
  c->comment = c->done = false;
  return true;
}
bool bs_feed(bs_client_t *c, uint8_t b) {
  c->bytes_received++;
  if (c->failed || !consume(c, b)) {
    c->failed = true;
    c->used = 0;
    return false;
  }
  return true;
}
bool bs_finish(bs_client_t *c) {
  if (!c->hello || c->frame || c->failed) {
    c->failed = true;
    c->used = 0;
    return false;
  }
  return true;
}
