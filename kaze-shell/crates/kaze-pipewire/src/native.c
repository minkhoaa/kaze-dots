#include <errno.h>
#include <gio/gio.h>
#include <math.h>
#include <pipewire/extensions/metadata.h>
#include <pipewire/pipewire.h>
#include <poll.h>
#include <spa/param/audio/raw-utils.h>
#include <spa/param/props.h>
#include <spa/param/route.h>
#include <spa/pod/builder.h>
#include <spa/pod/iter.h>
#include <spa/utils/result.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <wp/wp.h>

struct volume {
    uint32_t present;
    uint32_t channels;
    float volume;
    uint32_t mute;
    uint32_t monitor;
};

struct route {
    int32_t index;
    int32_t device;
    uint32_t direction;
    uint32_t available;
    int32_t priority;
    struct volume props;
};

struct events {
    void (*global)(void *, uint32_t, const char *, const struct spa_dict *);
    void (*removed)(void *, uint32_t);
    void (*info)(void *, uint32_t, const struct spa_dict *, int32_t);
    void (*volume)(void *, uint32_t, const struct volume *);
    void (*route)(void *, uint32_t, bool, bool, const struct route *);
    void (*property)(void *, uint32_t, const char *, const char *);
    void (*ready)(void *);
    void (*error)(void *, uint32_t, int, const char *);
};

struct media {
    struct pw_main_loop *loop;
    struct pw_context *context;
    struct pw_core *core;
    struct pw_registry *registry;
    struct pw_metadata *metadata;
    struct spa_hook core_listener;
    struct spa_hook registry_listener;
    struct spa_list bindings;
    int sync;
    bool synced;
    bool enumerate;
    bool passive_follow;
    void *user;
    const struct events *events;
};

struct binding {
    struct spa_list link;
    struct pw_proxy *proxy;
    struct spa_hook listener;
    struct media *media;
    uint32_t id;
    bool is_node;
};

static const struct spa_pod *value(const struct spa_pod *pod) {
    if (!pod || !spa_pod_is_choice(pod)) return pod;
    const struct spa_pod_choice *choice = (const struct spa_pod_choice *)pod;
    if (pod->size < sizeof(struct spa_pod_choice_body) || SPA_POD_CHOICE_N_VALUES(choice) == 0) return NULL;
    return SPA_POD_CHOICE_CHILD(choice);
}

static bool read_channel_volume(const struct spa_pod *pod, float *volume, uint32_t *channels) {
    if (spa_pod_get_float(pod, volume) == 0) {
        if (!isfinite(*volume)) return false;
        *channels = 1;
        return true;
    }
    if (!spa_pod_is_array(pod) || pod->size < sizeof(struct spa_pod_array_body) ||
        SPA_POD_ARRAY_VALUE_TYPE(pod) != SPA_TYPE_Float || SPA_POD_ARRAY_VALUE_SIZE(pod) != sizeof(float)) return false;
    uint32_t count = 0;
    const float *values = spa_pod_get_array(pod, &count);
    if (!values || count == 0 || count > SPA_AUDIO_MAX_CHANNELS) return false;
    *channels = count;
    *volume = 0;
    bool any_finite = false;
    for (uint32_t i = 0; i < count; ++i) {
        if (!isfinite(values[i])) continue;
        any_finite = true;
        if (values[i] > *volume) *volume = values[i];
    }
    return any_finite;
}

static struct volume parse_volume(const struct spa_pod *pod) {
    struct volume result = {0};
    if (!pod || !spa_pod_is_object(pod)) return result;
    const struct spa_pod_prop *prop;
    bool scalar = false, soft = false;
    float scalar_value = 0, soft_value = 0;
    SPA_POD_OBJECT_FOREACH((const struct spa_pod_object *)pod, prop) {
        const struct spa_pod *item = value(&prop->value);
        if (!item) continue;
        bool muted;
        uint32_t count = 0;
        switch (prop->key) {
        case SPA_PROP_volume:
            scalar = spa_pod_get_float(item, &scalar_value) == 0 && isfinite(scalar_value);
            break;
        case SPA_PROP_channelVolumes:
            if (read_channel_volume(item, &result.volume, &result.channels)) result.present |= 1;
            break;
        case SPA_PROP_softVolumes:
            soft = read_channel_volume(item, &soft_value, &count);
            break;
        case SPA_PROP_mute:
            if (spa_pod_get_bool(item, &muted) == 0) {
                result.present |= 2;
                result.mute = muted;
            }
            break;
        case SPA_PROP_monitorMute:
            if (spa_pod_get_bool(item, &muted) == 0) {
                result.present |= 4;
                result.monitor = muted;
            }
            break;
        }
    }
    if (!(result.present & 1) && (scalar || soft)) {
        result.volume = scalar ? scalar_value : soft_value;
        result.present |= 1;
    }
    return result;
}

static void emit_route(struct binding *b, bool device, bool current, const struct spa_pod *pod) {
    if (!b || !b->media || !pod || !spa_pod_is_object(pod)) return;
    struct route route = { .index = -1, .device = -1, .direction = UINT32_MAX };
    const struct spa_pod_prop *prop;
    SPA_POD_OBJECT_FOREACH((const struct spa_pod_object *)pod, prop) {
        const struct spa_pod *item = value(&prop->value);
        if (!item) continue;
        switch (prop->key) {
        case SPA_PARAM_ROUTE_index: spa_pod_get_int(item, &route.index); break;
        case SPA_PARAM_ROUTE_device: spa_pod_get_int(item, &route.device); break;
        case SPA_PARAM_ROUTE_direction: spa_pod_get_id(item, &route.direction); break;
        case SPA_PARAM_ROUTE_available: spa_pod_get_id(item, &route.available); break;
        case SPA_PARAM_ROUTE_priority: spa_pod_get_int(item, &route.priority); break;
        case SPA_PARAM_ROUTE_props: route.props = parse_volume(item); break;
        }
    }
    if (route.index >= 0 && route.direction <= SPA_DIRECTION_OUTPUT)
        b->media->events->route(b->media->user, b->id, device, current, &route);
}

static void node_info(void *data, const struct pw_node_info *info) {
    struct binding *b = data;
    if (!b || !b->media || !info) return;
    if (info->change_mask & (PW_NODE_CHANGE_MASK_PROPS | PW_NODE_CHANGE_MASK_STATE))
        b->media->events->info(b->media->user, b->id,
            info->change_mask & PW_NODE_CHANGE_MASK_PROPS ? info->props : NULL, info->state);
    if ((info->change_mask & PW_NODE_CHANGE_MASK_PARAMS) && (info->n_params == 0 || info->params)) {
        for (uint32_t i = 0; i < info->n_params; ++i) {
            const struct spa_param_info *p = &info->params[i];
            if (!(p->flags & SPA_PARAM_INFO_READ)) continue;
            if (p->id == SPA_PARAM_Route)
                b->media->events->route(b->media->user, b->id, false, true, NULL);
            if (p->id == SPA_PARAM_Props || p->id == SPA_PARAM_Route)
                pw_node_enum_params((struct pw_node *)b->proxy, 0, p->id, 0, UINT32_MAX, NULL);
        }
        b->media->enumerate = true;
    }
}

static void node_param(void *data, int seq, uint32_t id, uint32_t index, uint32_t next, const struct spa_pod *pod) {
    (void)seq; (void)index; (void)next;
    struct binding *b = data;
    if (!b || !b->media) return;
    if (id == SPA_PARAM_Props && pod) {
        const struct volume props = parse_volume(pod);
        b->media->events->volume(b->media->user, b->id, &props);
    } else if (id == SPA_PARAM_Route) emit_route(b, false, true, pod);
}

static const struct pw_node_events node_events = {
    .version = PW_VERSION_NODE_EVENTS, .info = node_info, .param = node_param,
};

static void device_info(void *data, const struct pw_device_info *info) {
    struct binding *b = data;
    if (!b || !b->media || !info || !(info->change_mask & PW_DEVICE_CHANGE_MASK_PARAMS)) return;
    if (info->n_params > 0 && !info->params) return;
    for (uint32_t i = 0; i < info->n_params; ++i) {
        const struct spa_param_info *p = &info->params[i];
        if (!(p->flags & SPA_PARAM_INFO_READ)) continue;
        if (p->id == SPA_PARAM_Route) {
            b->media->events->route(b->media->user, b->id, true, true, NULL);
            pw_device_enum_params((struct pw_device *)b->proxy, 0, p->id, 0, UINT32_MAX, NULL);
        }
    }
    b->media->enumerate = true;
}

static void device_param(void *data, int seq, uint32_t id, uint32_t index, uint32_t next, const struct spa_pod *pod) {
    (void)seq; (void)index; (void)next;
    if (data && id == SPA_PARAM_Route) emit_route(data, true, true, pod);
}

static const struct pw_device_events device_events = {
    .version = PW_VERSION_DEVICE_EVENTS, .info = device_info, .param = device_param,
};

static void client_info(void *data, const struct pw_client_info *info) {
    struct binding *b = data;
    if (!b || !b->media || !info) return;
    if (info->change_mask & PW_CLIENT_CHANGE_MASK_PROPS)
        b->media->events->info(b->media->user, b->id, info->props, 0);
}

static const struct pw_client_events client_events = { .version = PW_VERSION_CLIENT_EVENTS, .info = client_info };

static int property(void *data, uint32_t subject, const char *key, const char *type, const char *val) {
    (void)type;
    struct binding *b = data;
    if (!b || !b->media) return 0;
    b->media->events->property(b->media->user, subject, key, val);
    return 0;
}

static const struct pw_metadata_events metadata_events = { .version = PW_VERSION_METADATA_EVENTS, .property = property };

static void unbind(struct binding *b) {
    if ((struct pw_metadata *)b->proxy == b->media->metadata) b->media->metadata = NULL;
    spa_list_remove(&b->link);
    spa_hook_remove(&b->listener);
    pw_proxy_destroy(b->proxy);
}

static struct binding *binding(struct media *m, uint32_t id) {
    struct binding *b;
    spa_list_for_each(b, &m->bindings, link)
        if (b->id == id) return b;
    return NULL;
}

static void global(void *data, uint32_t id, uint32_t permissions, const char *type, uint32_t version, const struct spa_dict *props) {
    (void)permissions;
    struct media *m = data;
    if (!m || !type) return;
    const void *callbacks = NULL;
    uint32_t supported = 0;
    const char *kind = NULL;
    if (strcmp(type, PW_TYPE_INTERFACE_Node) == 0) {
        const char *class = props ? spa_dict_lookup(props, PW_KEY_MEDIA_CLASS) : NULL;
        if (class && (g_str_has_suffix(class, "/Internal") ||
            (!g_str_has_prefix(class, "Audio/Sink") && !g_str_has_prefix(class, "Audio/Source") &&
             strcmp(class, "Stream/Output/Audio") != 0 && strcmp(class, "Stream/Input/Audio") != 0 &&
             strstr(class, "Video") == NULL))) return;
        kind = "Node";
        callbacks = &node_events;
        supported = PW_VERSION_NODE;
    } else if (strcmp(type, PW_TYPE_INTERFACE_Device) == 0) {
        kind = "Device";
        callbacks = &device_events;
        supported = PW_VERSION_DEVICE;
    } else if (strcmp(type, PW_TYPE_INTERFACE_Client) == 0) {
        kind = "Client";
        callbacks = &client_events;
        supported = PW_VERSION_CLIENT;
    } else if (strcmp(type, PW_TYPE_INTERFACE_Link) == 0) {
        kind = "Link";
    } else if (strcmp(type, PW_TYPE_INTERFACE_Metadata) == 0 && !m->metadata && props) {
        const char *name = spa_dict_lookup(props, PW_KEY_METADATA_NAME);
        if (name && strcmp(name, "default") == 0) {
            kind = "Metadata";
            callbacks = &metadata_events;
            supported = PW_VERSION_METADATA;
        }
    }
    if (!kind) return;
    m->events->global(m->user, id, kind, props);
    if (!callbacks) return;
    struct binding *existing = binding(m, id);
    if (existing) unbind(existing);
    struct pw_proxy *proxy = pw_registry_bind(m->registry, id, type, SPA_MIN(version, supported), sizeof(struct binding));
    if (!proxy) return;
    struct binding *b = pw_proxy_get_user_data(proxy);
    b->id = id;
    b->media = m;
    b->proxy = proxy;
    b->is_node = callbacks == &node_events;
    spa_list_append(&m->bindings, &b->link);
    if (callbacks == &metadata_events) m->metadata = (struct pw_metadata *)proxy;
    pw_proxy_add_object_listener(proxy, &b->listener, callbacks, b);
    m->enumerate = true;
}

static void removed(void *data, uint32_t id) {
    struct media *m = data;
    if (!m) return;
    struct binding *b = binding(m, id);
    if (b) unbind(b);
    m->events->removed(m->user, id);
}

static const struct pw_registry_events registry_events = {
    .version = PW_VERSION_REGISTRY_EVENTS, .global = global, .global_remove = removed,
};

static void core_done(void *data, uint32_t id, int seq) {
    struct media *m = data;
    if (!m || id != PW_ID_CORE || seq != m->sync || m->synced) return;
    if (m->enumerate) {
        m->enumerate = false;
        m->sync = pw_core_sync(m->core, PW_ID_CORE, 0);
    } else {
        m->synced = true;
        m->events->ready(m->user);
    }
}

static void core_error(void *data, uint32_t id, int seq, int result, const char *message) {
    (void)seq;
    struct media *m = data;
    if (!m) return;
    m->events->error(m->user, id, result, message);
}

static void core_info(void *data, const struct pw_core_info *info) {
    struct media *m = data;
    if (!m || !info) return;
    unsigned int major, minor;
    m->passive_follow = info->version && sscanf(info->version, "%u.%u", &major, &minor) == 2 &&
        (major > 1 || (major == 1 && minor >= 7));
}

static const struct pw_core_events core_events = {
    .version = PW_VERSION_CORE_EVENTS, .info = core_info, .done = core_done, .error = core_error,
};

void nt_media_free(struct media *m) {
    if (!m) return;
    struct binding *b, *next;
    spa_list_for_each_safe(b, next, &m->bindings, link) unbind(b);
    if (m->registry) {
        spa_hook_remove(&m->registry_listener);
        pw_proxy_destroy((struct pw_proxy *)m->registry);
    }
    if (m->core) {
        spa_hook_remove(&m->core_listener);
        pw_core_disconnect(m->core);
    }
    if (m->context) pw_context_destroy(m->context);
    if (m->loop) pw_main_loop_destroy(m->loop);
    free(m);
}

struct media *nt_media_new(const struct events *events, void *user, int *error) {
    if (!events || !error) {
        if (error) *error = -EINVAL;
        return NULL;
    }
    pw_init(NULL, NULL);
    struct media *m = calloc(1, sizeof(*m));
    if (!m) { *error = -ENOMEM; return NULL; }
    spa_list_init(&m->bindings);
    m->events = events;
    m->user = user;
    m->loop = pw_main_loop_new(NULL);
    if (m->loop) m->context = pw_context_new(pw_main_loop_get_loop(m->loop), pw_properties_new("module.rt", "false", NULL), 0);
    if (m->context) m->core = pw_context_connect(m->context, NULL, 0);
    if (m->core) {
        pw_core_add_listener(m->core, &m->core_listener, &core_events, m);
        m->registry = pw_core_get_registry(m->core, PW_VERSION_REGISTRY, 0);
        if (m->registry) {
            pw_registry_add_listener(m->registry, &m->registry_listener, &registry_events, m);
            m->sync = pw_core_sync(m->core, PW_ID_CORE, 0);
            if (m->sync >= 0) return m;
            errno = -m->sync;
        }
    }
    *error = errno ? -errno : -EIO;
    nt_media_free(m);
    return NULL;
}

int nt_media_fd(struct media *m) {
    if (!m || !m->loop) return -EINVAL;
    return pw_loop_get_fd(pw_main_loop_get_loop(m->loop));
}
int nt_media_dispatch(struct media *m) {
    if (!m || !m->loop) return -EINVAL;
    struct pw_loop *loop = pw_main_loop_get_loop(m->loop);
    pw_loop_enter(loop);
    int result = pw_loop_iterate(loop, 0);
    pw_loop_leave(loop);
    return result;
}

int nt_media_property(struct media *m, uint32_t id, const char *key, const char *type, const char *val) {
    if (!m || !key) return -EINVAL;
    return m->metadata ? pw_metadata_set_property(m->metadata, id, key, type, val) : -ENOTCONN;
}

int nt_media_build_mixer_props_pod(void *buffer, uint32_t size, uint32_t channels, const struct volume *value) {
    if (!buffer || !SPA_IS_ALIGNED(buffer, SPA_POD_ALIGN) || !value) return -EINVAL;
    if ((value->present & 1) && (channels < 1 || channels > SPA_AUDIO_MAX_CHANNELS ||
        !isfinite(value->volume) || value->volume < 0.0f)) return -EINVAL;

    struct spa_pod_builder builder = SPA_POD_BUILDER_INIT(buffer, size);
    struct spa_pod_frame frame;
    if (spa_pod_builder_push_object(&builder, &frame, SPA_TYPE_OBJECT_Props, SPA_PARAM_Props) < 0)
        return -ENOMEM;
    if (value->present & 1) {
        float gains[SPA_AUDIO_MAX_CHANNELS];
        for (uint32_t i = 0; i < channels; ++i) gains[i] = value->volume;
        if (spa_pod_builder_prop(&builder, SPA_PROP_channelVolumes, 0) < 0 ||
            spa_pod_builder_array(&builder, (uint32_t)sizeof(float), SPA_TYPE_Float, channels, gains) < 0)
            return -ENOMEM;
    }
    if (value->present & 2) {
        if (spa_pod_builder_prop(&builder, SPA_PROP_mute, 0) < 0 ||
            spa_pod_builder_bool(&builder, value->mute) < 0) return -ENOMEM;
    }
    if (value->present & 4) {
        if (spa_pod_builder_prop(&builder, SPA_PROP_monitorMute, 0) < 0 ||
            spa_pod_builder_bool(&builder, value->monitor) < 0) return -ENOMEM;
    }
    const struct spa_pod *pod = spa_pod_builder_pop(&builder, &frame);
    return pod ? (int)SPA_POD_SIZE(pod) : -ENOMEM;
}

int nt_media_mixer_props(struct media *m, uint32_t id, uint32_t channels, const struct volume *value) {
    if (!m) return -EINVAL;
    _Alignas(SPA_POD_ALIGN) uint8_t buffer[2048];
    int size = nt_media_build_mixer_props_pod(buffer, sizeof(buffer), channels, value);
    if (size < 0) return size;
    struct binding *b = binding(m, id);
    if (!b || !b->is_node) return -ENOENT;
    return pw_node_set_param((struct pw_node *)b->proxy, SPA_PARAM_Props, 0, (const struct spa_pod *)buffer);
}

struct stream_events {
    void (*state)(void *, int32_t);
    void (*capture)(void *, const float *, uint32_t, uint32_t, uint32_t);
    uint32_t (*play)(void *, float *, uint32_t);
    void (*drained)(void *);
};

struct media_stream {
    struct pw_stream *stream;
    struct spa_hook listener;
    struct stream_events events;
    void *user;
    uint32_t channels;
    uint32_t rate;
    bool input;
    bool ended;
};

static void stream_state(void *data, enum pw_stream_state before, enum pw_stream_state now, const char *error) {
    (void)before; (void)error;
    struct media_stream *s = data;
    if (!s || !s->events.state) return;
    s->events.state(s->user, now);
}

static void stream_drained(void *data) {
    struct media_stream *s = data;
    if (!s || !s->events.drained) return;
    s->events.drained(s->user);
}

static void stream_format(void *data, uint32_t id, const struct spa_pod *param) {
    struct media_stream *s = data;
    if (!s || !s->input || id != SPA_PARAM_Format) return;
    struct spa_audio_info_raw format = {0};
    if (!param || spa_format_audio_raw_parse(param, &format) < 0 || format.format != SPA_AUDIO_FORMAT_F32 ||
        format.rate == 0 || format.channels > SPA_AUDIO_MAX_CHANNELS) {
        s->channels = 0;
        s->rate = 0;
        return;
    }
    s->channels = format.channels;
    s->rate = format.rate;
}

static void stream_process(void *data) {
    struct media_stream *s = data;
    if (!s || !s->stream) return;
    struct pw_buffer *b;
    bool drain = false;
    while ((b = pw_stream_dequeue_buffer(s->stream))) {
        struct spa_data *d = b->buffer && b->buffer->n_datas ? b->buffer->datas : NULL;
        if (s->input) {
            if (d && d->data && d->chunk && d->maxsize && s->events.capture) {
                uint32_t offset = d->chunk->offset % d->maxsize;
                uint32_t size = SPA_MIN(d->chunk->size, d->maxsize - offset);
                const uint8_t *ptr = (const uint8_t *)d->data + offset;
                if (s->channels && s->rate && ((uintptr_t)ptr % sizeof(float)) == 0 && size >= sizeof(float))
                    s->events.capture(s->user, (const float *)ptr, size / sizeof(float), s->channels, s->rate);
            }
        } else {
            if (d && d->data && d->chunk && d->maxsize && s->events.play &&
                (d->type == SPA_DATA_MemPtr || d->type == SPA_DATA_MemFd) &&
                ((d->flags & SPA_DATA_FLAG_WRITABLE) != 0) &&
                s->channels > 0 && s->channels <= SPA_AUDIO_MAX_CHANNELS &&
                ((uintptr_t)d->data % sizeof(float)) == 0) {
                uint32_t frames = d->maxsize / sizeof(float) / s->channels;
                if (b->requested) frames = SPA_MIN(frames, b->requested);
                uint32_t max_samples = frames * s->channels;
                uint32_t samples = (s->ended || max_samples == 0) ? 0 : s->events.play(s->user, d->data, max_samples);
                if (samples > max_samples) samples = max_samples;
                samples -= samples % s->channels;
                d->chunk->offset = 0;
                d->chunk->stride = s->channels * sizeof(float);
                d->chunk->size = samples * sizeof(float);
                b->size = samples / s->channels;
                if (!s->ended && samples < max_samples) drain = s->ended = true;
            } else {
                if (d && d->chunk) {
                    d->chunk->offset = 0;
                    d->chunk->size = 0;
                }
                b->size = 0;
            }
        }
        pw_stream_queue_buffer(s->stream, b);
        if (!s->input) break;
    }
    if (drain) pw_stream_flush(s->stream, true);
}

static const struct pw_stream_events stream_events = {
    .version = PW_VERSION_STREAM_EVENTS, .state_changed = stream_state, .param_changed = stream_format,
    .process = stream_process, .drained = stream_drained,
};

void nt_stream_free(struct media_stream *s) {
    if (!s) return;
    if (s->stream) {
        spa_hook_remove(&s->listener);
        pw_stream_destroy(s->stream);
    }
    free(s);
}

int nt_media_build_audio_raw_format_pod(void *buffer, uint32_t size, uint32_t rate, uint32_t channels) {
    if (!buffer || !SPA_IS_ALIGNED(buffer, SPA_POD_ALIGN) || rate > INT32_MAX ||
        channels > SPA_AUDIO_MAX_CHANNELS) return -EINVAL;

    struct spa_pod_builder builder = SPA_POD_BUILDER_INIT(buffer, size);
    struct spa_pod_frame frame;
    if (spa_pod_builder_push_object(&builder, &frame, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat) < 0 ||
        spa_pod_builder_prop(&builder, SPA_FORMAT_mediaType, 0) < 0 ||
        spa_pod_builder_id(&builder, SPA_MEDIA_TYPE_audio) < 0 ||
        spa_pod_builder_prop(&builder, SPA_FORMAT_mediaSubtype, 0) < 0 ||
        spa_pod_builder_id(&builder, SPA_MEDIA_SUBTYPE_raw) < 0 ||
        spa_pod_builder_prop(&builder, SPA_FORMAT_AUDIO_format, 0) < 0 ||
        spa_pod_builder_id(&builder, SPA_AUDIO_FORMAT_F32) < 0) return -ENOMEM;
    if (rate != 0) {
        if (spa_pod_builder_prop(&builder, SPA_FORMAT_AUDIO_rate, 0) < 0 ||
            spa_pod_builder_int(&builder, (int32_t)rate) < 0) return -ENOMEM;
    }
    if (channels != 0) {
        if (spa_pod_builder_prop(&builder, SPA_FORMAT_AUDIO_channels, 0) < 0 ||
            spa_pod_builder_int(&builder, (int32_t)channels) < 0) return -ENOMEM;
    }
    if (channels == 1 || channels == 2) {
        const uint32_t positions[] = {
            channels == 1 ? SPA_AUDIO_CHANNEL_MONO : SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR
        };
        if (spa_pod_builder_prop(&builder, SPA_FORMAT_AUDIO_position, 0) < 0 ||
            spa_pod_builder_array(&builder, (uint32_t)sizeof(uint32_t), SPA_TYPE_Id, channels, positions) < 0)
            return -ENOMEM;
    }
    const struct spa_pod *pod = spa_pod_builder_pop(&builder, &frame);
    return pod ? (int)SPA_POD_SIZE(pod) : -ENOMEM;
}

struct media_stream *nt_stream_new(struct media *m, const struct stream_events *events, void *user,
    bool input, const char *name, const char *target, uint32_t rate, uint32_t channels, int *error) {
    if (!m || !m->core || !events || !name || !error || (!input && (channels == 0 || rate == 0))) {
        if (error) *error = -EINVAL;
        return NULL;
    }
    _Alignas(SPA_POD_ALIGN) uint8_t buffer[1024];
    *error = nt_media_build_audio_raw_format_pod(buffer, sizeof(buffer), rate, channels);
    if (*error < 0) return NULL;
    const struct spa_pod *param = (const struct spa_pod *)buffer;
    struct media_stream *s = calloc(1, sizeof(*s));
    if (!s) { *error = -ENOMEM; return NULL; }
    s->input = input;
    s->events = *events;
    s->user = user;
    s->channels = channels;
    struct pw_properties *props = pw_properties_new(PW_KEY_MEDIA_TYPE, "Audio", PW_KEY_APP_NAME,
        input ? "Kaze Shell Spectrum" : "Kaze Shell", PW_KEY_MEDIA_CATEGORY, input ? "Capture" : "Playback", NULL);
    if (!props) { *error = -ENOMEM; free(s); return NULL; }
    if (input) {
        pw_properties_set(props, PW_KEY_STREAM_MONITOR, "true");
        pw_properties_set(props, PW_KEY_STREAM_CAPTURE_SINK, "true");
        pw_properties_set(props, PW_KEY_TARGET_OBJECT, target);
        pw_properties_set(props, PW_KEY_NODE_PASSIVE, m->passive_follow ? "in-follow" : "true");
    } else {
        pw_properties_set(props, PW_KEY_MEDIA_ROLE, "Notification");
        pw_properties_set(props, PW_KEY_NODE_DONT_RECONNECT, "true");
    }
    s->stream = pw_stream_new(m->core, name, props);
    if (!s->stream) { *error = errno ? -errno : -EIO; free(s); return NULL; }
    pw_stream_add_listener(s->stream, &s->listener, &stream_events, s);
    *error = pw_stream_connect(s->stream, input ? PW_DIRECTION_INPUT : PW_DIRECTION_OUTPUT, PW_ID_ANY,
        PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS, &param, 1);
    if (*error < 0) { nt_stream_free(s); return NULL; }
    return s;
}

struct mixer {
    GMainContext *context;
    WpCore *core;
    WpComponentLoader *loader;
    guint pending;
    WpPlugin *volume;
    WpPlugin *defaults;
    GCancellable *cancel;
    GPollFD *poll;
    gint count;
    gint capacity;
    gint priority;
    guint flags;
    bool prepared;
    void (*changed)(void *, uint32_t);
    void *user;
};

static const char mixer_key[] = "kaze-mixer-pointer";

static void mixer_disconnected(WpCore *core, struct mixer *m) {
    (void)core;
    if (!m) return;
    m->flags |= 4;
}

static void mixer_changed(WpPlugin *plugin, guint id, struct mixer *m) {
    (void)plugin;
    if (m && m->changed) m->changed(m->user, id);
}

static void mixer_activated(GObject *object, GAsyncResult *result, gpointer data) {
    (void)data;
    struct mixer *m = g_object_steal_data(object, mixer_key);
    gboolean ok = wp_object_activate_finish(WP_OBJECT(object), result, NULL);
    if (!m) return;
    m->pending--;
    if (!ok || g_cancellable_is_cancelled(m->cancel)) return;
    wp_core_register_object(m->core, g_object_ref(object));
    if (object == G_OBJECT(m->volume)) {
        g_object_set(object, "scale", 1, NULL);
        m->flags |= 1;
        g_signal_connect(object, "changed", G_CALLBACK(mixer_changed), m);
    } else if (object == G_OBJECT(m->defaults)) {
        m->flags |= 2;
    }
}

static gboolean module_loader(gconstpointer object, gconstpointer type) {
    gpointer candidate = (gpointer)object;
    return WP_IS_COMPONENT_LOADER(candidate) &&
        WP_COMPONENT_LOADER_GET_IFACE(candidate)->supports_type(WP_COMPONENT_LOADER(candidate), type);
}

static void api_loaded(GObject *object, GAsyncResult *result, gpointer data) {
    (void)data;
    struct mixer *m = g_object_get_data(object, mixer_key);
    WpComponentLoader *loader = WP_COMPONENT_LOADER(object);
    g_autoptr(GObject) plugin = WP_COMPONENT_LOADER_GET_IFACE(loader)->load_finish(loader, result, NULL);
    if (!m) return;
    m->pending--;
    if (!WP_IS_PLUGIN(plugin) || g_cancellable_is_cancelled(m->cancel)) return;
    const char *name = wp_plugin_get_name(WP_PLUGIN(plugin));
    WpPlugin **slot;
    if (g_strcmp0(name, "mixer-api") == 0) slot = &m->volume;
    else if (g_strcmp0(name, "default-nodes-api") == 0) slot = &m->defaults;
    else return;
    if (*slot) return;
    *slot = WP_PLUGIN(g_steal_pointer(&plugin));
    g_object_set_data(G_OBJECT(*slot), mixer_key, m);
    m->pending++;
    wp_object_activate(WP_OBJECT(*slot), WP_PLUGIN_FEATURE_ENABLED, m->cancel, mixer_activated, NULL);
}

static void mixer_release(GObject *object) {
    if (!object) return;
    g_object_set_data(object, mixer_key, NULL);
    g_object_unref(object);
}

void nt_mixer_free(struct mixer *m) {
    if (!m) return;
    gboolean acquired = m->context && g_main_context_acquire(m->context);
    if (acquired) g_main_context_push_thread_default(m->context);
    if (m->core) g_signal_handlers_disconnect_by_data(m->core, m);
    if (m->cancel) g_cancellable_cancel(m->cancel);
    WpPlugin *plugins[] = {m->volume, m->defaults};
    for (size_t i = 0; i < G_N_ELEMENTS(plugins); ++i) {
        if (!plugins[i]) continue;
        g_signal_handlers_disconnect_by_data(plugins[i], m);
        if (g_object_get_data(G_OBJECT(plugins[i]), mixer_key))
            wp_object_abort_activation(WP_OBJECT(plugins[i]), "Mixer closed");
    }
    if (m->core) wp_core_disconnect(m->core);
    if (acquired) {
        gint64 deadline = g_get_monotonic_time() + 100 * G_TIME_SPAN_MILLISECOND;
        while (g_get_monotonic_time() < deadline) {
            if (g_main_context_iteration(m->context, FALSE)) continue;
            if (!m->pending) break;
            g_usleep(1000);
        }
    }
    mixer_release(G_OBJECT(m->volume));
    mixer_release(G_OBJECT(m->defaults));
    mixer_release(G_OBJECT(m->loader));
    if (m->core) g_object_unref(m->core);
    if (acquired) {
        g_main_context_pop_thread_default(m->context);
        g_main_context_release(m->context);
    }
    if (m->cancel) g_object_unref(m->cancel);
    if (m->context) g_main_context_unref(m->context);
    g_free(m->poll);
    free(m);
}

struct mixer *nt_mixer_new(void (*changed)(void *, uint32_t), void *user) {
    if (!changed) return NULL;
    wp_init(WP_INIT_PIPEWIRE | WP_INIT_SPA_TYPES);
    struct mixer *m = calloc(1, sizeof(*m));
    if (!m) return NULL;
    m->changed = changed;
    m->user = user;
    m->context = g_main_context_new();
    m->cancel = g_cancellable_new();
    if (!m->context || !m->cancel) { nt_mixer_free(m); return NULL; }
    g_main_context_push_thread_default(m->context);
    m->core = wp_core_new(m->context, NULL, wp_properties_new("module.rt", "false", NULL));
    bool connected = false;
    if (m->core) m->loader = wp_core_find_object(m->core, module_loader, "module");
    if (m->loader) {
        g_object_set_data(G_OBJECT(m->loader), mixer_key, m);
        g_signal_connect(m->core, "disconnected", G_CALLBACK(mixer_disconnected), m);
        connected = wp_core_connect(m->core);
        if (connected) {
            WpComponentLoaderInterface *iface = WP_COMPONENT_LOADER_GET_IFACE(m->loader);
            m->pending = 2;
            iface->load(m->loader, m->core, "libwireplumber-module-mixer-api", "module", NULL, m->cancel, api_loaded, NULL);
            iface->load(m->loader, m->core, "libwireplumber-module-default-nodes-api", "module", NULL, m->cancel, api_loaded, NULL);
        }
    }
    g_main_context_pop_thread_default(m->context);
    if (!connected) { nt_mixer_free(m); return NULL; }
    return m;
}

int nt_mixer_poll(struct mixer *m, const GPollFD **fds, int *timeout) {
    if (!m || !m->context || !fds || !timeout) return -EINVAL;
    if (!g_main_context_acquire(m->context)) return -EBUSY;
    m->prepared = g_main_context_prepare(m->context, &m->priority);
    while ((m->count = g_main_context_query(m->context, m->priority, timeout, m->poll, m->capacity)) > m->capacity) {
        m->capacity = m->count;
        m->poll = g_renew(GPollFD, m->poll, m->capacity);
    }
    if (m->prepared) *timeout = 0;
    *fds = m->poll;
    g_main_context_release(m->context);
    return m->count;
}

uint32_t nt_mixer_dispatch(struct mixer *m, const GPollFD *fds, int count) {
    if (!m || !m->context) return 0;
    if (count < 0 || (count > 0 && !fds) || count != m->count) return m->flags;
    if (!g_main_context_acquire(m->context)) return m->flags;
    g_main_context_push_thread_default(m->context);
    for (int i = 0; i < count; ++i)
        m->poll[i].revents = m->poll[i].fd == fds[i].fd ? fds[i].revents : 0;
    if (g_main_context_check(m->context, m->priority, m->poll, m->count) || m->prepared) g_main_context_dispatch(m->context);
    g_main_context_pop_thread_default(m->context);
    g_main_context_release(m->context);
    return m->flags;
}

bool nt_mixer_read(struct mixer *m, uint32_t id, float *volume, bool *mute) {
    if (!m || !m->volume || !volume || !mute || !(m->flags & 1)) return false;
    GVariant *value = NULL;
    g_signal_emit_by_name(m->volume, "get-volume", id, &value);
    if (!value) return false;
    gdouble gain = 0;
    gboolean muted = FALSE;
    gboolean ok = g_variant_lookup(value, "volume", "d", &gain);
    g_variant_lookup(value, "mute", "b", &muted);
    g_variant_unref(value);
    if (!ok || !isfinite(gain)) return false;
    *volume = (float)gain;
    *mute = muted;
    return true;
}

bool nt_mixer_write(struct mixer *m, uint32_t id, const struct volume *value) {
    if (!m || !m->volume || !value || !(m->flags & 1)) return false;
    if ((value->present & 1) && (!isfinite(value->volume) || value->volume < 0.0f)) return false;
    GVariantBuilder builder;
    g_variant_builder_init(&builder, G_VARIANT_TYPE_VARDICT);
    if (value->present & 1) g_variant_builder_add(&builder, "{sv}", "volume", g_variant_new_double(value->volume));
    if (value->present & 2) g_variant_builder_add(&builder, "{sv}", "mute", g_variant_new_boolean(value->mute));
    GVariant *variant = g_variant_ref_sink(g_variant_builder_end(&builder));
    gboolean ok = FALSE;
    g_signal_emit_by_name(m->volume, "set-volume", id, variant, &ok);
    g_variant_unref(variant);
    g_main_context_wakeup(m->context);
    return ok;
}

bool nt_mixer_default(struct mixer *m, const char *class, const char *name) {
    if (!m || !m->defaults || !class || !name || !(m->flags & 2)) return false;
    gboolean ok = FALSE;
    g_signal_emit_by_name(m->defaults, "set-default-configured-node-name", class, name, &ok);
    g_main_context_wakeup(m->context);
    return ok;
}
