#ifndef SCOOP_HTTP_H
#define SCOOP_HTTP_H

#include <stdint.h>

typedef struct {
  const uint8_t *data;
  int64_t size;
} http_byte_view;

#endif
