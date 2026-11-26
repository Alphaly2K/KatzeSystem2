#ifndef KATZE_SYSTEM2_H
#define KATZE_SYSTEM2_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ABI 0 requires the header and library from the same development build. */
#define KATZE_ABI_VERSION 0u
#define KATZE_NO_TEXTURE UINT32_MAX

typedef int32_t KatzeStatus;
typedef uint64_t KatzeSession;
enum {
    KATZE_OK = 0,
    KATZE_ABSENT = 1, /* Callback only: lookup miss or ordinary I/O failure. */
    KATZE_E_INVALID = -1,
    KATZE_E_VERSION = -2,
    KATZE_E_HANDLE = -3,
    KATZE_E_BUFFER = -4,
    KATZE_E_RUNTIME = -5,
    KATZE_E_REENTRANT = -6,
    KATZE_E_INTERNAL = -7
};

typedef struct KatzeBytes {
    const uint8_t *data;
    size_t len;
} KatzeBytes;

/* BYTES preserves the caller's path bytes. Private font names use CP932.
 * UTF16 uses the host byte order. Neither form includes a terminator. */
enum { KATZE_NAME_BYTES = 1, KATZE_NAME_UTF16 = 2 };
typedef struct KatzeName {
    uint32_t encoding;
    KatzeBytes bytes; /* len counts bytes in both forms. */
} KatzeName;

enum { KATZE_OPEN_RESOURCE = 1, KATZE_OPEN_SAVE = 2, KATZE_OPEN_FONT = 3 };
enum {
    KATZE_FILE = 1, KATZE_ARCHIVE = 2, KATZE_LOOSE_FIRST = 3, KATZE_ARCHIVE_FIRST = 4
};
typedef struct KatzeOpenRequest {
    uint32_t kind;
    uint32_t task_id; /* Used for saves. Zero otherwise. */
    uint32_t mode; /* Lookup order for resources. Zero otherwise. */
    KatzeName name;
} KatzeOpenRequest;
typedef struct KatzeSource {
    uint64_t token;
    uint64_t len;
} KatzeSource;

/* Success transfers one immutable snapshot, with one close per successful open.
 * read_at fills up to capacity and returns its count. A short read is allowed.
 * A zero count before the advertised end is a read failure. Return ABSENT from
 * open for a miss. The host may choose any token, including zero. */
typedef KatzeStatus (*KatzeOpen)(uint64_t context, const KatzeOpenRequest *, KatzeSource *);
typedef KatzeStatus (*KatzeReadAt)(uint64_t context, uint64_t token, uint64_t offset,
                                  uint8_t *output, size_t capacity, size_t *out_read);
typedef void (*KatzeClose)(uint64_t context, uint64_t token);

enum {
    KATZE_SAVE_WRITE = 1, KATZE_SAVE_PRESERVE_TIME, KATZE_SAVE_REMOVE,
    KATZE_SAVE_MODIFIED_TIME, KATZE_SAVE_MODIFIED_DATE, KATZE_CONFIG_MAIN,
    KATZE_CONFIG_SOUND, KATZE_CONFIG_SCRIPT, KATZE_FILE_CREATE, KATZE_FILE_APPEND,
    KATZE_FILE_WRITE, KATZE_FILE_CLOSE
};
typedef struct KatzeStoreRequest {
    uint32_t operation;
    uint32_t task_id;
    KatzeName name;
    KatzeBytes data;
    uint64_t file_token; /* Used only by FILE_WRITE and FILE_CLOSE. */
} KatzeStoreRequest;
typedef struct KatzeStoreMetadata {
    uint64_t filetime; /* Units of 100 ns from 1601-01-01 UTC. */
    uint32_t local_date[6]; /* Year, month, day, hour, minute, second. */
    uint64_t file_token; /* Output for FILE_CREATE. */
    size_t written; /* Output for FILE_WRITE. */
} KatzeStoreMetadata;
/* Config operations use an empty name. FILE_APPEND appends all supplied bytes
 * and can create a missing file. FILE_CREATE opens a file for writing at offset
 * zero, truncates it, and returns a token. Each successful create has its own
 * cursor and exactly one FILE_CLOSE. FILE_WRITE uses the token and reports the
 * number of bytes written. Short writes are allowed. FILE_CLOSE releases the
 * token before returning. FILE_WRITE and FILE_CLOSE have an empty name. */
typedef KatzeStatus (*KatzeStore)(uint64_t context, const KatzeStoreRequest *,
                                 KatzeStoreMetadata *);

enum {
    KATZE_DEVICE_KEYBOARD = 0, KATZE_DEVICE_MOUSE, KATZE_DEVICE_JOYPAD, KATZE_DEVICE_TOUCH
};
typedef struct KatzeKeyBinding {
    uint32_t enabled;
    uint8_t codes[4][4]; /* Indexed by device, then group (0 to 3). */
    uint32_t repeat[4][4]; /* Same indices as codes. */
} KatzeKeyBinding;
/* Called once during create, before input queries, with 80 logical key bindings.
 * User overrides are already applied. Copy any retained data before returning.
 * Return OK or ABSENT to continue. Other statuses stop creation. */
typedef KatzeStatus (*KatzeConfigureInput)(uint64_t context, const KatzeKeyBinding *bindings,
                                          size_t count);

enum {
    KATZE_INPUT_POLL = 1, KATZE_INPUT_POINTER, KATZE_INPUT_KEY, KATZE_INPUT_TAKE_WHEEL,
    KATZE_INPUT_FOREGROUND, KATZE_INPUT_FINISH, KATZE_INPUT_COMMIT, KATZE_INPUT_HISTORY,
    KATZE_INPUT_SHOW_CURSOR, KATZE_INPUT_CURSOR_VISIBLE, KATZE_INPUT_SET_POINTER,
    KATZE_INPUT_CLEAR_KEYS, KATZE_INPUT_CANCEL_WHEEL_REPEAT, KATZE_INPUT_CLEAR_TOUCHES
};
typedef struct KatzeInputState {
    uint32_t key;
    uint32_t group;
    uint32_t repeat;
    int32_t x;
    int32_t y;
    uint32_t value;
    uint8_t history[32];
} KatzeInputState;
/* Return OK after handling the operation. ABSENT uses the default for the
 * operation: focused, idle input or no device action. Other statuses fail the
 * update. POINTER writes logical x, y, and
 * active to value. KEY receives the logical key, group, and repeat request.
 * Write the event mask to value and the initial repeat flag to repeat.
 * TAKE_WHEEL writes the event mask and consumes pending events. FOREGROUND and
 * CURSOR_VISIBLE write a flag to value. HISTORY writes the history buffer.
 * SHOW_CURSOR reads value. SET_POINTER reads logical x and y. */
typedef KatzeStatus (*KatzeInput)(uint64_t context, uint32_t operation, KatzeInputState *);

enum { KATZE_FILTER_POINT = 0, KATZE_FILTER_LINEAR = 1 };
enum { KATZE_ADDRESS_MIRROR = 0, KATZE_ADDRESS_WRAP = 1 };
enum {
    KATZE_BLEND_NORMAL = 0, KATZE_BLEND_ADDITIVE, KATZE_BLEND_PREMULTIPLIED,
    KATZE_BLEND_MULTIPLY, KATZE_BLEND_INVERSE_DESTINATION, KATZE_BLEND_MULTIPLY_ADD
};
typedef struct KatzeVertex {
    float position[3];
    float reciprocal_w;
    uint32_t argb;
    float uv[2];
} KatzeVertex;
typedef struct KatzeTriangle {
    KatzeVertex vertices[3];
    uint32_t texture_index;
    uint32_t filter;
    uint32_t address[2];
    uint32_t blend_mode; /* Unknown modes use normal blending. */
    uint32_t clipped; /* Zero for no scissor. */
    int32_t clip[4]; /* Inclusive left/top and exclusive right/bottom. */
} KatzeTriangle;
typedef struct KatzeTexture {
    uint32_t width;
    uint32_t height;
    KatzeBytes bgra; /* Top-down, tightly packed BGRA8, straight alpha. */
} KatzeTexture;
typedef struct KatzeFrame {
    uint32_t width;
    uint32_t height;
    const KatzeTriangle *triangles; /* In draw order. */
    size_t triangle_count;
    const KatzeTexture *textures; /* Indices are local to this callback. */
    size_t texture_count;
} KatzeFrame;

enum { KATZE_RENDER_PRESENT = 1, KATZE_RENDER_READBACK = 2 };
/* For PRESENT, draw to the host's presentation target. For READBACK, draw to
 * a transparent target. If out_bgra is supplied, fill it with tightly packed
 * top-down BGRA8 (width * height * 4 bytes). It may also be supplied on
 * PRESENT for a screenshot. The frame and buffers expire on return. */
typedef KatzeStatus (*KatzeRender)(uint64_t context, uint32_t purpose, const KatzeFrame *,
                                  uint8_t *out_bgra, size_t out_len);

typedef struct KatzeHost {
    uint32_t struct_size; /* sizeof(KatzeHost) */
    uint32_t reserved; /* Zero. */
    uint64_t context; /* Opaque host token. */
    KatzeOpen open;
    KatzeReadAt read_at;
    KatzeClose close;
    KatzeStore store; /* Optional. Omission returns KATZE_ABSENT for storage requests. */
    KatzeInput input; /* Optional. Defaults to a focused device with no input. */
    KatzeRender render; /* Optional for sessions that skip presentation and readback. */
    KatzeConfigureInput configure_input; /* Optional startup binding notification. */
} KatzeHost;

typedef struct KatzeMovieInput {
    uint64_t len;
    const void *source;
    KatzeStatus (*read_at)(const void *source, uint64_t offset, uint8_t *output,
                           size_t capacity, size_t *out_read);
} KatzeMovieInput;

typedef KatzeMovieInput KatzeSourceReader;

typedef struct KatzeMovieMetadata {
    uint32_t width;
    uint32_t height;
    uint32_t sample_rate; /* Zero for a movie without audio. */
    double frame_rate;
    double duration; /* Seconds, or zero if unknown. */
} KatzeMovieMetadata;

typedef struct KatzeMovieOutput {
    double decoded_until; /* Advances on each successful step before EOF. */
    double video_time; /* Presentation time in seconds from stream start. */
    double audio_time;
    KatzeBytes video_bgra; /* Optional, tightly packed, top-down BGRA8. */
    const float *pcm; /* Optional finite interleaved stereo at the declared sample rate. */
    size_t pcm_samples; /* Total number of floats, up to 16,777,216. */
    uint32_t ended;
} KatzeMovieOutput;

/* Copy the input descriptor during open if needed in later callbacks. Its
 * source and read_at are valid until the matching close returns, and can be
 * used only during movie callbacks. read_at allows short reads. A successful
 * open transfers one decoder token, released by exactly one close. Return
 * KATZE_ABSENT to allow the built-in MPEG decoder to try, when available. A zero
 * token is valid. Leave video or PCM length zero when no new data is ready.
 * Output buffers must remain valid until the next callback for that decoder. */
typedef struct KatzeMovieHost {
    uint32_t struct_size; /* sizeof(KatzeMovieHost) */
    uint32_t reserved; /* Zero. */
    uint64_t context;
    KatzeStatus (*open)(uint64_t context, const KatzeMovieInput *, uint64_t *out_token,
                        KatzeMovieMetadata *out);
    KatzeStatus (*advance)(uint64_t context, uint64_t token, double seconds,
                           KatzeMovieOutput *out);
    KatzeStatus (*rewind)(uint64_t context, uint64_t token);
    void (*close)(uint64_t context, uint64_t token);
} KatzeMovieHost;

typedef struct KatzeParticleContext {
    const uint32_t *parameters; /* 32 raw script values. */
    uint32_t surface_size[2];
    float texture_size[2];
    float depth_offset;
    float camera_depth;
    uint32_t has_source;
    uint32_t source_argb;
    float source_position_2d[2];
    float source_position_3d[3];
    uint32_t elapsed;
    uint32_t delta;
    void *random;
    uint32_t (*next_integer)(void *random);
    float (*next_float)(void *random);
} KatzeParticleContext;

typedef struct KatzeParticleFrame {
    KatzeVertex (*quads)[4];
    float (*offsets)[4];
    uint32_t *flags; /* Zero hides the corresponding quad. */
    size_t quad_count;
    uint32_t blend_mode;
    uint32_t texture_address[2];
    uint32_t active; /* Clear to end the effect and its script wait. */
} KatzeParticleFrame;

enum { KATZE_PARTICLE_START = 1, KATZE_PARTICLE_ADVANCE = 2 };
/* Name and plugin bytes are borrowed during open. Return ABSENT for an
 * unsupported plugin, or OK and a token, including zero. Each OK has one
 * matching close. stop leaves the token available for another start.
 * Update may change array elements and the scalar output fields. The three
 * arrays have quad_count elements each. Their addresses, counts and random
 * callbacks are valid only during the callback on the owning session thread. */
typedef struct KatzeParticleHost {
    uint32_t struct_size; /* sizeof(KatzeParticleHost) */
    uint32_t reserved; /* Zero. */
    uint64_t context;
    KatzeStatus (*open)(uint64_t context, uint32_t task_id, KatzeBytes name,
                        KatzeBytes program, uint64_t *out_token);
    KatzeStatus (*update)(uint64_t context, uint64_t token, uint32_t operation,
                           const KatzeParticleContext *, KatzeParticleFrame *);
    void (*stop)(uint64_t context, uint64_t token);
    void (*close)(uint64_t context, uint64_t token);
} KatzeParticleHost;

typedef struct KatzeModelInput {
    KatzeSourceReader psz; /* Packed character body. */
    KatzeBytes initial_motion;
    KatzeBytes expression_table; /* Includes already expanded. */
    KatzeBytes body_table;
    KatzeBytes options; /* Original comma-separated option bytes. */
    uint32_t transition; /* Zero applies the selected differences immediately. */
} KatzeModelInput;

typedef struct KatzeModelOutput {
    uint32_t size[2];
    int32_t origin[2]; /* Top-left relative to the model anchor, in logical pixels. */
    KatzeBytes bgra; /* Tightly packed top-down BGRA8 with straight alpha. */
} KatzeModelOutput;

enum {
    KATZE_MODEL_MOTION = 1,
    KATZE_MODEL_DIFFERENCE_EFFECTS = 2,
    KATZE_MODEL_INERTIA_EFFECTS = 3,
    KATZE_MODEL_BLINK = 4,
    KATZE_MODEL_LIP_SYNC = 5,
    KATZE_MODEL_FADE = 6,
    KATZE_MODEL_INTERLEAVE = 7,
    KATZE_MODEL_INERTIA_LEVEL = 8,
    KATZE_MODEL_INERTIA_ENABLED = 9,
};

enum {
    KATZE_MODEL_DIFFERENCE_SPEED = 0,
    KATZE_MODEL_DIFFERENCE_VALUE = 1,
};

enum {
    KATZE_LIP_PATTERN = 1,
    KATZE_LIP_LEVEL = 2,
};

/* open, frame and close are required. Each successful open transfers a token
 * (zero is allowed). The PSZ reader may be copied and used on the session
 * thread during model callbacks until close returns. Other input bytes are
 * borrowed during open. The frame buffer must live until the next callback
 * for this model. Return ABSENT from open for an unsupported model, from frame
 * to hide the frame, from set_options to reopen with the new selection, from
 * set_tone to let the runtime apply tone to neutral frames, and from
 * effects_active when no effect is active. Model updates start and finish
 * explicit fades. A NULL optional callback uses the
 * corresponding default behavior. Present set_body_options and
 * set_effects_mode callbacks must return OK after applying their input. */
typedef struct KatzeModelHost {
    uint32_t struct_size; /* sizeof(KatzeModelHost) */
    uint32_t reserved; /* Zero. */
    uint64_t context;
    KatzeStatus (*open)(uint64_t context, const KatzeModelInput *, uint64_t *out_token);
    KatzeStatus (*set_options)(uint64_t context, uint64_t token, KatzeBytes options, uint32_t transition);
    KatzeStatus (*set_body_options)(uint64_t context, uint64_t token, KatzeBytes options);
    KatzeStatus (*set_effects_mode)(uint64_t context, uint64_t token, uint32_t mode);
    KatzeStatus (*set_tone)(uint64_t context, uint64_t token, const uint32_t rgb_percent[3]);
    KatzeStatus (*effects_active)(uint64_t context, uint64_t token, uint32_t system_time_ms);
    /* task_tick is the model task's elapsed logical clock. */
    KatzeStatus (*frame)(uint64_t context, uint64_t token, uint32_t system_time_ms,
                         uint32_t task_tick, KatzeModelOutput *out);
    void (*close)(uint64_t context, uint64_t token);
    /* Default difference keys for the current selection, in the
     * script encoding without NUL. Return ABSENT for an empty default.
     * Keep the output bytes valid until the next model callback. */
    KatzeStatus (*default_body_options)(uint64_t context, uint64_t token, KatzeBytes *out);
    /* Optional session-wide controls. group is in the script encoding and is
     * empty for settings without a group. ABSENT leaves a script local slot
     * unchanged or completes a request without applying it. */
    KatzeStatus (*get_setting)(uint64_t context, uint32_t setting, KatzeBytes group,
                               int32_t *out);
    KatzeStatus (*set_setting)(uint64_t context, uint32_t setting, KatzeBytes group,
                               int32_t value);
    KatzeStatus (*reset_settings)(uint64_t context);
    KatzeStatus (*reset_view)(uint64_t context, uint32_t width, uint32_t height);
    KatzeStatus (*clear_actions)(uint64_t context, uint64_t token);
    KatzeStatus (*advance_action)(uint64_t context, uint64_t token);
    KatzeStatus (*start_action)(uint64_t context, uint64_t token, KatzeBytes name);
    KatzeStatus (*action_active)(uint64_t context, uint64_t token);
    /* If omitted, use the model expression table and view magnification. */
    KatzeStatus (*attribute)(uint64_t context, uint64_t token, uint32_t index, int32_t out[3]);
    /* Optional difference controls. keys uses the script encoding and mode is
     * passed through from the script. ABSENT skips the update or returns an
     * empty selection. Return comma-separated keys, at most 2047 bytes without
     * NUL. Keep the output bytes valid until the next model callback. */
    KatzeStatus (*set_differences)(uint64_t context, uint64_t token, KatzeBytes keys, uint32_t mode);
    KatzeStatus (*current_differences)(uint64_t context, uint64_t token, KatzeBytes *out);
    /* A NULL parameter.data applies the multiplier to all difference parameters.
     * Named parameters use the script encoding. ABSENT skips the update. */
    KatzeStatus (*set_difference_scale)(uint64_t context, uint64_t token, uint32_t scale,
                                       KatzeBytes parameter, float multiplier);
    /* Finish active effects, preserving the selected keys and queued fades. */
    KatzeStatus (*clear_effects)(uint64_t context, uint64_t token);
    /* Called before frame. With playing == 1, levels starts at the current
     * voice cursor. The array is borrowed for this callback. playing == 0
     * ends lip playback and passes NULL and zero for levels and count. */
    KatzeStatus (*update_lip_sync)(uint64_t context, uint64_t token, uint32_t playing,
                                   const uint32_t *levels, size_t count);
    /* Requires update_lip_sync for stop notifications. Copy data before the
     * callback returns. started_ms uses the same clock as frame. Return
     * ABSENT to try another track or use the PCM signal. */
    KatzeStatus (*start_lip_track)(uint64_t context, uint64_t token, uint32_t kind,
                                  KatzeBytes data, uint32_t started_ms);
    /* KATZE_MODEL_BLINK or KATZE_MODEL_LIP_SYNC. Combine the caller's mode
     * with the session setting for this feature. */
    KatzeStatus (*set_feature_mode)(uint64_t context, uint64_t token, uint32_t feature,
                                    uint32_t mode);
    /* A NULL name.data stops the waiting motion. Names use the script encoding. */
    KatzeStatus (*set_waiting_motion)(uint64_t context, uint64_t token, KatzeBytes name);
    /* Suppress the named inertia group with a nonzero mode. A changed mode
     * clears its accumulated motion. NULL group.data restores mode zero to
     * all groups. Group names use the script encoding. */
    KatzeStatus (*set_inertia_group)(uint64_t context, uint64_t token, KatzeBytes group,
                                     uint32_t mode);
    /* Reapply the current effect settings to this session's live models,
     * preserving each model's overrides. */
    KatzeStatus (*refresh_effects)(uint64_t context);
    /* Request a fade for the next update. Zero applies without blending.
     * Honor the session fade setting and report active fades in effects_active. */
    KatzeStatus (*start_fade)(uint64_t context, uint64_t token, uint32_t duration_ms);
    /* Filter model layers before compositing. Modes 1, 2 and 3 are grayscale,
     * sepia and negative. Other values disable the filter. ABSENT requires
     * unfiltered frames so the runtime can filter the composited frame. */
    KatzeStatus (*set_color_filter)(uint64_t context, uint64_t token, uint32_t mode);
    /* While an accepted track is playing, supply its elapsed logical sound
     * tick before each model frame. UINT32_MAX suspends the cursor. */
    KatzeStatus (*seek_lip_track)(uint64_t context, uint64_t token, uint32_t tick);
    /* Receive the plane's XY translation in logical pixels before frame. */
    KatzeStatus (*set_plane_position)(uint64_t context, uint64_t token, float x, float y);
} KatzeModelHost;

/* All callbacks are optional. The toggle receives the current fullscreen flag
 * and writes the effective flag on OK. Omission or ABSENT keeps that flag.
 * Omission or ABSENT skips minimize or raise. Return nonzero from confirm_close
 * to accept. An unconditional exit notification goes to KATZE_STEP_EXITED. */
typedef struct KatzeWindowHost {
    uint32_t struct_size; /* sizeof(KatzeWindowHost) */
    uint32_t reserved; /* Zero. */
    uint64_t context;
    KatzeStatus (*toggle_fullscreen)(uint64_t context, uint32_t *fullscreen);
    KatzeStatus (*minimize)(uint64_t context);
    uint32_t (*confirm_close)(uint64_t context);
    /* Bring the window presenting the movie to the foreground. */
    KatzeStatus (*raise)(uint64_t context);
    /* Optional notifications after updates while the session is running.
     * The menu rebuild uses the current debug mode. Menu items are delivered
     * in submission order with the original script value. */
    void (*open_system_properties)(uint64_t context, uint32_t task_id);
    void (*rebuild_menu)(uint64_t context, uint32_t task_id, uint32_t debug_mode);
    void (*menu_item)(uint64_t context, uint32_t task_id, uint32_t command_id, uint32_t value);
} KatzeWindowHost;

typedef struct KatzeLocalDateTime {
    uint16_t year, month, weekday, day, hour, minute, second;
} KatzeLocalDateTime;

enum { KATZE_TEXT_SCRIPT = 1, KATZE_TEXT_UTF16 = 2 };

enum { KATZE_NATIVE_ENTER = 1, KATZE_NATIVE_EXIT = 2 };
typedef struct KatzeNativeCall {
    uint32_t task_id;
    uint32_t native_id; /* The number in the script, before alias resolution. */
    size_t byte_offset;
    uint32_t phase;
    uint32_t failed; /* Nonzero only when an exit reports a runtime error. */
} KatzeNativeCall;

/* All callbacks are optional. local_date_time returns nonzero when available.
 * weekday is Sunday (0) through Saturday (6). Open fields retain the script's
 * original bytes. The message has no UTF-16 terminator in its length.
 * Omission, OK and ABSENT all complete open and message_box. Negative
 * statuses report integration errors. Copy callback data before returning. */
typedef struct KatzeSystemHost {
    uint32_t struct_size; /* sizeof(KatzeSystemHost) */
    uint32_t reserved; /* Zero. */
    uint64_t context;
    uint32_t (*local_date_time)(uint64_t context, KatzeLocalDateTime *out);
    KatzeStatus (*open)(uint64_t context, uint32_t task_id, KatzeBytes target,
                        KatzeBytes parameters, KatzeBytes directory);
    KatzeStatus (*message_box)(uint64_t context, uint32_t task_id, const uint16_t *text,
                               size_t text_len);
    /* Receives requests in order after a successful update. If NULL,
     * requests are discarded. Text is valid during the callback and has no
     * terminator. SCRIPT uses the script encoding. UTF16 uses native endian
     * and a byte length. */
    void (*clipboard)(uint64_t context, uint32_t task_id, uint32_t encoding, KatzeBytes text);
    /* Drained after each step, including on failure. Each encoding preserves
     * its own emission order. Text is valid during the callback. */
    void (*script_message)(uint64_t context, uint32_t encoding, KatzeBytes text);
    /* Synchronous diagnostic events. Calls can nest. Copy the event before
     * returning if needed. */
    void (*native_trace)(uint64_t context, const KatzeNativeCall *event);
} KatzeSystemHost;

typedef struct KatzeUtf16 {
    const uint16_t *data;
    size_t len; /* In native-endian UTF-16 code units. No terminator is needed. */
} KatzeUtf16;

/* Script directory substitutions. Values are copied during create. */
typedef struct KatzeFolderPaths {
    uint32_t struct_size; /* sizeof(KatzeFolderPaths) */
    uint32_t reserved; /* Zero. */
    KatzeUtf16 user_data;
    KatzeUtf16 common_data;
    KatzeUtf16 brand;
    KatzeUtf16 title;
    KatzeUtf16 save;
    KatzeUtf16 imglib;
} KatzeFolderPaths;

/* Select returns KATZE_ABSENT to cancel or KATZE_OK with a destination token.
 * Output paths are relative UTF-8, with '/' separating components. The path
 * and file data views are valid during their callback. Directory and file
 * callbacks return KATZE_OK on success. Each selected token gets one close.
 * Optional finished receives KATZE_OK or KATZE_E_RUNTIME with a UTF-8 message. */
typedef struct KatzeExportHost {
    uint32_t struct_size; /* sizeof(KatzeExportHost) */
    uint32_t reserved; /* Zero. */
    uint64_t context;
    KatzeStatus (*select)(uint64_t context, uint32_t task_id, uint64_t *out_token);
    KatzeStatus (*create_directory)(uint64_t context, uint64_t token, KatzeBytes path);
    KatzeStatus (*write_file)(uint64_t context, uint64_t token, KatzeBytes path, KatzeBytes data);
    void (*close)(uint64_t context, uint64_t token);
    void (*finished)(uint64_t context, uint32_t task_id, KatzeStatus, KatzeBytes message);
} KatzeExportHost;

enum { KATZE_CREATE_DETACHED_AUDIO = 1 };

typedef struct KatzeCreateInfo {
    uint32_t struct_size; /* sizeof(KatzeCreateInfo) */
    uint32_t flags; /* Optional KATZE_CREATE_* bits. */
    const KatzeHost *host;
    KatzeBytes startup_xml; /* UTF-8. Includes resource categories and logical size. */
    KatzeBytes entry; /* Script name bytes before category resolution. */
    KatzeBytes game_defaults_xml;
    KatzeBytes user_settings_xml;
    KatzeBytes sound_definition_xml;
    KatzeBytes sound_user_settings_xml;
    KatzeBytes script_encoding; /* Encoding label. Empty selects CP932. */
    const KatzeBytes *fonts; /* Font files, in preference order. */
    size_t font_count;
    KatzeBytes script_settings; /* Optional snapshot from KATZE_CONFIG_SCRIPT. */
    /* Optional services. NULL selects the runtime default for that service. */
    const KatzeMovieHost *movie;
    const KatzeParticleHost *particle;
    const KatzeModelHost *model;
    const KatzeWindowHost *window;
    const KatzeSystemHost *system;
    const KatzeFolderPaths *folders; /* Required by commands that expand paths. */
    const KatzeExportHost *export_host;
} KatzeCreateInfo;

enum { KATZE_WINDOW_CONTENT = 1, KATZE_WINDOW_MODE = 2, KATZE_WINDOW_FULLSCREEN = 4 };
typedef struct KatzeWindowState {
    uint32_t struct_size; /* sizeof(KatzeWindowState) */
    uint32_t flags; /* Present fields, using KATZE_WINDOW_* bits. */
    int32_t content_rect[4]; /* Left, top, right, bottom in window client coordinates. */
    uint32_t mode; /* Raw script window mode, independent of fullscreen preferences. */
    uint32_t fullscreen; /* Report the host mode when KATZE_WINDOW_FULLSCREEN is set. */
} KatzeWindowState;

typedef struct KatzeWindowPreferences {
    uint32_t window_size[2]; /* Preferred client size, width then height. */
    uint32_t fullscreen_size[2]; /* Preferred display size, width then height. */
    uint32_t fullscreen; /* Nonzero for configured or reported fullscreen. */
} KatzeWindowPreferences;

typedef struct KatzeSessionInfo {
    uint32_t width;
    uint32_t height;
} KatzeSessionInfo;
typedef struct KatzeFrameTime {
    uint32_t tick;
    uint32_t increment;
    uint32_t system_time_ms;
} KatzeFrameTime;
enum { KATZE_STEP_EXITED = 1, KATZE_STEP_LANGUAGE_REFRESHED = 2 };

/* Calls block and can be made by any host thread. Session work runs serially
 * on its own thread. Detached mixing runs independently on a host thread.
 * Callbacks run on the owning session thread, including during create and
 * destroy. Callback code must keep its context alive through destroy (or a
 * failed create), and must return normally. Callbacks must avoid calling session
 * functions or waiting for work on the session thread. Callback arguments are
 * valid only during the callback. Copy anything needed after return.
 * destroy invalidates the handle, drains accepted session work, and releases
 * all remaining sources before returning. Calls racing with it either execute
 * or return E_HANDLE. Join host callers before unloading the library. */
typedef struct KatzeApi {
    uint32_t abi_version;
    uint32_t struct_size;
    /* Last failure on this calling thread. UTF-8 without NUL. On E_BUFFER,
     * writes the required size without consuming the message. */
    KatzeStatus (*copy_last_error)(uint8_t *output, size_t capacity, size_t *required);
    /* Copies input and callback tables during the call. Zeroes out on failure. */
    KatzeStatus (*create)(const KatzeCreateInfo *, KatzeSession *out);
    KatzeStatus (*destroy)(KatzeSession);
    KatzeStatus (*session_info)(KatzeSession, KatzeSessionInfo *out);
    /* Processes task notifications and unconditional exit in headless sessions. */
    KatzeStatus (*step)(KatzeSession, const KatzeFrameTime *, uint32_t *out_flags);
    KatzeStatus (*present)(KatzeSession);
    /* Output has room for frames * 2 interleaved floats, up to 8,388,608 frames.
     * With detached audio, mixing runs on the caller and can overlap step and
     * present. Mix calls for the same session serialize. The host feeds its
     * device through a buffer. */
    KatzeStatus (*mix_stereo)(KatzeSession, uint32_t sample_rate, float *output, size_t frames);
    /* Apply current window state before the next step. A missing
     * rectangle uses the logical surface. A missing mode leaves iswindow
     * unavailable. NULL clears both fields. A missing fullscreen flag keeps
     * the existing fullscreen setting. */
    KatzeStatus (*set_window_state)(KatzeSession, const KatzeWindowState *);
    /* Returns the pending request ID and initial UTF-8 text without
     * a terminator. A zero ID means no request. On E_BUFFER, retry with the
     * reported byte capacity. Each call reports the request current at that call. */
    KatzeStatus (*text_entry)(KatzeSession, uint64_t *request, uint8_t *output,
                              size_t capacity, size_t *required);
    /* Submit UTF-8 or pass NULL to cancel. A non-NULL empty view
     * submits an empty string. A stale or already handled ID returns OK with
     * accepted set to zero. IDs are local to their sessions. */
    KatzeStatus (*complete_text_entry)(KatzeSession, uint64_t request, const KatzeBytes *text,
                                       uint32_t *accepted);
    /* Read display preferences. session_info reports the logical surface size. */
    KatzeStatus (*window_preferences)(KatzeSession, KatzeWindowPreferences *out);
    /* Copy 80 key bindings for subsequent configuration saves. The host keeps
     * its input device mapping in sync. */
    KatzeStatus (*set_input_bindings)(KatzeSession, const KatzeKeyBinding *bindings, size_t count);
    /* Returns one if the game supplies the cursor image inside the canvas.
     * The host still controls pointer focus and system cursor visibility. */
    KatzeStatus (*uses_image_cursor)(KatzeSession, uint32_t *out);
} KatzeApi;

typedef KatzeStatus (*KatzeGetApi)(uint32_t abi_version, uint32_t table_size, const KatzeApi **out);
/* Pass KATZE_ABI_VERSION and sizeof(KatzeApi).
 * A successful query returns a static immutable table for the library's
 * lifetime. On E_VERSION, *out is NULL. Version 0 is for development builds:
 * use the header shipped with the library. */
KatzeStatus katze_system2_get_api(uint32_t abi_version, uint32_t table_size, const KatzeApi **out);

typedef struct KatzeTextReplacement {
    KatzeBytes source;
    KatzeBytes translation;
} KatzeTextReplacement;

/* Optional translation extension for the CP932 and UTF-8 message planes.
 * All strings are length-delimited UTF-8. configure copies the table and
 * resets queued work. Online replies are applied on a later session step.
 * Source and target are limited to 16 KiB each. The table accepts up to
 * 262144 entries and 64 MiB of string data.
 * The caller owns the output buffer for poll. ABSENT means no request.
 * E_BUFFER writes the required length and leaves the request queued.
 * Pass NULL to complete to keep the original text. ABSENT means the request
 * was already completed or belongs to an earlier configuration. */
typedef struct KatzeTranslationApiV1 {
    uint32_t abi_version;
    uint32_t struct_size;
    KatzeStatus (*configure)(KatzeSession session, uint32_t online,
                             const KatzeTextReplacement *entries, size_t count);
    KatzeStatus (*poll)(KatzeSession session, uint64_t *request, uint8_t *source,
                        size_t capacity, size_t *written);
    KatzeStatus (*complete)(KatzeSession session, uint64_t request,
                            const KatzeBytes *translation);
} KatzeTranslationApiV1;

const KatzeTranslationApiV1 *katze_system2_get_translation_api_v1(void);

#ifdef __cplusplus
}
#endif
#endif
