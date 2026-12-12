#include "internal.h"
#if defined(ESP_PLATFORM) && defined(BS_MBEDTLS)
// Optional ESP-IDF 5 / mbedTLS 3 software SHA backend. Finalizing a
// checkpoint must leave the current partial segment open for more bytes.
#include "esp_err.h"
void bs_sha_init(bs_sha *s) {
  mbedtls_sha256_init(s);
  ESP_ERROR_CHECK(mbedtls_sha256_starts(s, 0));
}
void bs_sha_add(bs_sha *s, const void *data, size_t n) {
  ESP_ERROR_CHECK(mbedtls_sha256_update(s, data, n));
}
void bs_sha_final(const bs_sha *src, uint8_t out[32]) {
  bs_sha copy;
  mbedtls_sha256_init(&copy);
  mbedtls_sha256_clone(&copy, src);
  ESP_ERROR_CHECK(mbedtls_sha256_finish(&copy, out));
  mbedtls_sha256_free(&copy);
}
#else
static const uint32_t k[64] = {
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1,
    0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2};
static uint32_t r(uint32_t x, unsigned n) { return (x >> n) | (x << (32 - n)); }
static void compress(bs_sha *s) {
  uint32_t w[16], a = s->h[0], b = s->h[1], c = s->h[2], d = s->h[3],
                  e = s->h[4], f = s->h[5], g = s->h[6], h = s->h[7];
  for (unsigned i = 0; i < 64; i++) {
    unsigned j = i % 16;
    if (i < 16) {
      const uint8_t *p = s->block + 4 * i;
      w[j] = (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 |
             p[3];
    } else {
      uint32_t x = w[(i - 15) % 16], y = w[(i - 2) % 16];
      w[j] += (r(x, 7) ^ r(x, 18) ^ (x >> 3)) + w[(i - 7) % 16] +
              (r(y, 17) ^ r(y, 19) ^ (y >> 10));
    }
    uint32_t t = h + (r(e, 6) ^ r(e, 11) ^ r(e, 25)) + ((e & f) ^ (~e & g)) +
                 k[i] + w[j];
    uint32_t u =
        (r(a, 2) ^ r(a, 13) ^ r(a, 22)) + ((a & b) ^ (b & c) ^ (a & c));
    h = g;
    g = f;
    f = e;
    e = d + t;
    d = c;
    c = b;
    b = a;
    a = t + u;
  }
  s->h[0] += a;
  s->h[1] += b;
  s->h[2] += c;
  s->h[3] += d;
  s->h[4] += e;
  s->h[5] += f;
  s->h[6] += g;
  s->h[7] += h;
}
void bs_sha_init(bs_sha *s) {
  *s = (bs_sha){{0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f,
                 0x9b05688c, 0x1f83d9ab, 0x5be0cd19},
                0,
                {0}};
}
void bs_sha_add(bs_sha *s, const void *data, size_t n) {
  const uint8_t *p = data;
  while (n--) {
    s->block[s->bytes++ % 64] = *p++;
    if (s->bytes % 64 == 0)
      compress(s);
  }
}
void bs_sha_final(const bs_sha *src, uint8_t out[32]) {
  bs_sha s = *src;
  uint64_t bits = s.bytes * 8;
  bs_sha_add(&s, "\x80", 1);
  while (s.bytes % 64 != 56)
    bs_sha_add(&s, "", 1);
  for (int i = 7; i >= 0; i--) {
    uint8_t b = bits >> (8 * i);
    bs_sha_add(&s, &b, 1);
  }
  for (unsigned i = 0; i < 32; i++)
    out[i] = s.h[i / 4] >> (24 - 8 * (i % 4));
}
#endif
