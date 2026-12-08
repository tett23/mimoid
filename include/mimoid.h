#ifndef MIMOID_H
#define MIMOID_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    MIMOID_TARGET_WASM32_UNKNOWN_UNKNOWN = 0,
    MIMOID_TARGET_WASM32_WASIP1 = 1,
    MIMOID_TARGET_WASM32_WASIP2 = 2,
    MIMOID_TARGET_AARCH64_APPLE_DARWIN = 3,
    MIMOID_TARGET_AARCH64_UNKNOWN_LINUX_GNU = 4,
    MIMOID_TARGET_X86_64_UNKNOWN_LINUX_GNU = 5,
    MIMOID_TARGET_X86_64_UNKNOWN_LINUX_MUSL = 6
} MimoidTarget;

typedef enum {
    MIMOID_EMIT_AUTO = 0,
    MIMOID_EMIT_EXE = 1,
    MIMOID_EMIT_OBJ = 2,
    MIMOID_EMIT_STATIC_LIB = 3,
    MIMOID_EMIT_SHARED_LIB = 4
} MimoidEmitKind;

typedef enum {
    MIMOID_METERING_DISABLED = 0,
    MIMOID_METERING_AGGREGATED = 1,
    MIMOID_METERING_EXACT = 2
} MimoidMeteringMode;

typedef enum {
    MIMOID_TRAP_WASM = 0,
    MIMOID_TRAP_STRUCTURED_ERROR = 1
} MimoidTrapMode;

typedef enum {
    MIMOID_HOST_CONTEXT_TABLE = 0,
    MIMOID_HOST_DIRECT_EXTERN = 1
} MimoidHostDispatchMode;

typedef enum {
    MIMOID_ERR_NONE = 0,
    MIMOID_ERR_DECODE = 1,
    MIMOID_ERR_VALIDATION = 2,
    MIMOID_ERR_UNHANDLED_EFFECT = 3,
    MIMOID_ERR_LOWERING = 4,
    MIMOID_ERR_BACKEND = 5,
    MIMOID_ERR_UNSUPPORTED = 6
} MimoidCompileErrorKind;

typedef struct {
    uint32_t target;
    uint32_t emit;
    uint32_t optimize;
    uint32_t metering;
    int64_t step_limit;
    uint32_t depth_limit;
    uint64_t heap_limit;
    uint32_t trap_mode;
    uint32_t host_dispatch;
    const char *host_import_module;
    const char *symbol_prefix;
} MimoidCompileOptions;

typedef struct {
    int32_t status;
    uint32_t error_kind;
    uint8_t *artifact_ptr;
    size_t artifact_len;
    uint8_t *abi_ptr;
    size_t abi_len;
    char *error_msg;
} MimoidCompileResult;

const char *mimoid_version(void);

int32_t mimoid_compile_mcore(
    const uint8_t *mcore_ptr,
    size_t mcore_len,
    const MimoidCompileOptions *opts,
    MimoidCompileResult *out
);

void mimoid_free_result(MimoidCompileResult *out);

#ifdef __cplusplus
}
#endif

#endif /* MIMOID_H */
