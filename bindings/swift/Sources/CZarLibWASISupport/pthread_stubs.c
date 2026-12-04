/*
 * Single-threaded pthread fallbacks for wasm32-wasip1.
 *
 * The Rust standard library for wasm32-wasip1 uses pthread keys for
 * thread-local destructors and pthread_create for std::thread. The
 * wasi-libc shipped in the Swift SDK for WebAssembly (non-threaded variant)
 * does not define these symbols, so czarlib fails to link without them.
 *
 * All definitions are weak: a libc that provides real implementations wins.
 * Thread creation fails with EAGAIN, which Rust reports as an error; zarlib
 * runs sequentially on WASI. Keys are a fixed-size table, which is enough for
 * the handful of keys the Rust runtime and its dependencies create.
 *
 * Every parameter is a 32-bit value on wasm32, which keeps these definitions
 * ABI-compatible with the declarations in wasi-libc and the Rust libc crate.
 */
/* Keeps the translation unit non-empty on other platforms. */
typedef int corezar_wasi_support_translation_unit;

#if defined(__wasi__) && !defined(_REENTRANT)

#include <errno.h>
#include <stddef.h>

#define COREZAR_WEAK __attribute__((weak))
#define COREZAR_MAX_KEYS 128

typedef unsigned int corezar_key_t;

static void *corezar_values[COREZAR_MAX_KEYS];
static unsigned char corezar_used[COREZAR_MAX_KEYS];

COREZAR_WEAK int pthread_key_create(corezar_key_t *key, void (*destructor)(void *)) {
    (void)destructor; /* The only thread never exits through pthread_exit. */
    for (corezar_key_t index = 0; index < COREZAR_MAX_KEYS; ++index) {
        if (!corezar_used[index]) {
            corezar_used[index] = 1;
            corezar_values[index] = NULL;
            *key = index;
            return 0;
        }
    }
    return EAGAIN;
}

COREZAR_WEAK int pthread_key_delete(corezar_key_t key) {
    if (key >= COREZAR_MAX_KEYS || !corezar_used[key]) return EINVAL;
    corezar_used[key] = 0;
    corezar_values[key] = NULL;
    return 0;
}

COREZAR_WEAK int pthread_setspecific(corezar_key_t key, const void *value) {
    if (key >= COREZAR_MAX_KEYS || !corezar_used[key]) return EINVAL;
    corezar_values[key] = (void *)value;
    return 0;
}

COREZAR_WEAK void *pthread_getspecific(corezar_key_t key) {
    return key < COREZAR_MAX_KEYS && corezar_used[key] ? corezar_values[key] : NULL;
}

COREZAR_WEAK int pthread_attr_init(void *attr) {
    (void)attr;
    return 0;
}

COREZAR_WEAK int pthread_attr_setstacksize(void *attr, size_t size) {
    (void)attr;
    (void)size;
    return 0;
}

COREZAR_WEAK int pthread_attr_destroy(void *attr) {
    (void)attr;
    return 0;
}

COREZAR_WEAK int pthread_create(void *thread, const void *attr, void *(*start)(void *), void *arg) {
    (void)thread;
    (void)attr;
    (void)start;
    (void)arg;
    return EAGAIN;
}

COREZAR_WEAK int pthread_detach(void *thread) {
    (void)thread;
    return 0;
}

#endif
