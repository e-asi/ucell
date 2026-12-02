/*
 * cel experimental native Guest C ABI: synchronous v1.1 and optional
 * stackless async extension v1.0.
 *
 * No Host pointer is valid after a Guest callback returns.
 * All native async frame state must be encoded as canonical wire bytes.
 *
 * This header is an experimental source-level contract; it is not yet
 * frozen or conformance-tested across C/C++/Rust toolchains.
 */
#ifndef CEL_GUEST_ABI_H
#define CEL_GUEST_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef _WIN32
# define CEL_EXPORT __declspec(dllexport)
#else
# define CEL_EXPORT __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define CEL_ABI_MAJOR 1u
#define CEL_ABI_MINOR 1u
#define CEL_ASYNC_MAJOR 1u
#define CEL_ASYNC_MINOR 0u

#define CEL_GUEST_OK 0
#define CEL_GUEST_INVALID 1
#define CEL_GUEST_BUFFER_TOO_SMALL 2
#define CEL_GUEST_FAILED 3

#define CEL_ASYNC_EVENT_START 1u
#define CEL_ASYNC_EVENT_CONTINUE 2u
#define CEL_ASYNC_EVENT_REPLY 3u
#define CEL_ASYNC_EVENT_TIMEOUT 4u
#define CEL_ASYNC_EVENT_CANCEL 5u

#define CEL_ASYNC_STEP_YIELD 1u
#define CEL_ASYNC_STEP_WAITING 2u
#define CEL_ASYNC_STEP_COMPLETE 3u
#define CEL_ASYNC_STEP_FAILED 4u

typedef struct cel_actor_handle {
    uint64_t slot;
    uint64_t generation;
} cel_actor_handle;

typedef struct cel_byte_span {
    const uint8_t *ptr;
    size_t len;
} cel_byte_span;

typedef struct cel_mutable_byte_span {
    uint8_t *ptr;
    size_t capacity;
    size_t written;
} cel_mutable_byte_span;

typedef int32_t (*cel_handle_message_fn)(
    void *context,
    cel_actor_handle actor,
    cel_byte_span state,
    cel_byte_span message,
    cel_mutable_byte_span *next_state,
    cel_mutable_byte_span *reply
);

typedef int32_t (*cel_migrate_state_fn)(
    void *context,
    cel_byte_span old_state,
    cel_mutable_byte_span *next_state
);

typedef struct cel_guest_v1 {
    uint8_t magic[8]; /* ASCII "CELABI01", no trailing NUL */
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t state_schema;
    uint32_t reserved; /* Must be 0 */
    uint64_t state_type_lo;
    uint64_t state_type_hi;
    void *context;
    cel_handle_message_fn handle;
    cel_migrate_state_fn migrate;
} cel_guest_v1_table;

typedef const cel_guest_v1_table *(*cel_guest_v1_entry_fn)(void);

/* Optional extension: export BOTH cel_guest_v1 and cel_guest_async_v1
 * when the current native loader is used. The sync entry may use a
 * rejecting stub for a purely asynchronous guest image. */
typedef struct cel_native_async_event {
    uint32_t kind;
    uint32_t reserved; /* Must be 0 */
    uint64_t request_id;
    cel_byte_span payload;
} cel_native_async_event;

typedef struct cel_native_async_outcome {
    uint32_t kind;
    uint32_t reserved; /* Must be 0 */
    uint64_t request_id;
} cel_native_async_outcome;

typedef int32_t (*cel_native_async_resume_fn)(
    void *context,
    cel_actor_handle actor,
    cel_byte_span frame,
    cel_native_async_event event,
    cel_mutable_byte_span *next_frame,
    cel_mutable_byte_span *effect_out,
    cel_mutable_byte_span *result_out,
    cel_native_async_outcome *outcome
);

typedef struct cel_guest_async_v1 {
    uint8_t magic[8]; /* ASCII "CELASYNC", no trailing NUL */
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t state_schema;
    uint32_t reserved; /* Must be 0 */
    uint64_t state_type_lo;
    uint64_t state_type_hi;
    void *context;
    cel_native_async_resume_fn resume;
} cel_guest_async_v1_table;

CEL_EXPORT const cel_guest_v1_table *cel_guest_v1(void);
CEL_EXPORT const cel_guest_async_v1_table *cel_guest_async_v1(void);

#ifdef __cplusplus
} /* extern "C" */
#endif

#if defined(__cplusplus)
# define CEL_STATIC_ASSERT(condition, message) static_assert(condition, message)
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
# define CEL_STATIC_ASSERT(condition, message) _Static_assert(condition, message)
#else
# define CEL_STATIC_ASSERT(condition, message)
#endif

CEL_STATIC_ASSERT(sizeof(cel_actor_handle) == 16,
    "cel ActorHandle must contain two 64-bit words");
CEL_STATIC_ASSERT(sizeof(cel_native_async_outcome) == 16,
    "cel native async outcome layout mismatch");
CEL_STATIC_ASSERT(offsetof(cel_guest_v1_table, state_type_lo) == 24,
    "cel guest identity field layout mismatch");
CEL_STATIC_ASSERT(offsetof(cel_guest_async_v1_table, state_type_hi) == 32,
    "cel async identity field layout mismatch");
#if UINTPTR_MAX == UINT64_MAX
CEL_STATIC_ASSERT(sizeof(cel_byte_span) == 16,
    "cel byte span 64-bit layout mismatch");
CEL_STATIC_ASSERT(sizeof(cel_mutable_byte_span) == 24,
    "cel mutable span 64-bit layout mismatch");
CEL_STATIC_ASSERT(sizeof(cel_native_async_event) == 32,
    "cel async event 64-bit layout mismatch");
CEL_STATIC_ASSERT(sizeof(cel_guest_v1_table) == 64,
    "cel synchronous GuestV1 64-bit layout mismatch");
CEL_STATIC_ASSERT(sizeof(cel_guest_async_v1_table) == 56,
    "cel asynchronous GuestV1 64-bit layout mismatch");
#endif
#undef CEL_STATIC_ASSERT

#endif /* CEL_GUEST_ABI_H */
