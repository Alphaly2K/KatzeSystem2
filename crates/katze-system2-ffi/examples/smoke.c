/* Host for the synthetic resources produced by fixtures.py. */
#include "katze_system2.h"

#include <assert.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <dlfcn.h>
#endif
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define BYTES(s) { (const uint8_t *)(s), sizeof(s) - 1 }

static const KatzeApi *api;

typedef struct MixProbe {
    pthread_mutex_t mutex;
    pthread_cond_t changed;
    int presenting, mixed;
    float pcm[2048];
} MixProbe;

typedef struct Host {
    const char *root;
    KatzeSession session;
    pthread_t worker;
    int worker_known;
    MixProbe *mix_probe;
    size_t opened, closed;
    size_t polls, presented, readbacks;
    KatzeKeyBinding *key_bindings;
    unsigned binding_saves;
    size_t triangles;
    size_t appended;
    size_t file_opens, file_closes;
    size_t file_cursors[2];
    uint8_t file[8];
    KatzeMovieInput movie_input;
    size_t movie_opened, movie_closed, movie_frames, movie_presented, movie_rewinds;
    double movie_time;
    float movie_pcm[1600];
    size_t particle_opened, particle_closed, particle_started, particle_ticks, particle_stopped;
    size_t particle_presented;
    KatzeSourceReader model_source;
    size_t model_opened, model_closed, model_options, model_body, model_mode;
    size_t model_body_defaults;
    size_t model_controls;
    size_t model_voice_updates, model_voice_nonzero, model_voice_stops, model_voice_tracks;
    size_t model_voice_seeks;
    int model_authored_voice, model_host_filter;
    uint32_t model_filter;
    size_t model_pending_checks, model_presented, model_positions, model_frames;
    uint8_t model_frame_bgra[4], model_expected_alpha;
    uint32_t model_until;
    uint32_t model_fade_pending, model_fade_started, model_fade_duration;
    unsigned fullscreen_toggles, minimize_calls, close_confirmations, raised;
    unsigned property_requests, menu_rebuilds, menu_items;
    unsigned system_requests, script_messages;
    unsigned invalid_key_calls;
    size_t invalid_key_offset;
    unsigned export_mode, export_stage, bundles_opened;
    uint8_t saved[512];
    size_t save_len, save_reads;
    unsigned save_active, save_stage, save_read_only;
} Host;

static Host *host_of(uint64_t context) {
    Host *host = (Host *)(uintptr_t)context;
    if (host->worker_known) {
        assert(pthread_equal(host->worker, pthread_self()));
    } else {
        host->worker = pthread_self();
        host->worker_known = 1;
    }
    return host;
}

static void must(KatzeStatus status) {
    if (status == KATZE_OK) return;
    if (!api) { fprintf(stderr, "API query status %d\n", status); abort(); }
    size_t size = 0;
    api->copy_last_error(NULL, 0, &size);
    uint8_t *description = calloc(size + 1, 1);
    assert(description);
    api->copy_last_error(description, size, &size);
    fprintf(stderr, "KatzeSystem2 status %d: %s\n", status, (char *)description);
    free(description);
    abort();
}

static int name_is(KatzeBytes name, const char *expected) {
    return name.len == strlen(expected) && !memcmp(name.data, expected, name.len);
}

static KatzeStatus open_source(uint64_t context, const KatzeOpenRequest *request,
                               KatzeSource *source) {
    Host *host = host_of(context);
    if (request->kind == KATZE_OPEN_SAVE && name_is(request->name.bytes, "slot.css")) {
        assert(request->task_id == 3 && request->mode == 0);
        assert(request->name.encoding == KATZE_NAME_BYTES);
        if (!host->save_active) return KATZE_ABSENT;
        source->token = 0;
        source->len = host->save_len;
        ++host->opened;
        ++host->save_reads;
        return KATZE_OK;
    }
    if (request->kind != KATZE_OPEN_RESOURCE) return KATZE_ABSENT;
    const char *name = NULL;
    if (request->name.encoding == KATZE_NAME_UTF16) {
        static const uint16_t cursor[] = { 'c', 'u', 'r', 's', 'o', 'r', '.', 'h', 'g', '2' };
        if (request->name.bytes.len != sizeof(cursor) ||
            memcmp(request->name.bytes.data, cursor, sizeof(cursor))) return KATZE_ABSENT;
        assert(request->mode == KATZE_LOOSE_FIRST);
        name = "cursor.hg2";
    } else if (request->name.encoding != KATZE_NAME_BYTES) {
        return KATZE_ABSENT;
    } else if (name_is(request->name.bytes, "cursor.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "cursor.kcs";
    } else if (name_is(request->name.bytes, "main.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "main.kcs";
    } else if (name_is(request->name.bytes, "movie.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "movie.kcs";
    } else if (name_is(request->name.bytes, "\xb2\xe2\xca\xd4.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "bindings.kcs";
    } else if (name_is(request->name.bytes, "sample.movie")) {
        assert(request->mode == KATZE_LOOSE_FIRST);
        name = "sample.movie";
    } else if (name_is(request->name.bytes, "particle.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "particle.kcs";
    } else if (name_is(request->name.bytes, "fx.eff")) {
        assert(request->mode == KATZE_FILE);
        name = "fx.eff";
    } else if (name_is(request->name.bytes, "tone.ogg")) {
        assert(request->mode == KATZE_LOOSE_FIRST);
        name = "tone.ogg";
    }
    if (name_is(request->name.bytes, "window.kcs") ||
        name_is(request->name.bytes, "window-exit.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = name_is(request->name.bytes, "window.kcs") ? "window.kcs" : "window-exit.kcs";
    } else if (name_is(request->name.bytes, "window-notify.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "window-notify.kcs";
    }
    if (name_is(request->name.bytes, "capture.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "capture.kcs";
    }
    if (name_is(request->name.bytes, "window-state.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "window-state.kcs";
    } else if (name_is(request->name.bytes, "window-state.fes")) {
        assert(request->mode == KATZE_LOOSE_FIRST);
        name = "window-state.fes";
    }
    if (name_is(request->name.bytes, "system.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "system.kcs";
    }
    if (name_is(request->name.bytes, "export.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "export.kcs";
    } else if (name_is(request->name.bytes, "bundle.pack")) {
        assert(request->mode == KATZE_LOOSE_FIRST && host->export_stage == 1);
        assert(host->bundles_opened++ == 0);
        name = "bundle.pack";
    }
    if (name_is(request->name.bytes, "saves.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "saves.kcs";
    }
    if (name_is(request->name.bytes, "folders.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "folders.kcs";
    }
    if (name_is(request->name.bytes, "text-entry.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "text-entry.kcs";
    }
    static const char *const model_files[] = {
        "actor.fes", "model.pfl", "actor.psz", "face.dif", "shared.inc", "body.dif", "m2view.cnf",
    };
    if (name_is(request->name.bytes, "model.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "model.kcs";
    }
    if (host->model_authored_voice) {
        if (name_is(request->name.bytes, "tone.lpb")) name = "tone.lpb";
        if (name_is(request->name.bytes, "tone.dbt")) name = "tone.dbt";
    }
    if (name_is(request->name.bytes, "model-attributes.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "model-attributes.kcs";
    }
    if (name_is(request->name.bytes, "model-ordinary.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "model-ordinary.kcs";
    }
    for (size_t i = 0; !name && i < sizeof(model_files) / sizeof(*model_files); ++i) {
        if (name_is(request->name.bytes, model_files[i])) {
            assert(request->mode == KATZE_LOOSE_FIRST);
            name = model_files[i];
        }
    }
    if (!name) return KATZE_ABSENT;
    char path[1024];
    int length = snprintf(path, sizeof(path), "%s/%s", host->root, name);
    assert(length > 0 && (size_t)length < sizeof(path));
    FILE *file = fopen(path, "rb");
    if (!file) return KATZE_ABSENT;
    assert(!fseek(file, 0, SEEK_END));
    long end = ftell(file);
    assert(end >= 0);
    source->token = (uint64_t)(uintptr_t)file;
    source->len = (uint64_t)end;
    ++host->opened;
    return KATZE_OK;
}

static KatzeStatus read_source(uint64_t context, uint64_t token, uint64_t offset,
                               uint8_t *output, size_t capacity, size_t *count) {
    Host *host = host_of(context);
    if (!token) {
        assert(host->save_active && offset < host->save_len);
        size_t available = host->save_len - (size_t)offset;
        *count = available < capacity ? available : capacity;
        if (*count > 5) *count = 5;
        memcpy(output, host->saved + offset, *count);
        return KATZE_OK;
    }
    FILE *file = (FILE *)(uintptr_t)token;
    assert(!fseek(file, (long)offset, SEEK_SET));
    /* Exercise short reads on the script and sound snapshots. */
    *count = fread(output, 1, capacity < 257 ? capacity : 257, file);
    return ferror(file) ? KATZE_E_RUNTIME : KATZE_OK;
}

static void close_source(uint64_t context, uint64_t token) {
    Host *host = host_of(context);
    if (token) assert(!fclose((FILE *)(uintptr_t)token));
    ++host->closed;
}

static KatzeStatus store(uint64_t context, const KatzeStoreRequest *request,
                         KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    assert(request->task_id == 3);
    switch (request->operation) {
    case KATZE_FILE_APPEND:
        assert(request->name.encoding == KATZE_NAME_BYTES && name_is(request->name.bytes, "probe.log"));
        assert(name_is(request->data, "host write\r\n"));
        ++host->appended;
        break;
    case KATZE_FILE_CREATE:
        assert(request->name.encoding == KATZE_NAME_BYTES && name_is(request->name.bytes, "transfer.bin"));
        assert(host->file_opens < 2);
        memset(host->file, 0, sizeof(host->file));
        metadata->file_token = host->file_opens++;
        break;
    case KATZE_FILE_WRITE: {
        assert(request->file_token < host->file_opens && request->data.len == 4);
        size_t token = request->file_token;
        size_t written = token == 1 ? 2 : request->data.len;
        assert(host->file_cursors[token] + written <= sizeof(host->file));
        memcpy(host->file + host->file_cursors[token], request->data.data, written);
        host->file_cursors[token] += written;
        metadata->written = written;
        break;
    }
    case KATZE_FILE_CLOSE:
        assert(request->file_token == host->file_closes++);
        break;
    default:
        assert(0 && "Unexpected storage operation");
    }
    return KATZE_OK;
}

static KatzeStatus export_select(uint64_t context, uint32_t task, uint64_t *token) {
    Host *host = host_of(context);
    assert(task == 4 && host->export_stage++ == 0);
    *token = 0;
    return host->export_mode == 1 ? KATZE_ABSENT : KATZE_OK;
}

static KatzeStatus export_directory(uint64_t context, uint64_t token, KatzeBytes path) {
    Host *host = host_of(context);
    assert(token == 0 && host->export_stage++ == 1 && name_is(path, "assets"));
    return KATZE_OK;
}

static KatzeStatus export_file(uint64_t context, uint64_t token, KatzeBytes path,
                                KatzeBytes data) {
    Host *host = host_of(context);
    assert(token == 0 && host->export_stage++ == 2);
    assert(name_is(path, "assets/\xe7\x8c\xab.txt"));
    assert(name_is(data, "synthetic archive export"));
    return host->export_mode == 2 ? KATZE_E_RUNTIME : KATZE_OK;
}

static void export_close(uint64_t context, uint64_t token) {
    Host *host = host_of(context);
    assert(token == 0 && host->export_stage++ == 3);
}

static void export_finished(uint64_t context, uint32_t task, KatzeStatus status, KatzeBytes message) {
    Host *host = host_of(context);
    assert(task == 4 && host->export_stage++ == 4);
    if (host->export_mode == 2) assert(status == KATZE_E_RUNTIME && message.len > 0);
    else assert(status == KATZE_OK && message.len == 0);
}

static KatzeStatus store_export(uint64_t context, const KatzeStoreRequest *request,
                                 KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    (void)metadata;
    assert(request->operation == KATZE_FILE_APPEND && request->task_id == 3);
    assert(request->name.encoding == KATZE_NAME_BYTES && name_is(request->name.bytes, "export.log"));
    assert(name_is(request->data, "1\r\n") && host->appended++ == 0);
    return KATZE_OK;
}

static KatzeStatus store_saves(uint64_t context, const KatzeStoreRequest *request,
                                KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    assert(request->task_id == 3 && !host->save_read_only);
    switch (request->operation) {
    case KATZE_SAVE_WRITE:
        assert(host->save_stage++ == 0 && !host->save_active);
        assert(request->data.len > 16 && request->data.len <= sizeof(host->saved));
        assert(!memcmp(request->data.data, "CSS\0", 4));
        memcpy(host->saved, request->data.data, request->data.len);
        host->save_len = request->data.len;
        host->save_active = 1;
        break;
    case KATZE_SAVE_PRESERVE_TIME:
        assert(host->save_stage++ == 1 && host->save_active);
        assert(request->data.len == host->save_len);
        assert(!memcmp(request->data.data, host->saved, host->save_len));
        break;
    case KATZE_SAVE_MODIFIED_DATE: {
        assert(host->save_stage++ == 2 && host->save_reads == 1);
        const uint32_t date[] = {2024, 2, 29, 12, 34, 56};
        memcpy(metadata->local_date, date, sizeof(date));
        break;
    }
    case KATZE_CONFIG_MAIN:
        assert(host->save_stage++ == 3 && request->name.bytes.len == 0);
        assert(request->data.len > 32 && !memcmp(request->data.data, "<?xml", 5));
        return KATZE_OK;
    case KATZE_FILE_APPEND:
        assert(host->save_stage++ == 4 && name_is(request->name.bytes, "saves.log"));
        assert(name_is(request->data, "settings complete\r\n"));
        return KATZE_OK;
    case KATZE_SAVE_REMOVE:
        assert(host->save_stage++ == 5 && host->save_active);
        host->save_active = 0;
        break;
    default:
        assert(0 && "Unexpected save operation");
    }
    assert(request->name.encoding == KATZE_NAME_BYTES && name_is(request->name.bytes, "slot.css"));
    return KATZE_OK;
}

static void save_result(uint64_t context, uint32_t task, uint32_t encoding, KatzeBytes text) {
    Host *host = host_of(context);
    assert(task == 3 && encoding == KATZE_TEXT_SCRIPT && host->system_requests++ == 0);
    const char *expected = host->save_read_only ? "0/0/0/0/123/hello/123"
                                               : "1/1/1/2024/123/hello/0";
    assert(name_is(text, expected));
}

static KatzeStatus store_folders(uint64_t context, const KatzeStoreRequest *request,
                                 KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    assert(request->task_id == 3);
    switch (request->operation) {
    case KATZE_FILE_CREATE: {
        const uint16_t path[] = {'s', 'a', 'v', 'e', '/', 0x8cc7, 0xd83c, 0xdf1f,
                                 '/', 'p', 'r', 'o', 'b', 'e', '.', 'b', 'm', 'p'};
        assert(request->name.encoding == KATZE_NAME_UTF16);
        assert(request->name.bytes.len == sizeof(path));
        assert(!memcmp(request->name.bytes.data, path, sizeof(path)));
        assert(host->file_opens++ == 0);
        metadata->file_token = 42;
        break;
    }
    case KATZE_FILE_WRITE:
        assert(request->file_token == 42 && request->data.len > 54);
        assert(!memcmp(request->data.data, "BM", 2));
        metadata->written = request->data.len;
        break;
    case KATZE_FILE_CLOSE:
        assert(request->file_token == 42 && host->file_closes++ == 0);
        break;
    case KATZE_FILE_APPEND:
        assert(request->name.encoding == KATZE_NAME_BYTES);
        assert(name_is(request->name.bytes, "result.log"));
        assert(name_is(request->data, "8/2/1\r\n"));
        assert(host->appended++ == 0);
        break;
    default:
        assert(0 && "Unexpected folder storage operation");
    }
    return KATZE_OK;
}

static KatzeStatus render_folders(uint64_t context, uint32_t purpose, const KatzeFrame *frame,
                                  uint8_t *output, size_t size) {
    Host *host = host_of(context);
    assert(purpose == KATZE_RENDER_READBACK && output);
    assert(size == frame->width * frame->height * 4u);
    memset(output, 255, size);
    ++host->readbacks;
    return KATZE_OK;
}

static KatzeStatus store_text_entry(uint64_t context, const KatzeStoreRequest *request,
                                    KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    (void)metadata;
    assert(request->operation == KATZE_FILE_APPEND && request->task_id == 3);
    assert(request->name.encoding == KATZE_NAME_BYTES && name_is(request->name.bytes, "input.log"));
    assert(host->appended < 2);
    assert(name_is(request->data, host->appended == 0 ? "1:\x82\xa0\r\n" : "2:\r\n"));
    ++host->appended;
    return KATZE_OK;
}

static KatzeStatus input(uint64_t context, uint32_t operation, KatzeInputState *state) {
    Host *host = host_of(context);
    if (operation == KATZE_INPUT_POLL) ++host->polls;
    if (operation == KATZE_INPUT_KEY) state->repeat = 0;
    return KATZE_OK;
}

static KatzeStatus configure_input(uint64_t context, const KatzeKeyBinding *bindings, size_t count) {
    Host *host = host_of(context);
    assert(!host->polls && !host->key_bindings[0].enabled && count == 80);
    assert(bindings[0].enabled && !bindings[1].enabled && bindings[79].enabled);
    assert(bindings[0].codes[KATZE_DEVICE_KEYBOARD][2] == 13);
    assert(bindings[0].repeat[KATZE_DEVICE_KEYBOARD][2] == 7);
    assert(bindings[0].codes[KATZE_DEVICE_TOUCH][0] == 5);
    assert(bindings[79].codes[KATZE_DEVICE_JOYPAD][3] == 6);
    memcpy(host->key_bindings, bindings, count * sizeof(*bindings));
    return KATZE_OK;
}

static KatzeStatus input_confirm(uint64_t context, uint32_t operation, KatzeInputState *state) {
    Host *host = host_of(context);
    const KatzeKeyBinding *confirm = &host->key_bindings[0];
    assert(confirm->enabled);
    if (operation == KATZE_INPUT_POLL) {
        ++host->polls;
        return KATZE_OK;
    }
    if (operation == KATZE_INPUT_KEY && state->key == 0) {
        const uint8_t enter = 13;
        const int pressed = host->polls == 1 &&
                            confirm->codes[KATZE_DEVICE_KEYBOARD][state->group] == enter;
        state->value = pressed ? 1 : 0;
        state->repeat = pressed && state->repeat ?
                        confirm->repeat[KATZE_DEVICE_KEYBOARD][state->group] : 0;
        return KATZE_OK;
    }
    return KATZE_ABSENT;
}

static KatzeStatus store_bindings(uint64_t context, const KatzeStoreRequest *request,
                                  KatzeStoreMetadata *metadata) {
    (void)metadata;
    Host *host = host_of(context);
    assert(request->task_id == 3);
    if (request->operation == KATZE_CONFIG_MAIN) {
        char *xml = calloc(request->data.len + 1, 1);
        assert(xml && host->binding_saves++ == 0);
        memcpy(xml, request->data.data, request->data.len);
        assert(strstr(xml, "<kb3_00>45</kb3_00>"));
        assert(strstr(xml, "<kb3r_00>9</kb3r_00>"));
        assert(strstr(xml, "<jp4_79>6</jp4_79>"));
        free(xml);
        return KATZE_OK;
    }
    assert(request->operation == KATZE_FILE_APPEND);
    assert(request->name.encoding == KATZE_NAME_BYTES &&
           name_is(request->name.bytes, "\xb2\xe2\xca\xd4.log") && host->appended < 2);
    assert(name_is(request->data, host->appended == 0 ? "1\r\n" : "0\r\n"));
    ++host->appended;
    return KATZE_OK;
}

static const uint8_t movie_bgra[16] = {
    0x11, 0x22, 0x33, 0xff, 0x11, 0x22, 0x33, 0xff,
    0x11, 0x22, 0x33, 0xff, 0x11, 0x22, 0x33, 0xff
};

static KatzeStatus open_movie(uint64_t context, const KatzeMovieInput *input,
                              uint64_t *token, KatzeMovieMetadata *metadata) {
    Host *host = host_of(context);
    static const char expected[] = "synthetic movie resource";
    uint8_t bytes[sizeof(expected) - 1];
    size_t read = 0;
    assert(input->len == sizeof(bytes));
    must(input->read_at(input->source, 0, bytes, sizeof(bytes), &read));
    assert(read == sizeof(bytes) && !memcmp(bytes, expected, read));
    host->movie_input = *input;
    *token = 0;
    *metadata = (KatzeMovieMetadata){ 2, 2, 48000, 60.0, 0.1 };
    ++host->movie_opened;
    for (size_t i = 0; i < sizeof(host->movie_pcm) / sizeof(float); i += 2) {
        host->movie_pcm[i] = .25f;
        host->movie_pcm[i + 1] = -.25f;
    }
    return KATZE_OK;
}

static KatzeStatus advance_movie(uint64_t context, uint64_t token, double seconds,
                                 KatzeMovieOutput *output) {
    Host *host = host_of(context);
    assert(token == 0 && seconds > 0.0);
    double start = host->movie_time;
    host->movie_time += seconds;
    *output = (KatzeMovieOutput){
        .decoded_until = host->movie_time, .video_time = start, .audio_time = start,
        .video_bgra = { movie_bgra, sizeof(movie_bgra) },
        .pcm = host->movie_pcm, .pcm_samples = sizeof(host->movie_pcm) / sizeof(float),
        .ended = host->movie_time >= 0.1,
    };
    ++host->movie_frames;
    return KATZE_OK;
}

static KatzeStatus rewind_movie(uint64_t context, uint64_t token) {
    Host *host = host_of(context);
    assert(token == 0);
    host->movie_time = 0.0;
    ++host->movie_rewinds;
    return KATZE_OK;
}

static void close_movie(uint64_t context, uint64_t token) {
    Host *host = host_of(context);
    assert(token == 0);
    uint8_t byte;
    size_t read;
    KatzeMovieInput *input = &host->movie_input;
    must(input->read_at(input->source, input->len - 1, &byte, 1, &read));
    assert(read == 1 && byte == 'e');
    ++host->movie_closed;
}

static KatzeStatus open_particle(uint64_t context, uint32_t task_id, KatzeBytes name,
                                 KatzeBytes bytes, uint64_t *token) {
    Host *host = host_of(context);
    assert(task_id == 4 && name_is(name, "fx.eff"));
    assert(name_is(bytes, "synthetic host effect"));
    ++host->particle_opened;
    *token = 21;
    return KATZE_OK;
}

static KatzeStatus update_particle(uint64_t context, uint64_t token, uint32_t operation,
                                   const KatzeParticleContext *scene, KatzeParticleFrame *frame) {
    Host *host = host_of(context);
    assert(token == 21 && frame->quad_count == 1 && frame->active);
    assert(scene->parameters[0] == 0 && scene->surface_size[0] == 64 && scene->surface_size[1] == 48);
    if (operation == KATZE_PARTICLE_START) {
        assert(scene->elapsed == 0 && scene->delta == 0);
        uint32_t random = scene->next_integer(scene->random);
        assert(random != 0);
        ++host->particle_started;
    } else {
        assert(operation == KATZE_PARTICLE_ADVANCE);
        float random = scene->next_float(scene->random);
        assert(random >= 0.0f && random <= 1.0f);
        ++host->particle_ticks;
    }
    for (size_t i = 0; i < 4; ++i) {
        KatzeVertex *vertex = &frame->quads[0][i];
        vertex->position[0] = 8.0f * (float)(i & 1) - 4.0f;
        vertex->position[1] = 8.0f * (float)(i >> 1) - 4.0f;
        vertex->position[2] = 0.0f;
        vertex->argb = 0xff205060;
        vertex->reciprocal_w = 1.0f;
    }
    frame->flags[0] = 1;
    frame->blend_mode = KATZE_BLEND_ADDITIVE;
    if (host->particle_ticks > 2) frame->active = 0;
    return KATZE_OK;
}

static void stop_particle(uint64_t context, uint64_t token) {
    assert(token == 21);
    ++host_of(context)->particle_stopped;
}

static void close_particle(uint64_t context, uint64_t token) {
    assert(token == 21);
    ++host_of(context)->particle_closed;
}

static const uint8_t model_bgra[] = { 1, 2, 3, 255 };
static const uint8_t model_filtered_bgra[] = { 7, 11, 13, 255 };
static const uint8_t model_negative_bgra[] = { 254, 253, 252, 255 };

static KatzeStatus open_model(uint64_t context, const KatzeModelInput *input, uint64_t *token) {
    assert(input->transition == 1);
    Host *host = host_of(context);
    uint8_t signature[4];
    size_t read = 0;
    assert(input->psz.len == sizeof("PSZ\0synthetic bytes") - 1);
    must(input->psz.read_at(input->psz.source, 0, signature, sizeof(signature), &read));
    assert(read == sizeof(signature) && !memcmp(signature, "PSZ\0", sizeof(signature)));
    assert(name_is(input->initial_motion, "stand") && name_is(input->options, "5"));
    assert(name_is(input->expression_table, "#dif\nsmile 0\n#pattern\nsmile 1\n#attribute\n7 1 2 3\n8 -5 7 -23\n"));
    assert(name_is(input->body_table, "#pattern\nbody 1\n"));
    host->model_source = input->psz;
    ++host->model_opened;
    *token = 17;
    return KATZE_OK;
}

static KatzeStatus start_model_action(uint64_t context, uint64_t token, KatzeBytes name) {
    assert(token == 17 && name_is(name, "greet"));
    assert(host_of(context)->model_controls++ == 0);
    return KATZE_OK;
}

static KatzeStatus query_model_action(uint64_t context, uint64_t token) {
    assert(token == 17 && host_of(context)->model_controls++ == 1);
    return KATZE_OK;
}

static KatzeStatus advance_model_action(uint64_t context, uint64_t token) {
    assert(token == 17 && host_of(context)->model_controls++ == 2);
    return KATZE_OK;
}

static KatzeStatus clear_model_actions(uint64_t context, uint64_t token) {
    assert(token == 17 && host_of(context)->model_controls++ == 3);
    return KATZE_OK;
}

static KatzeStatus model_attribute(uint64_t context, uint64_t token, uint32_t index, int32_t out[3]) {
    assert(token == 17 && index == 7 && host_of(context)->model_controls++ == 4);
    out[0] = -11;
    out[1] = 22;
    out[2] = 33;
    return KATZE_OK;
}

static KatzeStatus set_model_differences(uint64_t context, uint64_t token, KatzeBytes keys,
                                         uint32_t mode) {
    Host *host = host_of(context);
    assert(token == 17);
    if (host->model_controls++ == 5) {
        assert(mode == UINT32_C(0x80000001) && name_is(keys, "5,9"));
    } else {
        assert(host->model_controls == 8 && mode == 0 && name_is(keys, "4,2"));
    }
    return KATZE_OK;
}

static KatzeStatus current_model_differences(uint64_t context, uint64_t token, KatzeBytes *out) {
    assert(token == 17 && host_of(context)->model_controls++ == 6);
    *out = (KatzeBytes)BYTES("4,2");
    return KATZE_OK;
}

static KatzeStatus set_model_difference_scale(uint64_t context, uint64_t token, uint32_t scale,
                                               KatzeBytes parameter, float multiplier) {
    static const struct {
        const char *parameter;
        float multiplier;
    } expected[] = {
        {NULL, 2.0f}, {"eye", -0.0f}, {"eye", 1.25f}, {"mouth", 0.75f},
        {NULL, -2.0f}, {"mouth", 0.5f}, {"eye", 1.25f}, {"mouth", 0.75f},
    };
    size_t call = host_of(context)->model_controls++;
    assert(token == 17 && call >= 8 && call < 16);
    size_t which = call - 8;
    assert(scale == (which < 4 ? KATZE_MODEL_DIFFERENCE_SPEED : KATZE_MODEL_DIFFERENCE_VALUE));
    if (expected[which].parameter) {
        assert(name_is(parameter, expected[which].parameter));
    } else {
        assert(!parameter.data && !parameter.len);
    }
    assert(!memcmp(&multiplier, &expected[which].multiplier, sizeof(multiplier)));
    return KATZE_OK;
}

static KatzeStatus set_actor_effects_mode(uint64_t context, uint64_t token, uint32_t mode) {
    assert(token == 17 && mode == UINT32_C(0x80000003));
    assert(host_of(context)->model_controls++ == 16);
    return KATZE_OK;
}

static KatzeStatus clear_actor_effects(uint64_t context, uint64_t token) {
    Host *host = host_of(context);
    const size_t call = host->model_controls++;
    assert(token == 17 && (call == 17 || call == 34));
    assert(host->model_fade_pending == (call == 34 ? 20u : 0u));
    host->model_fade_duration = 0;
    return KATZE_OK;
}

static KatzeStatus update_actor_lip_sync(uint64_t context, uint64_t token, uint32_t playing,
                                         const uint32_t *levels, size_t count) {
    Host *host = host_of(context);
    assert(token == 17);
    if (playing) {
        assert(playing == 1 && levels && count == 80 && !host->model_voice_stops);
        ++host->model_voice_updates;
        host->model_voice_nonzero += levels[0] != 0;
    } else {
        assert(!levels && !count && (host->model_voice_updates > 0 || host->model_voice_tracks == 4));
        ++host->model_voice_stops;
    }
    return KATZE_OK;
}

static KatzeStatus set_actor_feature_mode(uint64_t context, uint64_t token, uint32_t feature,
                                          uint32_t mode) {
    size_t call = host_of(context)->model_controls++;
    assert(token == 17 && call >= 18 && call <= 20);
    assert(feature == (call == 18 ? KATZE_MODEL_BLINK : KATZE_MODEL_LIP_SYNC));
    assert(mode == (call == 18 ? UINT32_C(0x80000001) : call == 19 ? 0u : 3u));
    return KATZE_OK;
}

static KatzeStatus set_actor_waiting_motion(uint64_t context, uint64_t token, KatzeBytes name) {
    size_t call = host_of(context)->model_controls++;
    assert(token == 17 && call >= 21 && call <= 23);
    if (call == 21) assert(name_is(name, "breathing"));
    if (call == 22) assert(name.data && !name.len);
    if (call == 23) assert(!name.data && !name.len);
    return KATZE_OK;
}

static KatzeStatus set_actor_inertia_group(uint64_t context, uint64_t token, KatzeBytes group,
                                           uint32_t mode) {
    size_t call = host_of(context)->model_controls++;
    assert(token == 17 && call >= 24 && call <= 28);
    if (call == 24) assert(name_is(group, "eye") && mode == UINT32_C(0x80000003));
    if (call == 25 || call == 26) assert(!group.data && !group.len && !mode);
    if (call == 27) assert(name_is(group, "eye") && !mode);
    if (call == 28) assert(name_is(group, "mouth") && mode == UINT32_MAX);
    return KATZE_OK;
}

static KatzeStatus refresh_actor_effects(uint64_t context) {
    Host *host = host_of(context);
    assert(host->model_opened == 1 && !host->model_closed && host->model_controls++ == 29);
    return KATZE_OK;
}

static KatzeStatus start_actor_fade(uint64_t context, uint64_t token, uint32_t duration_ms) {
    Host *host = host_of(context);
    const size_t call = host->model_controls++;
    assert(token == 17 && (call == 30 || call == 31 || call == 33));
    assert(duration_ms == (call == 30 ? 0u : call == 31 ? UINT32_C(0x80000060) : 20u));
    host->model_fade_pending = duration_ms;
    return KATZE_OK;
}

static KatzeStatus actor_effect_active(uint64_t context, uint64_t token, uint32_t time) {
    Host *host = host_of(context);
    size_t check = host->model_pending_checks++;
    assert(token == 17 && check < 8);
    if (check < 2) {
        assert(time == 17 && host->model_controls == 31 + check);
    } else {
        assert(host->model_controls == 35 && time == 17 + 5 * (check - 2));
    }
    KatzeStatus status = host->model_fade_duration ? KATZE_OK : KATZE_ABSENT;
    assert(status == (check >= 3 && check <= 6 ? KATZE_OK : KATZE_ABSENT));
    return status;
}

static KatzeStatus set_actor_color_filter(uint64_t context, uint64_t token, uint32_t mode) {
    Host *host = host_of(context);
    assert(token == 17 && host->model_controls++ == 32 && mode == 3);
    host->model_filter = mode;
    return host->model_host_filter ? KATZE_OK : KATZE_ABSENT;
}

static KatzeStatus start_actor_lip_track(uint64_t context, uint64_t token, uint32_t kind,
                                         KatzeBytes data, uint32_t started_ms) {
    Host *host = host_of(context);
    size_t call = host->model_voice_tracks++;
    assert(token == 17 && call < 4 && started_ms == (call < 2 ? 17u : 22u));
    assert(host->model_authored_voice);
    if (call % 2 == 0) {
        assert(kind == KATZE_LIP_PATTERN && data.len == 52 && !memcmp(data.data, "LPD", 4));
        return KATZE_ABSENT;
    }
    const uint8_t expected[] = {30, 0, 0, 0, 45, 0, 0, 0, 65, 0, 0, 0};
    assert(kind == KATZE_LIP_LEVEL);
    assert(data.len == sizeof(expected) && !memcmp(data.data, expected, sizeof(expected)));
    return KATZE_OK;
}

static KatzeStatus seek_actor_lip_track(uint64_t context, uint64_t token, uint32_t tick) {
    Host *host = host_of(context);
    size_t call = host->model_voice_seeks++;
    assert(token == 17 && host->model_authored_voice && call < 3);
    assert(host->model_voice_tracks == (call == 0 ? 2u : 4u));
    assert(tick == (call == 2 ? 1u : 0u));
    return KATZE_OK;
}

static KatzeStatus set_model_options(uint64_t context, uint64_t token, KatzeBytes options, uint32_t transition) {
    Host *host = host_of(context);
    assert(transition == (host->model_controls == 4 ? 1u : 0u));
    assert(token == 17 && name_is(options, "6,,9"));
    ++host->model_options;
    return KATZE_OK;
}

static KatzeStatus set_model_body(uint64_t context, uint64_t token, KatzeBytes options) {
    Host *host = host_of(context);
    assert(token == 17);
    if (host->model_body_defaults == 0) {
        assert(host->model_options == 1 && name_is(options, "next"));
        ++host->model_body_defaults;
    } else {
        assert(name_is(options, "1,,3"));
        ++host->model_body;
    }
    return KATZE_OK;
}

static KatzeStatus get_model_setting(uint64_t context, uint32_t setting, KatzeBytes group,
                                     int32_t *out) {
    assert(host_of(context)->model_controls++ == 0);
    assert(setting == KATZE_MODEL_INERTIA_LEVEL && group.len == 4);
    assert(!memcmp(group.data, "hair", 4));
    *out = 73;
    return KATZE_OK;
}

static KatzeStatus set_model_setting(uint64_t context, uint32_t setting, KatzeBytes group,
                                     int32_t value) {
    assert(host_of(context)->model_controls++ == 1);
    assert(setting == KATZE_MODEL_INERTIA_LEVEL && group.len == 4);
    assert(!memcmp(group.data, "coat", 4) && value == 73);
    return KATZE_OK;
}

static KatzeStatus reset_model_settings(uint64_t context) {
    assert(host_of(context)->model_controls++ == 2);
    return KATZE_OK;
}

static KatzeStatus reset_model_view(uint64_t context, uint32_t width, uint32_t height) {
    assert(host_of(context)->model_controls++ == 3 && width == 64 && height == 48);
    return KATZE_OK;
}

static KatzeStatus model_default_body_options(uint64_t context, uint64_t token, KatzeBytes *out) {
    Host *host = host_of(context);
    assert(token == 17 && host->model_body == 0);
    if (!host->model_options) return KATZE_ABSENT;
    *out = (KatzeBytes)BYTES("next");
    return KATZE_OK;
}

static KatzeStatus set_model_mode(uint64_t context, uint64_t token, uint32_t mode) {
    Host *host = host_of(context);
    assert(token == 17 && mode == 0);
    ++host->model_mode;
    return KATZE_OK;
}

static KatzeStatus model_effect_active(uint64_t context, uint64_t token, uint32_t time) {
    Host *host = host_of(context);
    assert(token == 17);
    if (!host->model_body) return KATZE_ABSENT;
    if (!host->model_until) host->model_until = time + 60;
    if (time >= host->model_until) return KATZE_ABSENT;
    ++host->model_pending_checks;
    return KATZE_OK;
}

static KatzeStatus set_fes_model_position(uint64_t context, uint64_t token, float x, float y) {
    Host *host = host_of(context);
    assert(token == 17 && x == 20.f && y == 40.f);
    assert(host->model_positions == host->model_frames);
    ++host->model_positions;
    return KATZE_OK;
}

static KatzeStatus model_frame(uint64_t context, uint64_t token, uint32_t time,
                               uint32_t task_tick, KatzeModelOutput *out) {
    Host *host = host_of(context);
    assert(token == 17 && time > 0 && task_tick < time);
    ++host->model_frames;
    assert(!host->model_positions || host->model_positions == host->model_frames);
    const uint8_t *pixels = host->model_filter && host->model_host_filter
        ? model_filtered_bgra : model_bgra;
    if (host->model_fade_pending) {
        host->model_fade_started = time;
        host->model_fade_duration = host->model_fade_pending;
        host->model_fade_pending = 0;
    }
    uint32_t elapsed = time - host->model_fade_started;
    if (elapsed < host->model_fade_duration) {
        memcpy(host->model_frame_bgra, pixels, sizeof(host->model_frame_bgra));
        host->model_frame_bgra[3] = 63 + (uint64_t)elapsed * 192 / host->model_fade_duration;
        pixels = host->model_frame_bgra;
    } else {
        host->model_fade_duration = 0;
    }
    *out = (KatzeModelOutput){ {1, 1}, {-1, -1}, { pixels, sizeof(model_bgra) } };
    return KATZE_OK;
}

static void close_model(uint64_t context, uint64_t token) {
    Host *host = host_of(context);
    assert(token == 17);
    KatzeSourceReader *source = &host->model_source;
    uint8_t byte;
    size_t read = 0;
    must(source->read_at(source->source, source->len - 1, &byte, 1, &read));
    assert(read == 1 && byte == 's');
    ++host->model_closed;
}

/* Paint the solid triangles in the fixture and satisfy script readback. */
static float edge(const KatzeVertex *a, const KatzeVertex *b, float x, float y) {
    return (b->position[0] - a->position[0]) * (y - a->position[1])
         - (b->position[1] - a->position[1]) * (x - a->position[0]);
}

static KatzeStatus render(uint64_t context, uint32_t purpose, const KatzeFrame *frame,
                          uint8_t *output, size_t size) {
    Host *host = host_of(context);
    KatzeSessionInfo ignored;
    assert(api->session_info(host->session, &ignored) == KATZE_E_REENTRANT);
    assert(frame->width == 64 && frame->height == 48);
    if (host->movie_opened) {
        assert(purpose == KATZE_RENDER_PRESENT && !output && !size);
        if (frame->texture_count) {
            assert(frame->texture_count == 1);
            assert(frame->textures[0].width == 2 && frame->textures[0].height == 2);
            KatzeBytes pixels = frame->textures[0].bgra;
            assert(pixels.len == sizeof(movie_bgra) && !memcmp(pixels.data, movie_bgra, pixels.len));
            ++host->movie_presented;
        }
        return KATZE_OK;
    }
    if (host->particle_opened) {
        assert(purpose == KATZE_RENDER_PRESENT && !output && !size);
        for (size_t i = 0; i < frame->triangle_count; ++i) {
            const KatzeTriangle *triangle = &frame->triangles[i];
            assert(triangle->blend_mode == KATZE_BLEND_ADDITIVE);
            assert(triangle->vertices[0].argb == 0xff205060);
            ++host->particle_presented;
        }
        return KATZE_OK;
    }
    if (host->model_opened) {
        assert(purpose == KATZE_RENDER_PRESENT && !output && !size);
        if (frame->texture_count) {
            assert(frame->texture_count == 1 && frame->triangle_count == 2);
            const KatzeTexture *texture = &frame->textures[0];
            assert(texture->width == 1 && texture->height == 1);
            assert(texture->bgra.len == sizeof(model_bgra));
            const uint8_t *expected = model_bgra;
            if (host->model_filter) {
                expected = host->model_host_filter ? model_filtered_bgra : model_negative_bgra;
            }
            assert(!memcmp(texture->bgra.data, expected, 3));
            uint8_t expected_alpha = host->model_expected_alpha ? host->model_expected_alpha : expected[3];
            assert(texture->bgra.data[3] == expected_alpha);
            ++host->model_presented;
        }
        return KATZE_OK;
    }
    if (purpose == KATZE_RENDER_READBACK) ++host->readbacks;
    else { assert(purpose == KATZE_RENDER_PRESENT); ++host->presented; }
    uint8_t scratch[64 * 48 * 4] = {0};
    if (output) assert(size == sizeof(scratch));
    else assert(size == 0 && purpose == KATZE_RENDER_PRESENT);
    for (size_t i = 0; i < frame->triangle_count; ++i) {
        const KatzeTriangle *tri = &frame->triangles[i];
        assert(tri->texture_index == KATZE_NO_TEXTURE);
        const KatzeVertex *a = &tri->vertices[0], *b = &tri->vertices[1], *c = &tri->vertices[2];
        for (uint32_t y = 0; y < frame->height; ++y) {
            for (uint32_t x = 0; x < frame->width; ++x) {
                float ab = edge(a, b, x + .5f, y + .5f);
                float bc = edge(b, c, x + .5f, y + .5f);
                float ca = edge(c, a, x + .5f, y + .5f);
                if ((ab >= 0 && bc >= 0 && ca >= 0) || (ab <= 0 && bc <= 0 && ca <= 0)) {
                    uint8_t *pixel = &scratch[(y * frame->width + x) * 4];
                    for (unsigned channel = 0; channel < 4; ++channel)
                        pixel[channel] = (uint8_t)(a->argb >> (8 * channel));
                }
            }
        }
    }
    assert(frame->triangle_count > 0);
    int painted = 0;
    for (size_t i = 3; i < sizeof(scratch); i += 4) painted |= scratch[i];
    assert(painted);
    host->triangles += frame->triangle_count;
    if (output) memcpy(output, scratch, size);
    return KATZE_OK;
}

static KatzeStatus capture_render(uint64_t context, uint32_t purpose, const KatzeFrame *frame,
                                  uint8_t *bgra, size_t size) {
    Host *host = host_of(context);
    assert(purpose == KATZE_RENDER_PRESENT && frame->width == 64 && frame->height == 48);
    ++host->presented;
    if (!bgra) {
        assert(!size);
        return KATZE_OK;
    }
    assert(size == 64 * 48 * 4);
    for (unsigned y = 0; y < 48; ++y) {
        for (unsigned x = 0; x < 64; ++x) {
            uint8_t *pixel = bgra + (y * 64 + x) * 4;
            pixel[0] = (uint8_t)x;
            pixel[1] = (uint8_t)y;
            pixel[2] = 0x30;
            pixel[3] = 0xc0;
        }
    }
    ++host->readbacks;
    return KATZE_OK;
}

static KatzeStatus store_capture(uint64_t context, const KatzeStoreRequest *request,
                                 KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    assert(request->task_id == 3);
    switch (request->operation) {
    case KATZE_FILE_CREATE: {
        assert(host->file_opens == host->file_closes && host->file_opens < 2);
        const uint16_t name[] = {'s','n','a','p','\\','s','n','a','p','_',
                                 '0','0','0','0','0','0','0','0','1',
                                 (uint16_t)('7' + host->file_opens),'.','b','m','p'};
        assert(request->name.encoding == KATZE_NAME_UTF16);
        assert(request->name.bytes.len == sizeof(name));
        assert(!memcmp(request->name.bytes.data, name, sizeof(name)));
        metadata->file_token = ++host->file_opens;
        return KATZE_OK;
    }
    case KATZE_FILE_WRITE: {
        assert(request->file_token == host->file_opens && host->file_opens == host->file_closes + 1);
        const uint8_t *bmp = request->data.data;
        const size_t bmp_length = 54 + 64 * 48 * 3;
        assert(request->data.len == ((bmp_length + 7) & ~(size_t)7));
        assert(!memcmp(bmp, "BM", 2));
        assert(!memcmp(bmp + 2, (const uint8_t[]){54,36,0,0}, 4));
        for (size_t at = bmp_length; at < request->data.len; ++at) assert(!bmp[at]);
        assert(!memcmp(bmp + 18, (const uint8_t[]){64,0,0,0,48,0,0,0,1,0,24,0}, 12));
        for (unsigned y = 0; y < 48; ++y) {
            for (unsigned x = 0; x < 64; ++x) {
                const uint8_t *pixel = bmp + 54 + (y * 64 + x) * 3;
                assert(pixel[0] == x && pixel[1] == 47 - y && pixel[2] == 0x30);
            }
        }
        metadata->written = request->data.len;
        ++host->appended;
        return KATZE_OK;
    }
    case KATZE_FILE_CLOSE:
        assert(request->file_token == ++host->file_closes);
        return KATZE_OK;
    default:
        abort();
    }
}

static KatzeStatus store_window_state(uint64_t context, const KatzeStoreRequest *request,
                                      KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    assert(request->task_id == 3);
    switch (request->operation) {
    case KATZE_FILE_CREATE:
        assert(request->name.encoding == KATZE_NAME_BYTES && name_is(request->name.bytes, "bounds"));
        assert(host->file_opens == host->file_closes && host->file_opens < 2);
        metadata->file_token = host->file_opens++;
        return KATZE_OK;
    case KATZE_FILE_WRITE: {
        assert(request->file_token == host->file_closes && request->data.len == 20);
        static const uint32_t expected[2][5] = {
            { (uint32_t)-30, 12, 120, 60, UINT32_C(0x80000142) },
            { 0, 0, 64, 48, UINT32_C(0x80000142) },
        };
        for (size_t word = 0; word < 5; ++word) {
            const uint8_t *bytes = request->data.data + 4 * word;
            uint32_t value = (uint32_t)bytes[0] | (uint32_t)bytes[1] << 8 |
                             (uint32_t)bytes[2] << 16 | (uint32_t)bytes[3] << 24;
            assert(value == expected[host->file_closes][word]);
        }
        metadata->written = request->data.len;
        ++host->appended;
        return KATZE_OK;
    }
    case KATZE_FILE_CLOSE:
        assert(request->file_token == host->file_closes++);
        return KATZE_OK;
    default:
        abort();
    }
}

static KatzeStatus toggle_fullscreen(uint64_t context, uint32_t *fullscreen) {
    Host *host = host_of(context);
    *fullscreen = ++host->fullscreen_toggles & 1;
    return KATZE_OK;
}

static KatzeStatus decline_fullscreen(uint64_t context, uint32_t *fullscreen) {
    Host *host = host_of(context);
    assert(*fullscreen == 1);
    *fullscreen = 0;
    ++host->fullscreen_toggles;
    return KATZE_ABSENT;
}

static KatzeStatus minimize(uint64_t context) {
    ++host_of(context)->minimize_calls;
    return KATZE_OK;
}

static KatzeStatus raise_movie_window(uint64_t context) {
    ++host_of(context)->raised;
    return KATZE_OK;
}

static void open_system_properties(uint64_t context, uint32_t task) {
    assert(task != 0);
    ++host_of(context)->property_requests;
}

static void rebuild_menu(uint64_t context, uint32_t task, uint32_t mode) {
    assert(task != 0 && mode == 0xdeadbeefu);
    ++host_of(context)->menu_rebuilds;
}

static void menu_item(uint64_t context, uint32_t task, uint32_t command, uint32_t value) {
    Host *host = host_of(context);
    assert(task != 0 && command == 0x77 && host->menu_items < 2);
    assert(value == (host->menu_items == 0 ? 3u : 0u));
    ++host->menu_items;
}

static uint32_t confirm_close(uint64_t context) {
    return ++host_of(context)->close_confirmations == 2;
}

static uint32_t local_date_time(uint64_t context, KatzeLocalDateTime *out) {
    Host *host = host_of(context);
    assert(host->system_requests++ == 0);
    *out = (KatzeLocalDateTime){2042, 2, 5, 8, 19, 4, 27};
    return 1;
}

static KatzeStatus open_system(uint64_t context, uint32_t task, KatzeBytes target,
                               KatzeBytes parameters, KatzeBytes directory) {
    Host *host = host_of(context);
    assert(host->system_requests++ == 1 && task == 3);
    assert(name_is(target, "2042-2-8 19:4:27 (5)"));
    assert(name_is(parameters, "--demo") && name_is(directory, "sandbox"));
    return KATZE_ABSENT;
}

static KatzeStatus system_message(uint64_t context, uint32_t task, const uint16_t *text,
                                  size_t count) {
    Host *host = host_of(context);
    assert(host->system_requests++ == 2 && task == 3);
    assert(count == 1 && text[0] == 0x732b);
    return KATZE_ABSENT;
}

static void clipboard(uint64_t context, uint32_t task, uint32_t encoding, KatzeBytes text) {
    Host *host = host_of(context);
    assert(task == 3);
    switch (host->system_requests++) {
    case 3: {
        static const uint8_t raw[] = {0x94,0x4c,13,10};
        assert(encoding == KATZE_TEXT_SCRIPT);
        assert(text.len == sizeof(raw) && !memcmp(text.data, raw, sizeof(raw)));
        break;
    }
    case 4: {
        static const uint16_t wide[] = {0x3042,13,10};
        assert(encoding == KATZE_TEXT_UTF16);
        assert(text.len == sizeof(wide) && !memcmp(text.data, wide, sizeof(wide)));
        break;
    }
    default:
        abort();
    }
}

static void script_message(uint64_t context, uint32_t encoding, KatzeBytes text) {
    Host *host = host_of(context);
    switch (host->script_messages++) {
    case 0:
        assert(encoding == KATZE_TEXT_SCRIPT && name_is(text, "\x94\x4c"));
        break;
    case 1: {
        static const uint16_t wide[] = {0x3042, '\n'};
        assert(encoding == KATZE_TEXT_UTF16);
        assert(text.len == sizeof(wide) && !memcmp(text.data, wide, sizeof(wide)));
        break;
    }
    case 2:
        assert(encoding == KATZE_TEXT_SCRIPT && name_is(text, "before failure"));
        break;
    default:
        abort();
    }
}

static void native_trace(uint64_t context, const KatzeNativeCall *event) {
    Host *host = host_of(context);
    if (event->native_id != 403) return;
    assert(event->task_id == 3);
    switch (host->invalid_key_calls++) {
    case 0:
        assert(event->phase == KATZE_NATIVE_ENTER && !event->failed);
        host->invalid_key_offset = event->byte_offset;
        break;
    case 1:
        assert(event->phase == KATZE_NATIVE_EXIT && event->failed);
        assert(event->byte_offset == host->invalid_key_offset);
        break;
    default:
        abort();
    }
}

static void *step_on_host_thread(void *context) {
    Host *host = context;
    uint32_t flags = UINT32_MAX;
    KatzeFrameTime time = { 1, 1, 16 };
    must(api->step(host->session, &time, &flags));
    assert(!(flags & KATZE_STEP_EXITED));
    size_t needed = 99;
    assert(api->copy_last_error(NULL, 0, &needed) == KATZE_OK && needed == 0);
    return NULL;
}

static void *present_until_stopped(void *context) {
    Host *host = context;
    KatzeStatus status;
    do { status = api->present(host->session); } while (status == KATZE_OK);
    assert(status == KATZE_E_HANDLE);
    return NULL;
}

static KatzeStatus render_during_mix(uint64_t context, uint32_t purpose, const KatzeFrame *frame,
                                      uint8_t *output, size_t size) {
    KatzeStatus status = render(context, purpose, frame, output, size);
    if (purpose != KATZE_RENDER_PRESENT || status != KATZE_OK) return status;
    MixProbe *probe = host_of(context)->mix_probe;
    struct timespec deadline;
    assert(timespec_get(&deadline, TIME_UTC) == TIME_UTC);
    deadline.tv_sec += 5;
    assert(!pthread_mutex_lock(&probe->mutex));
    probe->presenting = 1;
    assert(!pthread_cond_signal(&probe->changed));
    while (!probe->mixed) {
        assert(!pthread_cond_timedwait(&probe->changed, &probe->mutex, &deadline));
    }
    assert(!pthread_mutex_unlock(&probe->mutex));
    return KATZE_OK;
}

static void *mix_during_present(void *context) {
    Host *host = context;
    MixProbe *probe = host->mix_probe;
    assert(!pthread_mutex_lock(&probe->mutex));
    while (!probe->presenting) assert(!pthread_cond_wait(&probe->changed, &probe->mutex));
    assert(!pthread_mutex_unlock(&probe->mutex));

    must(api->mix_stereo(host->session, 48000, probe->pcm, sizeof(probe->pcm) / (2 * sizeof(float))));
    assert(!pthread_mutex_lock(&probe->mutex));
    probe->mixed = 1;
    assert(!pthread_cond_signal(&probe->changed));
    assert(!pthread_mutex_unlock(&probe->mutex));

    float pcm[128];
    KatzeStatus status;
    do { status = api->mix_stereo(host->session, 48000, pcm, 64); } while (status == KATZE_OK);
    assert(status == KATZE_E_HANDLE);
    return NULL;
}

typedef struct TextReply {
    KatzeSession session;
    uint64_t request;
    KatzeBytes answer;
    uint32_t accepted;
} TextReply;

static void *reply_to_text_entry(void *context) {
    TextReply *reply = context;
    must(api->complete_text_entry(reply->session, reply->request, &reply->answer, &reply->accepted));
    return NULL;
}

static void check_text_entry(Host *host, KatzeCreateInfo create) {
    static const KatzeBytes entry = BYTES("text-entry");
    static const KatzeBytes malformed = BYTES("\xff");
    static const KatzeBytes answer = BYTES("\xe3\x81\x82");
    KatzeHost callbacks = *create.host;
    callbacks.context = (uint64_t)(uintptr_t)host;
    callbacks.store = store_text_entry;
    create.entry = entry;
    create.host = &callbacks;
    must(api->create(&create, &host->session));

    uint64_t first, current;
    size_t length;
    uint32_t flags, accepted;
    must(api->text_entry(host->session, &current, NULL, 0, &length));
    assert(current == 0 && length == 0);
    KatzeFrameTime time = {1, 1, 17};
    must(api->step(host->session, &time, &flags));
    assert(api->text_entry(host->session, &first, NULL, 0, &length) == KATZE_E_BUFFER);
    assert(first != 0 && length == 3);
    uint8_t initial[4] = {0, 0, 0, 0xcf};
    must(api->text_entry(host->session, &current, initial, sizeof(initial), &length));
    assert(current == first && length == 3 && !memcmp(initial, "\xe7\x8c\xab\xcf", 4));

    time = (KatzeFrameTime){2, 1, 34};
    must(api->step(host->session, &time, &flags));
    must(api->complete_text_entry(host->session, first, &answer, &accepted));
    assert(accepted == 0);
    must(api->text_entry(host->session, &current, initial, sizeof(initial), &length));
    assert(current != 0 && current != first && length == 3);
    assert(api->complete_text_entry(host->session, current, &malformed, &accepted) == KATZE_E_INVALID);
    TextReply reply = {host->session, current, answer, 0};
    pthread_t caller;
    assert(!pthread_create(&caller, NULL, reply_to_text_entry, &reply));
    assert(!pthread_join(caller, NULL));
    assert(reply.accepted == 1);
    must(api->complete_text_entry(host->session, current, NULL, &accepted));
    assert(accepted == 0);

    time = (KatzeFrameTime){3, 1, 51};
    must(api->step(host->session, &time, &flags));
    must(api->text_entry(host->session, &current, NULL, 0, &length));
    assert(host->appended == 1 && current != 0 && length == 0);
    must(api->complete_text_entry(host->session, current, NULL, &accepted));
    assert(accepted == 1);
    time = (KatzeFrameTime){4, 1, 68};
    must(api->step(host->session, &time, &flags));
    assert(host->appended == 2);
    must(api->text_entry(host->session, &current, NULL, 0, &length));
    assert(current == 0 && length == 0);
    must(api->destroy(host->session));
    assert(host->opened == host->closed);
}

int main(int argc, char *argv[]) {
    if (argc != 3) {
        fprintf(stderr, "usage: %s SHARED_LIBRARY FIXTURE_DIRECTORY\n", argv[0]);
        return 2;
    }
#ifdef _WIN32
    HMODULE library = LoadLibraryA(argv[1]);
    if (!library) {
        fprintf(stderr, "LoadLibrary failed (%lu)\n", (unsigned long)GetLastError());
        return 1;
    }
    KatzeGetApi get_api = (KatzeGetApi)(void (*)(void))GetProcAddress(library, "katze_system2_get_api");
#else
    void *library = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!library) { fprintf(stderr, "%s\n", dlerror()); return 1; }
    KatzeGetApi get_api = (KatzeGetApi)dlsym(library, "katze_system2_get_api");
#endif
    assert(get_api);
    /* Pin the development ABI independently of the header and library. */
    must(get_api(0u, sizeof(KatzeApi), &api));
    assert(api->abi_version == KATZE_ABI_VERSION && api->struct_size == sizeof(*api));
    const KatzeApi *unsupported = api;
    assert(get_api(1, sizeof(KatzeApi), &unsupported) == KATZE_E_VERSION && !unsupported);
    unsupported = api;
    assert(get_api(KATZE_ABI_VERSION, sizeof(KatzeApi) - 1, &unsupported) == KATZE_E_VERSION &&
           !unsupported);
    unsupported = api;
    assert(get_api(KATZE_ABI_VERSION, sizeof(KatzeApi) + 1, &unsupported) == KATZE_E_VERSION &&
           !unsupported);
    size_t error_size;
    assert(api->copy_last_error(NULL, 0, &error_size) == KATZE_E_BUFFER && error_size > 0);

    Host host = { .root = argv[2] };
    const KatzeHost services = {
        .struct_size = sizeof(services), .context = (uint64_t)(uintptr_t)&host,
        .open = open_source, .read_at = read_source, .close = close_source,
        .store = store, .input = input, .render = render,
    };
    const KatzeCreateInfo create = {
        .struct_size = sizeof(create), .host = &services, .entry = BYTES("main"),
        .startup_xml = BYTES("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
                             "<document><SCREEN><width>64</width><height>48</height>"
                             "<full_width>128</full_width><full_height>96</full_height>"
                             "</SCREEN><INT><int00><name>kcs</name><ext>kcs</ext>"
                             "</int00><int01><name>tag</name><ext>tag</ext></int01>"
                             "<int02><name>movie</name><ext>movie</ext></int02>"
                             "<int03><name>ptclpi</name><ext>eff</ext></int03>"
                             "<int04><name>image</name><ext>hg3</ext></int04>"
                             "<int05><name>fes</name><ext>fes</ext></int05>"
                             "<int06><name>m2config</name></int06>"
                             "<int07><name>m2psb</name></int07>"
                             "<int08><name>export</name><ext>pack</ext></int08></INT></document>"),
    };
    KatzeCreateInfo short_create = create;
    short_create.struct_size = sizeof(uint32_t);
    assert(api->create(&short_create, &host.session) == KATZE_E_INVALID && !host.session);
    static const KatzeBytes missing_entry = BYTES("missing");
    KatzeCreateInfo missing = create;
    missing.entry = missing_entry;
    assert(api->create(&missing, &host.session) == KATZE_E_RUNTIME && !host.session);
    assert(host.opened == host.closed);
    host.worker_known = 0;
    must(api->create(&create, &host.session));
    assert(!pthread_equal(host.worker, pthread_self()));
    KatzeSessionInfo info;
    must(api->session_info(host.session, &info));
    assert(info.width == 64 && info.height == 48);

    pthread_t caller;
    assert(!pthread_create(&caller, NULL, step_on_host_thread, &host));
    assert(!pthread_join(caller, NULL));
    must(api->present(host.session));
    float pcm[2048];
    /* An oversized request must fail before allocating or accessing its output. */
    assert(api->mix_stereo(host.session, 48000, pcm, 8388609) == KATZE_E_INVALID);
    must(api->mix_stereo(host.session, 48000, pcm, sizeof(pcm) / (2 * sizeof(float))));
    int nonzero = 0;
    for (size_t i = 0; i < sizeof(pcm) / sizeof(float); ++i) nonzero |= pcm[i] != 0.0f;
    assert(nonzero);
    assert(api->copy_last_error(NULL, 0, &error_size) == KATZE_E_BUFFER && error_size > 0);

    assert(!pthread_create(&caller, NULL, present_until_stopped, &host));
    must(api->destroy(host.session));
    assert(!pthread_join(caller, NULL));
    assert(api->destroy(host.session) == KATZE_E_HANDLE);
    assert(host.appended == 1 && host.file_opens == 2 && host.file_closes == 2);
    assert(!memcmp(host.file, "XXSEtail", sizeof(host.file)));
    assert(host.opened == 2 && host.closed == host.opened);
    assert(host.presented && host.readbacks && host.triangles && host.polls);
    MixProbe mix = { .mutex = PTHREAD_MUTEX_INITIALIZER, .changed = PTHREAD_COND_INITIALIZER };
    Host detached = { .root = argv[2], .mix_probe = &mix };
    KatzeHost detached_services = services;
    detached_services.context = (uint64_t)(uintptr_t)&detached;
    detached_services.render = render_during_mix;
    KatzeCreateInfo detached_create = create;
    detached_create.host = &detached_services;
    detached_create.flags = KATZE_CREATE_DETACHED_AUDIO;
    must(api->create(&detached_create, &detached.session));
    assert(!pthread_create(&caller, NULL, step_on_host_thread, &detached));
    assert(!pthread_join(caller, NULL));
    assert(!pthread_create(&caller, NULL, mix_during_present, &detached));
    must(api->present(detached.session));
    must(api->destroy(detached.session));
    assert(!pthread_join(caller, NULL));
    assert(!memcmp(mix.pcm, pcm, sizeof(pcm)));
    assert(detached.opened == 2 && detached.closed == detached.opened);
    assert(!pthread_cond_destroy(&mix.changed));
    assert(!pthread_mutex_destroy(&mix.mutex));

    Host playback = { .root = argv[2] };
    KatzeHost movie_services = services;
    movie_services.context = (uint64_t)(uintptr_t)&playback;
    KatzeCreateInfo movie_create = create;
    static const KatzeBytes movie_entry = BYTES("movie");
    movie_create.entry = movie_entry;
    movie_create.host = &movie_services;
    KatzeMovieHost movie = {
        .struct_size = sizeof(movie), .context = movie_services.context,
        .open = open_movie, .advance = advance_movie, .rewind = rewind_movie, .close = close_movie,
    };
    KatzeMovieHost invalid_movie = movie;
    invalid_movie.close = NULL;
    movie_create.movie = &invalid_movie;
    assert(api->create(&movie_create, &playback.session) == KATZE_E_INVALID);
    assert(playback.session == 0 && playback.opened == 0);
    const KatzeWindowHost movie_window = {
        .struct_size = sizeof(movie_window), .context = movie_services.context,
        .toggle_fullscreen = toggle_fullscreen, .minimize = minimize, .confirm_close = confirm_close,
        .raise = raise_movie_window,
    };
    movie_create.movie = &movie;
    movie_create.window = &movie_window;
    movie_create.flags = KATZE_CREATE_DETACHED_AUDIO;
    must(api->create(&movie_create, &playback.session));
    nonzero = 0;
    for (uint32_t tick = 1; tick <= 20; ++tick) {
        KatzeFrameTime time = { tick, 1, 17 * tick };
        uint32_t flags;
        must(api->step(playback.session, &time, &flags));
        assert(!(flags & KATZE_STEP_EXITED));
        must(api->present(playback.session));
        must(api->mix_stereo(playback.session, 48000, pcm, 800));
        for (size_t i = 0; i < 1600; ++i) nonzero |= pcm[i] != 0.0f;
    }
    assert(nonzero && playback.movie_frames && playback.movie_presented && playback.movie_rewinds);
    assert(playback.raised == 1);
    must(api->destroy(playback.session));
    assert(playback.movie_opened == 1 && playback.movie_closed == 1);
    assert(playback.opened == 2 && playback.closed == playback.opened);
    Host effect = { .root = argv[2] };
    KatzeHost effect_services = services;
    effect_services.context = (uint64_t)(uintptr_t)&effect;
    KatzeCreateInfo effect_create = create;
    static const KatzeBytes effect_entry = BYTES("particle");
    effect_create.entry = effect_entry;
    effect_create.host = &effect_services;
    KatzeParticleHost particle = {
        .struct_size = sizeof(particle), .context = effect_services.context,
        .open = open_particle, .update = update_particle, .stop = stop_particle, .close = close_particle,
    };
    effect_create.particle = &particle;
    must(api->create(&effect_create, &effect.session));
    for (uint32_t tick = 1; tick <= 8; ++tick) {
        KatzeFrameTime time = { tick, 1, 17 * tick };
        uint32_t flags;
        must(api->step(effect.session, &time, &flags));
        assert(!(flags & KATZE_STEP_EXITED));
        must(api->present(effect.session));
    }
    assert(effect.particle_started == 2 && effect.particle_stopped == 1);
    assert(effect.particle_ticks == 3 && effect.particle_presented);
    must(api->destroy(effect.session));
    assert(effect.particle_opened == 1 && effect.particle_closed == 1);
    assert(effect.opened == 2 && effect.closed == effect.opened);
    Host model = { .root = argv[2] };
    KatzeHost model_services = services;
    model_services.context = (uint64_t)(uintptr_t)&model;
    KatzeCreateInfo model_create = create;
    static const KatzeBytes model_entry = BYTES("model");
    model_create.entry = model_entry;
    model_create.host = &model_services;
    const KatzeModelHost model_host = {
        .struct_size = sizeof(model_host), .context = model_services.context,
        .open = open_model, .set_options = set_model_options, .set_body_options = set_model_body,
        .set_effects_mode = set_model_mode, .effects_active = model_effect_active,
        .frame = model_frame, .close = close_model, .default_body_options = model_default_body_options,
        .get_setting = get_model_setting, .set_setting = set_model_setting,
        .reset_settings = reset_model_settings, .reset_view = reset_model_view,
        .set_plane_position = set_fes_model_position,
    };
    KatzeModelHost old_model_host = model_host;
    old_model_host.struct_size = offsetof(KatzeModelHost, get_setting);
    model_create.model = &old_model_host;
    assert(api->create(&model_create, &model.session) == KATZE_E_INVALID && !model.session);
    model_create.model = &model_host;
    must(api->create(&model_create, &model.session));
    for (uint32_t tick = 1; tick <= 12; ++tick) {
        KatzeFrameTime time = { tick, 1, 17 * tick };
        const size_t presented = model.model_presented;
        uint32_t flags;
        must(api->step(model.session, &time, &flags));
        assert(!(flags & KATZE_STEP_EXITED));
        must(api->present(model.session));
        if (model.model_until && time.system_time_ms < model.model_until)
            assert(model.model_presented == presented + 1);
        if (model.model_until && time.system_time_ms > model.model_until + 17)
            assert(model.model_presented == presented);
    }
    assert(model.model_opened == 1 && model.model_options == 1);
    assert(model.model_positions && model.model_positions == model.model_frames);
    assert(model.model_controls == 4);
    assert(model.model_mode == 1 && model.model_body == 1 && model.model_body_defaults == 1);
    assert(model.model_pending_checks > 1 && model.model_presented > 1 && model.model_presented < 12);
    must(api->destroy(model.session));
    assert(model.model_closed == 1 && model.opened == model.closed);
    for (int authored = 0; authored < 2; ++authored) {
        Host actor = {
            .root = argv[2], .model_authored_voice = authored, .model_host_filter = authored,
        };
        KatzeHost actor_services = services;
        actor_services.context = (uint64_t)(uintptr_t)&actor;
        KatzeModelHost actor_model = model_host;
        actor_model.context = actor_services.context;
        actor_model.set_plane_position = NULL;
        actor_model.start_action = start_model_action;
        actor_model.action_active = query_model_action;
        actor_model.advance_action = advance_model_action;
        actor_model.clear_actions = clear_model_actions;
        actor_model.attribute = model_attribute;
        actor_model.set_differences = set_model_differences;
        actor_model.current_differences = current_model_differences;
        actor_model.set_difference_scale = set_model_difference_scale;
        actor_model.set_effects_mode = set_actor_effects_mode;
        actor_model.clear_effects = clear_actor_effects;
        actor_model.update_lip_sync = update_actor_lip_sync;
        actor_model.start_lip_track = start_actor_lip_track;
        actor_model.seek_lip_track = seek_actor_lip_track;
        actor_model.set_feature_mode = set_actor_feature_mode;
        actor_model.set_waiting_motion = set_actor_waiting_motion;
        actor_model.set_inertia_group = set_actor_inertia_group;
        actor_model.refresh_effects = refresh_actor_effects;
        actor_model.start_fade = start_actor_fade;
        actor_model.effects_active = actor_effect_active;
        actor_model.set_color_filter = set_actor_color_filter;
        KatzeCreateInfo actor_create = model_create;
        actor_create.host = &actor_services;
        actor_create.entry = (KatzeBytes)BYTES("model-ordinary");
        actor_create.model = &actor_model;
        must(api->create(&actor_create, &actor.session));
        float voice_pcm[4096];
        static const uint8_t fade_alpha[] = {63, 111, 159, 207, 255, 255};
        for (uint32_t index = 0; index < sizeof(fade_alpha); ++index) {
            uint32_t tick = index + 1;
            KatzeFrameTime time = { tick, 1, 17 + 5 * index };
            uint32_t flags;
            must(api->step(actor.session, &time, &flags));
            actor.model_expected_alpha = fade_alpha[index];
            const size_t presented = actor.model_presented;
            must(api->present(actor.session));
            assert(actor.model_presented == presented + 1);
            if (tick <= 3) {
                must(api->mix_stereo(actor.session, 44100, voice_pcm, tick < 3 ? 64 : 2048));
            }
        }
        assert(actor.model_voice_stops == 1);
        assert(actor.model_voice_tracks == (authored ? 4u : 0u));
        assert(actor.model_voice_updates == (authored ? 0u : 3u));
        assert(actor.model_voice_seeks == (authored ? 3u : 0u));
        assert((actor.model_voice_nonzero != 0) == !authored);
        assert(actor.model_opened == 1 && actor.model_options == 1 && actor.model_controls == 35 && actor.model_pending_checks == 8);
        must(api->destroy(actor.session));
        assert(actor.model_closed == 1 && actor.opened == actor.closed);
    }
    Host attributes = { .root = argv[2] };
    KatzeHost attributes_services = services;
    attributes_services.context = (uint64_t)(uintptr_t)&attributes;
    KatzeModelHost attributes_model = model_host;
    attributes_model.context = attributes_services.context;
    attributes_model.set_plane_position = NULL;
    KatzeCreateInfo attributes_create = model_create;
    attributes_create.host = &attributes_services;
    attributes_create.entry = (KatzeBytes)BYTES("model-attributes");
    attributes_create.model = &attributes_model;
    must(api->create(&attributes_create, &attributes.session));
    const KatzeFrameTime attributes_time = { 1, 1, 17 };
    uint32_t attributes_flags;
    must(api->step(attributes.session, &attributes_time, &attributes_flags));
    must(api->destroy(attributes.session));
    assert(attributes.model_opened == 1 && attributes.model_closed == 1);
    assert(attributes.opened == attributes.closed);
    Host cursor = { .root = argv[2] };
    KatzeHost cursor_services = services;
    cursor_services.context = (uint64_t)(uintptr_t)&cursor;
    KatzeCreateInfo cursor_create = create;
    static const KatzeBytes cursor_entry = BYTES("cursor");
    cursor_create.entry = cursor_entry;
    cursor_create.host = &cursor_services;
    must(api->create(&cursor_create, &cursor.session));
    uint32_t image_cursor = UINT32_MAX;
    must(api->uses_image_cursor(cursor.session, &image_cursor));
    assert(image_cursor == 0);
    KatzeFrameTime cursor_time = { 1, 1, 16 };
    uint32_t cursor_flags;
    must(api->step(cursor.session, &cursor_time, &cursor_flags));
    must(api->uses_image_cursor(cursor.session, &image_cursor));
    assert(image_cursor == 1);
    for (uint32_t tick = 2; tick <= 4; ++tick) {
        cursor_time = (KatzeFrameTime){ tick, 1, 16 * tick };
        must(api->step(cursor.session, &cursor_time, &cursor_flags));
    }
    must(api->uses_image_cursor(cursor.session, &image_cursor));
    assert(image_cursor == 0);
    must(api->destroy(cursor.session));
    assert(cursor.opened == 2 && cursor.closed == cursor.opened);

    Host window = { .root = argv[2] };
    KatzeHost window_services = services;
    window_services.context = (uint64_t)(uintptr_t)&window;
    KatzeCreateInfo window_create = create;
    static const KatzeBytes window_entry = BYTES("window");
    window_create.entry = window_entry;
    window_create.host = &window_services;
    const KatzeWindowHost window_host = {
        .struct_size = sizeof(window_host), .context = window_services.context,
        .toggle_fullscreen = toggle_fullscreen, .minimize = minimize, .confirm_close = confirm_close,
        .open_system_properties = open_system_properties, .rebuild_menu = rebuild_menu,
        .menu_item = menu_item,
    };
    window_create.window = &window_host;
    static const KatzeBytes saved_window = BYTES("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
        "<document><WINDOW><width>320</width><height>240</height>"
        "<full_width>192</full_width><fullscreen>1</fullscreen></WINDOW></document>");
    window_create.user_settings_xml = saved_window;
    must(api->create(&window_create, &window.session));
    KatzeWindowPreferences preferences;
    must(api->window_preferences(window.session, &preferences));
    assert(preferences.fullscreen == 1);
    assert(preferences.window_size[0] == 320 && preferences.window_size[1] == 240);
    assert(preferences.fullscreen_size[0] == 192 && preferences.fullscreen_size[1] == 96);
    must(api->session_info(window.session, &info));
    assert(info.width == 64 && info.height == 48);
    const KatzeWindowState windowed = {
        .struct_size = sizeof(windowed), .flags = KATZE_WINDOW_FULLSCREEN, .fullscreen = 0,
    };
    must(api->set_window_state(window.session, &windowed));
    must(api->window_preferences(window.session, &preferences));
    assert(preferences.fullscreen == 0);
    must(api->set_window_state(window.session, NULL));
    must(api->window_preferences(window.session, &preferences));
    assert(preferences.fullscreen == 0);
    uint32_t flags;
    KatzeFrameTime time = {1, 1, 17};
    must(api->step(window.session, &time, &flags));
    assert(flags == 0 && window.fullscreen_toggles == 1 && window.minimize_calls == 1);
    must(api->window_preferences(window.session, &preferences));
    assert(preferences.fullscreen == 1);
    assert(window.close_confirmations == 1);
    assert(window.property_requests == 1 && window.menu_rebuilds == 1 && window.menu_items == 2);
    time = (KatzeFrameTime){2, 1, 34};
    must(api->step(window.session, &time, &flags));
    assert(flags == KATZE_STEP_EXITED && window.close_confirmations == 2);
    time = (KatzeFrameTime){3, 1, 51};
    must(api->step(window.session, &time, &flags));
    assert(flags == KATZE_STEP_EXITED && window.minimize_calls == 1);
    must(api->destroy(window.session));
    assert(window.opened == window.closed);

    Host embedded = { .root = argv[2] };
    KatzeHost embedded_services = services;
    embedded_services.context = (uint64_t)(uintptr_t)&embedded;
    const KatzeWindowHost embedded_window = {
        .struct_size = sizeof(embedded_window), .context = embedded_services.context,
        .toggle_fullscreen = decline_fullscreen, .open_system_properties = open_system_properties,
        .rebuild_menu = rebuild_menu, .menu_item = menu_item,
    };
    KatzeCreateInfo embedded_create = window_create;
    embedded_create.host = &embedded_services;
    embedded_create.window = &embedded_window;
    must(api->create(&embedded_create, &embedded.session));
    for (uint32_t tick = 1; tick <= 2; ++tick) {
        time = (KatzeFrameTime){tick, 1, 17 * tick};
        must(api->step(embedded.session, &time, &flags));
        assert(!flags);
    }
    must(api->window_preferences(embedded.session, &preferences));
    assert(preferences.fullscreen == 1 && embedded.fullscreen_toggles == 1);
    assert(embedded.property_requests == 1 && embedded.menu_rebuilds == 1 && embedded.menu_items == 2);
    must(api->destroy(embedded.session));
    assert(embedded.opened == embedded.closed);

    static const KatzeBytes exit_entry = BYTES("window-exit");
    window_create.entry = exit_entry;
    window.worker_known = 0;
    must(api->create(&window_create, &window.session));
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(window.session, &time, &flags));
    assert(flags == KATZE_STEP_EXITED && window.close_confirmations == 2);
    must(api->destroy(window.session));
    assert(window.opened == window.closed);

    window_create.window = NULL;
    window.worker_known = 0;
    must(api->create(&window_create, &window.session));
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(window.session, &time, &flags));
    assert(flags == KATZE_STEP_EXITED && window.close_confirmations == 2);
    time = (KatzeFrameTime){2, 1, 34};
    must(api->step(window.session, &time, &flags));
    assert(flags == KATZE_STEP_EXITED);
    must(api->destroy(window.session));
    assert(window.opened == window.closed);

    static const KatzeBytes notify_entry = BYTES("window-notify");
    window_create.entry = notify_entry;
    window.worker_known = 0;
    must(api->create(&window_create, &window.session));
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(window.session, &time, &flags));
    assert(flags == 0);
    time = (KatzeFrameTime){2, 1, 34};
    must(api->step(window.session, &time, &flags));
    assert(flags == KATZE_STEP_EXITED);
    must(api->destroy(window.session));
    assert(window.opened == window.closed);

    Host capture = { .root = argv[2] };
    KatzeHost capture_services = services;
    capture_services.context = (uint64_t)(uintptr_t)&capture;
    capture_services.store = store_capture;
    capture_services.render = capture_render;
    KatzeCreateInfo capture_create = create;
    static const KatzeBytes capture_entry = BYTES("capture");
    capture_create.host = &capture_services;
    capture_create.entry = capture_entry;
    must(api->create(&capture_create, &capture.session));
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(capture.session, &time, &flags));
    assert(!flags && !capture.file_opens);
    must(api->present(capture.session));
    must(api->present(capture.session));
    time = (KatzeFrameTime){2, 1, 34};
    must(api->step(capture.session, &time, &flags));
    must(api->present(capture.session));
    assert(!flags && capture.presented == 3 && capture.readbacks == 2);
    assert(capture.file_opens == 2 && capture.appended == 2 && capture.file_closes == 2);
    must(api->destroy(capture.session));
    assert(capture.opened == capture.closed);
    Host state = { .root = argv[2] };
    KatzeHost state_services = services;
    state_services.context = (uint64_t)(uintptr_t)&state;
    state_services.store = store_window_state;
    KatzeCreateInfo state_create = create;
    static const KatzeBytes state_entry = BYTES("window-state");
    state_create.host = &state_services;
    state_create.entry = state_entry;
    must(api->create(&state_create, &state.session));
    const KatzeWindowState metrics = {
        .struct_size = sizeof(metrics), .flags = KATZE_WINDOW_CONTENT | KATZE_WINDOW_MODE,
        .content_rect = {-30, 12, 90, 72}, .mode = UINT32_C(0x80000142),
    };
    must(api->set_window_state(state.session, &metrics));
    KatzeWindowState bad_metrics = metrics;
    bad_metrics.content_rect[2] = -40;
    assert(api->set_window_state(state.session, &bad_metrics) == KATZE_E_INVALID);
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(state.session, &time, &flags));
    assert(!flags && state.appended == 1);
    must(api->set_window_state(state.session, NULL));
    time = (KatzeFrameTime){2, 1, 34};
    must(api->step(state.session, &time, &flags));
    assert(!flags && state.appended == 2 && state.file_opens == state.file_closes);
    must(api->destroy(state.session));
    assert(state.opened == state.closed);
    Host system = { .root = argv[2] };
    KatzeHost system_services = services;
    system_services.context = (uint64_t)(uintptr_t)&system;
    KatzeCreateInfo system_create = create;
    static const KatzeBytes system_entry = BYTES("system");
    system_create.host = &system_services;
    system_create.entry = system_entry;
    const KatzeSystemHost system_host = {
        .struct_size = sizeof(system_host), .context = system_services.context,
        .local_date_time = local_date_time, .open = open_system, .message_box = system_message,
        .clipboard = clipboard, .script_message = script_message, .native_trace = native_trace,
    };
    system_create.system = &system_host;
    must(api->create(&system_create, &system.session));
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(system.session, &time, &flags));
    assert(!flags && system.system_requests == 5 && system.script_messages == 2);
    time = (KatzeFrameTime){2, 1, 34};
    assert(api->step(system.session, &time, &flags) == KATZE_E_RUNTIME);
    assert(system.system_requests == 5 && system.script_messages == 3 && system.invalid_key_calls == 2);
    must(api->destroy(system.session));
    assert(system.opened == system.closed);
    for (unsigned mode = 0; mode < 3; ++mode) {
        Host exported = { .root = argv[2], .export_mode = mode };
        KatzeHost export_services = services;
        export_services.context = (uint64_t)(uintptr_t)&exported;
        export_services.store = store_export;
        const KatzeExportHost export_host = {
            .struct_size = sizeof(export_host), .context = export_services.context,
            .select = export_select, .create_directory = export_directory,
            .write_file = export_file, .close = export_close, .finished = export_finished,
        };
        static const KatzeBytes export_entry = BYTES("export");
        KatzeCreateInfo export_create = create;
        export_create.host = &export_services;
        export_create.entry = export_entry;
        export_create.export_host = &export_host;
        must(api->create(&export_create, &exported.session));
        time = (KatzeFrameTime){1, 1, 17};
        must(api->step(exported.session, &time, &flags));
        assert(!flags && exported.appended == 1);
        assert(exported.export_stage == (mode == 1 ? 1 : 5));
        assert(exported.bundles_opened == (mode == 1 ? 0 : 1));
        time = (KatzeFrameTime){2, 1, 34};
        must(api->step(exported.session, &time, &flags));
        assert(exported.export_stage == (mode == 1 ? 1 : 5));
        must(api->destroy(exported.session));
        assert(exported.opened == exported.closed);
    }
    Host save = { .root = argv[2] };
    Host read_only = { .root = argv[2], .save_read_only = 1, .save_active = 1 };
    for (unsigned mode = 0; mode < 2; ++mode) {
        Host *current = mode ? &read_only : &save;
        if (mode) {
            memcpy(current->saved, save.saved, save.save_len);
            current->save_len = save.save_len;
        }
        KatzeHost save_services = services;
        save_services.context = (uint64_t)(uintptr_t)current;
        save_services.store = mode ? NULL : store_saves;
        const KatzeSystemHost save_system = {
            .struct_size = sizeof(save_system), .context = save_services.context,
            .clipboard = save_result,
        };
        static const KatzeBytes save_entry = BYTES("saves");
        KatzeCreateInfo save_create = create;
        save_create.host = &save_services;
        save_create.system = &save_system;
        save_create.entry = save_entry;
        must(api->create(&save_create, &current->session));
        time = (KatzeFrameTime){1, 1, 17};
        must(api->step(current->session, &time, &flags));
        assert(!flags && current->system_requests == 1 && current->save_reads == (mode ? 3 : 2));
        assert(current->save_stage == (mode ? 0 : 6) && current->save_active == mode);
        must(api->destroy(current->session));
        assert(current->opened == current->closed);
    }
    Host folder = { .root = argv[2] };
    KatzeHost folder_services = services;
    folder_services.context = (uint64_t)(uintptr_t)&folder;
    folder_services.store = store_folders;
    folder_services.render = render_folders;
    static const KatzeBytes folder_entry = BYTES("folders");
    KatzeCreateInfo folder_create = create;
    folder_create.host = &folder_services;
    folder_create.entry = folder_entry;
    uint16_t save_path[] = {'s', 'a', 'v', 'e', '/', 0x8cc7, 0xd83c, 0xdf1f};
    const uint16_t image_path[] = {'i', 'm', 'p', 'o', 'r', 't'};
    KatzeFolderPaths folders = {
        .struct_size = sizeof(folders), .save = {NULL, 1},
        .imglib = {image_path, sizeof(image_path) / sizeof(*image_path)},
    };
    folder_create.folders = &folders;
    assert(api->create(&folder_create, &folder.session) == KATZE_E_INVALID);
    assert(!folder.session && folder.opened == 0);
    folders.save = (KatzeUtf16){save_path, sizeof(save_path) / sizeof(*save_path)};
    must(api->create(&folder_create, &folder.session));
    save_path[0] = 'x';
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(folder.session, &time, &flags));
    assert(!flags && folder.readbacks == 1 && folder.appended == 1);
    assert(folder.file_opens == 1 && folder.file_closes == 1);
    must(api->destroy(folder.session));
    assert(folder.opened == folder.closed);
    KatzeKeyBinding key_bindings[80] = {0};
    Host bindings = { .root = argv[2], .key_bindings = key_bindings };
    const KatzeHost binding_host = {
        .struct_size = sizeof(binding_host), .context = (uint64_t)(uintptr_t)&bindings,
        .open = open_source, .read_at = read_source, .close = close_source,
        .store = store_bindings, .input = input_confirm, .configure_input = configure_input,
    };
    const KatzeCreateInfo binding_create = {
        .struct_size = sizeof(binding_create), .host = &binding_host,
        .entry = BYTES("\xb2\xe2\xca\xd4"), .script_encoding = BYTES("gbk"),
        .startup_xml = BYTES("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
                             "<document><SCREEN><width>64</width><height>48</height></SCREEN>"
                             "<INT><int00><name>kcs</name><ext>kcs</ext></int00></INT>"
                             "<KEYCUSTOMIZE><key00><name>Confirm</name><keyboard3>32</keyboard3>"
                             "<rep_keyboard3>2</rep_keyboard3><touch1>5</touch1></key00>"
                             "<key79><name>Last</name><joypad4>6</joypad4></key79>"
                             "</KEYCUSTOMIZE></document>"),
        .user_settings_xml = BYTES("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
                                    "<document><KEY><kb3_00>13</kb3_00><kb3r_00>7</kb3r_00>"
                                    "</KEY></document>"),
    };
    must(api->create(&binding_create, &bindings.session));
    assert(key_bindings[0].enabled);
    time = (KatzeFrameTime){1, 1, 17};
    must(api->step(bindings.session, &time, &flags));
    assert(!flags && bindings.appended == 1);
    key_bindings[0].codes[KATZE_DEVICE_KEYBOARD][2] = 45;
    key_bindings[0].repeat[KATZE_DEVICE_KEYBOARD][2] = 9;
    must(api->set_input_bindings(bindings.session, key_bindings, 80));
    assert(api->set_input_bindings(bindings.session, key_bindings, 81) == KATZE_E_INVALID);
    time = (KatzeFrameTime){2, 1, 34};
    must(api->step(bindings.session, &time, &flags));
    assert(!flags && bindings.appended == 2 && bindings.polls == 2 && bindings.binding_saves == 1);
    must(api->destroy(bindings.session));
    assert(bindings.opened == bindings.closed);
    Host text = { .root = argv[2] };
    check_text_entry(&text, create);
#ifdef _WIN32
    assert(FreeLibrary(library));
#else
    assert(!dlclose(library));
#endif
    puts("C host: version negotiation, thread isolation, saves, file output, directory expansion, archive export, readback, movie, session and detached PCM, particles, models, image cursor, window requests and state, system requests, clipboard, text entry, input bindings, sequence capture and shutdown passed");
    return 0;
}
