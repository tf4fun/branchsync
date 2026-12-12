#include "branchsync.h"
#include "stack.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// Trap even a transient allocation from any linked protocol object.
void *__wrap_malloc(size_t n) {
  (void)n;
  abort();
}
void *__wrap_calloc(size_t n, size_t m) {
  (void)n;
  (void)m;
  abort();
}
void *__wrap_realloc(void *p, size_t n) {
  (void)p;
  (void)n;
  abort();
}
static bs_client_t client;
static bool hex(uint8_t *p) {
  for (int i = 0; i < 32; i++)
    if (scanf("%2hhx", p + i) != 1)
      return false;
  return true;
}
static bool vectors(void) {
  unsigned texts = 0, outcomes = 0;
  const uint8_t s[] = "中🙂abc";
  for (size_t n = 0; n <= sizeof s; n++) {
    if (bs_trim(s, sizeof s - 1, n) !=
        (n == 0 || n == 3 || (n >= 7 && n <= 10)))
      return false;
  }
  char type;
  while (scanf(" %c", &type) == 1) {
    if (type == 'T') {
      uint64_t offset, length;
      uint8_t before[32], expected[32], got[32];
      if (scanf("%" SCNu64 " %" SCNu64, &offset, &length) != 2 ||
          !hex(before) || !hex(expected) || getchar() != '\n')
        return false;
      bs_chain_init(&client.chain, offset, before);
      for (uint64_t i = offset; i < length; i++) {
        int b = getchar();
        if (b == EOF)
          return false;
        uint8_t p[4] = {(uint8_t)b};
        size_t n = b < 128 ? 1 : b < 224 ? 2 : b < 240 ? 3 : 4;
        if (fread(p + 1, 1, n - 1, stdin) != n - 1 ||
            !bs_chain_add(&client.chain, p, n))
          return false;
        i += n - 1;
      }
      bs_text_hash(&client.chain, got);
      if (client.chain.length != length || memcmp(got, expected, 32))
        return false;
      texts++;
    } else if (type == 'O') {
      char a[64], b[64], head[64], id[64], expect[64], want[64], ids[4][64],
          after[4][64];
      bs_record ops[4];
      uint64_t held, at;
      unsigned n;
      if (scanf("%63s%63s%" SCNu64 "%" SCNu64 "%63s%63s%63s%63s%u", a, b, &held,
                &at, head, id, expect, want, &n) != 9 ||
          n > 4)
        return false;
      for (unsigned i = 0; i < n; i++) {
        if (scanf("%63s%63s", ids[i], after[i]) != 2)
          return false;
        ops[i] = (bs_record){ids[i], after[i]};
      }
      const char *names[] = {"open", "admitted", "superseded", "unknown"};
      if (strcmp(names[bs_outcome(!strcmp(a, b), held <= at, head, ops, n, id,
                                  expect)],
                 want))
        return false;
      outcomes++;
    } else
      return false;
  }
  printf("UTF-8 trim OK, text/window %u, outcome %u\n", texts, outcomes);
  return texts == 32 && outcomes == 20;
}
int main(int argc, char **argv) {
  if (sizeof client > 6144 || BS_STACK_BOUND > 2048 ||
      sizeof client + BS_STACK_BOUND > 8192)
    return 2;
  bs_init(&client);
  if (argc == 2 && !strcmp(argv[1], "--vectors"))
    return vectors() ? 0 : 1;
  int b;
  while ((b = getchar()) != EOF) {
    if (!bs_feed(&client, (uint8_t)b)) {
      fprintf(stderr, "invalid stream at byte %" PRIu64 " (state %u)\n",
              client.bytes_received, client.pc);
      break;
    }
  }
  bs_version *v = client.versions;
  printf("{\"sizeofClient\":%zu,\"peakStaticBytes\":%zu,\"peakHeapBytes\":0,"
         "\"stackBoundBytes\":%d,"
         "\"bytesReceived\":%" PRIu64 ",\"maxWireEventBytes\":%" PRIu64
         ",\"appliedVersion\":%" PRIu64 ","
         "\"verifiedVersion\":%" PRIu64
         ",\"finalHash\":\"%s\",\"overflowCount\":%" PRIu64 "}\n",
         sizeof client, sizeof client, BS_STACK_BOUND, client.bytes_received,
         client.max_wire_event_bytes, v->applied, v->verified, v->hash,
         client.overflow_count);
  return bs_finish(&client) && !ferror(stdin) ? 0 : 1;
}
