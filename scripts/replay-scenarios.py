#!/usr/bin/env python3
"""Replays every scenario in a directory and reports what each one reached.

A scenario is a keystroke script named FEATURE-SEED.keys, made for the map
that SEED gives, or FEATURE.ROLE-SEED.keys to play ROLE. If there is a
FEATURE...-SEED.supplies file, the game starts with the things and monsters it
lists (compare-replay.sh --supplies). Every hero gets the same map for a seed, so it takes seeds,
not heroes, to cover different maps. Each runs through compare-replay.sh
with the options given before DIR. A replay that matches C shows nothing
about a feature it never reaches, so this also counts, for each feature,
the distinct seeds whose C trace shows it happening, and with --require
fails if a feature has none.
"""

import argparse
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# Features shown by a message the C oracle prints.
MESSAGES = {
    "door-opens": r"The door opens",
    "shop-robbed": r"You escaped the shop without paying",
    "shop-used-up": r"Used up items?:",
    "throw-ranges": r"throw/hurtle range calculations",
    "door-resists": r"The door resists|This door is locked",
    "boulder-pushed": r"effort you move",
    "boulder-stuck": r"but in vain",
    "stairs-down": r"You descend the stairs|climb down the ladder",
    "stairs-up": r"You climb up the stairs",
    "hidden-found": r"You find a hidden",
    "engraving-read": r'You read: \\"',
    "lamp-lit": r"lamp is now on",
    "lamp-put-out": r"lamp is now off",
    "fought-nothing": r"attack thin air|You harmlessly attack",
    "extended-command": r'"event":"shim_get_ext_cmd"',
    "picked-up": r'"[a-zA-Z$] - .*\.(?: \(\d+ in total\)\.)?"',
    "pick-up-menu": r"Pick up what\?",
    "heavy-load": r"trouble lifting",
    "cannot-lift": r"cannot lift any more",
    "items-compared": r"You learn more about your items",
    "label-read": r"You decipher the label",
    "dropped": r"You drop ",
    "drop-menu": r"What would you like to drop\?",
    "drop-by-kind": r"Drop what type of items\?",
    "cannot-drop": r"You cannot drop something",
    "too-many": r"You have only \d",
    "fell-downstairs": r"falls? down the stairs",
    "knocked-downstairs": r"From the impact",
    "put-in": r"You put .* into the",
    "took-out": r"Take what out of ",
    "looked-inside": r"Contents of the",
    "locked-box": r"to be locked",
    "box-empty": r"(box|chest) is empty",
    "tipped": r"spills? out",
    "named": r" named ss",
    "called": r" called frob",
    "item-actions": r"Do what with the",
    "adjusted": r'"(?:Moving|Swapping|Merging|Collecting|Splitting)[a-z ]*: ',
    "in-use-list": r"Inventory in use",
    "kind-list": r"Items (?:known to be|that were)[a-z ]*:",
    "engraved": r"You (?:write in|engrave in|add to)",
    "weapon-dulled": r"gets dull",
    "autopickup": r"Autopickup: ON",
    "put-on": r"You finish your dressing maneuver",
    "took-off": r"You finish taking off your",
    "took-all-off": r"You finish disrobing",
    "cursed-armor": r"(?:It is|They are) cursed",
    "welded": r"welds? (?:itself|themselves) to your dominant|welded to your",
    "ring-worn": r"\(on (?:right|left) hand\)",
    "amulet-worn": r"[Aa]mulet[a-z \"]* \(being worn\)|amulet \(being",
    "levitated": r"float in the air",
    "floated-down": r"You float gently",
    "wielded": r"\(weapon in hand\)|weapon in (?:right )?hand",
    "two-weapons": r"You begin two-weapon combat",
    "quivered": r"\((?:in quiver|at the ready)",
    "altar-drop": r"lands? on the altar",
    "encumbered": r"movements are slowed slightly",
    "ate": r"You finish eating",
    "ate-fill": r"hard time getting all of it down",
    "meal-resumed": r"You resume your meal",
    "meal-stopped": r"You stop eating",
    "rotten-food": r"Blecch!  (?:Rotten|Awful)",
    "nauseated": r"feeling mildly nauseated",
    "vomited": r"You vomit",
    "confused": r"feel slightly confused|lightheaded",
    "fainted": r"You faint from lack of food",
    "fortune-read": r"It reads:",
    "tin-opened": r"You succeed in opening the tin",
    "tin-eaten": r"You consume ",
    "tin-discarded": r"You discard the open tin",
    "corpse-tasted": r"corpse tastes ",
    "corpse-sickened": r"You feel (?:deathly )?sick",
    "conduct-broken": r"You feel guilty",
    "spinach": r"feel like Popeye",
    "healed": r"You feel (?:much )?better",
    "quaffed-water": r"This tastes like water",
    "juice": r"This tastes like .*juice",
    "drunk": r"tastes like liquid fire",
    "potion-confused": r"Huh, What\?",
    "confused-loot": r"Being confused, you find nothing|find old loot|now there is loot",
    "potion-slept": r"You suddenly fall asleep",
    "paralysed": r"are frozen to the",
    "invisible": r"you can't see yourself",
    "hastened": r"moving (?:much )?faster",
    "slowed-down": r"yourself slow down",
    "blinded": r"cloud of darkness",
    "felt-around": r"You try to feel what",
    "hallucinated": r"Everything looks so cosmic",
    "strange-name": r"to call you",
    "floating": r"You start to float",
    "out-of-reach": r"floating high above|But you can't reach it|cannot reach",
    "dropped-from-above": r"hits? the floor",
    "level-gained": r"Welcome to experience level",
    "stronger": r"You feel (?:strong|smart|wise|agile|tough|charismatic)!",
    "sickened": r"tastes like poison",
    "blessed-by-water": r"with a light blue aura|glows? amber",
    "potions-mixed": r" with (?:one of )?the .*\.\.\.",
    "mixture-changed": r"mixture (?:looks|bubbles|.*evaporates)",
    "mixture-exploded": r"BOOM!  They explode",
    "energised": r"Magical energies",
    "scroll-read": r"As you read the scroll, it disappears",
    "read-something": r"It reads:",
    "confused-reading": r"Being confused, you mispronounce",
    "blank-scroll": r"This scroll seems to be blank",
    "area-lit": r"A lit field surrounds you",
    "area-darkened": r"surrounded by darkness",
    "remove-curse": r"someone is helping you|you need some help",
    "armor-enchanted": r"glows silver for a",
    "weapon-enchanted": r"glows blue for a",
    "erodeproofed": r"shimmering golden",
    "armor-destroyed": r"crumbles and turns to dust|falls apart|burn|smoulders|corrodes|Your .* rusts",
    "hands-glow": r"hands begin to glow|glow a brilliant red",
    "identified": r"identify scroll|What would you like to identify",
    "identify-menu": r"What would you like to identify",
    "charged": r"glows white for a moment|spins clockwise",
    "spell-forgotten": r"Maud",
    "earth-scroll": r"ceiling rumbles",
    "gas-cloud": r"cloud of noxious gas",
    "scroll-blanked": r"scroll of .* fades",
    "book-blanked": r"spellbook of .* fades",
    "book-written": r"spellbook warps strangely",
    "scroll-miswritten": r"and the scroll disappears",
    "marker-dried": r"Your marker dries out",
    "book-studied": r"You begin to memorize the runes",
    "book-failed": r"spellbook crumbles to dust|too much to comprehend|contact poison|feel threatened",
    "dull-book": r"This book is so dull",
    "spell-cast": r"begins to shimmer with",
    "spell-unaffordable": r"don't have enough energy to cast",
    "spells-listed": r"Currently known spells",
    "scared-laughter": r"maniacal laughter",
    "zapped-self": r"You bash yourself|set yourself afire|imitate a popsicle|shot yourself|sleep ray hits you|suddenly moving much faster",
    "ray-bounced": r"bounces!",
    "ray-missed-hero": r"whizzes by you",
    "ray-hit-hero": r"hits you!",
    "item-burned": r"catches fire and burns|boils? and explodes?",
    "item-froze": r"freezes? and shatters?",
    "item-shocked": r"breaks apart and explodes|turns to dust and vanishes",
    "armor-burned": r"smoulders?",
    "blinded-by-flash": r"blinded by the flash",
    "door-locked-by-magic": r"The door locks|assembles itself into a door|swings shut, and locks",
    "door-unlocked-by-magic": r"The door unlocks",
    "door-broken-by-magic": r"The door crashes open|door is razed|consumed in flames|door splinters|freezes and shatters",
    "hidden-revealed": r"You reveal ",
    "rock-fell": r"loosen a rock|A rock is dislodged",
    "stone-broke": r"statue shatters|boulder falls apart",
    "things-polymorphed": r"shuddering vibrations",
    "probed": r"probe beneath|probe reveals nothing|Contents of",
    "dreaded": r"shudder in dread",
    "direction-help": r"Valid direction keys are",
    "engraving-vanished": r"The engraving on the .* vanishes",
    "engraved-with-wand": r"You engrave in|Lightning arcs|Flames fly",
    "telepathy": r"strange mental acuity",
    "poison-resistant": r"You feel (especially )?healthy",
    "fire-resistant": r"momentary chill",
    "cold-resistant": r"full of hot air",
    "sleep-resistant": r"You feel wide awake",
    "disintegration-resistant": r"You feel very firm",
    "shock-resistant": r"health currently feels amplified",
    "acid-resistant": r"less concerned about being harmed by acid",
    "stoning-resistant": r"less concerned about becoming petrified",
    "teleporting": r"You feel very jumpy",
    "teleport-control": r"in control of yourself",
    "strength-eaten": r"You feel strong",
    "wraith-eaten": r"Welcome to experience level",
    "newt-buzz": r"mild buzz",
    "invisible-eaten": r"All of a sudden",
    "stunned-by-bat": r"finish eating the giant bat corpse",
    "hallucinating-eaten": r"Oh wow!",
    "speed-uncertain": r"velocity suddenly",
    "shape-changed": r"change coming over you",
    "mimicked": r"temptation to mimic",
    "lycanthropy": r"finish eating the werewolf corpse",
    "displaced-eaten": r"difficulty pinpointing",
    "brain-food": r"real brain food|tasted bland",
    "nurse-eaten": r"finish eating the nurse corpse",
    "pet-eaten": r"was a bad idea",
    "cannibal": r"You cannibal",
    "slimed": r"don't feel very well",
    "petrified": r"You turn to stone",
    "sickness-cured": r"finish eating the lizard corpse",
    "jumped": r"Where do you want to jump",
    "jump-refused": r"Illegal move|Too far|obstacle preventing that jump|see where to land|can't jump very far",
    "photographed": r"take a picture of|blinded by the flash",
    "listened": r"hear nothing special|seems healthy enough|faint typing noise",
    "listened-to-dead": r"health for a statue|unfortunate being",
    "hidden-heard": r"hollow sound",
    "mirrored": r"look as .* as ever|You reflect the",
    "whistled": r"whistling sound|humming noise",
    "rang-bell": r"You ring ",
    "leashed-nobody": r"Leash yourself|no creature there",
    "towelled": r"already clean|feels clean now|wipe off your|got the glop off",
    "whipped-self": r"with your bullwhip",
    "cracked-whip": r"^Snap!|flick a bug off",
    "candle-lit": r"flames? burns? brightly",
    "oil-lit": r"You light your potion",
    "burning-oil-drunk": r"You burn your face",
    "rubbed-lamp": r"puff of smoke|lamp is not particularly rewarding|turns out to be empty",
    "stone-rubbed": r"scratch marks on the|streaks on the|scritch|polished now",
    "greased": r"thick layer of grease|with grease|slips? from your",
    "no-corpse-to-tin": r"don't have anything to tin|can't tin that",
    "figurine-broke": r"writhes and then shatters",
    "horn-of-plenty": r"What's this\?|from the horn|appears|spills? out",
    "unicorn-horn-cured": r"feel less (?:confused|\w+) now",
    "royal-jelly-rubbed": r"rub the royal jelly on",
    "candelabrum-filled": r"candles? attached|You attach ",
    "candelabrum-lit": r"candelabrum's .*burns?|candles? burns? brightly",
    "trap-set": r"You finish (?:arming|setting)",
    "corpse-tinned": r"- a tin of",
    "silent-chat": r"makes no sound",
    "horn-spilled": r"spills? out\\.",
    "pied": r"immerse your face",
    "polearm": r"Where do you want to hit",
    "pole-missed": r"no one there to hit|uselessly attack|bounces harmlessly|Too close!",
    "grappled": r"yanked toward|slices through|hook yourself|snag an object",
    "bag-bit": r"huge set of teeth",
    "book-flipped": r"flip through the pages",
    "coin-flipped": r"It comes up (heads|tails)|double header",
    "wand-broken": r"high above your head",
    "skills-listed": r"Fighting Skills",
    "skill-advanced": r"You are now (more|most) skilled",
    "skill-flagged": r"flagged by",
    "boulder-felt": r"That feels like a boulder",
    "boulder-in-way": r"There is a boulder in your way",
    "no-leverage": r"enough leverage to push",
    "hero-fell": r"You fall down the stairs",
    "exercised": r"You feel (tough|wise|strong|agile)!",
    "abused": r"You feel (fragile|foolish|weak|clumsy)!",
    "exercise-told": r"You must have been|You haven't been",
    "gas-breathed": r"You cough",
    "hunger": r"beginning to feel (hungry|weak)",
    "objects-seen": r"You see here|Things that are here",
}


def moved_features(keys, states):
    """Features shown by how far one key moved the hero."""
    found = set()
    for i, key in enumerate(keys):
        if i + 1 >= len(states):
            break
        before, after = states[i], states[i + 1]
        if before["uz"] != after["uz"]:
            continue
        dx = abs(after["ux"] - before["ux"])
        dy = abs(after["uy"] - before["uy"])
        char = chr(key)
        running = char in "HJKL" or (i > 0 and keys[i - 1] == ord("G")) or key in (8, 10, 11, 12)
        if running and max(dx, dy) >= 3:
            found.add("ran")
            # A straight run that ends off its line followed a corridor.
            if dx and dy:
                found.add("run-turned")
        if char in ".," and max(dx, dy) >= 5:
            found.add("travelled")
    return found


def visited_branches(states):
    """The branches of the dungeon the hero has been in."""
    names = {1: "gehennom", 3: "quest", 6: "vlads-tower", 7: "endgame"}
    return {names[s["uz"][0]] for s in states if s["uz"][0] in names}


def run(path, options):
    feature, seed = path.stem.rsplit("-", 1)
    if "." in feature:
        options = ["--role", feature.rsplit(".", 1)[1], *options]
    supplies = path.with_suffix(".supplies")
    if supplies.exists():
        options = ["--supplies", supplies.read_text().strip(), *options]
    result = subprocess.run(
        [ROOT / "scripts/compare-replay.sh", *options, path, seed],
        capture_output=True, text=True, stdin=subprocess.DEVNULL,
        env={**os.environ, "REPLAY_BUILT": "1"}, timeout=120,
    )
    if result.returncode != 0:
        return path, seed, None, result.stderr + result.stdout
    playground = pathlib.Path(re.search(r"^Identical replay: (.*)$", result.stdout, re.M)[1])
    trace = (playground / "startup.jsonl").read_text(encoding="utf-8")
    states = [json.loads(line) for line in (playground / "state.jsonl").open()]
    found = {name for name, pattern in MESSAGES.items() if re.search(pattern, trace)}
    found |= moved_features(path.read_bytes(), states)
    found |= visited_branches(states)
    shutil.rmtree(playground)
    return path, seed, found, ""


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--options", default="")
    parser.add_argument("--no-monsters", action="store_true")
    parser.add_argument("--prompts", action="store_true")
    parser.add_argument("--wizard", action="store_true")
    parser.add_argument("--require", default="", help="comma-separated features")
    parser.add_argument("--which", default="", help="name the scenarios that reach this feature")
    parser.add_argument("dir", type=pathlib.Path)
    args = parser.parse_args()
    options = (["--options", args.options] if args.options else []) + (
        ["--no-monsters"] if args.no_monsters else []) + (
        ["--prompts"] if args.prompts else []) + (
        ["--wizard"] if args.wizard else [])
    paths = sorted(args.dir.resolve().glob("*.keys"))
    if not paths:
        sys.exit(f"no scenarios in {args.dir}")
    # Build both sides once, by running one scenario with the build.
    subprocess.run(
        [ROOT / "scripts/compare-replay.sh", "--rng-through", "mklev",
         ROOT / "oracle/scripts/empty.keys", "1"],
        check=True, capture_output=True, stdin=subprocess.DEVNULL,
    )
    seeds, failed = {}, 0
    with concurrent.futures.ThreadPoolExecutor() as pool:
        for path, seed, found, error in pool.map(lambda p: run(p, options), paths):
            if found is None:
                failed += 1
                print(f"{path.name} differs:\n{error}", file=sys.stderr)
            for feature in found or ():
                seeds.setdefault(feature, set()).add(seed)
            if args.which and args.which in (found or ()):
                print(f"{args.which}: {path.name}")
    print(f"Identical replays for {len(paths) - failed} of {len(paths)} scenarios")
    for feature in sorted(seeds):
        print(f"  {feature:16} {len(seeds[feature])} maps")
    missing = [f for f in args.require.split(",") if f and f not in seeds]
    if missing:
        print(f"no scenario reaches: {', '.join(missing)}", file=sys.stderr)
    sys.exit(1 if failed or missing else 0)


if __name__ == "__main__":
    main()
