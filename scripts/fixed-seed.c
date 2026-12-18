/*
 * For comparing the C game with the port on a terminal: both read their random
 * seeds from the file that NETHACK_SEED_FILE names instead of the system's
 * source. Loaded with DYLD_INSERT_LIBRARIES (macOS) or LD_PRELOAD (Linux) by
 * scripts/compare-tty.py.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *
seed_file(const char *path)
{
    const char *file = getenv("NETHACK_SEED_FILE");

    if (file && path
        && (!strcmp(path, "/dev/random") || !strcmp(path, "/dev/urandom")))
        return file;
    return path;
}

#ifdef __APPLE__
#define DYLD_INTERPOSE(replacement, replacee)                               \
    __attribute__((used)) static struct {                                   \
        const void *r;                                                      \
        const void *e;                                                      \
    } interpose_##replacee __attribute__((section("__DATA,__interpose"))) = \
        { (const void *) (unsigned long) &replacement,                      \
          (const void *) (unsigned long) &replacee };

static FILE *
seeded_fopen(const char *path, const char *mode)
{
    return fopen(seed_file(path), mode);
}

static int
seeded_open(const char *path, int flags, ...)
{
    va_list arguments;
    int mode = 0;

    if (flags & O_CREAT) {
        va_start(arguments, flags);
        mode = va_arg(arguments, int);
        va_end(arguments);
    }
    return open(seed_file(path), flags, mode);
}

DYLD_INTERPOSE(seeded_fopen, fopen)
DYLD_INTERPOSE(seeded_open, open)
#else
FILE *
fopen(const char *path, const char *mode)
{
    FILE *(*real)(const char *, const char *) =
        (FILE *(*)(const char *, const char *)) dlsym(RTLD_NEXT, "fopen");

    return real(seed_file(path), mode);
}

int
open(const char *path, int flags, ...)
{
    int (*real)(const char *, int, ...) =
        (int (*)(const char *, int, ...)) dlsym(RTLD_NEXT, "open");
    va_list arguments;
    int mode = 0;

    if (flags & O_CREAT) {
        va_start(arguments, flags);
        mode = va_arg(arguments, int);
        va_end(arguments);
    }
    return real(seed_file(path), flags, mode);
}

int
open64(const char *path, int flags, ...)
{
    int (*real)(const char *, int, ...) =
        (int (*)(const char *, int, ...)) dlsym(RTLD_NEXT, "open64");
    va_list arguments;
    int mode = 0;

    if (flags & O_CREAT) {
        va_start(arguments, flags);
        mode = va_arg(arguments, int);
        va_end(arguments);
    }
    return real(seed_file(path), flags, mode);
}
#endif
