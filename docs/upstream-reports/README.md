# Reports for upstream

Drafts of the reports for the bugs in [upstream-bugs.md](../upstream-bugs.md)
that upstream's `NetHack-5.0` branch has not fixed (checked at `6f2edd957`,
2026-12-18), one file per report. Entries with one cause share a report.

## Plan

- `private/`: UB-098 and UB-101 affect setuid and setgid installs. Send
  them through the DevTeam's contact form,
  <https://www.nethack.org/common/contact.html>, not as GitHub issues. Each
  file lists the form's fields.
- `day-01/` to `day-09/`: GitHub issues on
  [NetHack/NetHack](https://github.com/NetHack/NetHack/issues), one
  directory a day, crashes and hangs first and build issues last.
- `maybe/`: UB-022 (argument order, which C leaves unspecified) and UB-104
  (glibc's `regcomp()`, fed only by the player's own options). They
  go with the day-09 batch, last.
- `day-10/` and `day-11/`: bugs found in 5.0.1 itself, checked at
  `2567fd5e5` (2026-12-24).

All were filed by 2026-12-24, except UB-004, which someone else's pull
request already covers.

Before filing a day's batch, check that the branch has not fixed them since
(`git -C reference/NetHack-upstream fetch`), and look for new duplicates in
the issues and in the DevTeam's known bugs
(<https://www.nethack.org/v500/bugs.html>). A file's first line is the
issue's title; the rest is its body. The 1Password `GH_TOKEN` cannot open
issues on other repositories, so the command uses `gh`'s own login (`gh auth
login --web`):

```sh
f=docs/upstream-reports/day-01/UB-034.md
env -u GH_TOKEN gh issue create --repo NetHack/NetHack --title "$(head -n1 "$f" | sed 's/^# //')" \
  --body-file <(tail -n +3 "$f")
```

When a report is filed, put its link in the table, and move the entries to
"Reported" in [upstream-bugs.md](../upstream-bugs.md).

## Status

| Batch | Report | Title | Filed |
| --- | --- | --- | --- |
| private | [UB-098](private/UB-098.md) | #saveoptions writes with a setgid game's rights | 2026-12-19, contact form (sent twice: the first copy lost its opening lines) |
| private | [UB-101](private/UB-101.md) | Unchecked setgid()/setuid() before running a shell or mailer | 2026-12-19, contact form |
| day-01 | [UB-034](day-01/UB-034.md) | A price change hangs with two bills on a level | 2026-12-19, [#1802](https://github.com/NetHack/NetHack/issues/1802) |
| day-01 | [UB-076](day-01/UB-076.md) | A potion breaking on the stairs can crash a punished hero's game | 2026-12-19, [#1803](https://github.com/NetHack/NetHack/issues/1803) |
| day-01 | [UB-077](day-01/UB-077.md) | Division by zero for a known "spell" without a level | 2026-12-19, [#1804](https://github.com/NetHack/NetHack/issues/1804) |
| day-01 | [UB-078](day-01/UB-078.md) | #wizfliplevel tears a shopkeeper's long worm tail off | 2026-12-19, [#1805](https://github.com/NetHack/NetHack/issues/1805) |
| day-01 | [UB-102](day-01/UB-102.md) | selection.randline() off the map never ends | 2026-12-19, [#1806](https://github.com/NetHack/NetHack/issues/1806) |
| day-01 | [UB-066](day-01/UB-066.md) | A magic portal that a wizard wished for reads outside dungeons[] | 2026-12-19, [#1807](https://github.com/NetHack/NetHack/issues/1807) |
| day-01 | [UB-075](day-01/UB-075.md) | "(null) was trapped" after a fatal riding accident | 2026-12-19, [#1808](https://github.com/NetHack/NetHack/issues/1808) |
| day-01 | [UB-007](day-01/UB-007.md) | strNsubst() can write one byte past its work buffer | 2026-12-19, [#1809](https://github.com/NetHack/NetHack/issues/1809) |
| day-01 | [UB-006](day-01/UB-006.md) | s_suffix("") reads before its buffer | 2026-12-19, [#1810](https://github.com/NetHack/NetHack/issues/1810) |
| day-02 | [UB-010](day-02/UB-010.md) | des.object() returns an object that merged into a monster's inventory | 2026-12-20, [#1816](https://github.com/NetHack/NetHack/issues/1816) |
| day-02 | [UB-003](day-02/UB-003.md) | split_rects() reads removed rectangles | 2026-12-20, [#1817](https://github.com/NetHack/NetHack/issues/1817) |
| day-02 | [UB-021](day-02/UB-021.md) | A memory-limited Lua state cannot allocate while its collector is stopped | 2026-12-20, [#1818](https://github.com/NetHack/NetHack/issues/1818) |
| day-02 | [UB-014](day-02/UB-014.md) | Vaults are filled with gold twice | 2026-12-20, [#1819](https://github.com/NetHack/NetHack/issues/1819) |
| day-02 | [UB-020](day-02/UB-020.md) | The Rogue level's rooms are never filled | 2026-12-20, [#1820](https://github.com/NetHack/NetHack/issues/1820) |
| day-02 | [UB-079-082](day-02/UB-079-082.md) | Subrooms of subrooms: lost on reload, and not flipped | 2026-12-20, [#1821](https://github.com/NetHack/NetHack/issues/1821) |
| day-02 | [UB-016](day-02/UB-016.md) | A dungeon's alignment is never used | 2026-12-20, [#1822](https://github.com/NetHack/NetHack/issues/1822) |
| day-02 | [UB-018](day-02/UB-018.md) | Non-co-aligned altars and monsters draw their alignment twice or three times | 2026-12-20, [#1823](https://github.com/NetHack/NetHack/issues/1823) |
| day-02 | [UB-008](day-02/UB-008.md) | align_shift() keeps the previous level's alignment within a turn | 2026-12-20, [#1824](https://github.com/NetHack/NetHack/issues/1824) |
| day-03 | [UB-031](day-03/UB-031.md) | Trap missiles hit well-armored monsters more often | 2026-12-21, [#1830](https://github.com/NetHack/NetHack/issues/1830) |
| day-03 | [UB-028](day-03/UB-028.md) | Any gold keeps a monster from flowing under a door | 2026-12-21, [#1831](https://github.com/NetHack/NetHack/issues/1831) |
| day-03 | [UB-030](day-03/UB-030.md) | A leashed pet is not pulled to the squares beside the hero | 2026-12-21, [#1832](https://github.com/NetHack/NetHack/issues/1832) |
| day-03 | [UB-058](day-03/UB-058.md) | The hero cannot walk from a pit into the next one | 2026-12-21, [#1833](https://github.com/NetHack/NetHack/issues/1833) |
| day-03 | [UB-060](day-03/UB-060.md) | Zapping digging from a pit opens doors and undiggable rock | 2026-12-21, [#1834](https://github.com/NetHack/NetHack/issues/1834) |
| day-03 | [UB-033](day-03/UB-033.md) | Any contribution makes up for a whole robbery | 2026-12-21, [#1835](https://github.com/NetHack/NetHack/issues/1835) |
| day-03 | [UB-032](day-03/UB-032.md) | Gem prices on a bill stop updating after a missing object | 2026-12-21, [#1836](https://github.com/NetHack/NetHack/issues/1836) |
| day-03 | [UB-097](day-03/UB-097.md) | Dropping an even number of things takes no time | 2026-12-21, [#1837](https://github.com/NetHack/NetHack/issues/1837) |
| day-03 | [UB-025-026](day-03/UB-025-026.md) | obj_delivery(): objects arrive in the wrong pass and never scatter | 2026-12-21, [#1838](https://github.com/NetHack/NetHack/issues/1838) |
| day-04 | [UB-035](day-04/UB-035.md) | A monster burning up changes the rest of the explosion | 2026-12-22, [#1843](https://github.com/NetHack/NetHack/issues/1843) |
| day-04 | [UB-036](day-04/UB-036.md) | Swapping with a pet checks the wrong square for a boulder | 2026-12-22, [#1844](https://github.com/NetHack/NetHack/issues/1844) |
| day-04 | [UB-037](day-04/UB-037.md) | A nymph waits the whole delay for armor already coming off | 2026-12-22, [#1845](https://github.com/NetHack/NetHack/issues/1845) |
| day-04 | [UB-042](day-04/UB-042.md) | A hero can only wrap itself around a long worm's tail | 2026-12-22, [#1846](https://github.com/NetHack/NetHack/issues/1846) |
| day-04 | [UB-045](day-04/UB-045.md) | A hero never knocks anything out of a doorway | 2026-12-22, [#1847](https://github.com/NetHack/NetHack/issues/1847) |
| day-04 | [UB-049](day-04/UB-049.md) | A hero turned grid bug can still land diagonally from a steed | 2026-12-22, [#1848](https://github.com/NetHack/NetHack/issues/1848) |
| day-04 | [UB-054](day-04/UB-054.md) | Sitting in water never wets the boots | 2026-12-22, [#1849](https://github.com/NetHack/NetHack/issues/1849) |
| day-04 | [UB-055](day-04/UB-055.md) | A demon cannot pray to a chaotic god | 2026-12-22, [#1850](https://github.com/NetHack/NetHack/issues/1850) |
| day-04 | [UB-063](day-04/UB-063.md) | Demonbane may banish a demon to the Castle | 2026-12-22, [#1851](https://github.com/NetHack/NetHack/issues/1851) |
| day-05 | [UB-013](day-05/UB-013.md) | Mimics posing as eggs keep unhatchable monster types | 2026-12-23, [#1853](https://github.com/NetHack/NetHack/issues/1853) |
| day-05 | [UB-017](day-05/UB-017.md) | Mimic boulders are never moved off traps | 2026-12-23, [#1854](https://github.com/NetHack/NetHack/issues/1854) |
| day-05 | [UB-011](day-05/UB-011.md) | Niche corpses are always female and skip object initialization | 2026-12-23, [#1855](https://github.com/NetHack/NetHack/issues/1855) |
| day-05 | [UB-009](day-05/UB-009.md) | makemon() gives an MM_EMIN minion a parentmid of 0 | 2026-12-23, [#1856](https://github.com/NetHack/NetHack/issues/1856) |
| day-05 | [UB-024](day-05/UB-024.md) | Entering an empty shop compares pointers into one buffer | 2026-12-23, [#1857](https://github.com/NetHack/NetHack/issues/1857) |
| day-05 | [UB-040](day-05/UB-040.md) | Entering a throne room or zoo wakes the wrong room's monsters | 2026-12-23, [#1858](https://github.com/NetHack/NetHack/issues/1858) |
| day-05 | [UB-044](day-05/UB-044.md) | A blessed potion of polymorph draws its time limit twice | 2026-12-23, [#1859](https://github.com/NetHack/NetHack/issues/1859) |
| day-05 | [UB-071](day-05/UB-071.md) | Force-fighting marks the wrong spot after the hero is teleported | 2026-12-23, [#1860](https://github.com/NetHack/NetHack/issues/1860) |
| day-05 | [UB-073](day-05/UB-073.md) | The hero is asked about level teleporters that can't work | 2026-12-23, [#1861](https://github.com/NetHack/NetHack/issues/1861) |
| day-05 | [UB-061](day-05/UB-061.md) | A question during queued commands swallows one of them | 2026-12-23, [#1862](https://github.com/NetHack/NetHack/issues/1862) |
| day-06 | [UB-027](day-06/UB-027.md) | Slippery fingers update the status line backwards | 2026-12-23, [#1865](https://github.com/NetHack/NetHack/issues/1865) |
| day-06 | [UB-038](day-06/UB-038.md) | A cancelled Medusa never "doesn't look all that ugly" | 2026-12-23, [#1866](https://github.com/NetHack/NetHack/issues/1866) |
| day-06 | [UB-039](day-06/UB-039.md) | Looking around inside an engulfer shows the hero as the engulfer | 2026-12-23, [#1867](https://github.com/NetHack/NetHack/issues/1867) |
| day-06 | [UB-048](day-06/UB-048.md) | Slippery gloves are named "(being worn); slippery)" | 2026-12-23, [#1868](https://github.com/NetHack/NetHack/issues/1868) |
| day-06 | [UB-051](day-06/UB-051.md) | A second death under a drawbridge passes an empty message | 2026-12-23, [#1869](https://github.com/NetHack/NetHack/issues/1869) |
| day-06 | [UB-052](day-06/UB-052.md) | Floating up while in a web is told as if in a bear trap | 2026-12-23, [#1870](https://github.com/NetHack/NetHack/issues/1870) |
| day-06 | [UB-057](day-06/UB-057.md) | "more info" about a marauding orc cannot be asked for directly | 2026-12-23, [#1871](https://github.com/NetHack/NetHack/issues/1871) |
| day-06 | [UB-059](day-06/UB-059.md) | Looking up a fruit garbles its name | 2026-12-23, [#1872](https://github.com/NetHack/NetHack/issues/1872) |
| day-06 | [UB-062](day-06/UB-062.md) | The Staff of Aesculapius says "You feel better." twice | 2026-12-23, [#1873](https://github.com/NetHack/NetHack/issues/1873) |
| day-07 | [UB-072](day-07/UB-072.md) | cinv_ansimpleoname() tests strncmp() backwards | 2026-12-24, [#1874](https://github.com/NetHack/NetHack/issues/1874) |
| day-07 | [UB-074](day-07/UB-074.md) | A lone thing in use has no heading | 2026-12-24, [#1875](https://github.com/NetHack/NetHack/issues/1875) |
| day-07 | [UB-023](day-07/UB-023.md) | A checkpoint brings back an engraving's worn-off start | 2026-12-24, [#1876](https://github.com/NetHack/NetHack/issues/1876) |
| day-07 | [UB-015](day-07/UB-015.md) | The fruit option can name the fruit after a real food | 2026-12-24, [#1877](https://github.com/NetHack/NetHack/issues/1877) |
| day-07 | [UB-080](day-07/UB-080.md) | The time a game began shifts by an hour | 2026-12-24, [#1878](https://github.com/NetHack/NetHack/issues/1878) |
| day-07 | [UB-083](day-07/UB-083.md) | DECgraphics is never turned on for a terminal that has it | 2026-12-24, [#1879](https://github.com/NetHack/NetHack/issues/1879) |
| day-07 | [UB-084](day-07/UB-084.md) | A bad pickup_types is reported without the bad part | 2026-12-24, [#1880](https://github.com/NetHack/NetHack/issues/1880) |
| day-07 | [UB-085](day-07/UB-085.md) | #saveoptions reverses some lists | 2026-12-24, [#1881](https://github.com/NetHack/NetHack/issues/1881) |
| day-07 | [UB-087](day-07/UB-087.md) | A saved roguesymset can't be read back | 2026-12-24, [#1882](https://github.com/NetHack/NetHack/issues/1882) |
| day-08 | [UB-086](day-08/UB-086.md) | A symbol line can read past its comma | 2026-12-24, [#1890](https://github.com/NetHack/NetHack/issues/1890) |
| day-08 | [UB-089](day-08/UB-089.md) | A class of objects customizes one object | 2026-12-24, [#1891](https://github.com/NetHack/NetHack/issues/1891) |
| day-08 | [UB-088](day-08/UB-088.md) | The glyph of water is called "flask of nwater" | 2026-12-24, [#1892](https://github.com/NetHack/NetHack/issues/1892) |
| day-08 | [UB-092](day-08/UB-092.md) | >-1% and <101% are refused | 2026-12-24, [#1893](https://github.com/NetHack/NetHack/issues/1893) |
| day-08 | [UB-093](day-08/UB-093.md) | The menu gives some highlights the wrong attributes | 2026-12-24, [#1894](https://github.com/NetHack/NetHack/issues/1894) |
| day-08 | [UB-094](day-08/UB-094.md) | The symbol for pets is looked up twice | 2026-12-24, [#1895](https://github.com/NetHack/NetHack/issues/1895) |
| day-08 | [UB-095](day-08/UB-095.md) | number_pad loses the commands of meta keys | 2026-12-24, [#1896](https://github.com/NetHack/NetHack/issues/1896) |
| day-08 | [UB-043-053-056-070](day-08/UB-043-053-056-070.md) | Four small message typos | 2026-12-24, [#1897](https://github.com/NetHack/NetHack/issues/1897) |
| day-08 | [UB-050-064-065](day-08/UB-050-064-065.md) | Three wizard-mode display bugs | 2026-12-24, [#1898](https://github.com/NetHack/NetHack/issues/1898) |
| day-09 | [UB-001](day-09/UB-001.md) | The groff check treats any nroff as groff | 2026-12-24, [#1901](https://github.com/NetHack/NetHack/issues/1901) |
| day-09 | [UB-100-107](day-09/UB-100-107.md) | linux.501 can't build libnh.a: it asks for the old Lua archive | 2026-12-24, [#1902](https://github.com/NetHack/NetHack/issues/1902) |
| day-09 | [UB-005](day-09/UB-005.md) | pmatchz() is declared but not defined | 2026-12-24, [#1903](https://github.com/NetHack/NetHack/issues/1903) |
| day-09 | [UB-004](day-09/UB-004.md) | The RNG functions accept non-positive bounds in a release build | not filed: [#1863](https://github.com/NetHack/NetHack/pull/1863), by someone else, reports and fixes it |
| day-09 | [UB-002](day-09/UB-002.md) | Room order for equal lx depends on the C library | 2026-12-24, [#1904](https://github.com/NetHack/NetHack/issues/1904) |
| maybe | [UB-022](maybe/UB-022.md) | Random draws in one call's arguments come in a platform's order | 2026-12-24, [#1905](https://github.com/NetHack/NetHack/issues/1905) |
| maybe | [UB-104](maybe/UB-104.md) | Option patterns go to regcomp() unchecked | 2026-12-24, [#1906](https://github.com/NetHack/NetHack/issues/1906) |
| day-10 | [UB-108](day-10/UB-108.md) | The stash prompt can overflow getobj()'s qbuf | 2026-12-24, [#1907](https://github.com/NetHack/NetHack/issues/1907) |
| day-10 | [UB-114](day-10/UB-114.md) | A panic save is no longer marked as one | 2026-12-24, [#1908](https://github.com/NetHack/NetHack/issues/1908) |
| day-10 | [UB-115](day-10/UB-115.md) | Monsters hiding under objects are revealed when a level is loaded | 2026-12-24, [#1909](https://github.com/NetHack/NetHack/issues/1909) |
| day-10 | [UB-112](day-10/UB-112.md) | mention_decor is read from the wrong file when --nethackrc is used | 2026-12-24, [#1910](https://github.com/NetHack/NetHack/issues/1910) |
| day-10 | [UB-109](day-10/UB-109.md) | A giant ant corpse is always "male" or "female" | 2026-12-24, [#1911](https://github.com/NetHack/NetHack/issues/1911) |
| day-11 | [UB-113](day-11/UB-113.md) | Wizard-mode terrain wishes still count as wishes | 2026-12-24, [#1912](https://github.com/NetHack/NetHack/issues/1912) |
| day-11 | [UB-111](day-11/UB-111.md) | A stray command-line argument is blamed on the option before it | 2026-12-24, [#1913](https://github.com/NetHack/NetHack/issues/1913) |
| day-11 | [UB-110](day-11/UB-110.md) | #wizthrowranges shows the wrong t-units for ammunition thrown by hand | 2026-12-24, [#1914](https://github.com/NetHack/NetHack/issues/1914) |
| day-11 | [UB-116](day-11/UB-116.md) | In wizard mode, sorting objects sets something_worth_saving after the game is over | 2026-12-24, [#1915](https://github.com/NetHack/NetHack/issues/1915) |
| day-11 | [UB-106](day-11/UB-106.md) | macOS.501 with WANT_LIBNH: recover needs lua_support, which is gone | 2026-12-24, [#1916](https://github.com/NetHack/NetHack/issues/1916) |
