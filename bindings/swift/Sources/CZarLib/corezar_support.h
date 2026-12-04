#ifndef COREZAR_SUPPORT_H
#define COREZAR_SUPPORT_H

#include <stddef.h>

/*
 * Overwrites a buffer through a volatile pointer so the stores are not
 * removed as dead writes. CoreZAR uses it to clear request buffers that may
 * contain passwords once czarlib has consumed them.
 */
static inline void corezar_secure_zero(void *buffer, size_t length) {
    volatile unsigned char *bytes = (volatile unsigned char *)buffer;
    while (length > 0) {
        *bytes++ = 0;
        --length;
    }
}

#endif
