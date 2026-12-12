#include "internal.h"

enum { PRIMARY, HEAD, STATUS };
static bool eq(const char *a, const char *b) { return strcmp(a, b) == 0; }
static bool safe(const char *s, size_t cap) {
  size_t n = strlen(s);
  return n && n < cap &&
         strspn(s, "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456"
                   "789_-") == n;
}
static bool select_path(bs_client_t *c) {
  const char *p = c->token;
  if (eq(p, "/books/B/op"))
    c->which = HEAD;
  else if (eq(p, "/views/B/status"))
    c->which = STATUS;
  else {
    if (c->primary[0] && !eq(p, c->primary))
      return false;
    c->body = !strncmp(p, "/books/B/chapters/", 18);
    if (c->body) {
      if (!p[18] || strspn(p + 18, "0123456789") != strlen(p + 18))
        return false;
    } else if (!eq(p, "/views/B/latest"))
      return false;
    strcpy(c->primary, p);
    c->which = PRIMARY;
  }
  unsigned bit = 1u << c->which;
  if (c->seen & bit)
    return false;
  c->seen |= bit;
  return true;
}
static void add(bs_sha *s, const char *p) { bs_sha_add(s, p, strlen(p)); }
static void decimal(bs_sha *s, uint64_t n) {
  char buf[20];
  unsigned i = sizeof buf;
  do {
    buf[--i] = '0' + n % 10;
    n /= 10;
  } while (n);
  bs_sha_add(s, buf + i, sizeof buf - i);
}
// Reader's bounded header alphabet needs no JSON escaping. Emit JCS order
// independently of the wire order, including body before chapter.
static void digest(bs_client_t *c, char out[23]) {
  bs_sha s;
  uint8_t hash[32];
  char text[44];
  bs_header *h = &c->head;
  bs_sha_init(&s);
  if (c->which == PRIMARY) {
    bs_text_hash(&c->chain, hash);
    bs_encode(hash, 32, text);
    if (c->body) {
      add(&s, "v{\"body\":\"#");
      add(&s, text);
      add(&s, "\",\"chapter\":");
      decimal(&s, h->chapter);
    } else {
      add(&s, "v{\"chapter\":");
      decimal(&s, h->chapter);
      add(&s, ",\"text\":\"#");
      add(&s, text);
      add(&s, "\"");
    }
  } else if (c->which == HEAD) {
    add(&s, "v{\"after\":");
    if (h->after[0]) {
      add(&s, "\"");
      add(&s, h->after);
      add(&s, "\"");
    } else
      add(&s, "null");
    add(&s, ",\"id\":\"");
    add(&s, h->id);
    add(&s, "\",\"kind\":\"");
    add(&s, h->kind);
    add(&s, "\",\"status\":\"");
    add(&s, h->status);
    add(&s, "\"");
  } else {
    add(&s, "v{\"chapter\":");
    decimal(&s, h->status_chapter);
    add(&s, ",\"operation\":\"");
    add(&s, h->operation);
    add(&s, h->pending ? "\",\"pending\":true" : "\",\"pending\":false");
  }
  add(&s, "}");
  bs_sha_final(&s, hash);
  bs_encode(hash, 16, out);
}
static bool reset_text(bs_client_t *c) {
  if (c->skip)
    return true;
  if (c->offset > c->length ||
      (!c->offset && memcmp(c->seed, (uint8_t[32]){0}, 32)))
    return false;
  bs_chain_init(&c->chain, c->offset, c->seed);
  c->used = c->tail = 0;
  return true;
}
static bool roll(bs_client_t *c) {
  if (c->rolling || c->expect_seed || !c->number)
    return false;
  uint64_t next = c->offset + c->number;
  for (unsigned i = 0; i < 4; i++) {
    if (c->chain.cut[i].offset != next)
      continue;
    c->offset = next;
    c->rolling = true;
    memcpy(c->seed, c->chain.cut[i].hash, 32);
    if (c->used > c->chain.length - next)
      c->used = c->chain.length - next;
    return true;
  }
  return false;
}
static bool field(bs_client_t *c, const char *name) {
  const char *p = c->body ? "/body" : "/text";
  return !strncmp(c->path, p, 5) && eq(c->path + 5, name);
}
static bool set_field(bs_client_t *c, int t) {
  bs_header *h = &c->head;
  const char *p = c->path, *v = c->token;
  if (c->which == PRIMARY) {
    if (eq(p, "/chapter") && t == 'n') {
      h->chapter = c->number;
      return true;
    }
    if (field(c, "/length") && t == 'n') {
      c->length = c->number;
      return c->length == c->chain.length;
    }
    if (field(c, "/offset") && t == 'n' && c->rolling &&
        c->number == c->offset) {
      c->rolling = false;
      c->expect_seed = true;
      return true;
    }
    if (field(c, "/before") && t == 's' && c->expect_seed) {
      uint8_t b[32];
      c->expect_seed = false;
      return bs_decode(v, 32, b) && !memcmp(b, c->seed, 32);
    }
    return false;
  }
  if (c->which == STATUS) {
    if (eq(p, "/chapter") && t == 'n') {
      h->status_chapter = c->number;
      return true;
    }
    if (eq(p, "/pending") && (t == 't' || t == 'f')) {
      h->pending = t == 't';
      return true;
    }
    if (eq(p, "/operation") && t == 's' && safe(v, sizeof h->operation)) {
      strcpy(h->operation, v);
      return true;
    }
    return false;
  }
  if (t != 's')
    return false;
  uint8_t id[16];
  if (eq(p, "/id") && bs_decode(v, 16, id))
    strcpy(h->id, v);
  else if (eq(p, "/after") && bs_decode(v, 16, id))
    strcpy(h->after, v);
  else if (eq(p, "/kind") && safe(v, sizeof h->kind))
    strcpy(h->kind, v);
  else if (eq(p, "/status") && safe(v, sizeof h->status))
    strcpy(h->status, v);
  else
    return false;
  return true;
}

// Stackless token coroutine. Each NEXT suspends until the lexer emits one
// complete token. All live state across suspensions belongs to the client.
#define REQUIRE(x)                                                             \
  do {                                                                         \
    if (!(x))                                                                  \
      return false;                                                            \
  } while (0)
#define WAIT(i)                                                                \
  c->pc = __LINE__ * 8 + (i);                                                  \
  return true;                                                                 \
  case __LINE__ * 8 + (i):
#define NEXT WAIT(0)
#define TAKE(x) NEXT REQUIRE(t == (x))
#define KEY(x)                                                                 \
  WAIT(1) REQUIRE(t == 's' && eq(v, x));                                       \
  WAIT(2) REQUIRE(t == ':')
#define MORE(x)                                                                \
  WAIT(3) REQUIRE(t == ',');                                                   \
  KEY(x)
#define STORE(dst)                                                             \
  TAKE('s');                                                                   \
  REQUIRE(safe(v, sizeof(dst)));                                               \
  if (!c->skip)                                                                \
  strcpy(dst, v)
#define VER c->next[c->which]
bool bs_token(bs_client_t *c, int t) {
  char *v = c->token;
  bs_header *h = &c->head;
  uint8_t id[16];
  switch (c->pc) {
  case 0:
    REQUIRE(t == '{');
    memcpy(c->next, c->versions, sizeof c->next);
    if (!c->hello) {
      KEY("protocol");
      TAKE('s');
      REQUIRE(eq(v, "branchsync/1"));
      MORE("schema");
      TAKE('s');
      REQUIRE(eq(v, "reader.v1"));
      MORE("instance");
      TAKE('s');
      REQUIRE(bs_decode(v, 16, id));
      strcpy(c->instance, v);
      MORE("limits");
      TAKE('{');
      KEY("segmentBytes");
      TAKE('n');
      REQUIRE(c->number == BS_L);
      MORE("maxEvent");
      TAKE('n');
      c->limit = c->number;
      REQUIRE(c->limit >= c->frame);
      MORE("checkMs");
      TAKE('n');
      MORE("quietMs");
      TAKE('n');
      MORE("heartbeatMs");
      TAKE('n');
      MORE("outcomeDepth");
      TAKE('n');
      MORE("profile");
      TAKE('s');
      REQUIRE(eq(v, "stream") || eq(v, "strict"));
      TAKE('}');
      TAKE(',');
    }
    KEY("rev");
    TAKE('n');
    c->rev = c->number;
    TAKE(',');
    TAKE('s');
    c->mode = eq(v, "changes")    ? CHANGES
              : eq(v, "check")    ? CHECK
              : eq(v, "overflow") ? OVERFLOW
                                  : 0;
    REQUIRE(c->mode);
    TAKE(':');
    if (c->mode == OVERFLOW) {
      TAKE('{');
      KEY("bytes");
      TAKE('n');
      REQUIRE(c->number > c->limit);
      TAKE(',');
      TAKE('s');
      if (eq(v, "all")) {
        TAKE(':');
        TAKE('t');
        goto overflow_end;
      }
      REQUIRE(eq(v, "paths"));
      TAKE(':');
    }
    TAKE('[');
    NEXT;
    if (t != ']')
      for (;;) {
        REQUIRE(t == '{');
        KEY("path");
        TAKE('s');
        REQUIRE(select_path(c));
        c->skip = false;
        c->partial = false;
        TAKE(',');
        TAKE('s');
        if (c->mode != CHANGES || eq(v, "snapshot")) {
          if (c->mode == CHANGES) {
            TAKE(':');
            TAKE('{');
            KEY("base");
            NEXT;
            REQUIRE(t == '0' || t == 'n');
            c->partial = t == 'n';
            if (c->partial)
              REQUIRE(VER.applied && c->number == VER.applied);
            TAKE(',');
            TAKE('s');
          }
          REQUIRE(eq(v, "at"));
          TAKE(':');
          TAKE('n');
          c->at = c->number;
          REQUIRE(c->at <= c->rev);
          c->skip = c->at <= VER.applied;
          MORE("hash");
          TAKE('s');
          REQUIRE(bs_decode(v, 16, id));
          strcpy(c->hash, v);
          if (c->mode == CHANGES) {
            MORE("node");
            TAKE('{');
            TAKE('s');
            if (eq(v, "same")) {
              REQUIRE(c->partial && c->at == VER.applied);
              TAKE(':');
              TAKE('t');
            } else {
              REQUIRE(eq(v, "v"));
              TAKE(':');
              TAKE('{');
              if (c->which == HEAD) {
                KEY("id");
                STORE(h->id);
                REQUIRE(bs_decode(v, 16, id));
                MORE("after");
                NEXT;
                if (t == '0') {
                  if (!c->skip)
                    h->after[0] = 0;
                } else {
                  REQUIRE(t == 's' && bs_decode(v, 16, id));
                  if (!c->skip)
                    strcpy(h->after, v);
                }
                MORE("kind");
                STORE(h->kind);
                MORE("status");
                STORE(h->status);
              } else {
                KEY("chapter");
                TAKE('n');
                if (c->which == STATUS) {
                  if (!c->skip)
                    h->status_chapter = c->number;
                  MORE("operation");
                  STORE(h->operation);
                  MORE("pending");
                  NEXT;
                  REQUIRE(t == 't' || t == 'f');
                  if (!c->skip)
                    h->pending = t == 't';
                } else {
                  if (!c->skip)
                    h->chapter = c->number;
                  MORE(c->body ? "body" : "text");
                  c->window = true;
                  goto window;
                }
              }
            snapshot_end:
              TAKE('}');
            }
            TAKE('}');
            TAKE('}');
          } else if (c->mode == CHECK)
            REQUIRE(c->at <= VER.applied);
          if (c->mode != OVERFLOW && c->at >= VER.applied) {
            if (c->which == PRIMARY)
              REQUIRE(c->length == c->chain.length);
            digest(c, VER.hash);
            REQUIRE(eq(VER.hash, c->hash));
            VER.verified = VER.applied = c->at;
          }
        } else if (eq(v, "from")) {
          TAKE(':');
          TAKE('n');
          c->skip = c->rev <= VER.applied;
          REQUIRE(c->skip || (VER.applied && c->number == VER.applied));
          MORE("ops");
          TAKE('[');
          for (;;) {
            TAKE('{');
            KEY("op");
            TAKE('s');
            REQUIRE(safe(v, sizeof c->op));
            strcpy(c->op, v);
            MORE("path");
            TAKE('s');
            strcpy(c->path, v);
            if (eq(c->op, "append")) {
              REQUIRE(c->which == PRIMARY && field(c, "/text"));
              MORE("text");
              c->text = true;
              TAKE('s');
              c->text = false;
            } else if (eq(c->op, "trim")) {
              REQUIRE(c->which == PRIMARY && field(c, "/text"));
              MORE("count");
              TAKE('n');
              REQUIRE(c->skip || roll(c));
            } else {
              REQUIRE(eq(c->op, "set"));
              MORE("value");
              if (c->which == PRIMARY && field(c, "")) {
                c->window = false;
              window:
                TAKE('{');
                KEY("before");
                TAKE('s');
                REQUIRE(bs_decode(v, 32, c->seed));
                MORE("length");
                TAKE('n');
                if (!c->skip)
                  c->length = c->number;
                MORE("offset");
                TAKE('n');
                if (!c->skip)
                  c->offset = c->number;
                REQUIRE(reset_text(c));
                MORE("text");
                c->text = true;
                TAKE('s');
                c->text = false;
                REQUIRE(c->skip || c->length == c->chain.length);
                TAKE('}');
                if (c->window)
                  goto snapshot_end;
              } else {
                NEXT;
                REQUIRE(c->skip || set_field(c, t));
              }
            }
            TAKE('}');
            NEXT;
            if (t == ']')
              break;
            REQUIRE(t == ',');
          }
          REQUIRE(!c->rolling && !c->expect_seed &&
                  c->length == c->chain.length);
          if (!c->skip)
            VER.applied = c->rev;
        } else {
          REQUIRE(eq(v, "end"));
          TAKE(':');
          TAKE('{');
          KEY("reason");
          TAKE('s');
          MORE("final");
          NEXT;
          REQUIRE(t == 't' || t == 'f');
          TAKE('}');
          memset(&VER, 0, sizeof VER);
          if (c->which == PRIMARY)
            c->used = 0;
        }
        TAKE('}');
        NEXT;
        if (t == ']')
          break;
        REQUIRE(t == ',');
        NEXT;
      }
    if (c->mode == OVERFLOW) {
    overflow_end:
      TAKE('}');
    }
    TAKE('}');
    c->done = true;
    return true;
  default:
    return false;
  }
}
