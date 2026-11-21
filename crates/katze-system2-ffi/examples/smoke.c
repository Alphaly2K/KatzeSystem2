/* POSIX host for the synthetic resources produced by fixtures.py. */
#include "katze_system2.h"

#include <assert.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BYTES(s) { (const uint8_t *)(s), sizeof(s) - 1 }

static const KatzeApiV1 *api;

typedef struct Host {
    const char *root;
    KatzeSession session;
    pthread_t worker;
    int worker_known;
    size_t opened, closed;
    size_t polls, presented, readbacks;
    size_t triangles;
    size_t appended;
    size_t file_opens, file_closes;
    size_t file_cursors[2];
    uint8_t file[8];
    KatzeMovieInput movie_input;
    size_t movie_opened, movie_closed, movie_frames, movie_presented, movie_rewinds;
    double movie_time;
    float movie_pcm[1600];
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
    if (request->kind != KATZE_OPEN_RESOURCE || request->name.encoding != KATZE_NAME_CP932)
        return KATZE_ABSENT;
    const char *name = NULL;
    if (name_is(request->name.bytes, "main.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "main.kcs";
    } else if (name_is(request->name.bytes, "movie.kcs")) {
        assert(request->mode == KATZE_ARCHIVE_FIRST);
        name = "movie.kcs";
    } else if (name_is(request->name.bytes, "sample.movie")) {
        assert(request->mode == KATZE_LOOSE_FIRST);
        name = "sample.movie";
    } else if (name_is(request->name.bytes, "tone.ogg")) {
        assert(request->mode == KATZE_LOOSE_FIRST);
        name = "tone.ogg";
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
    host_of(context);
    FILE *file = (FILE *)(uintptr_t)token;
    assert(!fseek(file, (long)offset, SEEK_SET));
    /* Exercise short reads on the script and sound snapshots. */
    *count = fread(output, 1, capacity < 257 ? capacity : 257, file);
    return ferror(file) ? KATZE_E_RUNTIME : KATZE_OK;
}

static void close_source(uint64_t context, uint64_t token) {
    Host *host = host_of(context);
    assert(!fclose((FILE *)(uintptr_t)token));
    ++host->closed;
}

static KatzeStatus store(uint64_t context, const KatzeStoreRequest *request,
                         KatzeStoreMetadata *metadata) {
    Host *host = host_of(context);
    assert(request->task_id == 3);
    switch (request->operation) {
    case KATZE_FILE_APPEND:
        assert(request->name.encoding == KATZE_NAME_CP932 && name_is(request->name.bytes, "probe.log"));
        assert(name_is(request->data, "host write\r\n"));
        ++host->appended;
        break;
    case KATZE_FILE_CREATE:
        assert(request->name.encoding == KATZE_NAME_CP932 && name_is(request->name.bytes, "transfer.bin"));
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

static KatzeStatus input(uint64_t context, uint32_t operation, KatzeInputState *state) {
    Host *host = host_of(context);
    if (operation == KATZE_INPUT_POLL) ++host->polls;
    if (operation == KATZE_INPUT_KEY) state->repeat = 0;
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

int main(int argc, char *argv[]) {
    if (argc != 3) {
        fprintf(stderr, "usage: %s SHARED_LIBRARY FIXTURE_DIRECTORY\n", argv[0]);
        return 2;
    }
    void *library = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!library) { fprintf(stderr, "%s\n", dlerror()); return 1; }
    KatzeGetApi get_api = (KatzeGetApi)dlsym(library, "katze_system2_get_api");
    assert(get_api);
    must(get_api(KATZE_ABI_MAJOR, offsetof(KatzeApiV1, create_with_movie), &api));
    const KatzeApiV1 *extended;
    must(get_api(KATZE_ABI_MAJOR, sizeof(KatzeApiV1), &extended));
    assert(api == extended && api->abi_major == 1 && api->abi_minor >= 1 &&
           api->struct_size >= sizeof(*api));
    const KatzeApiV1 *unsupported = api;
    assert(get_api(2, 0, &unsupported) == KATZE_E_VERSION && !unsupported);
    assert(get_api(1, UINT32_MAX, &unsupported) == KATZE_E_VERSION && !unsupported);
    size_t error_size;
    assert(api->copy_last_error(NULL, 0, &error_size) == KATZE_E_BUFFER && error_size > 0);

    Host host = { .root = argv[2] };
    const KatzeHostV1 services = {
        .struct_size = sizeof(services), .context = (uint64_t)(uintptr_t)&host,
        .open = open_source, .read_at = read_source, .close = close_source,
        .store = store, .input = input, .render = render,
    };
    const KatzeCreateInfo create = {
        .struct_size = sizeof(create), .host = &services, .entry = BYTES("main"),
        .startup_xml = BYTES("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"
                             "<document><SCREEN><width>64</width><height>48</height>"
                             "</SCREEN><INT><int00><name>kcs</name><ext>kcs</ext>"
                             "</int00><int01><name>tag</name><ext>tag</ext></int01>"
                             "<int02><name>movie</name><ext>movie</ext></int02></INT></document>"),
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
    Host playback = { .root = argv[2] };
    KatzeHostV1 movie_services = services;
    movie_services.context = (uint64_t)(uintptr_t)&playback;
    KatzeCreateInfo movie_create = create;
    static const KatzeBytes movie_entry = BYTES("movie");
    movie_create.entry = movie_entry;
    movie_create.host = &movie_services;
    KatzeMovieHostV1 movie = {
        .struct_size = sizeof(movie), .context = movie_services.context,
        .open = open_movie, .advance = advance_movie, .rewind = rewind_movie, .close = close_movie,
    };
    KatzeMovieHostV1 invalid_movie = movie;
    invalid_movie.close = NULL;
    assert(api->create_with_movie(&movie_create, &invalid_movie, &playback.session) == KATZE_E_INVALID);
    assert(playback.session == 0 && playback.opened == 0);
    must(api->create_with_movie(&movie_create, &movie, &playback.session));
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
    must(api->destroy(playback.session));
    assert(playback.movie_opened == 1 && playback.movie_closed == 1);
    assert(playback.opened == 2 && playback.closed == playback.opened);
    assert(!dlclose(library));
    puts("C host: version negotiation, thread isolation, file output, readback, movie, PCM and shutdown passed");
    return 0;
}
