/*
 * Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
 * from 2026. This file is derived from mondata.h. The Git history records each
 * change and its date.
 *
 * Copyright (c) 1989 Mike Threepoint
 * NetHack may be freely redistributed.  See license for details.
 */

/* nethack-rs oracle: the mondata.h macros as functions, so the oracle tests
   can compare the port's monster-type predicates with C's. The oracle build
   adds this object to libnh.a, which is compiled as libnh is, so it also has
   what else needs libnh's struct layouts. */

#include "hack.h"

/* Does what DUMPLOGFILE in sysconf does, in builds that have dumplogs. */
void nhrs_set_dumplogfile(const char *);

void
nhrs_set_dumplogfile(const char *format)
{
#ifdef DUMPLOG
    sysopt.dumplogfile = dupstr(format);
#else
    nhUse(format);
#endif
}

/* Does what LIVELOG in sysconf does. */
void nhrs_set_livelog(long);

void
nhrs_set_livelog(long kinds)
{
    sysopt.livelog = kinds;
}

#define NHRS_MACRO(name) \
    int nhrs_##name(int); \
    int nhrs_##name(int mndx) { return (int) (name(&mons[mndx])); }

NHRS_MACRO(verysmall)
NHRS_MACRO(bigmonst)
NHRS_MACRO(immune_poisongas)
NHRS_MACRO(is_flyer)
NHRS_MACRO(is_floater)
NHRS_MACRO(is_clinger)
NHRS_MACRO(is_swimmer)
NHRS_MACRO(breathless)
NHRS_MACRO(amphibious)
NHRS_MACRO(cant_drown)
NHRS_MACRO(passes_walls)
NHRS_MACRO(amorphous)
NHRS_MACRO(noncorporeal)
NHRS_MACRO(tunnels)
NHRS_MACRO(needspick)
NHRS_MACRO(hides_under)
NHRS_MACRO(is_hider)
NHRS_MACRO(ceiling_hider)
NHRS_MACRO(haseyes)
NHRS_MACRO(eyecount)
NHRS_MACRO(nohands)
NHRS_MACRO(nolimbs)
NHRS_MACRO(notake)
NHRS_MACRO(has_head)
NHRS_MACRO(has_horns)
NHRS_MACRO(is_whirly)
NHRS_MACRO(flaming)
NHRS_MACRO(is_silent)
NHRS_MACRO(unsolid)
NHRS_MACRO(mindless)
NHRS_MACRO(humanoid)
NHRS_MACRO(is_animal)
NHRS_MACRO(slithy)
NHRS_MACRO(is_wooden)
NHRS_MACRO(thick_skinned)
NHRS_MACRO(hug_throttles)
NHRS_MACRO(digests)
NHRS_MACRO(enfolds)
NHRS_MACRO(slimeproof)
NHRS_MACRO(lays_eggs)
NHRS_MACRO(eggs_in_water)
NHRS_MACRO(regenerates)
NHRS_MACRO(perceives)
NHRS_MACRO(can_teleport)
NHRS_MACRO(control_teleport)
NHRS_MACRO(telepathic)
NHRS_MACRO(is_armed)
NHRS_MACRO(acidic)
NHRS_MACRO(poisonous)
NHRS_MACRO(carnivorous)
NHRS_MACRO(herbivorous)
NHRS_MACRO(metallivorous)
NHRS_MACRO(polyok)
NHRS_MACRO(is_shapeshifter)
NHRS_MACRO(is_undead)
NHRS_MACRO(is_were)
NHRS_MACRO(is_elf)
NHRS_MACRO(is_dwarf)
NHRS_MACRO(is_gnome)
NHRS_MACRO(is_orc)
NHRS_MACRO(is_human)
NHRS_MACRO(is_bat)
NHRS_MACRO(is_bird)
NHRS_MACRO(is_giant)
NHRS_MACRO(is_golem)
NHRS_MACRO(is_domestic)
NHRS_MACRO(is_demon)
NHRS_MACRO(is_mercenary)
NHRS_MACRO(is_male)
NHRS_MACRO(is_female)
NHRS_MACRO(is_neuter)
NHRS_MACRO(is_wanderer)
NHRS_MACRO(always_hostile)
NHRS_MACRO(always_peaceful)
NHRS_MACRO(extra_nasty)
NHRS_MACRO(strongmonst)
NHRS_MACRO(can_breathe)
NHRS_MACRO(cantwield)
NHRS_MACRO(could_twoweap)
NHRS_MACRO(cantweararm)
NHRS_MACRO(throws_rocks)
NHRS_MACRO(type_is_pname)
NHRS_MACRO(is_lord)
NHRS_MACRO(is_prince)
NHRS_MACRO(is_ndemon)
NHRS_MACRO(is_dlord)
NHRS_MACRO(is_dprince)
NHRS_MACRO(is_minion)
NHRS_MACRO(likes_gold)
NHRS_MACRO(likes_gems)
NHRS_MACRO(likes_objs)
NHRS_MACRO(likes_magic)
NHRS_MACRO(webmaker)
NHRS_MACRO(is_unicorn)
NHRS_MACRO(is_longworm)
NHRS_MACRO(is_covetous)
NHRS_MACRO(infravision)
NHRS_MACRO(infravisible)
NHRS_MACRO(is_displacer)
NHRS_MACRO(is_mplayer)
NHRS_MACRO(is_watch)
NHRS_MACRO(is_rider)
NHRS_MACRO(is_placeholder)
NHRS_MACRO(is_reviver)
NHRS_MACRO(unique_corpstat)
NHRS_MACRO(emits_light)
NHRS_MACRO(likes_lava)
NHRS_MACRO(pm_invisible)
NHRS_MACRO(likes_fire)
NHRS_MACRO(touch_petrifies)
NHRS_MACRO(flesh_petrifies)
NHRS_MACRO(passes_rocks)
NHRS_MACRO(is_mind_flayer)
NHRS_MACRO(is_vampire)
NHRS_MACRO(hates_light)
NHRS_MACRO(weirdnonliving)
NHRS_MACRO(nonliving)
NHRS_MACRO(completelyburns)
NHRS_MACRO(completelyrots)
NHRS_MACRO(completelyrusts)
NHRS_MACRO(vegan)
NHRS_MACRO(vegetarian)
NHRS_MACRO(corpse_eater)
