#include "internal.h"
enum { IDLE, STRING, ESCAPE, HEX, LOW_SLASH, LOW_U, INTEGER, WORD };

static bool codepoint(bs_client_t *c) {
  unsigned u = c->unicode;
  c->lex = STRING;
  if (c->high) {
    if (u < 0xdc00 || u > 0xdfff)
      return false;
    u += 0x10000 + ((c->high - 0xd800) << 10) - 0xdc00;
    c->high = 0;
  } else if (u >= 0xd800 && u <= 0xdfff) {
    if (u >= 0xdc00)
      return false;
    c->high = u;
    c->lex = LOW_SLASH;
    return true;
  }
  if (u < 128)
    return bs_byte(c, u);
  if (u < 2048)
    return bs_byte(c, 192 | (u >> 6)) && bs_byte(c, 128 | (u & 63));
  if (u >= 65536) {
    if (!bs_byte(c, 240 | (u >> 18)) || !bs_byte(c, 128 | ((u >> 12) & 63)))
      return false;
  } else if (!bs_byte(c, 224 | (u >> 12)))
    return false;
  return bs_byte(c, 128 | ((u >> 6) & 63)) && bs_byte(c, 128 | (u & 63));
}
bool bs_json(bs_client_t *c, uint8_t b) {
  bool digit = b >= '0' && b <= '9';
  switch (c->lex) {
  case STRING:
    if (b < 32)
      return false;
    if (b == '"' || b == '\\') {
      if (c->utf_n)
        return false;
      if (b == '\\') {
        c->lex = ESCAPE;
        return true;
      }
      c->token[c->n] = 0;
      c->lex = IDLE;
      return bs_token(c, 's');
    }
    return bs_byte(c, b);
  case LOW_SLASH:
    c->lex = LOW_U;
    return b == '\\';
  case LOW_U:
    if (b != 'u')
      return false; /* fall through */
  case ESCAPE: {
    if (b == 'u') {
      c->digits = c->unicode = 0;
      c->lex = HEX;
      return true;
    }
    const char *esc = "\"\\/bfnrt";
    const char *p = strchr(esc, b);
    c->lex = STRING;
    return b && p && bs_byte(c, "\"\\/\b\f\n\r\t"[p - esc]);
  }
  case HEX: {
    unsigned lower = b | 32;
    if (!digit && (lower < 'a' || lower > 'f'))
      return false;
    c->unicode =
        c->unicode * 16 + (digit ? (unsigned)(b - '0') : lower - 'a' + 10);
    return ++c->digits < 4 || codepoint(c);
  }
  case INTEGER:
    if (digit) {
      if (!c->number)
        return false;
      c->number = c->number * 10 + b - '0';
      return c->number <= BS_MAX_INT;
    }
    c->lex = IDLE;
    if (!bs_token(c, 'n'))
      return false;
    break;
  case WORD:
    if (b >= 'a' && b <= 'z') {
      if (c->n >= 5)
        return false;
      c->token[c->n++] = b;
      return true;
    }
    c->token[c->n] = 0;
    c->lex = IDLE;
    if (strcmp(c->token, "true") && strcmp(c->token, "false") &&
        strcmp(c->token, "null"))
      return false;
    if (!bs_token(c, c->token[0] == 'n' ? '0' : c->token[0]))
      return false;
    break;
  }
  if (b == ' ' || b == '\t')
    return true;
  if (c->done)
    return false;
  if (b == '"') {
    c->lex = STRING;
    c->n = 0;
    return true;
  }
  if (digit) {
    c->lex = INTEGER;
    c->number = b - '0';
    return true;
  }
  if (b == 'n' || b == 't' || b == 'f') {
    c->lex = WORD;
    c->token[0] = b;
    c->n = 1;
    return true;
  }
  return b && strchr("{}[],:", b) && bs_token(c, b);
}
