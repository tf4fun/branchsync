#include "branchsync.h"
#include <string.h>
enum { CHANGES = 1, CHECK, OVERFLOW };
bool bs_json(bs_client_t *, uint8_t);
bool bs_token(bs_client_t *, int);
bool bs_byte(bs_client_t *, uint8_t);
unsigned bs_width(uint8_t);
bool bs_scalar(const uint8_t *, size_t);
