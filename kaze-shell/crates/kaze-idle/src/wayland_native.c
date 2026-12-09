#define _GNU_SOURCE
#include "ext-idle-notify-v1.h"
#include "idle-inhibit-unstable-v1.h"
#include "viewporter.h"
#include "wlr-layer-shell-unstable-v1.h"
#include <limits.h>
#include <stdbool.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <unistd.h>

struct idle_watch {
    struct ext_idle_notification_v1 *object;
    void (*event)(void *, bool);
    void *user;
};

static void idled(void *data, struct ext_idle_notification_v1 *object) {
    (void)object;
    struct idle_watch *watch = data;
    if (!watch || !watch->event) return;
    watch->event(watch->user, true);
}

static void resumed(void *data, struct ext_idle_notification_v1 *object) {
    (void)object;
    struct idle_watch *watch = data;
    if (!watch || !watch->event) return;
    watch->event(watch->user, false);
}

static const struct ext_idle_notification_v1_listener listener = { .idled = idled, .resumed = resumed };

struct idle_watch *nt_idle_arm(struct ext_idle_notifier_v1 *notifier, struct wl_seat *seat, uint32_t timeout,
    bool input_only, void (*event)(void *, bool), void *user) {
    if (!notifier || !seat || !event) return NULL;
    if (input_only && ext_idle_notifier_v1_get_version(notifier) < 2) return NULL;
    struct idle_watch *watch = calloc(1, sizeof(*watch));
    if (!watch) return NULL;
    watch->event = event;
    watch->user = user;
    watch->object = input_only ? ext_idle_notifier_v1_get_input_idle_notification(notifier, timeout, seat) :
        ext_idle_notifier_v1_get_idle_notification(notifier, timeout, seat);
    if (watch->object && ext_idle_notification_v1_add_listener(watch->object, &listener, watch) == 0) return watch;
    if (watch->object) ext_idle_notification_v1_destroy(watch->object);
    free(watch);
    return NULL;
}

void nt_idle_disarm(struct idle_watch *watch) {
    if (!watch) return;
    if (watch->object) ext_idle_notification_v1_destroy(watch->object);
    free(watch);
}

struct zwp_idle_inhibitor_v1 *nt_idle_inhibit(struct zwp_idle_inhibit_manager_v1 *manager, struct wl_surface *surface) {
    if (!manager || !surface) return NULL;
    return zwp_idle_inhibit_manager_v1_create_inhibitor(manager, surface);
}

void nt_idle_uninhibit(struct zwp_idle_inhibitor_v1 *inhibitor) {
    if (!inhibitor) return;
    zwp_idle_inhibitor_v1_destroy(inhibitor);
}

#define FADE_BUFFERS 3

struct fade_surface;

struct fade_slot {
    struct fade_surface *fade;
    struct wl_buffer *buffer;
    uint32_t *pixel;
    bool busy;
};

struct fade_surface {
    struct wl_surface *surface;
    struct zwlr_layer_surface_v1 *layer;
    struct wp_viewport *viewport;
    struct wl_callback *frame;
    uint32_t *pixels;
    struct fade_slot slots[FADE_BUFFERS];
    void (*ready)(void *);
    void *user;
    uint32_t desired;
    bool dirty;
    bool configured;
    bool mapped;
    bool closed;
};

static void render(struct fade_surface *fade) {
    if (!fade || fade->closed || !fade->dirty || !fade->configured) return;
    for (size_t i = 0; i < FADE_BUFFERS; ++i) {
        struct fade_slot *slot = &fade->slots[i];
        if (slot->busy) continue;
        *slot->pixel = fade->desired;
        slot->busy = true;
        fade->dirty = false;
        wl_surface_attach(fade->surface, slot->buffer, 0, 0);
        if (wl_surface_get_version(fade->surface) >= WL_SURFACE_DAMAGE_BUFFER_SINCE_VERSION)
            wl_surface_damage_buffer(fade->surface, 0, 0, 1, 1);
        else wl_surface_damage(fade->surface, 0, 0, INT32_MAX, INT32_MAX);
        wl_surface_commit(fade->surface);
        fade->mapped = true;
        return;
    }
}

static void buffer_release(void *data, struct wl_buffer *buffer) {
    (void)buffer;
    struct fade_slot *slot = data;
    if (!slot || !slot->fade) return;
    slot->busy = false;
    render(slot->fade);
}

static const struct wl_buffer_listener buffer_listener = { .release = buffer_release };

static void frame_done(void *data, struct wl_callback *callback, uint32_t time) {
    (void)time;
    struct fade_surface *fade = data;
    if (callback) wl_callback_destroy(callback);
    if (!fade) return;
    fade->frame = NULL;
    if (!fade->closed && fade->ready) fade->ready(fade->user);
}

static const struct wl_callback_listener frame_listener = { .done = frame_done };

static void layer_configure(void *data, struct zwlr_layer_surface_v1 *layer, uint32_t serial, uint32_t width, uint32_t height) {
    struct fade_surface *fade = data;
    if (!fade || !layer || fade->closed) return;
    zwlr_layer_surface_v1_ack_configure(layer, serial);
    if (!fade->viewport || !fade->surface || width == 0 || height == 0 || width > INT32_MAX || height > INT32_MAX) return;
    wp_viewport_set_destination(fade->viewport, width, height);
    if (fade->configured) {
        wl_surface_commit(fade->surface);
    } else {
        fade->configured = true;
        if (fade->ready) fade->ready(fade->user);
    }
}

static void layer_closed(void *data, struct zwlr_layer_surface_v1 *layer) {
    (void)layer;
    if (!data) return;
    ((struct fade_surface *)data)->closed = true;
}

static const struct zwlr_layer_surface_v1_listener layer_listener = {
    .configure = layer_configure, .closed = layer_closed,
};

void nt_fade_free(struct fade_surface *fade) {
    if (!fade) return;
    if (fade->frame) wl_callback_destroy(fade->frame);
    if (fade->viewport) wp_viewport_destroy(fade->viewport);
    if (fade->layer) zwlr_layer_surface_v1_destroy(fade->layer);
    if (fade->surface) wl_surface_destroy(fade->surface);
    for (size_t i = 0; i < FADE_BUFFERS; ++i)
        if (fade->slots[i].buffer) wl_buffer_destroy(fade->slots[i].buffer);
    if (fade->pixels != MAP_FAILED) munmap(fade->pixels, FADE_BUFFERS * sizeof(uint32_t));
    free(fade);
}

struct fade_surface *nt_fade_new(struct wl_compositor *compositor, struct wl_shm *shm, struct zwlr_layer_shell_v1 *layer_shell,
    struct wp_viewporter *viewporter, struct wl_output *output, const char *name, void (*ready)(void *), void *user) {
    if (!compositor || !shm || !layer_shell || !viewporter || !name || !ready) return NULL;
    struct fade_surface *fade = calloc(1, sizeof(*fade));
    if (!fade) return NULL;
    fade->pixels = MAP_FAILED;
    fade->ready = ready;
    fade->user = user;
    const int size = FADE_BUFFERS * sizeof(uint32_t);
    int fd = memfd_create("kaze-idle-grace", MFD_CLOEXEC);
    if (fd < 0) goto fail;
    if (ftruncate(fd, size) != 0) { close(fd); goto fail; }
    fade->pixels = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (fade->pixels == MAP_FAILED) { close(fd); goto fail; }
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, size);
    close(fd);
    if (!pool) goto fail;
    for (size_t i = 0; i < FADE_BUFFERS; ++i) {
        struct fade_slot *slot = &fade->slots[i];
        slot->fade = fade;
        slot->pixel = &fade->pixels[i];
        slot->buffer = wl_shm_pool_create_buffer(pool, i * sizeof(uint32_t), 1, 1, sizeof(uint32_t), WL_SHM_FORMAT_ARGB8888);
        if (!slot->buffer || wl_buffer_add_listener(slot->buffer, &buffer_listener, slot) != 0) {
            wl_shm_pool_destroy(pool);
            goto fail;
        }
    }
    wl_shm_pool_destroy(pool);
    fade->surface = wl_compositor_create_surface(compositor);
    if (!fade->surface) goto fail;
    struct wl_region *empty = wl_compositor_create_region(compositor);
    if (!empty) goto fail;
    wl_surface_set_input_region(fade->surface, empty);
    wl_region_destroy(empty);
    fade->layer = zwlr_layer_shell_v1_get_layer_surface(layer_shell, fade->surface, output, ZWLR_LAYER_SHELL_V1_LAYER_OVERLAY, name);
    if (!fade->layer || zwlr_layer_surface_v1_add_listener(fade->layer, &layer_listener, fade) != 0) goto fail;
    fade->viewport = wp_viewporter_get_viewport(viewporter, fade->surface);
    if (!fade->viewport) goto fail;
    zwlr_layer_surface_v1_set_size(fade->layer, 0, 0);
    zwlr_layer_surface_v1_set_anchor(fade->layer, ZWLR_LAYER_SURFACE_V1_ANCHOR_TOP | ZWLR_LAYER_SURFACE_V1_ANCHOR_BOTTOM |
        ZWLR_LAYER_SURFACE_V1_ANCHOR_LEFT | ZWLR_LAYER_SURFACE_V1_ANCHOR_RIGHT);
    zwlr_layer_surface_v1_set_exclusive_zone(fade->layer, -1);
    zwlr_layer_surface_v1_set_keyboard_interactivity(fade->layer, ZWLR_LAYER_SURFACE_V1_KEYBOARD_INTERACTIVITY_NONE);
    wl_surface_commit(fade->surface);
    return fade;
fail:
    nt_fade_free(fade);
    return NULL;
}

void nt_fade_paint(struct fade_surface *fade, uint8_t alpha) {
    if (!fade) return;
    fade->desired = (uint32_t)alpha << 24;
    fade->dirty = true;
    render(fade);
}

void nt_fade_request_frame(struct fade_surface *fade) {
    if (!fade || fade->closed || !fade->mapped || fade->frame) return;
    fade->frame = wl_surface_frame(fade->surface);
    if (!fade->frame) return;
    if (wl_callback_add_listener(fade->frame, &frame_listener, fade) != 0) {
        wl_callback_destroy(fade->frame);
        fade->frame = NULL;
        return;
    }
    wl_surface_commit(fade->surface);
}
