/*
 * ucell experimental native Guest C ABI: synchronous v1.1 and optional
 * stackless async extension v1.0.
 *
 * No Host pointer is valid after a Guest callback returns.
 * All native async frame state must be encoded as canonical wire bytes.
 *
 * This header is an experimental source-level contract; it is not yet
 * frozen or conformance-tested across C/C++/Rust toolchains.
 */
#ifndef UCELL_GUEST_ABI_H
#define UCELL_GUEST_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef _WIN32
# define UCELL_EXPORT __declspec(dllexport)
#else
# define UCELL_EXPORT __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

#define UCELL_ABI_MAJOR 1u
#define UCELL_ABI_MINOR 1u
#define UCELL_ASYNC_MAJOR 1u
#define UCELL_ASYNC_MINOR 0u

#define UCELL_GUEST_OK 0
#define UCELL_GUEST_INVALID 1
#define UCELL_GUEST_BUFFER_TOO_SMALL 2
#define UCELL_GUEST_FAILED 3

#define UCELL_ASYNC_EVENT_START 1u
#define UCELL_ASYNC_EVENT_CONTINUE 2u
#define UCELL_ASYNC_EVENT_REPLY 3u
#define UCELL_ASYNC_EVENT_TIMEOUT 4u
#define UCELL_ASYNC_EVENT_CANCEL 5u

#define UCELL_ASYNC_STEP_YIELD 1u
#define UCELL_ASYNC_STEP_WAITING 2u
#define UCELL_ASYNC_STEP_COMPLETE 3u
#define UCELL_ASYNC_STEP_FAILED 4u

typedef struct ucell_actor_handle {
    uint64_t slot;
    uint64_t generation;
} ucell_actor_handle;

typedef struct ucell_byte_span {
    const uint8_t *ptr;
    size_t len;
} ucell_byte_span;

typedef struct ucell_mutable_byte_span {
    uint8_t *ptr;
    size_t capacity;
    size_t written;
} ucell_mutable_byte_span;

typedef int32_t (*ucell_handle_message_fn)(
    void *context,
    ucell_actor_handle actor,
    ucell_byte_span state,
    ucell_byte_span message,
    ucell_mutable_byte_span *next_state,
    ucell_mutable_byte_span *reply
);

typedef int32_t (*ucell_migrate_state_fn)(
    void *context,
    ucell_byte_span old_state,
    ucell_mutable_byte_span *next_state
);

typedef struct ucell_guest_v1 {
    uint8_t magic[8]; /* ASCII "UCELLABI", no trailing NUL */
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t state_schema;
    uint32_t reserved; /* Must be 0 */
    uint64_t state_type_lo;
    uint64_t state_type_hi;
    void *context;
    ucell_handle_message_fn handle;
    ucell_migrate_state_fn migrate;
} ucell_guest_v1_table;

typedef const ucell_guest_v1_table *(*ucell_guest_v1_entry_fn)(void);

/* Optional extension: export BOTH ucell_guest_v1 and ucell_guest_async_v1
 * when the current native loader is used. The sync entry may use a
 * rejecting stub for a purely asynchronous guest image. */
typedef struct ucell_native_async_event {
    uint32_t kind;
    uint32_t reserved; /* Must be 0 */
    uint64_t request_id;
    ucell_byte_span payload;
} ucell_native_async_event;

typedef struct ucell_native_async_outcome {
    uint32_t kind;
    uint32_t reserved; /* Must be 0 */
    uint64_t request_id;
} ucell_native_async_outcome;

typedef int32_t (*ucell_native_async_resume_fn)(
    void *context,
    ucell_actor_handle actor,
    ucell_byte_span frame,
    ucell_native_async_event event,
    ucell_mutable_byte_span *next_frame,
    ucell_mutable_byte_span *effect_out,
    ucell_mutable_byte_span *result_out,
    ucell_native_async_outcome *outcome
);

typedef struct ucell_guest_async_v1 {
    uint8_t magic[8]; /* ASCII "UCELASYN", no trailing NUL */
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t state_schema;
    uint32_t reserved; /* Must be 0 */
    uint64_t state_type_lo;
    uint64_t state_type_hi;
    void *context;
    ucell_native_async_resume_fn resume;
} ucell_guest_async_v1_table;

UCELL_EXPORT const ucell_guest_v1_table *ucell_guest_v1(void);
UCELL_EXPORT const ucell_guest_async_v1_table *ucell_guest_async_v1(void);

#ifdef __cplusplus
} /* extern "C" */
#endif

#if defined(__cplusplus)
# define UCELL_STATIC_ASSERT(condition, message) static_assert(condition, message)
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
# define UCELL_STATIC_ASSERT(condition, message) _Static_assert(condition, message)
#else
# define UCELL_STATIC_ASSERT(condition, message)
#endif

UCELL_STATIC_ASSERT(sizeof(ucell_actor_handle) == 16,
    "ucell ActorHandle must contain two 64-bit words");
UCELL_STATIC_ASSERT(sizeof(ucell_native_async_outcome) == 16,
    "ucell native async outcome layout mismatch");
UCELL_STATIC_ASSERT(offsetof(ucell_guest_v1_table, state_type_lo) == 24,
    "ucell guest identity field layout mismatch");
UCELL_STATIC_ASSERT(offsetof(ucell_guest_async_v1_table, state_type_hi) == 32,
    "ucell async identity field layout mismatch");
#if UINTPTR_MAX == UINT64_MAX
UCELL_STATIC_ASSERT(sizeof(ucell_byte_span) == 16,
    "ucell byte span 64-bit layout mismatch");
UCELL_STATIC_ASSERT(sizeof(ucell_mutable_byte_span) == 24,
    "ucell mutable span 64-bit layout mismatch");
UCELL_STATIC_ASSERT(sizeof(ucell_native_async_event) == 32,
    "ucell async event 64-bit layout mismatch");
UCELL_STATIC_ASSERT(sizeof(ucell_guest_v1_table) == 64,
    "ucell synchronous GuestV1 64-bit layout mismatch");
UCELL_STATIC_ASSERT(sizeof(ucell_guest_async_v1_table) == 56,
    "ucell asynchronous GuestV1 64-bit layout mismatch");
#endif
#undef UCELL_STATIC_ASSERT

#endif /* UCELL_GUEST_ABI_H */
