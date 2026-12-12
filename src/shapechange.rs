//! Shapechangers taking a new form (`mon.c`), as far as making a monster
//! needs it: a new chameleon, doppelganger, sandestin or vampire picks its
//! first shape.
//!
//! C: mon.c

use crate::game::{Game, MonsterId};
use crate::tables::MonsterType;
use crate::tables::ids::*;

/// C `I_SPECIAL` (`prop.h`): in `worn_mask`, the monster should
/// recheck its gear on its next turn.
const I_SPECIAL: i64 = 0x2000_0000;

/// C `nasties[]` (`wizard.c`).
const NASTIES: [i16; 44] = [
    PM_COCKATRICE,
    PM_ETTIN,
    PM_STALKER,
    PM_MINOTAUR,
    PM_OWLBEAR,
    PM_PURPLE_WORM,
    PM_XAN,
    PM_UMBER_HULK,
    PM_XORN,
    PM_ZRUTY,
    PM_LEOCROTTA,
    PM_BALUCHITHERIUM,
    PM_CARNIVOROUS_APE,
    PM_FIRE_ELEMENTAL,
    PM_JABBERWOCK,
    PM_IRON_GOLEM,
    PM_OCHRE_JELLY,
    PM_GREEN_SLIME,
    PM_DISPLACER_BEAST,
    PM_GENETIC_ENGINEER,
    PM_BLACK_DRAGON,
    PM_RED_DRAGON,
    PM_ARCH_LICH,
    PM_VAMPIRE_LEADER,
    PM_MASTER_MIND_FLAYER,
    PM_DISENCHANTER,
    PM_WINGED_GARGOYLE,
    PM_STORM_GIANT,
    PM_OLOG_HAI,
    PM_ELF_NOBLE,
    PM_ELVEN_MONARCH,
    PM_OGRE_TYRANT,
    PM_CAPTAIN,
    PM_GREMLIN,
    PM_SILVER_DRAGON,
    PM_ORANGE_DRAGON,
    PM_GREEN_DRAGON,
    PM_YELLOW_DRAGON,
    PM_GUARDIAN_NAGA,
    PM_FIRE_GIANT,
    PM_ALEAX,
    PM_COUATL,
    PM_HORNED_DEVIL,
    PM_BARBED_DEVIL,
];

/// The shapechanger type monster type `species` changes as, or `NON_PM`.
/// C: mon.c:pm_to_cham()
pub fn shapeshifter_of(species: i16) -> i16 {
    if (0..NUMMONS).contains(&species)
        && crate::tables::MONSTERS[species as usize].is_shapeshifter()
    {
        species
    } else {
        NON_PM
    }
}

fn monster_symbol_upper(monster_type: &MonsterType) -> bool {
    (crate::tables::DEF_MONSYMS[monster_type.symbol as usize].symbol as u8).is_ascii_uppercase()
}

impl Game {
    fn rogue_level(&self) -> bool {
        self.topology.is_named(self.hero.level, "rogue")
    }

    fn genocided(&self, species: i16) -> bool {
        u16::from(self.monster_vitals[species as usize].flags) & G_GENOD != 0
    }

    /// A random nasty monster type, below difficulty `difcap` if possible.
    /// C: wizard.c:pick_nasty()
    pub fn pick_nasty(&mut self, difcap: i32) -> i16 {
        let mut res = NASTIES[self.rng.below(NASTIES.len() as i32) as usize];
        if self.rogue_level() && !monster_symbol_upper(&self.monster_types[res as usize]) {
            res = NASTIES[self.rng.below(NASTIES.len() as i32) as usize];
        }
        let m = &self.monster_types[res as usize];
        let wrong_place = m.generation_flags
            & if self.hero_in_gehennom() {
                G_NOHELL
            } else {
                G_HELL
            }
            != 0;
        let alt = if self.genocided(res)
            || (difcap > 0 && i32::from(m.difficulty) >= difcap)
            || wrong_place
        {
            crate::monster_type::big_to_little(i32::from(res)) as i16
        } else {
            res
        };
        if alt != res && !self.genocided(alt) {
            let name = self.monster_types[alt as usize].names[2].unwrap_or_default();
            let last = name.rsplit_once(' ').map(|(_, l)| l);
            if !name.starts_with("baby ") && !matches!(last, Some("hatchling" | "pup" | "cub")) {
                res = alt;
            }
        }
        res
    }

    /// A random animal type.
    /// C: mon.c:pick_animal()
    /// C: mon.c:mon_animal_list()
    pub fn pick_animal(&mut self) -> i16 {
        let animals: Vec<i16> = (LOW_PM..SPECIAL_PM)
            .filter(|&i| self.monster_types[i as usize].is_animal())
            .collect();
        let mut res = animals[self.rng.below(animals.len() as i32) as usize];
        if self.rogue_level() && !monster_symbol_upper(&self.monster_types[res as usize]) {
            res = animals[self.rng.below(animals.len() as i32) as usize];
        }
        res
    }

    /// Whether monster `monster` carries an item of the endgame quest.
    /// C: wizard.c:mon_has_special()
    pub fn monster_has_special_item(&self, monster: MonsterId) -> bool {
        self.objects
            .object_chain(self.monsters.get(monster).inventory)
            .into_iter()
            .any(|o| {
                let o = self.objects.get(o);
                matches!(
                    o.kind,
                    AMULET_OF_YENDOR
                        | BELL_OF_OPENING
                        | CANDELABRUM_OF_INVOCATION
                        | SPE_BOOK_OF_THE_DEAD
                ) || i16::from(o.artifact) >= ART_ORB_OF_DETECTION
            })
    }

    /// A doppelganger's role form: a random player-monster type. C takes
    /// one from the high-score list 12 times in 13; that file is not
    /// ported yet, so the list is empty, as for C without a record file.
    /// C: topten.c:tt_doppel()
    fn doppelganger_topten_form(&mut self) -> i16 {
        let _ = self.rng.below(13);
        self.rng.range(
            i32::from(PM_WIZARD - PM_ARCHEOLOGIST) + 1,
            i32::from(PM_ARCHEOLOGIST),
        ) as i16
    }

    /// A vampire's next shape: a bat, a fog cloud, a wolf (for lords and
    /// Vlad), or its own.
    /// C: mon.c:pickvampshape()
    fn pick_vampire_shape(&mut self, monster: MonsterId) -> i16 {
        let m = self.monsters.get(monster);
        let cham = m.shapeshifter_species;
        let in_own_form = m.species == cham;
        let (monster_x, monster_y) = (m.x, m.y);
        let uppercase_only = self.rogue_level();
        let mut wolfchance = 10;
        let mut species = cham;
        let mut stage = cham;
        if stage == PM_VLAD_THE_IMPALER {
            if self.monster_has_special_item(monster) {
                stage = NON_PM;
            } else {
                wolfchance = 3;
                stage = PM_VAMPIRE_LEADER;
            }
        }
        if stage == PM_VAMPIRE_LEADER {
            if self.rng.below(wolfchance) == 0
                && !uppercase_only
                && !(self.is_pool(monster_x, monster_y) || self.is_lava(monster_x, monster_y))
            {
                species = PM_WOLF;
                stage = NON_PM;
            } else {
                stage = PM_VAMPIRE;
            }
        }
        if stage == PM_VAMPIRE {
            species = if self.rng.below(4) == 0 && !uppercase_only {
                PM_FOG_CLOUD
            } else {
                PM_VAMPIRE_BAT
            };
        }
        if self.genocided(species) || (!in_own_form && self.rng.below(4) == 0) {
            return cham;
        }
        species
    }

    /// C: mon.c:isspecmon()
    fn is_special_monster(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        m.is_shopkeeper || m.is_priest || m.is_guard || m.id == self.quest_status.leader_id
    }

    /// C: mon.c:validspecmon()
    fn valid_special_monster(&self, monster: MonsterId, species: i16) -> bool {
        if species == NON_PM {
            return true;
        }
        if self.accept_new_form(monster, species).is_none() {
            return false;
        }
        if self.is_special_monster(monster) {
            let monster_type = &self.monster_types[species as usize];
            if monster_type.cant_pick_up() || !monster_type.has_head() {
                return false;
            }
        }
        true
    }

    /// The form shapechanger `monster` takes next, or `NON_PM`.
    ///
    /// C lets a wizard-mode player choose the form; that is not ported.
    /// C: mon.c:select_newcham_form()
    pub fn select_new_form(&mut self, monster: MonsterId) -> i16 {
        let mut species = NON_PM;
        match self.monsters.get(monster).shapeshifter_species {
            PM_SANDESTIN => {
                if self.rng.below(7) != 0 {
                    let cap = i32::from(self.monster_types[PM_ARCHON as usize].difficulty) - 1;
                    species = self.pick_nasty(cap);
                }
            }
            PM_DOPPELGANGER => {
                if self.rng.below(7) == 0 {
                    let cap = i32::from(self.monster_types[PM_JABBERWOCK as usize].difficulty) - 1;
                    species = self.pick_nasty(cap);
                } else if self.rng.below(3) != 0 {
                    species = self.doppelganger_topten_form();
                } else if self.rng.below(3) == 0 {
                    species = self.rng.range(
                        i32::from(PM_APPRENTICE - PM_STUDENT) + 1,
                        i32::from(PM_STUDENT),
                    ) as i16;
                    if species == self.role.guard_species {
                        species = NON_PM;
                    }
                } else {
                    let mut tryct = 5;
                    loop {
                        species = self
                            .rng
                            .range(i32::from(SPECIAL_PM - LOW_PM), i32::from(LOW_PM))
                            as i16;
                        let m = &self.monster_types[species as usize];
                        if m.humanoid() && m.can_polymorph_into() {
                            break;
                        }
                        tryct -= 1;
                        if tryct == 0 {
                            break;
                        }
                    }
                    if tryct == 0 {
                        species = NON_PM;
                    }
                }
            }
            PM_CHAMELEON => {
                if self.rng.below(3) == 0 {
                    species = self.pick_animal();
                }
            }
            PM_VLAD_THE_IMPALER | PM_VAMPIRE_LEADER | PM_VAMPIRE => {
                species = self.pick_vampire_shape(monster);
            }
            NON_PM => {
                assert!(
                    self.which_armor(monster, W_ARM).is_none(),
                    "dragon armor forms are not ported yet"
                );
            }
            _ => {}
        }
        if species == NON_PM {
            let mut tryct = 50;
            loop {
                species = self
                    .rng
                    .range(i32::from(SPECIAL_PM - LOW_PM), i32::from(LOW_PM))
                    as i16;
                tryct -= 1;
                let retry = tryct > 0
                    && !self.valid_special_monster(monster, species)
                    && (tryct > 40
                        && self.rogue_level()
                        && !monster_symbol_upper(&self.monster_types[species as usize]));
                if !retry {
                    break;
                }
            }
        }
        species
    }

    /// Monster type `species` if shapechanger `monster` may take that form.
    /// C: mon.c:accept_newcham_form()
    fn accept_new_form(&self, monster: MonsterId, species: i16) -> Option<i16> {
        if species == NON_PM || self.genocided(species) {
            return None;
        }
        let mdat = &self.monster_types[species as usize];
        if mdat.is_placeholder() {
            return None;
        }
        if mdat.is_player_monster() {
            return Some(species);
        }
        let cham = self.monsters.get(monster).shapeshifter_species;
        if mdat.is_shapeshifter() && (0..NUMMONS).contains(&cham) && cham == species {
            return Some(species);
        }
        mdat.can_polymorph_into().then_some(species)
    }

    /// Changes monster `monster`'s gender to suit form `mdat`, or sometimes at
    /// random.
    /// C: mon.c:mgender_from_permonst()
    fn gender_from_species(&mut self, monster: MonsterId, mdat: i16) {
        let monster_type = self.monster_types[mdat as usize];
        let cham = self.monsters.get(monster).shapeshifter_species;
        let vampshifter = matches!(cham, PM_VAMPIRE | PM_VAMPIRE_LEADER | PM_VLAD_THE_IMPALER);
        if monster_type.is_male() {
            self.monsters.get_mut(monster).female = false;
        } else if monster_type.is_female() {
            self.monsters.get_mut(monster).female = true;
        } else if !monster_type.is_neuter()
            && self.rng.below(10) == 0
            && !(monster_type.is_vampire() || vampshifter)
        {
            let m = self.monsters.get_mut(monster);
            m.female = !m.female;
        }
    }

    /// Gives shapechanger `monster` form `mdat`, or a new random form for
    /// `None`; true if it changed.
    ///
    /// C also handles monsters that are not shapechangers, with messages
    /// and the effects on gear and on the hero; this is the part a new
    /// monster, without gear, needs.
    /// C: mon.c:newcham()
    pub fn new_shape(&mut self, monster: MonsterId, mdat: Option<i16>) -> bool {
        let m = self.monsters.get(monster);
        assert!(
            m.inventory.is_none() && m.worm_number == 0 && m.appearance_type == 0 && !m.leashed,
            "changing the form of a monster with gear, a tail or a disguise is not ported yet"
        );
        assert!(
            m.shapeshifter_species != NON_PM,
            "polymorphing non-shapechangers is not ported yet"
        );
        let olddata = m.species;
        let mdat = match mdat {
            None => {
                let mut mdat = None;
                let rogue = self.rogue_level();
                for tryct in (1..=20).rev() {
                    let species = self.select_new_form(monster);
                    mdat = self.accept_new_form(monster, species);
                    if tryct > 15
                        && rogue
                        && mdat
                            .is_some_and(|d| !monster_symbol_upper(&self.monster_types[d as usize]))
                    {
                        mdat = None;
                    }
                    if mdat.is_some() {
                        break;
                    }
                }
                let Some(mdat) = mdat else { return false };
                mdat
            }
            Some(mdat) => {
                if u16::from(self.monster_vitals[mdat as usize].flags) & crate::tables::ids::G_GENOD
                    != 0
                {
                    return false;
                }
                mdat
            }
        };
        if mdat == olddata {
            return false;
        }
        self.gender_from_species(monster, mdat);
        let m = self.monsters.get(monster);
        let (hpn, hpd) = (m.hit_points, m.max_hit_points);
        self.new_monster_hit_points(monster, mdat);
        let m = self.monsters.get_mut(monster);
        m.hit_points = (i64::from(hpn) * i64::from(m.hit_points) / i64::from(hpd)) as i32;
        if m.hit_points < 0 || m.hit_points > m.max_hit_points {
            m.hit_points = m.max_hit_points;
        }
        if m.hit_points == 0 {
            m.hit_points = 1;
        }
        m.set_monster_species(&self.monster_types, mdat);
        let old_light = self.monster_types[olddata as usize].emits_light();
        let new_light = self.monster_types[mdat as usize].emits_light();
        if old_light != new_light {
            // It used to give light and now doesn't, or the other way
            // round, or its range changed.
            use crate::light::{LS_MONSTER, LightId};
            if old_light != 0 {
                self.del_light_source(LS_MONSTER, LightId::Monster(monster));
            }
            if new_light != 0 {
                let m = self.monsters.get(monster);
                let (x, y) = (m.x, m.y);
                self.new_light_source(
                    x,
                    y,
                    new_light as i16,
                    LS_MONSTER,
                    LightId::Monster(monster),
                );
            }
        }
        let new_invisible = self.monster_types[mdat as usize].species_invisible();
        let old_invisible = self.monster_types[olddata as usize].species_invisible();
        let m = self.monsters.get_mut(monster);
        if !m.permanently_invisible || old_invisible {
            m.permanently_invisible = new_invisible;
        }
        m.invisible = if m.invisibility_blocked {
            false
        } else {
            m.permanently_invisible
        };
        if m.undetected {
            self.hide_under(monster);
        }
        if mdat == PM_LONG_WORM {
            let wormno = self.get_worm_number();
            self.monsters.get_mut(monster).worm_number = wormno;
            if wormno != 0 {
                let segs = self.rng.below(5);
                self.init_worm(monster, segs);
                let m = self.monsters.get(monster);
                let (monster_x, monster_y) = (m.x, m.y);
                self.place_worm_tail_randomly(monster, monster_x, monster_y);
            }
        }
        let m = self.monsters.get_mut(monster);
        m.ever_seen = false;
        if m.shapeshifter_species == NON_PM && self.monster_types[mdat as usize].symbol == S_VAMPIRE
        {
            m.shapeshifter_species = shapeshifter_of(mdat);
        }
        // possibly_unwield(), mon_break_armor() and mselftouch() have
        // nothing to act on for a monster without gear.
        self.monsters.get_mut(monster).worn_mask |= I_SPECIAL;
        true
    }
}
