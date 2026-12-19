/* A C caller of json_check (Task G.9). Built against either library:

     gcc -I../../build caller.c ../../build/json_check.dll -o caller        (Windows)
     gcc -I../../build caller.c -L../../build -ljson_check -o caller        (Linux; LD_LIBRARY_PATH)
     gcc -I../../build caller.c ../../build/libjson_check.a -o caller       (static)

   `caller` reads JSON on standard input and prints it canonically. `caller --self-test`
   checks each status and calls from 8 threads at once, and prints "ok". */
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "json_check.h"

static int canonical_is(const char *in, const char *want) {
    json_check_bytes out;
    if (json_check_canonical((const uint8_t *)in, strlen(in), &out) != 0) return 0;
    int same = out.len == strlen(want) && memcmp(out.data, want, out.len) == 0;
    json_check_free(out.data);
    return same;
}

static void *worker(void *arg) {
    intptr_t id = (intptr_t)arg;
    char in[64], want[64];
    for (int k = 0; k < 2000; k++) {
        snprintf(in, sizeof in, "{ \"z\": %d, \"a\": [%d, true] }", k, (int)id);
        snprintf(want, sizeof want, "{\"a\":[%d,true],\"z\":%d}", (int)id, k);
        if (!canonical_is(in, want)) return (void *)1;
    }
    return NULL;
}

static int fails = 0;
#define CHECK(c) do { if (!(c)) { printf("FAIL line %d: %s\n", __LINE__, #c); fails++; } } while (0)

static int self_test(void) {
    uint8_t ok = 9;
    const char *good = "{\"b\": 1, \"a\": [true, null]}";
    CHECK(json_check_valid((const uint8_t *)good, strlen(good), &ok) == 0 && ok == 1);
    CHECK(json_check_valid((const uint8_t *)"{\"a\":}", 6, &ok) == 0 && ok == 0);
    CHECK(json_check_valid(NULL, 0, &ok) == 0 && ok == 0);
    CHECK(canonical_is(good, "{\"a\":[true,null],\"b\":1}"));
    CHECK(canonical_is("[1, 2", ""));
    /* Past JSON.parse's bound the call is refused, and the failure names the clause. */
    size_t big = 4194305;
    uint8_t *huge = malloc(big);
    memset(huge, ' ', big);
    json_check_bytes out = { NULL, 0 };
    CHECK(json_check_canonical(huge, big, &out) == 1 && out.data == NULL);
    CHECK(strcmp(json_check_failure(), "JSON_CHECK.canonical.small") == 0);
    CHECK(json_check_valid(huge, big, &ok) == 0 && ok == 0);
    free(huge);
    CHECK(json_check_canonical(NULL, 3, &out) == 2);
    CHECK(json_check_valid((const uint8_t *)"1", 1, NULL) == 2);

    pthread_t t[8];
    for (intptr_t i = 0; i < 8; i++) pthread_create(&t[i], NULL, worker, (void *)i);
    for (int i = 0; i < 8; i++) {
        void *r = NULL;
        pthread_join(t[i], &r);
        CHECK(r == NULL);
    }
    printf(fails ? "FAILED %d\n" : "ok\n", fails);
    return fails != 0;
}

int main(int argc, char **argv) {
    if (argc > 1 && strcmp(argv[1], "--self-test") == 0) return self_test();
    size_t cap = 1 << 16, len = 0, n;
    uint8_t *buf = malloc(cap);
    while (buf && (n = fread(buf + len, 1, cap - len, stdin)) > 0) {
        len += n;
        if (len == cap) buf = realloc(buf, cap *= 2);
    }
    if (!buf) return 3;
    json_check_bytes out;
    int32_t st = json_check_canonical(buf, len, &out);
    free(buf);
    if (st == 1) {
        fprintf(stderr, "refused: %s\n", json_check_failure());
        return 2;
    }
    if (st != 0 || out.len == 0) {
        if (st == 0) json_check_free(out.data);
        fprintf(stderr, "not JSON\n");
        return 1;
    }
    fwrite(out.data, 1, out.len, stdout);
    putchar('\n');
    json_check_free(out.data);
    return 0;
}
