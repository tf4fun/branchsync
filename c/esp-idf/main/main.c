#include "branchsync.h"
#include "esp_log.h"
#include <stdio.h>
static bs_client_t client;
typedef char protocol_budget[(sizeof client <= 6144) ? 1 : -1];
// Replay a trace via stdin; an HTTP transport can feed the same byte API.
void app_main(void) {
  bs_init(&client);
  ESP_LOGI("branchsync", "client: %u bytes", (unsigned)sizeof client);
  int b;
  while ((b = getchar()) != EOF) {
    if (!bs_feed(&client, (uint8_t)b)) {
      ESP_LOGE("branchsync", "resubscribe without have");
      return;
    }
    if (client.overflow)
      break;
  }
  ESP_LOGI("branchsync", "complete=%d hash=%s", bs_finish(&client),
           client.versions[0].hash);
}
