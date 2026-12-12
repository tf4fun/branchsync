#include "internal.h"
bs_result bs_outcome(bool same_instance, bool held, const char *head,
                     const bs_record *ops, size_t n, const char *id,
                     const char *expect) {
  if (!same_instance || !held)
    return BS_UNKNOWN;
  bool successor = false;
  for (size_t i = 0; i < n; i++) {
    if (!strcmp(ops[i].id, id))
      return BS_ADMITTED;
    if (ops[i].after && !strcmp(ops[i].after, expect))
      successor = true;
  }
  if (!strcmp(head, expect))
    return BS_OPEN;
  return successor ? BS_SUPERSEDED : BS_UNKNOWN;
}
