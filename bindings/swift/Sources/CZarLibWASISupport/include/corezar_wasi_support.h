#ifndef COREZAR_WASI_SUPPORT_H
#define COREZAR_WASI_SUPPORT_H

/*
 * CZarLibWASISupport has no public API. On single-threaded WASI it provides
 * the pthread symbols that the Rust standard library for wasm32-wasip1
 * references but the Swift SDK's wasi-libc does not define.
 */

#endif
