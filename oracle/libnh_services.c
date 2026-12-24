/*
 * Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
 * from 2026. This file is derived from unixmain.c. The Git history records
 * each change and its date.
 *
 * Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
 * Copyright (c) Robert Patrick Rankin, 2011.
 * NetHack may be freely redistributed.  See license for details.
 */

/* Unix services that the stable libnhmain.c omits. The oracle build adds
   this object to libnh.a, so every libnh user (the shim and the Rust oracle
   tests) links the same definitions.

   This file is compiled without libnh's Makefile CFLAGS, so NHUUID is
   undefined here even where libnh defines it (macOS): get_nhuuid() leaves
   svn.nhuuid empty. Oracle saves and bones therefore carry an empty UUID,
   unlike the tty reference build; see compatibility-baseline.md. */

#include "hack.h"

#include <string.h>
#include <unistd.h>

#if defined(MACOS) && defined(NHUUID)
extern void get_macos_uuid(char *);
#endif

boolean
whoami(void)
{
    if (!*svp.plname) {
        const char *s = nh_getenv("USER");

        if (!s || !*s)
            s = nh_getenv("LOGNAME");
        if (!s || !*s)
            s = getlogin();
        if (s && *s) {
            (void) strncpy(svp.plname, s, sizeof svp.plname - 1);
            if (strchr(svp.plname, '-'))
                return TRUE;
        }
    }
    return FALSE;
}

void
get_nhuuid(void)
{
#if defined(NHUUID)
    char struuid[NHUUIDSZ] = { 0 };

    if (svn.nhuuid[0])
        return;
#if defined(MACOS)
    get_macos_uuid(struuid);
#elif defined(LINUX)
    uuid_t binuuid;
    uuid_generate_random(binuuid);
    uuid_unparse(binuuid, struuid);
#endif
    if (struuid[0])
        Snprintf(svn.nhuuid, sizeof svn.nhuuid, "%s", struuid);
#endif
}

void
free_nhuuid(void)
{
    size_t i;

    for (i = 0; i < sizeof svn.nhuuid; i++)
        svn.nhuuid[i] = 0;
}
