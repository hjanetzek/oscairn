/* SPDX-License-Identifier: AGPL-3.0-or-later */
/* The LV2 host in Rust (core/lv2-host/rust, exported from oscairn_engine_core's static library
 * when built with OSCAIRN_LV2=ON and OSCAIRN_LV2_HOST=rust), behind one C interface for
 * core/lv2-host/RustHost.cpp. Mirrors core/plugin-host/src/clap_host.h. */
#pragma once
#include <clap/events.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
#include <kick_clap/Host.h>
typedef kick::clap::Event oscairn_lv2_event;
typedef kick::clap::Statistics oscairn_lv2_statistics;
static_assert(sizeof(oscairn_lv2_event) == 64 && alignof(oscairn_lv2_event) == 8, "an event is 64 bytes");
static_assert(sizeof(kick::clap::Statistics) == 8 * 20 && offsetof(kick::clap::Statistics, restarts) == 8 * 8 &&
              offsetof(kick::clap::Statistics, cpuMicroseconds) == 8 * 19, "kick::clap::Statistics layout");
static_assert(sizeof(clap_event_transport_t) == 104 && alignof(clap_event_transport_t) == 8, "clap_event_transport_t layout");
extern "C" {
#else
typedef struct { _Alignas(8) uint8_t bytes[64]; } oscairn_lv2_event;
typedef struct
{
    uint64_t blocks, droppedEvents, processErrors;
    double lastMicroseconds, maximumMicroseconds;
    uint64_t deadlineMisses, controlSilences, idleBlocks;
    uint64_t restarts;
    uint64_t lateBlocks, silentBlocks;
    double allowanceMicroseconds;
    uint64_t busyBlocks, missPanics, minorFaults, majorFaults, involuntarySwitches;
    uint64_t calledBlocks, restedBlocks;
    double cpuMicroseconds;
} oscairn_lv2_statistics;
#endif

typedef struct oscairn_lv2_host oscairn_lv2_host;

enum { OSCAIRN_LV2_RUNTIME_ERROR = 1, OSCAIRN_LV2_INVALID_ARGUMENT = 2 };

typedef struct
{
    uint32_t default_bytes;
    uint32_t max_port_bytes;
    uint32_t max_total_bytes;
} oscairn_lv2_buffer_limits;

typedef struct
{
    const char* path;
    size_t path_len;
    const char* id;
    size_t id_len;
    const char* name;
    size_t name_len;
    const char* vendor;
    size_t vendor_len;
    const char* version;
    size_t version_len;
    const char* description;
    size_t description_len;
} oscairn_lv2_descriptor;

typedef struct
{
    uint32_t id;
    const char* name;
    size_t name_len;
    uint32_t channels;
    uint32_t flags;
} oscairn_lv2_port;

typedef struct
{
    uint32_t id;
    const char* name;
    size_t name_len;
    const char* module;
    size_t module_len;
    double minimum;
    double maximum;
    double default_value;
    uint32_t flags;
} oscairn_lv2_parameter;

typedef struct
{
    void* context;
    void (*descriptor)(void* context, const oscairn_lv2_descriptor* d);
    void (*feature)(void* context, const char* feature, size_t len);
    void (*port)(void* context, bool input, const oscairn_lv2_port* p);
    void (*parameter)(void* context, const oscairn_lv2_parameter* p);
} oscairn_lv2_description;

typedef struct
{
    const char* uri;
    size_t uri_len;
    const char* name;
    size_t name_len;
    uint32_t type;
    bool readable;
    bool writable;
} oscairn_lv2_property_info;

typedef struct
{
    uint32_t type; /* 1=Bool, 2=Int, 3=Long, 4=Float, 5=Double, 6=String, 7=Path */
    bool bool_value;
    int32_t int_value;
    int64_t long_value;
    float float_value;
    double double_value;
    const char* text;
    size_t text_len;
} oscairn_lv2_property_value;

typedef struct
{
    const char* library;
    size_t library_len;
    const char* path;
    size_t path_len;
    const char* sha256;
    size_t sha256_len;
    bool optional;
} oscairn_lv2_asset;

typedef struct
{
    void* context;
    /* Returns 0 on success (calls ok), 1 on std::exception (calls err), 2 on unknown exception. */
    int (*create)(void* context, const char* path, size_t path_len,
                  void (*ok)(void* dst, const oscairn_lv2_asset* reference),
                  void (*err)(void* dst, const char* msg, size_t msg_len),
                  void* dst);
    /* Returns 0 on success (calls ok), 1 on std::exception (calls err), 2 on unknown exception. */
    int (*resolve)(void* context, const char* library, size_t library_len,
                   const char* path, size_t path_len,
                   const char* sha256, size_t sha256_len,
                   void (*ok)(void* dst, const char* local_path, size_t local_path_len, const char* sha256, size_t sha256_len),
                   void (*err)(void* dst, const char* msg, size_t msg_len),
                   void* dst);
} oscairn_lv2_assets;

const char* rust_lv2_error(int* kind);
oscairn_lv2_host* rust_lv2_new(const char* bundle, const char* id, double rate, uint32_t frames, bool offline, const oscairn_lv2_buffer_limits* limits);
void rust_lv2_free(oscairn_lv2_host* host);
void rust_lv2_describe(const oscairn_lv2_host* host, const oscairn_lv2_description* to);
uint32_t rust_lv2_note_input_ports(const oscairn_lv2_host* host);
uint32_t rust_lv2_note_output_ports(const oscairn_lv2_host* host);
bool rust_lv2_supports_state(const oscairn_lv2_host* host);
void rust_lv2_service(oscairn_lv2_host* host);
void rust_lv2_properties(const oscairn_lv2_host* host, void (*cb)(void* ctx, const oscairn_lv2_property_info* info), void* ctx);
bool rust_lv2_set_property(oscairn_lv2_host* host, const char* uri, size_t uri_len, const oscairn_lv2_property_value* value);
bool rust_lv2_request_property(oscairn_lv2_host* host, const char* uri, size_t uri_len);
bool rust_lv2_property_value(const oscairn_lv2_host* host, const char* uri, size_t uri_len, void (*cb)(void* ctx, const oscairn_lv2_property_value* value), void* ctx);
void rust_lv2_set_assets(oscairn_lv2_host* host, const oscairn_lv2_assets* assets);
void rust_lv2_asset_dependencies(const oscairn_lv2_host* host, void (*cb)(void* ctx, const oscairn_lv2_asset* asset), void* ctx);
bool rust_lv2_save_state(oscairn_lv2_host* host, const char* directory, size_t len);
bool rust_lv2_load_state(oscairn_lv2_host* host, const char* directory, size_t len);
void rust_lv2_presets(oscairn_lv2_host* host, void (*cb)(void* ctx, const char* uri, size_t uri_len, const char* name, size_t name_len), void* ctx);
bool rust_lv2_load_preset(oscairn_lv2_host* host, const char* id, size_t len);
bool rust_lv2_main_audio_ports(const oscairn_lv2_host* host, bool input, uint32_t out[2], uint32_t* count);
double rust_lv2_parameter_value(const oscairn_lv2_host* host, uint32_t id);
void rust_lv2_parameter_text(const oscairn_lv2_host* host, uint32_t id, double value, void (*cb)(void* ctx, const char* text, size_t len), void* ctx);
bool rust_lv2_set_parameter(oscairn_lv2_host* host, uint32_t id, double value);
bool rust_lv2_parameter_gesture(const oscairn_lv2_host* host, uint32_t id, bool begin);
bool rust_lv2_pop_output(oscairn_lv2_host* host);
uint64_t rust_lv2_output_event_drops(const oscairn_lv2_host* host);
const oscairn_lv2_event* rust_lv2_output_events(const oscairn_lv2_host* host, uint32_t* count);
void rust_lv2_statistics(const oscairn_lv2_host* host, oscairn_lv2_statistics* out);
void rust_lv2_panic(const oscairn_lv2_host* host);
bool rust_lv2_process(oscairn_lv2_host* host, const float* const* inputs, uint32_t ni, float* const* outputs, uint32_t no, uint32_t frames, const oscairn_lv2_event* events, uint32_t count, const clap_event_transport_t* transport);

#ifdef __cplusplus
}
#endif
