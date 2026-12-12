#ifndef BRANCHSYNC_H
#define BRANCHSYNC_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define BS_RING 2048
#define BS_L 4096
#define BS_MAX_INT UINT64_C(9007199254740991)
#if defined(ESP_PLATFORM) && defined(BS_MBEDTLS)
#include "mbedtls/sha256.h"
typedef mbedtls_sha256_context bs_sha;
#else
typedef struct {
  uint32_t h[8];
  uint64_t bytes;
  uint8_t block[64];
} bs_sha;
#endif
void bs_sha_init(bs_sha *);
void bs_sha_add(bs_sha *, const void *, size_t);
void bs_sha_final(const bs_sha *, uint8_t out[32]);
void bs_encode(const uint8_t *, size_t, char *);
bool bs_decode(const char *, size_t, uint8_t *);
bool bs_trim(const uint8_t *, size_t, size_t);

typedef struct {
  bs_sha current;
  uint64_t length, start;
  uint8_t before[32];
  // Keep recent segment boundaries for rolling small windows.
  struct {
    uint64_t offset;
    uint8_t hash[32];
  } cut[4];
  unsigned cursor;
} bs_chain;
void bs_chain_init(bs_chain *, uint64_t, const uint8_t[32]);
bool bs_chain_add(bs_chain *, const uint8_t *, size_t);
void bs_text_hash(const bs_chain *, uint8_t[32]);

typedef struct {
  const char *id, *after;
} bs_record;
typedef enum { BS_OPEN, BS_ADMITTED, BS_SUPERSEDED, BS_UNKNOWN } bs_result;
bs_result bs_outcome(bool same_instance, bool held, const char *head,
                     const bs_record *ops, size_t n, const char *id,
                     const char *expect);

typedef struct {
  uint64_t applied, verified;
  char hash[23];
} bs_version;
typedef struct {
  char id[23], after[23], kind[32], status[16], operation[16];
  uint64_t chapter, status_chapter;
  bool pending;
} bs_header;
typedef struct {
  bs_chain chain;
  bs_header head;
  bs_version versions[3], next[3];
  uint8_t ring[BS_RING];
  size_t tail, used;
  uint64_t bytes_received, max_wire_event_bytes, overflow_count, frame, limit;
  uint64_t rev, at, length, offset, number;
  unsigned pc, lex, prefix, seen, which, mode;
  unsigned utf_need, utf_n, unicode, digits, high;
  uint8_t utf[4], seed[32];
  char token[96], path[96], op[12], hash[23], instance[23], primary[96];
  size_t n;
  bool hello, comment, cr, done, failed, overflow, text, skip, window, body,
      partial, rolling, expect_seed;
} bs_client_t;
void bs_init(bs_client_t *);
bool bs_feed(bs_client_t *, uint8_t);
bool bs_finish(bs_client_t *);
#endif
