#ifndef KATZE_GAME_HOST_H
#define KATZE_GAME_HOST_H

#include "katze_system2.h"

#ifdef __cplusplus
extern "C" {
#endif

/* Get the runtime table from the same library via katze_system2_get_api.
 * Mount gives one create request. Keep it mounted through session destruction.
 * An empty encoding selects CP932. An empty save directory disables persistence.
 * All arguments are NUL-terminated UTF-8. */
const KatzeCreateInfo *katze_game_mount(const char *directory, const char *encoding,
                                        const char *save_directory);

/* Attach host services before creating the session. Keep the table readable
 * through create and its callbacks and context alive through destroy. */
KatzeStatus katze_game_set_movie_host(const KatzeCreateInfo *, const KatzeMovieHost *);
KatzeStatus katze_game_set_model_host(const KatzeCreateInfo *, const KatzeModelHost *);

/* Opt in before creating the session. Drain between session operations or
 * after destroy. Each UTF-8 message is valid only during the callback. */
void katze_game_enable_script_messages(const KatzeCreateInfo *);
void katze_game_drain_script_messages(const KatzeCreateInfo *,
                                      void (*report)(const uint8_t *, size_t));

/* Call between session operations. pixels copies the last presented BGRA frame.
 * Button source 0 denotes keyboard virtual keys. Source 1 denotes mouse codes
 * 1 (left), 2 (right), 3 (middle), 6 (wheel up) and 7 (wheel down). */
size_t katze_game_pixels(const KatzeCreateInfo *, uint8_t *output, size_t capacity);
#ifdef __APPLE__
/* macOS Metal presentation. Supply a live IOSurface with the given BGRA
 * dimensions or NULL to detach. Present completes the GPU work before return. */
KatzeStatus katze_game_attach_surface(const KatzeCreateInfo *, void *surface,
                                     uint32_t width, uint32_t height);
KatzeStatus katze_game_present_surface(const KatzeCreateInfo *, KatzeSession);
/* Queue a Metal presentation under the asynchronous step rules below.
 * The completion reports the status after GPU work finishes. */
KatzeStatus katze_game_present_surface_async(const KatzeCreateInfo *, KatzeSession,
                                            void (*finished)(KatzeStatus));
#endif

/* Submit one step with increment 1. On success, finished is called once on the
 * session thread. Keep it callable through destroy. It must return without
 * waiting for the caller or reentering the session API. Access the mount only
 * after the completion. Detached audio may mix while a step is pending. */
KatzeStatus katze_game_step_async(KatzeSession, uint32_t tick, uint32_t milliseconds,
                                 void (*finished)(KatzeStatus, uint32_t flags));
/* Same queue rules as katze_game_step_async. On completion, diagnostic holds a
 * UTF-8 prefix of the error, with no terminator. Keep it writable until the
 * callback. On submission failure the callback and buffer are not used. */
KatzeStatus katze_game_step_async_report(KatzeSession, uint32_t tick, uint32_t milliseconds,
                                        uint8_t *diagnostic, size_t capacity,
                                        void (*finished)(KatzeStatus, uint32_t flags, size_t written));
/* Queue software presentation with the same buffer and completion rules.
 * Pixels are available through katze_game_pixels after a successful completion. */
KatzeStatus katze_game_present_async_report(KatzeSession, uint8_t *diagnostic,
                                           size_t capacity,
                                           void (*finished)(KatzeStatus, size_t written));

void katze_game_pointer(const KatzeCreateInfo *, int32_t x, int32_t y, uint32_t active);
void katze_game_button(const KatzeCreateInfo *, uint32_t source, uint32_t code, uint32_t down);
void katze_game_focus(const KatzeCreateInfo *, uint32_t focused);

/* Drain after step. Returns 1 for toggle fullscreen, 2 for minimize, or zero.
 * Report the outcome of a fullscreen operation via set_window_state. */
uint32_t katze_game_take_window_action(const KatzeCreateInfo *);

/* Call once after destroy or after a failed create. Returns the number of
 * remaining open sources, normally zero. */
size_t katze_game_unmount(const KatzeCreateInfo *);

/* Optional exports with device-audio. Stop and join output before destroying
 * the session. The callbacks use the mix function of the matching API table. */
void *katze_game_audio_start(KatzeSession, KatzeStatus (*mix)(KatzeSession, uint32_t,
                                                           float *, size_t));
void katze_game_audio_stop(void *output);

#ifdef __cplusplus
}
#endif

#endif
