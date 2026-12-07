// Copyright 2026 The Gardel Authors. All rights reserved.
// Use of this source code is governed by a BSD-style
// license that can be found in the LICENSE file.

//! In-process native services for the reactive host (Phase G.6b, spec §11.6, G-D7).
//!
//! Each service declared in `[native.services]` runs on one dedicated helper thread,
//! started lazily on its first `Native(tag, service, request)` command, serving its
//! queued requests in FIFO order. Replies arrive as `NativeReply(tag, res)` events
//! on the existing answer queue.

use std::fmt::Write as _;

/// Generates the C runtime support for `COMMAND.Native` and `EVENT.NativeReply`.
///
/// When `services` is empty, emits only the lightweight stub that handles scripted/replay
/// traces and returns `Error(OsError(2))` (unknown service) or `Error(OsError(125))`
/// (stopping) in live mode, without referencing `gardel_bytes` or spawning any threads.
pub(crate) fn native_runtime(services: &[(String, String)]) -> String {
    if services.is_empty() {
        return r#"/* Native commands (spec 11.6, Phase G.6b): no services declared in this build. */
static bool gardel_native_stopping = false;
static void gardel_host_native(uint64_t tag, GardelString service, GardelBytes req) {
    if (gardel_host_script) {
        fprintf(stderr, "native: %llu ", (unsigned long long)tag);
        gardel_trace_text(service.data, service.len);
        fprintf(stderr, " ");
        gardel_trace_bytes(req);
        fprintf(stderr, "\n");
        return;
    }
    struct gardel_answer* a = gardel_answer_new(GARDEL_HOST_NATIVE_REPLY);
    a->ev.tag = tag;
    a->ev.ok = false;
    a->ev.err = gardel_native_stopping ? 125 : 2;
    gardel_loop_answered = true;
    gardel_answer_post(a);
}
static void gardel_native_finish(void) {}
"#
        .to_string();
    }

    let mut table = String::new();
    for (name, sym) in services {
        let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(
            table,
            "    {{ \"{escaped}\", {sym}, false, false, false, NULL, NULL, GARDEL_NATIVE_SYNC_INIT }},"
        );
    }

    format!(
        r#"/* Native services (spec 11.6, Phase G.6b): one helper thread per declared service,
   started on first request, serving queued requests in FIFO order. */
typedef int32_t (*gardel_native_fn)(const uint8_t*, size_t, gardel_bytes*);
struct gardel_native_req {{
    uint64_t tag;
    uint8_t* data;
    size_t len;
    struct gardel_native_req* next;
}};
#ifdef _WIN32
#define GARDEL_NATIVE_SYNC_FIELDS void* lock; void* cv; void* done_cv;
#define GARDEL_NATIVE_SYNC_INIT NULL, NULL, NULL
#else
#define GARDEL_NATIVE_SYNC_FIELDS pthread_mutex_t lock; pthread_cond_t cv; pthread_cond_t done_cv;
#define GARDEL_NATIVE_SYNC_INIT PTHREAD_MUTEX_INITIALIZER, PTHREAD_COND_INITIALIZER, PTHREAD_COND_INITIALIZER
#endif
struct gardel_native_service {{
    const char* name;
    gardel_native_fn fn;
    bool started;
    bool stopping;
    bool exited;
    struct gardel_native_req* head;
    struct gardel_native_req** tail;
    GARDEL_NATIVE_SYNC_FIELDS
}};
static struct gardel_native_service gardel_native_services[] = {{
{table}}};
#define GARDEL_NATIVE_SERVICE_COUNT (sizeof gardel_native_services / sizeof gardel_native_services[0])
static bool gardel_native_stopping = false;

static void gardel_native_lock(struct gardel_native_service* s) {{
#ifdef _WIN32
    AcquireSRWLockExclusive(&s->lock);
#else
    pthread_mutex_lock(&s->lock);
#endif
}}
static void gardel_native_unlock(struct gardel_native_service* s) {{
#ifdef _WIN32
    ReleaseSRWLockExclusive(&s->lock);
#else
    pthread_mutex_unlock(&s->lock);
#endif
}}
static void gardel_native_wait(struct gardel_native_service* s) {{
#ifdef _WIN32
    SleepConditionVariableSRW(&s->cv, &s->lock, 0xFFFFFFFFu, 0);
#else
    pthread_cond_wait(&s->cv, &s->lock);
#endif
}}
static void gardel_native_signal(struct gardel_native_service* s) {{
#ifdef _WIN32
    WakeConditionVariable(&s->cv);
#else
    pthread_cond_signal(&s->cv);
#endif
}}
static void gardel_native_signal_done(struct gardel_native_service* s) {{
#ifdef _WIN32
    WakeConditionVariable(&s->done_cv);
#else
    pthread_cond_signal(&s->done_cv);
#endif
}}
static void gardel_native_wait_done(struct gardel_native_service* s, uint64_t ms) {{
#ifdef _WIN32
    SleepConditionVariableSRW(&s->done_cv, &s->lock, ms > 0x7FFFFFFFu ? 0x7FFFFFFFu : (unsigned long)ms, 0);
#else
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    ts.tv_sec += (time_t)(ms / 1000u);
    ts.tv_nsec += (long)(ms % 1000u) * 1000000L;
    if (ts.tv_nsec >= 1000000000L) {{
        ts.tv_sec += 1;
        ts.tv_nsec -= 1000000000L;
    }}
    pthread_cond_timedwait(&s->done_cv, &s->lock, &ts);
#endif
}}

static void gardel_native_worker(void* arg) {{
    struct gardel_native_service* s = (struct gardel_native_service*)arg;
    for (;;) {{
        gardel_native_lock(s);
        while (!s->head && !s->stopping) {{
            gardel_native_wait(s);
        }}
        if (s->stopping) {{
            struct gardel_native_req* q = s->head;
            s->head = NULL;
            s->tail = &s->head;
            s->exited = true;
            gardel_native_signal_done(s);
            gardel_native_unlock(s);
            while (q) {{
                struct gardel_native_req* nxt = q->next;
                free(q->data);
                free(q);
                q = nxt;
            }}
            return;
        }}
        struct gardel_native_req* req = s->head;
        s->head = req->next;
        if (!s->head) s->tail = &s->head;
        gardel_native_unlock(s);

        gardel_bytes reply = {{ NULL, 0, NULL }};
        int32_t st = s->fn(req->data, req->len, &reply);
        free(req->data);
        uint64_t tag = req->tag;
        free(req);

        struct gardel_answer* a = gardel_answer_new(GARDEL_HOST_NATIVE_REPLY);
        a->ev.tag = tag;
        if (st == 0) {{
            a->ev.ok = true;
            a->ev.data = (GardelBytes){{ reply.data, (uint64_t)reply.len, reply.owner }};
        }} else {{
            a->ev.ok = false;
            a->ev.err = (int64_t)st;
        }}
        gardel_answer_post(a);
    }}
}}

static struct gardel_native_service* gardel_native_find(GardelString name) {{
    for (size_t i = 0; i < GARDEL_NATIVE_SERVICE_COUNT; i++) {{
        size_t n = strlen(gardel_native_services[i].name);
        if ((uint64_t)n == name.len && (n == 0 || memcmp(gardel_native_services[i].name, name.data, n) == 0)) {{
            return &gardel_native_services[i];
        }}
    }}
    return NULL;
}}

static void gardel_host_native(uint64_t tag, GardelString service, GardelBytes req) {{
    if (gardel_host_script) {{
        fprintf(stderr, "native: %llu ", (unsigned long long)tag);
        gardel_trace_text(service.data, service.len);
        fprintf(stderr, " ");
        gardel_trace_bytes(req);
        fprintf(stderr, "\n");
        return;
    }}
    if (gardel_native_stopping) {{
        struct gardel_answer* a = gardel_answer_new(GARDEL_HOST_NATIVE_REPLY);
        a->ev.tag = tag;
        a->ev.ok = false;
        a->ev.err = 125;
        gardel_loop_answered = true;
        gardel_answer_post(a);
        return;
    }}
    struct gardel_native_service* s = gardel_native_find(service);
    if (!s) {{
        struct gardel_answer* a = gardel_answer_new(GARDEL_HOST_NATIVE_REPLY);
        a->ev.tag = tag;
        a->ev.ok = false;
        a->ev.err = 2;
        gardel_loop_answered = true;
        gardel_answer_post(a);
        return;
    }}
    struct gardel_native_req* node = (struct gardel_native_req*)malloc(sizeof *node);
    if (!node) gardel_out_of_memory();
    node->tag = tag;
    node->len = (size_t)req.len;
    node->data = (uint8_t*)malloc(node->len ? node->len : 1u);
    if (!node->data) gardel_out_of_memory();
    if (node->len) memcpy(node->data, req.data, node->len);
    node->next = NULL;

    gardel_native_lock(s);
    if (!s->tail) s->tail = &s->head;
    *s->tail = node;
    s->tail = &node->next;
    bool start_now = !s->started;
    if (start_now) s->started = true;
    gardel_native_signal(s);
    gardel_native_unlock(s);
    if (start_now) gardel_thread_run(gardel_native_worker, s);
}}

/* After Stop: drop unstarted queued requests and wait at most GARDEL_NET_EXIT_MS (1 s)
   for any in-flight native service calls to finish. */
static void gardel_native_finish(void) {{
    gardel_native_stopping = true;
    for (size_t i = 0; i < GARDEL_NATIVE_SERVICE_COUNT; i++) {{
        struct gardel_native_service* s = &gardel_native_services[i];
        gardel_native_lock(s);
        bool was_started = s->started;
        s->stopping = true;
        struct gardel_native_req* q = s->head;
        s->head = NULL;
        s->tail = &s->head;
        if (was_started) gardel_native_signal(s);
        gardel_native_unlock(s);
        while (q) {{
            struct gardel_native_req* nxt = q->next;
            free(q->data);
            free(q);
            q = nxt;
        }}
    }}
    uint64_t deadline = gardel_host_now_ms() + GARDEL_NET_EXIT_MS;
    for (size_t i = 0; i < GARDEL_NATIVE_SERVICE_COUNT; i++) {{
        struct gardel_native_service* s = &gardel_native_services[i];
        gardel_native_lock(s);
        while (s->started && !s->exited) {{
            uint64_t now = gardel_host_now_ms();
            if (now >= deadline) break;
            gardel_native_wait_done(s, deadline - now);
        }}
        gardel_native_unlock(s);
    }}
}}
"#
    )
}
