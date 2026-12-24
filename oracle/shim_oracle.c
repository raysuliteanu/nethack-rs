/*
 * Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
 * from 2026. This file is derived from winshim.c. The Git history records each
 * change and its date.
 *
 * Copyright (c) Adam Powers, 2020
 * NetHack may be freely redistributed.  See license for details.
 */

#include "hack.h"
#include "func_tab.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern int nhmain(int, char **);
/* oracle patch 0005: the clock getnow() and u_init() use when nonzero. */
extern time_t nhrs_fixed_now;
/* Of mondata_macros.c. */
extern void nhrs_set_dumplogfile(const char *);
extern void nhrs_set_livelog(long);
/* Keep in sync with nethack_verification::oracle_startup::DEFAULT_BIRTHDAY. */
#define NHRS_DEFAULT_TIME "1709294400"
extern void shim_graphics_set_callback(
    void (*)(const char *, void *, const char *, ...));

static FILE *trace_file;
static FILE *state_file;
static unsigned long event_sequence;
static int next_window_id;
/* Keystrokes read from the script file, used in order. */
static unsigned char *scripted_input;
static size_t scripted_input_len;
static size_t input_offset;

static void
json_string(const char *text)
{
    const unsigned char *p = (const unsigned char *) text;

    fputc('"', trace_file);
    while (p && *p) {
        switch (*p) {
        case '"':
        case '\\':
            fputc('\\', trace_file);
            fputc(*p, trace_file);
            break;
        case '\b':
            fputs("\\b", trace_file);
            break;
        case '\f':
            fputs("\\f", trace_file);
            break;
        case '\n':
            fputs("\\n", trace_file);
            break;
        case '\r':
            fputs("\\r", trace_file);
            break;
        case '\t':
            fputs("\\t", trace_file);
            break;
        default:
            if (*p < 0x20 || *p == 0x7f)
                fprintf(trace_file, "\\u%04x", (unsigned) *p);
            else
                fputc(*p, trace_file);
            break;
        }
        ++p;
    }
    fputc('"', trace_file);
}

static void
event_start(const char *name)
{
    fprintf(trace_file, "{\"seq\":%lu,\"event\":", event_sequence++);
    json_string(name);
}

static void
event_end(void)
{
    fputs("}\n", trace_file);
    fflush(trace_file);
}

static void
event_simple(const char *name)
{
    event_start(name);
    event_end();
}

/* The levels that nethack_rs::dungeon::DungeonTopology::named_levels has. */
static const struct {
    const char *name;
    d_level *address;
} named_levels[] = {
    { "air", &air_level },
    { "asmodeus", &asmodeus_level },
    { "astral", &astral_level },
    { "baalz", &baalzebub_level },
    { "bigrm", &bigroom_level },
    { "castle", &stronghold_level },
    { "earth", &earth_level },
    { "fakewiz1", &portal_level },
    { "fire", &fire_level },
    { "juiblex", &juiblex_level },
    { "knox", &knox_level },
    { "medusa", &medusa_level },
    { "oracle", &oracle_level },
    { "orcus", &orcus_level },
    { "rogue", &rogue_level },
    { "sanctum", &sanctum_level },
    { "valley", &valley_level },
    { "water", &water_level },
    { "wizard1", &wiz1_level },
    { "wizard2", &wiz2_level },
    { "wizard3", &wiz3_level },
    { "minend", &mineend_level },
    { "soko1", &sokoend_level },
    { "x-strt", &qstart_level },
    { "x-loca", &qlocate_level },
    { "x-goal", &nemesis_level },
};

static void
dump_topology(void)
{
    FILE *output = fopen("topology.txt", "w");
    s_level *level;
    branch *connection;
    int i;

    if (!output) {
        perror("topology.txt");
        return;
    }
    for (i = 0; i < svn.n_dgns; i++) {
        fprintf(output, "D %d %d %d %d %d %d\n", i,
                svd.dungeons[i].num_dunlevs, svd.dungeons[i].entry_lev,
                svd.dungeons[i].depth_start, svd.dungeons[i].ledger_start,
                svd.dungeons[i].dunlev_ureached);
    }
    for (level = svs.sp_levchn; level; level = level->next) {
        fprintf(output, "L %s %d %d %d %d %d %d %d %d %d %d %d\n",
                level->proto, level->dlevel.dnum, level->dlevel.dlevel,
                level->boneid, level->flags.align, level->rndlevs,
                level->flags.town, level->flags.hellish,
                level->flags.maze_like, level->flags.rogue_like,
                level->flags.unconnected, 0);
    }
    for (connection = svb.branches; connection; connection = connection->next) {
        fprintf(output, "B %d %d %d %d %d %d %d\n", connection->id,
                connection->type, connection->end1.dnum,
                connection->end1.dlevel, connection->end2.dnum,
                connection->end2.dlevel, connection->end1_up);
    }
    fprintf(output, "T %s\n", svt.tune);
    fprintf(output, "Q %d %d %d %d %d\n", quest_dnum, sokoban_dnum,
            mines_dnum, tower_dnum, tutorial_dnum);
    for (i = 0; i < SIZE(named_levels); i++) {
        if (Lassigned(named_levels[i].address))
            fprintf(output, "N %s %d %d\n", named_levels[i].name,
                    named_levels[i].address->dnum, named_levels[i].address->dlevel);
    }
    fclose(output);
}

/* One line of hero state each time the game asks for input. */
static void
dump_state(void)
{
    fprintf(state_file,
            "{\"input\":%lu,\"moves\":%ld,\"ux\":%d,\"uy\":%d,"
            "\"uz\":[%d,%d],\"uhp\":%d,\"uhpmax\":%d}\n",
            (unsigned long) input_offset, svm.moves, u.ux, u.uy, u.uz.dnum,
            u.uz.dlevel, u.uhp, u.uhpmax);
    fflush(state_file);
}

/* Makes level `newlevel` as goto_level() makes a new one, without the
   hero arriving: the current level is freed (savelev() in FREEING mode,
   so nothing is written), then mklev() makes the new one, which the dump
   hook records. Keep in sync with nethack_rs's Game::goto_new_level(). */
static void
build_level(d_level *newlevel)
{
    char whynot[BUFSZ];
    NHFILE *nhfp;
    /* entering the endgame or leaving the tutorial, there is no way back */
    boolean newdungeon = (u.uz.dnum != newlevel->dnum),
            leaving_tutorial = (newdungeon && !In_endgame(newlevel)
                                && !In_tutorial(newlevel)
                                && In_tutorial(&u.uz)),
            cant_go_back = ((newdungeon && In_endgame(newlevel))
                            || leaving_tutorial);

    if (cant_go_back)
        free_luathemes(leaving_tutorial ? tut_themes : most_themes);
    nhfp = create_levelfile(ledger_no(&u.uz), whynot);
    if (!nhfp) {
        fprintf(stderr, "build_level: %s\n", whynot);
        exit(EXIT_FAILURE);
    }
    nhfp->mode = FREEING;
    savelev(nhfp, ledger_no(&u.uz));
    close_nhfile(nhfp);
    if (cant_go_back)
        discard_migrations();
    assign_level(&u.uz0, &u.uz);
    assign_level(&u.uz, newlevel);
    assign_level(&u.utolev, newlevel);
    u.utotype = UTOTYPE_NONE;
    if (!builds_up(&u.uz)) {
        if (dunlev(&u.uz) > dunlev_reached(&u.uz))
            dunlev_reached(&u.uz) = dunlev(&u.uz);
    } else {
        if (dunlev_reached(&u.uz) == 0
            || dunlev(&u.uz) < dunlev_reached(&u.uz))
            dunlev_reached(&u.uz) = dunlev(&u.uz);
    }
    stairway_free_all();
    (void) memset((genericptr_t) &svu.updest, 0, sizeof svu.updest);
    (void) memset((genericptr_t) &svd.dndest, 0, sizeof svd.dndest);
    mklev();
}

/* With NETHACK_ORACLE_ALL_LEVELS set, builds every other level of the
   dungeon, in dungeon order, once the game is under way, then exits.
   Keep in sync with nethack_rs's dump_levels. */
static void
build_all_levels(void)
{
    d_level start = u.uz, lev;
    int d, l;

    for (d = 0; d < svn.n_dgns; d++)
        for (l = 1; l <= svd.dungeons[d].num_dunlevs; l++) {
            s_level *sp;

            lev.dnum = d;
            lev.dlevel = l;
            sp = Is_special(&lev);
            /* the Planes' placeholder has no level file */
            if (on_level(&lev, &start) || (sp && !strcmp(sp->proto, "dummy")))
                continue;
            build_level(&lev);
        }
    event_simple("all_levels_built");
    fclose(trace_file);
    fclose(state_file);
    exit(EXIT_SUCCESS);
}

/* With NETHACK_ORACLE_SUPPLIES set, gives the hero what it lists, separated
   by semicolons, before the first command: things by the names that wishes
   use, and with a leading '@' monsters next to the hero.
   Keep in sync with nethack_verification::oracle_startup::give_supplies(). */
/* Where a supply that is part of the map goes: the first plain floor next to
   the hero, or a bit further. */
static boolean
supply_spot(coord *cc)
{
    int r, dx, dy;

    for (r = 1; r <= 3; r++)
        for (dx = -r; dx <= r; dx++)
            for (dy = -r; dy <= r; dy++) {
                cc->x = u.ux + dx, cc->y = u.uy + dy;
                if (!u_at(cc->x, cc->y) && isok(cc->x, cc->y)
                    && levl[cc->x][cc->y].typ == ROOM
                    && !t_at(cc->x, cc->y))
                    return TRUE;
            }
    return FALSE;
}

/* "=fountain": a feature of the map next to the hero. A "high altar" takes
   the Amulet, as those on the Astral Plane do. */
static void
supply_terrain(const char *name)
{
    static const struct {
        const char *name;
        schar typ;
    } kinds[] = {
        { "fountain", FOUNTAIN }, { "sink", SINK },     { "throne", THRONE },
        { "altar", ALTAR },       { "grave", GRAVE },   { "pool", POOL },
        { "moat", MOAT },         { "lava", LAVAPOOL }, { "ice", ICE },
        { "tree", TREE },         { "bars", IRONBARS },
        { "high altar", ALTAR },
    };
    static const char *const gods[] = { "chaotic ", "neutral ", "lawful " };
    const char *p = name;
    aligntyp al = u.ualign.type;
    coord cc;
    int i;

    if (!supply_spot(&cc))
        return;
    for (i = 0; i < SIZE(gods); i++)
        if (!strncmp(name, gods[i], strlen(gods[i]))) {
            al = (aligntyp) (i - 1);
            p = name + strlen(gods[i]);
        }
    if (!strncmp(name, "unaligned ", 10)) {
        al = A_NONE;
        p = name + 10;
    }
    for (i = 0; i < SIZE(kinds); i++)
        if (!strcmp(p, kinds[i].name)) {
            if (kinds[i].typ == GRAVE) {
                make_grave(cc.x, cc.y, "Supplied");
            } else {
                (void) set_levltyp(cc.x, cc.y, kinds[i].typ);
                if (kinds[i].typ == ALTAR)
                    levl[cc.x][cc.y].altarmask =
                        Align2amask(al)
                        | (!strncmp(p, "high ", 5) ? AM_SANCTUM : 0);
            }
            recalc_block_point(cc.x, cc.y);
            newsym(cc.x, cc.y);
        }
}

/* "^bear trap": a trap next to the hero. */
static void
supply_trap(const char *name)
{
    coord cc;
    int kind;

    if (supply_spot(&cc))
        for (kind = NO_TRAP + 1; kind < TRAPNUM; kind++)
            if (!strcmp(name, trapname(kind, TRUE)))
                (void) maketrap(cc.x, cc.y, kind);
}

/* Joins Fort Ludios to the hero's level, as a vault's portal would, with the
   portal next to the hero. Keep in sync with the port's
   Game::connect_fort_ludios(). */
static void
connect_fort_ludios(void)
{
    branch *br = dungeon_branch("Fort Ludios");
    d_level *source = on_level(&knox_level, &br->end1) ? &br->end2 : &br->end1;
    struct trap *portal;
    coord cc;

    if (source->dnum < svn.n_dgns || !supply_spot(&cc))
        return;
    *source = u.uz;
    insert_branch(br, TRUE);
    portal = maketrap(cc.x, cc.y, MAGIC_PORTAL);
    if (portal)
        portal->dst = knox_level;
}

/* "!Amulet of Yendor": a thing of just this type, even if it can't be
   wished for. */
static void
supply_exact_object(const char *name)
{
    struct obj *otmp, *cat;
    int otyp;

    if (!strcmp(name, "Schroedinger's Box")) { /* as m_initinv() makes it */
        otmp = mksobj(LARGE_BOX, FALSE, FALSE);
        cat = mksobj(CORPSE, TRUE, FALSE);
        otmp->spe = 1;
        set_corpsenm(cat, PM_HOUSECAT);
        (void) stop_timer(ROT_CORPSE, obj_to_any(cat));
        (void) add_to_container(otmp, cat);
        otmp->owt = weight(otmp);
        (void) hold_another_object(otmp, "You drop %s.", doname(otmp),
                                   (const char *) 0);
        return;
    }
    for (otyp = 1; otyp < NUM_OBJECTS; otyp++)
        if (OBJ_NAME(objects[otyp]) && !strcmp(OBJ_NAME(objects[otyp]), name)) {
            otmp = mksobj(otyp, TRUE, FALSE);
            (void) hold_another_object(otmp, "You drop %s.", doname(otmp),
                                       (const char *) 0);
            break;
        }
}

/* "*pony": a tame monster with a saddle, next to the hero. */
static void
supply_steed(const char *name)
{
    int mndx = name_to_mon(name, (int *) 0);
    struct monst *mtmp;

    if (mndx == NON_PM)
        return;
    mtmp = makemon(&mons[mndx], u.ux, u.uy, NO_MM_FLAGS);
    if (mtmp) {
        (void) tamedog(mtmp, (struct obj *) 0, FALSE);
        if (can_saddle(mtmp) && !which_armor(mtmp, W_SADDLE))
            put_saddle_on_mon((struct obj *) 0, mtmp);
    }
}

/* "~luck=5": a number of the hero's. */
static void
supply_number(const char *name)
{
    const char *value = strchr(name, '=');
    int n = value ? atoi(value + 1) : 0;

    if (!strncmp(name, "luck=", 5))
        u.uluck = (schar) n;
    else if (!strncmp(name, "record=", 7))
        u.ualign.record = n;
    else if (!strncmp(name, "timeout=", 8))
        u.ublesscnt = n;
    else if (!strncmp(name, "anger=", 6))
        u.ugangr = n;
    else if (!strncmp(name, "hunger=", 7))
        u.uhunger = n;
    else if (!strncmp(name, "level=", 6))
        while (u.ulevel < n)
            pluslvl(FALSE);
}

static void
give_supplies(void)
{
    static boolean given = FALSE;
    const char *list = getenv("NETHACK_ORACLE_SUPPLIES");

    if (given || !list)
        return;
    given = TRUE;
    while (*list) {
        char name[BUFSZ];
        size_t len = strcspn(list, ";");

        if (len >= sizeof name) {
            fprintf(stderr, "a supply's name is too long\n");
            exit(EXIT_FAILURE);
        }
        (void) memcpy(name, list, len);
        name[len] = '\0';
        list += len + (list[len] != '\0');
        if (*name == '=') {
            supply_terrain(name + 1);
        } else if (*name == '^') {
            supply_trap(name + 1);
        } else if (*name == '~') {
            supply_number(name + 1);
        } else if (*name == '>') {
            int i;

            if (!strcmp(name + 1, "invocation")) {
                d_level above_sanctum = sanctum_level;

                above_sanctum.dlevel--;
                schedule_goto(&above_sanctum, UTOTYPE_NONE, (char *) 0,
                              (char *) 0);
            }
            for (i = 0; i < SIZE(named_levels); i++)
                if (!strcmp(name + 1, named_levels[i].name)
                    && Lassigned(named_levels[i].address)) {
                    if (named_levels[i].address == &knox_level)
                        connect_fort_ludios();
                    schedule_goto(named_levels[i].address, UTOTYPE_NONE,
                                  (char *) 0, (char *) 0);
                }
        } else if (*name == '!') {
            supply_exact_object(name + 1);
        } else if (*name == '*') {
            supply_steed(name + 1);
        } else if (*name == '&') {
            int form = name_to_mon(name + 1, (int *) 0);

            if (form != NON_PM)
                (void) polymon(form);
        } else if (*name == '@') {
            int mndx = name_to_mon(name + 1, (int *) 0);

            if (mndx != NON_PM)
                (void) makemon(&mons[mndx], u.ux, u.uy, NO_MM_FLAGS);
        } else {
            struct obj *otmp = readobjnam(name, (struct obj *) 0);

            if (otmp && !Is_pseudoobj(otmp))
                (void) hold_another_object(otmp, "You drop %s.",
                                           doname(otmp), (const char *) 0);
        }
    }
}

static int
next_input(const char *event_name)
{
    int value;

    dump_state();
    if (program_state.in_moveloop)
        give_supplies();
    if (program_state.in_moveloop && getenv("NETHACK_ORACLE_ALL_LEVELS"))
        build_all_levels();
    if (input_offset >= scripted_input_len) {
        dump_topology();
        event_simple("script_end");
        fclose(trace_file);
        fclose(state_file);
        exit(EXIT_SUCCESS);
    }
    value = scripted_input[input_offset++];
    event_start(event_name);
    fprintf(trace_file, ",\"value\":%d", value);
    event_end();
    return value;
}

/* With NETHACK_ORACLE_PROMPTS set, prompts and menus take their answers
   from the keystroke script instead of fixed defaults. Keep the answering
   rules in sync with nethack_rs::interface::window::HeadlessWindowPort. */
static int
scripted_prompts(void)
{
    return getenv("NETHACK_ORACLE_PROMPTS") != 0;
}

/* The script's next key for a prompt, which is not traced by itself. */
static int
prompt_key(void)
{
    if (input_offset >= scripted_input_len)
        (void) next_input("script_end"); /* ends the run */
    return scripted_input[input_offset++];
}

/* A key that answers a question with the given choices: any key if there
   are none; ESC means 'q', 'n' or the default; space and return mean the
   default; other keys are skipped. */
static char
prompt_yn(const char *choices, char def)
{
    if (!choices || !*choices)
        return (char) prompt_key();
    for (;;) {
        char c = (char) prompt_key();

        if (c == '\033')
            return strchr(choices, 'q') ? 'q' : strchr(choices, 'n') ? 'n' : def;
        if (c == ' ' || c == '\r' || c == '\n')
            return def;
        if (strchr(choices, c))
            return c;
    }
}

/* A line up to a newline; ESC gives C's "\033". */
static void
prompt_line(char *buffer)
{
    int n = 0;

    for (;;) {
        int c = prompt_key();

        if (c == '\033') {
            Strcpy(buffer, "\033");
            return;
        }
        if (c == '\n')
            break;
        if (n < BUFSZ - 1)
            buffer[n++] = (char) c;
    }
    buffer[n] = '\0';
}

/* The items of the menu being built, for prompt_menu(). */
static struct prompt_item {
    anything id;
    char ch, gch;
    boolean selected;
    long count;
} prompt_items[512];
static int prompt_item_count;

/* Picks from the menu: a letter or group key picks or drops items, after
   an optional count; ',' picks all and '-' none; return or space ends
   and ESC cancels. Items without a letter get a-z, A-Z in order. */
static int
prompt_menu(int how, menu_item **menu_list)
{
    long count = 0;
    int i, n, next = 0, done = 0;

    *menu_list = (menu_item *) 0;
    if (how == PICK_NONE)
        return 0;
    for (i = 0; i < prompt_item_count; i++)
        if (prompt_items[i].id.a_void && !prompt_items[i].ch && next < 52) {
            prompt_items[i].ch =
                (char) (next < 26 ? 'a' + next : 'A' + next - 26);
            next++;
        }
    while (!done) {
        int c = prompt_key(), hit = 0;

        if (c == '\033')
            return -1;
        if (c == '\n' || c == ' ')
            break;
        if (c >= '0' && c <= '9') {
            count = count * 10 + (c - '0');
            continue;
        }
        for (i = 0; i < prompt_item_count; i++) {
            struct prompt_item *p = &prompt_items[i];

            if (!p->id.a_void)
                continue;
            if (how == PICK_ANY && (c == ',' || c == '-')) {
                p->selected = (c == ',');
                p->count = -1L;
            } else if (c == p->ch || (c == p->gch && !hit)
                       || (c == p->gch && how == PICK_ANY)) {
                hit = 1;
                if (how == PICK_ONE) {
                    for (n = 0; n < prompt_item_count; n++)
                        prompt_items[n].selected = FALSE;
                    p->selected = done = 1;
                } else {
                    p->selected = !p->selected;
                }
                p->count = count ? count : -1L;
                if (c == p->ch || done)
                    break;
            }
        }
        count = 0;
    }
    for (n = i = 0; i < prompt_item_count; i++)
        n += prompt_items[i].selected ? 1 : 0;
    if (n) {
        menu_item *mi = *menu_list = (menu_item *) alloc(n * sizeof *mi);

        (void) memset((genericptr_t) mi, 0, n * sizeof *mi);
        for (i = 0; i < prompt_item_count; i++)
            if (prompt_items[i].selected) {
                mi->item = prompt_items[i].id;
                mi->count = prompt_items[i].count;
                mi++;
            }
    }
    return n;
}

/* The index of the extended command named on a script line, or -1. */
static int
prompt_ext_cmd(void)
{
    char buffer[BUFSZ];
    int i;

    prompt_line(buffer);
    for (i = 0; extcmdlist[i].ef_txt; i++)
        if (!strcmp(extcmdlist[i].ef_txt, buffer))
            return i;
    return -1;
}

static void
window_callback(const char *name, void *ret_ptr, const char *fmt, ...)
{
    va_list args;

    (void) fmt;
    va_start(args, fmt);

    if (!strcmp(name, "shim_init_nhwindows")) {
        iflags.window_inited = TRUE;
        /* sysconf has been read by now. */
        if (getenv("NETHACK_ORACLE_DUMPLOG"))
            nhrs_set_dumplogfile(getenv("NETHACK_ORACLE_DUMPLOG"));
        if (getenv("NETHACK_ORACLE_LIVELOG"))
            nhrs_set_livelog(atol(getenv("NETHACK_ORACLE_LIVELOG")));
        event_simple(name);
    } else if (!strcmp(name, "shim_create_nhwindow")) {
        int type = va_arg(args, int);
        int id = next_window_id++;
        *((winid *) ret_ptr) = id;
        event_start(name);
        fprintf(trace_file, ",\"window_type\":%d,\"id\":%d", type, id);
        event_end();
    } else if (!strcmp(name, "shim_putstr")) {
        int id = va_arg(args, int);
        int attr = va_arg(args, int);
        const char *text = va_arg(args, const char *);
        event_start(name);
        fprintf(trace_file, ",\"id\":%d,\"attr\":%d,\"text\":", id, attr);
        json_string(text);
        event_end();
    } else if (!strcmp(name, "shim_raw_print")
               || !strcmp(name, "shim_raw_print_bold")) {
        const char *text = va_arg(args, const char *);
        event_start(name);
        fputs(",\"text\":", trace_file);
        json_string(text);
        event_end();
    } else if (!strcmp(name, "shim_clear_nhwindow")
               || !strcmp(name, "shim_destroy_nhwindow")) {
        int id = va_arg(args, int);
        event_start(name);
        fprintf(trace_file, ",\"id\":%d", id);
        event_end();
    } else if (!strcmp(name, "shim_curs")) {
        int id = va_arg(args, int);
        int x = va_arg(args, int);
        int y = va_arg(args, int);
        event_start(name);
        fprintf(trace_file, ",\"id\":%d,\"x\":%d,\"y\":%d", id, x, y);
        event_end();
    } else if (!strcmp(name, "shim_cliparound")) {
        int x = va_arg(args, int);
        int y = va_arg(args, int);
        event_start(name);
        fprintf(trace_file, ",\"x\":%d,\"y\":%d", x, y);
        event_end();
    } else if (!strcmp(name, "shim_start_menu")) {
        int id = va_arg(args, int);
        unsigned long behavior = va_arg(args, unsigned long);
        prompt_item_count = 0;
        event_start(name);
        fprintf(trace_file, ",\"id\":%d,\"behavior\":%lu", id, behavior);
        event_end();
    } else if (!strcmp(name, "shim_add_menu")) {
        /* Everything but the identifier, which may be a pointer. */
        int id = va_arg(args, int);
        const glyph_info *info = va_arg(args, const glyph_info *);
        int ch, gch, attr, clr;
        const char *text;
        unsigned int itemflags;
        const anything *ident = va_arg(args, const anything *);
        ch = va_arg(args, int);
        gch = va_arg(args, int);
        attr = va_arg(args, int);
        clr = va_arg(args, int);
        text = va_arg(args, const char *);
        itemflags = va_arg(args, unsigned int);
        if (prompt_item_count < SIZE(prompt_items)) {
            struct prompt_item *p = &prompt_items[prompt_item_count++];

            p->id = ident ? *ident : cg.zeroany;
            p->ch = (char) ch;
            p->gch = (char) gch;
            p->selected = (itemflags & MENU_ITEMFLAGS_SELECTED) != 0;
            p->count = -1L;
        }
        event_start(name);
        fprintf(trace_file,
                ",\"id\":%d,\"glyph\":%d,\"ch\":%d,\"gch\":%d,\"attr\":%d,"
                "\"clr\":%d,\"flags\":%u,\"text\":",
                id, info ? info->glyph : NO_GLYPH, (int) (unsigned char) ch,
                (int) (unsigned char) gch, attr, clr, itemflags);
        json_string(text);
        event_end();
    } else if (!strcmp(name, "shim_end_menu")) {
        int id = va_arg(args, int);
        const char *prompt = va_arg(args, const char *);
        event_start(name);
        fprintf(trace_file, ",\"id\":%d,\"prompt\":", id);
        if (prompt)
            json_string(prompt);
        else
            fputs("null", trace_file);
        event_end();
    } else if (!strcmp(name, "shim_putmsghistory")) {
        const char *text = va_arg(args, const char *);
        int restoring = va_arg(args, int);
        event_start(name);
        fputs(",\"text\":", trace_file);
        if (text)
            json_string(text);
        else
            fputs("null", trace_file);
        fprintf(trace_file, ",\"restoring\":%d", restoring);
        event_end();
    } else if (!strcmp(name, "shim_display_nhwindow")) {
        int id = va_arg(args, int);
        int blocking = va_arg(args, int);
        event_start(name);
        fprintf(trace_file, ",\"id\":%d,\"blocking\":%d", id, blocking);
        event_end();
    } else if (!strcmp(name, "shim_print_glyph")) {
        int id = va_arg(args, int);
        int x = va_arg(args, int);
        int y = va_arg(args, int);
        const glyph_info *info = va_arg(args, const glyph_info *);
        (void) va_arg(args, const glyph_info *);
        event_start(name);
        fprintf(trace_file, ",\"id\":%d,\"x\":%d,\"y\":%d", id, x, y);
        if (info) {
            fprintf(trace_file, ",\"glyph\":%d,\"ttychar\":%d", info->glyph,
                    info->ttychar);
        } else {
            fputs(",\"glyph\":null,\"ttychar\":null", trace_file);
        }
        event_end();
    } else if (!strcmp(name, "shim_status_update")) {
        int field = va_arg(args, int);
        genericptr_t ptr = va_arg(args, genericptr_t);
        int changed;
        int percent;
        int color;
        changed = va_arg(args, int);
        percent = va_arg(args, int);
        color = va_arg(args, int);
        (void) va_arg(args, unsigned long *);
        event_start(name);
        fprintf(trace_file,
                ",\"field\":%d,\"changed\":%d,\"percent\":%d,\"color\":%d",
                field, changed, percent, color);
        /* The value shown, so that comparisons check it too: the text,
           or for the conditions, their mask. */
        if (field == BL_CONDITION) {
            fprintf(trace_file, ",\"value\":\"%lx\"",
                    *(unsigned long *) ptr);
        } else if (field >= 0 && ptr) {
            fputs(",\"value\":", trace_file);
            json_string((const char *) ptr);
        }
        event_end();
    } else if (!strcmp(name, "shim_nhgetch")) {
        *((int *) ret_ptr) = next_input(name);
    } else if (!strcmp(name, "shim_nh_poskey")) {
        (void) va_arg(args, coordxy *);
        (void) va_arg(args, coordxy *);
        (void) va_arg(args, int *);
        *((int *) ret_ptr) = next_input(name);
    } else if (!strcmp(name, "shim_yn_function")) {
        const char *query = va_arg(args, const char *);
        const char *choices = va_arg(args, const char *);
        char answer = (char) va_arg(args, int);
        if (scripted_prompts())
            answer = prompt_yn(choices, answer);
        event_start(name);
        fputs(",\"query\":", trace_file);
        json_string(query);
        fputs(",\"choices\":", trace_file);
        json_string(choices);
        fprintf(trace_file, ",\"answer\":%d", (int) answer);
        event_end();
        *((char *) ret_ptr) = answer;
    } else if (!strcmp(name, "shim_getlin")) {
        char *buffer;
        const char *query = va_arg(args, const char *);
        buffer = va_arg(args, char *);
        buffer[0] = '\0';
        if (scripted_prompts()) {
            prompt_line(buffer);
            event_start(name);
            fputs(",\"query\":", trace_file);
            json_string(query);
            fputs(",\"answer\":", trace_file);
            json_string(buffer);
            event_end();
        } else {
            event_simple(name);
        }
    } else if (!strcmp(name, "shim_select_menu")) {
        int id = va_arg(args, int);
        int how = va_arg(args, int);
        MENU_ITEM_P **menu_list = va_arg(args, MENU_ITEM_P **);
        *((int *) ret_ptr) = scripted_prompts() ? prompt_menu(how, menu_list)
                                                : -1;
        event_start(name);
        fprintf(trace_file, ",\"id\":%d,\"how\":%d", id, how);
        if (scripted_prompts())
            fprintf(trace_file, ",\"picked\":%d", *((int *) ret_ptr));
        event_end();
    } else if (!strcmp(name, "shim_get_ext_cmd")) {
        *((int *) ret_ptr) = scripted_prompts() ? prompt_ext_cmd() : -1;
        event_simple(name);
    } else if (!strcmp(name, "shim_doprev_message")) {
        *((int *) ret_ptr) = 0;
        event_simple(name);
    } else if (!strcmp(name, "shim_display_file")) {
        event_start(name);
        fputs(",\"file\":", trace_file);
        json_string(va_arg(args, const char *));
        event_end();
    } else if (!strcmp(name, "shim_getmsghistory")) {
        *((char **) ret_ptr) = (char *) 0;
        event_simple(name);
    } else if (!strcmp(name, "shim_get_color_string")) {
        *((char **) ret_ptr) = (char *) 0;
        event_simple(name);
    } else if (!strcmp(name, "shim_ctrl_nhwindow")) {
        *((win_request_info **) ret_ptr) = (win_request_info *) 0;
        event_simple(name);
    } else if (!strcmp(name, "shim_message_menu")) {
        char let = (char) va_arg(args, int);
        (void) va_arg(args, int);
        (void) va_arg(args, const char *);
        *((char *) ret_ptr) = let;
        event_simple(name);
    } else if (!strcmp(name, "shim_player_selection")) {
        /* The monster-free replays (Phase 7): no monster is made from
           here on, not even by mklev(), as if a wizard had turned on
           debug_mongen, which options cannot set before the game starts.
           Keep in sync with nethack_verification::oracle_startup::OracleOptions. */
        if (getenv("NETHACK_ORACLE_NO_MONSTERS"))
            iflags.debug_mongen = TRUE;
        event_simple(name);
    } else if (!strcmp(name, "shim_player_selection_or_tty")) {
        *((boolean *) ret_ptr) = FALSE;
        event_simple(name);
    } else {
        event_simple(name);
    }

    va_end(args);
}

/* The value of environment variable `name`, or `fallback` if it is unset.
   An empty value stays empty. */
static const char *
option_env(const char *name, const char *fallback)
{
    const char *value = getenv(name);

    return value ? value : fallback;
}

/* Reads the whole keystroke script: raw bytes, used exactly as written. */
static int
read_script(const char *path)
{
    FILE *script = fopen(path, "rb");
    size_t capacity = 0;
    int c;

    if (!script) {
        perror(path);
        return 0;
    }
    while ((c = fgetc(script)) != EOF) {
        if (scripted_input_len == capacity) {
            unsigned char *grown;

            capacity = capacity ? 2 * capacity : 256;
            grown = realloc(scripted_input, capacity);
            if (!grown) {
                perror("realloc");
                fclose(script);
                return 0;
            }
            scripted_input = grown;
        }
        scripted_input[scripted_input_len++] = (unsigned char) c;
    }
    fclose(script);
    return 1;
}

int
main(int argc, char **argv)
{
    char playground[4096];
    char trace_path[4096];
    char state_path[4096];
    char *nhargv[6];
    int nhargc = 0;
    char role_arg[64], race_arg[64], options[512];
    const char *role = option_env("NETHACK_ORACLE_ROLE", "Arc");
    const char *race = option_env("NETHACK_ORACLE_RACE", "Human");
    const char *gender = option_env("NETHACK_ORACLE_GENDER", "male");
    const char *align = option_env("NETHACK_ORACLE_ALIGN", "lawful");
    int result;

    if (argc != 3) {
        fprintf(stderr, "usage: %s PLAYGROUND SCRIPT\n", argv[0]);
        return EXIT_FAILURE;
    }
    if (!read_script(argv[2]))
        return EXIT_FAILURE;
    if (!realpath(argv[1], playground)) {
        perror(argv[1]);
        return EXIT_FAILURE;
    }
    if (snprintf(trace_path, sizeof trace_path, "%s/startup.jsonl", playground)
            >= (int) sizeof trace_path
        || snprintf(state_path, sizeof state_path, "%s/state.jsonl",
                    playground) >= (int) sizeof state_path) {
        fprintf(stderr, "playground path is too long\n");
        return EXIT_FAILURE;
    }

    trace_file = fopen(trace_path, "w");
    if (!trace_file) {
        perror(trace_path);
        return EXIT_FAILURE;
    }
    state_file = fopen(state_path, "w");
    if (!state_file) {
        perror(state_path);
        fclose(trace_file);
        return EXIT_FAILURE;
    }

    if (chdir(playground) < 0) {
        perror(playground);
        fclose(trace_file);
        return EXIT_FAILURE;
    }
    /* A fixed clock, so the game's birthday (which names shopkeepers) and
       date-dependent messages repeat; NETHACK_ORACLE_TIME overrides it.
       The default, 2024-03-01 12:00 UTC, is no special moon phase or
       Friday the 13th in any time zone. */
    nhrs_fixed_now = (time_t) strtoll(
        option_env("NETHACK_ORACLE_TIME", NHRS_DEFAULT_TIME), (char **) 0, 10);
    setenv("HOME", playground, 1);
    setenv("USER", "oracle", 1);
    setenv("LOGNAME", "oracle", 1);
    /* An empty role, race, gender or alignment is left to role_init(). */
    options[0] = '\0';
    if (*gender)
        snprintf(options, sizeof options, "gender:%s,", gender);
    if (*align)
        snprintf(options + strlen(options), sizeof options - strlen(options),
                 "align:%s,", align);
    snprintf(options + strlen(options), sizeof options - strlen(options),
             "!tutorial");
    /* A replay's own options, such as pettype:none. */
    if (*option_env("NETHACK_ORACLE_OPTIONS", ""))
        snprintf(options + strlen(options), sizeof options - strlen(options),
                 ",%s", option_env("NETHACK_ORACLE_OPTIONS", ""));
    setenv("NETHACKOPTIONS", options, 1);

    nhargv[nhargc++] = (char *) "nethack-shim-oracle";
    nhargv[nhargc++] = (char *) "-uOracle";
    /* Wizard mode; reference/oracle/sysconf must let anyone into it. */
    if (getenv("NETHACK_ORACLE_WIZARD"))
        nhargv[nhargc++] = (char *) "-D";
    if (*role) {
        snprintf(role_arg, sizeof role_arg, "-p%s", role);
        nhargv[nhargc++] = role_arg;
    }
    if (*race) {
        snprintf(race_arg, sizeof race_arg, "-r%s", race);
        nhargv[nhargc++] = race_arg;
    }
    nhargv[nhargc] = (char *) 0;

    shim_graphics_set_callback(window_callback);
    result = nhmain(nhargc, nhargv);

    event_simple("unexpected_nhmain_return");
    fclose(trace_file);
    return result == 0 ? EXIT_SUCCESS : EXIT_FAILURE;
}
