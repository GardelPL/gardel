/*
 * Test-only F64 parsing and deterministic formatting for `gmath/tests`
 * until H.8 adds `NUMBER_TEXT.parse_f64` and `NUMBER_TEXT.f64_to_text`.
 */

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "gardel_ffi.h"

static uint64_t f64_to_bits(double x) {
    uint64_t bits = 0;
    memcpy(&bits, &x, sizeof(bits));
    return bits;
}

static double bits_to_f64(uint64_t bits) {
    double x = 0.0;
    memcpy(&x, &bits, sizeof(x));
    return x;
}

double gmath_test_parse_f64(const uint8_t *ptr, size_t len) {
    char buf[128];
    if (len >= sizeof(buf)) {
        return bits_to_f64(0x7ff8000000000000ULL);
    }
    memcpy(buf, ptr, len);
    buf[len] = '\0';

    if (strcmp(buf, "NaN") == 0) {
        return bits_to_f64(0x7ff8000000000000ULL);
    }
    if (strcmp(buf, "Inf") == 0 || strcmp(buf, "+Inf") == 0) {
        return bits_to_f64(0x7ff0000000000000ULL);
    }
    if (strcmp(buf, "-Inf") == 0) {
        return bits_to_f64(0xfff0000000000000ULL);
    }
    if (strcmp(buf, "-0.0") == 0 || strcmp(buf, "-0") == 0) {
        return bits_to_f64(0x8000000000000000ULL);
    }
    if (len > 2 && buf[0] == '0' && (buf[1] == 'x' || buf[1] == 'X')) {
        uint64_t bits = (uint64_t)strtoull(buf + 2, NULL, 16);
        return bits_to_f64(bits);
    }
    return strtod(buf, NULL);
}

/* Normalize MSVCRT's 3-digit exponents (e+002 -> e+02) so Windows and Linux match byte for byte. */
static void normalize_exp(char *s) {
    char *e = strchr(s, 'e');
    if (e == NULL) {
        e = strchr(s, 'E');
    }
    if (e == NULL) {
        return;
    }
    char *p = e + 1;
    if (*p == '+' || *p == '-') {
        p++;
    }
    if (p[0] == '0' && p[1] >= '0' && p[1] <= '9' && p[2] >= '0' && p[2] <= '9' && p[3] == '\0') {
        p[0] = p[1];
        p[1] = p[2];
        p[2] = '\0';
    }
}

gardel_bytes gmath_test_format_f64(double x) {
    char out[96];
    uint64_t bits = f64_to_bits(x);
    int n = 0;

    if ((bits & 0x7ff0000000000000ULL) == 0x7ff0000000000000ULL
        && (bits & 0x000fffffffffffffULL) != 0ULL) {
        n = snprintf(out, sizeof(out), "NaN");
    } else if (bits == 0x7ff0000000000000ULL) {
        n = snprintf(out, sizeof(out), "Inf");
    } else if (bits == 0xfff0000000000000ULL) {
        n = snprintf(out, sizeof(out), "-Inf");
    } else if (bits == 0x0000000000000000ULL) {
        n = snprintf(out, sizeof(out), "0 (0x0000000000000000)");
    } else if (bits == 0x8000000000000000ULL) {
        n = snprintf(out, sizeof(out), "-0 (0x8000000000000000)");
    } else {
        char num[64];
        snprintf(num, sizeof(num), "%.15g", x);
        normalize_exp(num);
        n = snprintf(out, sizeof(out), "%s (0x%016llx)", num, (unsigned long long)bits);
    }

    if (n < 0) {
        n = 0;
    }
    gardel_bytes b = gardel_ffi_bytes_new((size_t)n);
    if (n > 0) {
        memcpy(b.data, out, (size_t)n);
    }
    return b;
}
