// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from do_name.c and mondata.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! What monsters are called in messages (`do_name.c`): their given names,
//! types, titles and pronouns, as the hero sees or senses them.
//!
//! C: do_name.c

use crate::game::Catalog;
use crate::game::{Game, MonsterId};
use crate::monster::MonsterStore;
use crate::monster::creation::APPEARANCE_MONSTER;
use crate::object::names::grammar::{an, capitalized};
use crate::program::Program;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;
use nethack_data::tables::{GENDERS, Gender, MonsterType};

/// Which article [`Game::monster_name_with`] puts before a name.
/// C: ARTICLE_NONE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Article {
    None,
    The,
    /// "a" or "an".
    A,
    /// "your" for a pet, otherwise "the".
    Your,
}

bitflags::bitflags! {
    /// What to leave out of a monster's name, as C's `SUPPRESS_*` bits.
    /// C: x_monnam() suppress
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(crate) struct NameSuppression: u32 {
        const _ = !0;
    }
}

/// C: SUPPRESS_IT
pub(crate) const SUPPRESS_IT: NameSuppression = NameSuppression::from_bits_retain(0x01);
pub(crate) const SUPPRESS_INVISIBLE: NameSuppression = NameSuppression::from_bits_retain(0x02);
pub(crate) const SUPPRESS_HALLUCINATION: NameSuppression = NameSuppression::from_bits_retain(0x04);
pub(crate) const SUPPRESS_SADDLE: NameSuppression = NameSuppression::from_bits_retain(0x08);
pub(crate) const SUPPRESS_MAPPEARANCE: NameSuppression = NameSuppression::from_bits_retain(0x10);
/// Everything above: the monster's exact name.
pub(crate) const EXACT_NAME: NameSuppression = SUPPRESS_IT
    .union(SUPPRESS_INVISIBLE)
    .union(SUPPRESS_HALLUCINATION)
    .union(SUPPRESS_SADDLE)
    .union(SUPPRESS_MAPPEARANCE);
pub(crate) const SUPPRESS_NAME: NameSuppression = NameSuppression::from_bits_retain(0x20);
/// Use "someone" or "something" instead of "it".
pub(crate) const AUGMENT_IT: NameSuppression = NameSuppression::from_bits_retain(0x40);

/// How [`Game::pronoun_gender`] treats a monster that is not seen.
/// C: PRONOUN_NORMAL
#[expect(dead_code, reason = "a value of C's set that nothing uses yet")]
const PRONOUN_NORMAL: u32 = 0;
/// Never "it" for want of seeing the monster.
const PRONOUN_NO_IT: u32 = 1;
/// Random when hallucinating.
const PRONOUN_HALLU: u32 = 2;

/// The name of monster type `monster_type` for a female or male one.
/// C: do_name.c:pmname()
pub(crate) fn species_name(monster_type: &MonsterType, female: bool) -> &'static str {
    monster_type.names[usize::from(female)]
        .or(monster_type.names[2])
        .expect("every monster type has a neutral name")
}

impl Game {
    /// The name for monster `monster` in a message: with `article`,
    /// perhaps an `adjective`, and without what `suppress` (`SUPPRESS_*`)
    /// says to leave out. With `called`, a given name follows the type.
    /// C: do_name.c:x_monnam()
    /// C: do_name.c:bogon_is_pname()
    pub(crate) fn monster_name_with(
        &mut self,
        monster: MonsterId,
        article: Article,
        adjective: Option<&str>,
        suppress: NameSuppression,
        called: bool,
    ) -> String {
        let mut article = article;
        let mut suppress = suppress;
        let m = self.monsters.get(monster);
        let monster_type = self.catalog.monster_types[m.species.index()];
        let (invisible, tame, female) = (m.invisible, m.tameness != 0, m.female);
        let (is_priest, is_minion, is_shopkeeper) = (m.is_priest, m.is_minion, m.is_shopkeeper);
        let (worn_mask, level, appearance) = (m.worn_mask, m.level, m.appearance);
        let appears_as_monster = m.appearance_kind() == APPEARANCE_MONSTER;
        let game_over = self.program.state.game_over;

        if game_over {
            suppress |= SUPPRESS_HALLUCINATION;
        }
        if article == Article::Your && !tame {
            article = Article::The;
        }
        if self.hero.is_engulfed_by(monster) {
            article = Article::The;
            suppress |= SUPPRESS_INVISIBLE;
        }
        let do_hallu = self.hero.hallucination() && !suppress.contains(SUPPRESS_HALLUCINATION);
        let show_invisible = invisible && !suppress.contains(SUPPRESS_INVISIBLE);
        let do_it = !self.can_spot_monster(monster)
            && article != Article::Your
            && !game_over
            && self.hero.steed != Some(monster)
            && !self.hero.is_engulfed_by(monster)
            && !suppress.contains(SUPPRESS_IT);
        let do_saddle = !suppress.contains(SUPPRESS_SADDLE);
        let use_appearance = appears_as_monster && !suppress.contains(SUPPRESS_MAPPEARANCE);
        let do_exact = suppress.contains(EXACT_NAME);
        let do_name = !suppress.contains(SUPPRESS_NAME) || monster_type.type_is_proper_name();

        if do_it {
            if !suppress.contains(AUGMENT_IT) {
                return "it".to_owned();
            }
            let someone = if do_hallu {
                self.rng.below(2) == 0
            } else {
                monster_type.humanoid() && !monster_type.is_animal() && !monster_type.mindless()
            };
            return if someone { "someone" } else { "something" }.to_owned();
        }

        // Priests and minions: don't name an "invisible" priest when that
        // is suppressed, nor hallucinate one.
        if (is_priest || is_minion) && !use_appearance {
            let name = self.priest_name(monster, article, do_exact, do_hallu, show_invisible);
            if article == Article::None
                && let Some(rest) = name.strip_prefix("the ")
            {
                return rest.to_owned();
            }
            return name;
        }

        let monster_name = if use_appearance {
            species_name(&self.catalog.monster_types[appearance as usize], female)
        } else {
            species_name(&monster_type, female)
        };

        // Shopkeepers: use the shopkeeper's name, and the type only for a
        // polymorphed or invisible one.
        if is_shopkeeper && !do_hallu && !use_appearance {
            let name = self.shopkeeper_name(monster);
            if let Some(adjective) = adjective
                && article == Article::The
            {
                return format!("the {adjective} {name}");
            }
            if monster_type.index != i32::from(PM_SHOPKEEPER.0) || show_invisible {
                let invisible_word = if show_invisible { "invisible " } else { "" };
                return format!("{name} the {invisible_word}{monster_name}");
            }
            return name;
        }

        let mut buf = String::new();
        if let Some(adjective) = adjective {
            buf.push_str(adjective);
            buf.push(' ');
        }
        if show_invisible {
            buf.push_str("invisible ");
        }
        if do_saddle
            && worn_mask.contains(W_SADDLE)
            && !self.hero.blind()
            && !self.hero.hallucination()
        {
            buf.push_str("saddled ");
        }
        let has_adjectives = !buf.is_empty();

        let name_at_start;
        let given_name = self.monsters.monster_given_name(monster).map(str::to_owned);
        if do_hallu {
            let (name, code) = self
                .program
                .random_monster_name_and_code(&self.catalog, &mut self.rng);
            buf.push_str(&name);
            name_at_start = matches!(code, Some(b'-' | b'+' | b'='));
        } else if let Some(name) = given_name.filter(|_| do_name) {
            let title =
                nethack_data::support::util::find_substring_ignore_case(name.as_bytes(), b" the ");
            if monster_type.index == i32::from(PM_GHOST.0) {
                let possessive = nethack_data::support::util::s_suffix(name.as_bytes());
                buf.push_str(&String::from_utf8_lossy(&possessive));
                buf.push_str(" ghost");
                name_at_start = true;
            } else if called {
                buf.push_str(&format!("{monster_name} called {name}"));
                name_at_start = monster_type.type_is_proper_name();
            } else if let Some(at) = title.filter(|_| monster_type.is_player_monster()) {
                // "<name> the <adjective> <invisible> <saddled> <rank>"
                let split = at + " the ".len();
                let adjectives = std::mem::take(&mut buf);
                buf = format!("{}{adjectives}{}", &name[..split], &name[split..]);
                article = Article::None;
                name_at_start = true;
            } else {
                buf.push_str(&name);
                name_at_start = true;
            }
        } else if monster_type.is_player_monster() && !self.topology.in_endgame(self.hero.level) {
            let rank = self.hero_extras.rank_title_of(
                i32::from(level),
                monster_type.species_index_of(),
                female,
            );
            buf.push_str(&rank.to_lowercase());
            name_at_start = false;
        } else {
            buf.push_str(monster_name);
            name_at_start = monster_type.type_is_proper_name();
        }

        if name_at_start && (article == Article::Your || !has_adjectives) {
            article = if monster_type.index == i32::from(PM_WIZARD_OF_YENDOR.0) {
                Article::The
            } else {
                Article::None
            };
        } else if monster_type.generation_flags.intersects(G_UNIQ) && article == Article::A {
            article = Article::The;
        }
        match article {
            Article::Your => format!("your {buf}"),
            Article::The => format!("the {buf}"),
            Article::A => an(&buf),
            Article::None => buf,
        }
    }

    /// "<type> called <name>", without an article.
    /// C: do_name.c:l_monnam()
    pub(crate) fn monster_name_called(&mut self, monster: MonsterId) -> String {
        let suppress = self.monsters.suppress_saddle_if_named(monster);
        self.monster_name_with(monster, Article::None, None, suppress, true)
    }

    /// "the <monster>", its given name, or "it".
    /// C: do_name.c:mon_nam()
    pub(crate) fn monster_name(&mut self, monster: MonsterId) -> String {
        let suppress = self.monsters.suppress_saddle_if_named(monster);
        self.monster_name_with(monster, Article::The, None, suppress, false)
    }

    /// Like [`Game::monster_name`], but never "it", and "your" for a pet.
    /// C: do_name.c:noit_mon_nam()
    pub(crate) fn monster_name_never_it(&mut self, monster: MonsterId) -> String {
        let suppress = self.monsters.suppress_saddle_if_named(monster) | SUPPRESS_IT;
        self.monster_name_with(monster, Article::Your, None, suppress, false)
    }

    /// Like [`Game::monster_name`], but never "it"; "the", not "your", for
    /// a pet.
    /// C: do_name.c:noit_or_your_mon_nam()
    pub(crate) fn monster_name_never_it_never_your(&mut self, monster: MonsterId) -> String {
        let suppress = self.monsters.suppress_saddle_if_named(monster) | SUPPRESS_IT;
        self.monster_name_with(monster, Article::The, None, suppress, false)
    }

    /// Like [`Game::monster_name`], but "someone" or "something" for "it".
    /// C: do_name.c:some_mon_nam()
    pub(crate) fn monster_name_or_someone(&mut self, monster: MonsterId) -> String {
        let suppress = self.monsters.suppress_saddle_if_named(monster) | AUGMENT_IT;
        self.monster_name_with(monster, Article::The, None, suppress, false)
    }

    /// C: do_name.c:Monnam()
    pub(crate) fn monster_name_upper(&mut self, monster: MonsterId) -> String {
        capitalized(self.monster_name(monster))
    }

    /// C: do_name.c:noit_Monnam()
    pub(crate) fn monster_name_never_it_upper(&mut self, monster: MonsterId) -> String {
        capitalized(self.monster_name_never_it(monster))
    }

    /// C: do_name.c:noit_or_your_Monnam()
    pub(crate) fn monster_name_never_it_never_your_upper(&mut self, monster: MonsterId) -> String {
        capitalized(self.monster_name_never_it_never_your(monster))
    }

    /// C: do_name.c:Some_Monnam()
    pub(crate) fn monster_name_or_someone_upper(&mut self, monster: MonsterId) -> String {
        capitalized(self.monster_name_or_someone(monster))
    }

    /// The monster's type, without its given name.
    /// C: do_name.c:noname_monnam()
    pub(super) fn monster_name_without_given(
        &mut self,
        monster: MonsterId,
        article: Article,
    ) -> String {
        self.monster_name_with(monster, article, None, SUPPRESS_NAME, false)
    }

    /// The monster's own name, even if the hero does not know it.
    /// C: do_name.c:m_monnam()
    pub(crate) fn monster_exact_name(&mut self, monster: MonsterId) -> String {
        self.monster_name_with(monster, Article::None, None, EXACT_NAME, false)
    }

    /// "your <monster>" for a pet, otherwise "the <monster>".
    /// C: do_name.c:y_monnam()
    pub(crate) fn monster_name_your(&mut self, monster: MonsterId) -> String {
        let article = if self.monsters.get(monster).tameness != 0 {
            Article::Your
        } else {
            Article::The
        };
        let suppress = if self.hero.steed == Some(monster) {
            SUPPRESS_SADDLE
        } else {
            self.monsters.suppress_saddle_if_named(monster)
        };
        self.monster_name_with(monster, article, None, suppress, false)
    }

    /// C: do_name.c:YMonnam()
    pub(crate) fn monster_name_your_upper(&mut self, monster: MonsterId) -> String {
        capitalized(self.monster_name_your(monster))
    }

    /// "The <adjective> <monster>".
    /// C: do_name.c:Adjmonnam()
    pub(crate) fn monster_name_with_adjective(
        &mut self,
        monster: MonsterId,
        adjective: &str,
    ) -> String {
        let suppress = self.monsters.suppress_saddle_if_named(monster);
        capitalized(self.monster_name_with(monster, Article::The, Some(adjective), suppress, false))
    }

    /// "a <monster>".
    /// C: do_name.c:a_monnam()
    pub(crate) fn a_monster_name(&mut self, monster: MonsterId) -> String {
        let suppress = self.monsters.suppress_saddle_if_named(monster);
        self.monster_name_with(monster, Article::A, None, suppress, false)
    }

    /// C: do_name.c:Amonnam()
    pub(crate) fn a_monster_name_upper(&mut self, monster: MonsterId) -> String {
        capitalized(self.a_monster_name(monster))
    }

    /// A monster's name from afar, which on the Astral Plane does not give
    /// a high priest's alignment away.
    /// C: do_name.c:distant_monnam()
    pub(crate) fn distant_monster_name(&mut self, monster: MonsterId, article: Article) -> String {
        let m = self.monsters.get(monster);
        if m.species == PM_HIGH_CLERIC
            && !self.hero.hallucination()
            && self.topology.is_named(self.hero.level, "astral")
            && self.hero.distance_to(m.position.x, m.position.y) > 2
        {
            let the = if article == Article::The { "the " } else { "" };
            let title = if m.female {
                "high priestess"
            } else {
                "high priest"
            };
            return format!("{the}{title}");
        }
        self.monster_name_with(monster, article, None, NameSuppression::empty(), true)
    }

    /// The name of `monster` as the object of `other`'s action: "itself"
    /// and the like when they are the same.
    /// C: do_name.c:mon_nam_too()
    pub(crate) fn monster_name_or_itself(
        &mut self,
        monster: MonsterId,
        other: MonsterId,
    ) -> String {
        if monster != other {
            return self.monster_name(monster);
        }
        match self.pronoun_gender(monster, PRONOUN_HALLU) {
            0 => "himself",
            1 => "herself",
            3 => "themselves",
            _ => "itself",
        }
        .to_owned()
    }

    /// "<name> <verb>s <other text> itself", where `name` already names
    /// `monster`.
    /// C: do_name.c:monverbself()
    pub(crate) fn monster_verb_itself(
        &mut self,
        monster: MonsterId,
        name: &str,
        verb: &str,
        other_text: Option<&str>,
    ) -> String {
        let itself = self.monster_name_or_itself(monster, monster);
        let verbs = crate::object::names::grammar::verb_tense(Some(&itself), verb);
        let mut name = name.to_owned();
        if verb == verbs {
            // A plural verb: "they" or a plural name.
            let plural = crate::object::names::grammar::make_plural(name.as_bytes());
            name = String::from_utf8_lossy(&plural).into_owned();
            if name.eq_ignore_ascii_case("they") {
                let upper = name.starts_with('T');
                name = if upper { "Them" } else { "them" }.to_owned();
            }
        }
        match other_text.filter(|t| !t.is_empty()) {
            Some(text) => format!("{name} {verbs} {text} {itself}"),
            None => format!("{name} {verbs} {itself}"),
        }
    }

    /// The index in `GENDERS` of the pronouns for monster `monster`.
    /// C: mondata.c:pronoun_gender()
    fn pronoun_gender(&mut self, monster: MonsterId, flags: u32) -> usize {
        let override_vis = flags & PRONOUN_NO_IT != 0;
        let random_if_hallucinating = flags & PRONOUN_HALLU != 0;
        if random_if_hallucinating && self.hero.hallucination() {
            // "he", "she", "it" or "they".
            return self.rng.below(4) as usize;
        }
        if !override_vis && !self.can_spot_monster(monster) {
            return 2;
        }
        let m = self.monsters.get(monster);
        let monster_type = &self.catalog.monster_types[m.species.index()];
        if monster_type.is_neuter() {
            return 2;
        }
        if monster_type.humanoid()
            || monster_type.generation_flags.intersects(G_UNIQ)
            || monster_type.type_is_proper_name()
        {
            usize::from(m.female)
        } else {
            2
        }
    }

    fn pronouns(&mut self, monster: MonsterId, flags: u32) -> &'static Gender {
        &GENDERS[self.pronoun_gender(monster, flags)]
    }

    /// "he", "she", "it" or "they" for monster `monster`.
    /// C macro: you.h:mhe()
    pub(crate) fn monster_he(&mut self, monster: MonsterId) -> &'static str {
        self.pronouns(monster, PRONOUN_HALLU).he.unwrap_or("it")
    }

    /// C macro: you.h:mhim()
    pub(crate) fn monster_him(&mut self, monster: MonsterId) -> &'static str {
        self.pronouns(monster, PRONOUN_HALLU).him.unwrap_or("it")
    }

    /// C macro: you.h:mhis()
    pub(crate) fn monster_his(&mut self, monster: MonsterId) -> &'static str {
        self.pronouns(monster, PRONOUN_HALLU).his.unwrap_or("its")
    }

    /// C macro: you.h:noit_mhe()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn monster_he_never_it(&mut self, monster: MonsterId) -> &'static str {
        self.pronouns(monster, PRONOUN_NO_IT | PRONOUN_HALLU)
            .he
            .unwrap_or("it")
    }

    /// C macro: you.h:noit_mhim()
    pub(crate) fn monster_him_never_it(&mut self, monster: MonsterId) -> &'static str {
        self.pronouns(monster, PRONOUN_NO_IT | PRONOUN_HALLU)
            .him
            .unwrap_or("it")
    }

    /// C macro: you.h:noit_mhis()
    pub(super) fn monster_his_never_it(&mut self, monster: MonsterId) -> &'static str {
        self.pronouns(monster, PRONOUN_NO_IT | PRONOUN_HALLU)
            .his
            .unwrap_or("its")
    }
}

impl Program {
    /// A random monster's name, for a hallucinating hero.
    /// C: do_name.c:rndmonnam()
    pub(crate) fn random_monster_name(&mut self, catalog: &Catalog, rng: &mut GameRng) -> String {
        self.random_monster_name_and_code(catalog, rng).0
    }

    /// [`Program::random_monster_name`], with a made-up monster's name code.
    /// C: do_name.c:rndmonnam()
    pub(crate) fn random_monster_name_and_code(
        &mut self,
        catalog: &Catalog,
        rng: &mut GameRng,
    ) -> (String, Option<u8>) {
        const BOGUSMONSIZE: i32 = 100;
        let name = loop {
            let name = rng
                .below_on_display_rng(i32::from(SPECIAL_PM.0) + BOGUSMONSIZE - i32::from(LOW_PM.0))
                + i32::from(LOW_PM.0);
            if name >= i32::from(SPECIAL_PM.0) {
                break name;
            }
            let monster_type = &catalog.monster_types[name as usize];
            if !monster_type.type_is_proper_name()
                && !monster_type.generation_flags.intersects(G_NOGEN)
            {
                break name;
            }
        };
        if name >= i32::from(SPECIAL_PM.0) {
            return self.bogus_monster_name_and_code(rng);
        }
        let gender = rng.below_on_display_rng(2) as usize;
        let names = &catalog.monster_types[name as usize].names;
        let name = names[gender]
            .or(names[2])
            .expect("every monster type has a neutral name");
        (name.to_owned(), None)
    }
}

impl MonsterStore {
    /// Monster `monster`'s type's name, for its gender.
    /// C: do_name.c:mon_pmname()
    /// C: do_name.c:Mgender()
    pub(crate) fn monster_species_name(
        &self,
        catalog: &Catalog,
        monster: MonsterId,
    ) -> &'static str {
        let m = self.get(monster);
        species_name(&catalog.monster_types[m.species.index()], m.female)
    }

    /// What to call `monster` whatever the hero knows, with where it is if it
    /// is anywhere, and what it really is.
    /// C: do_name.c:minimal_monnam()
    pub(crate) fn minimal_monster_name(&self, catalog: &Catalog, monster: MonsterId) -> String {
        let m = self.get(monster);
        let name =
            |species: Species| species_name(&catalog.monster_types[species.index()], m.female);
        let manner = match (m.tameness != 0, m.peaceful) {
            (true, _) => "tame ",
            (false, true) => "peaceful ",
            (false, false) => "",
        };
        let mut text = format!("{manner}{}", name(m.species));
        if m.position != (Coord { x: 0, y: 0 }) {
            text.push_str(&format!(" <{},{}>", m.position.x, m.position.y));
        }
        if m.shapeshifter_species != NON_PM {
            text.push_str(&format!("{{{}}}", name(m.shapeshifter_species)));
        }
        text
    }
}

impl Program {
    /// The name of a monster there is not.
    /// C: do_name.c:bogusmon()
    pub(crate) fn bogus_monster_name(&mut self, rng: &mut GameRng) -> String {
        self.bogus_monster_name_and_code(rng).0
    }

    /// The name of a monster there is not, and the code in front of it for
    /// what kind of name it is, if any.
    /// C: do_name.c:bogusmon()
    fn bogus_monster_name_and_code(&mut self, rng: &mut GameRng) -> (String, Option<u8>) {
        const MD_PAD_BOGONS: usize = 20;
        let name = self.random_text_line(rng, "bogusmon", MD_PAD_BOGONS, true);
        if name.is_empty() {
            return ("bogon".to_owned(), None);
        }
        match name.strip_prefix(['-', '_', '+', '|', '=']) {
            Some(rest) => (rest.to_owned(), Some(name.as_bytes()[0])),
            None => (name, None),
        }
    }
}

impl MonsterStore {
    /// Whether monster `monster` has a given name.
    /// C macro: mextra.h:has_mgivenname()
    pub(crate) fn monster_has_given_name(&self, monster: MonsterId) -> bool {
        self.monster_given_name(monster).is_some()
    }

    /// Monster `monster`'s given name, if any.
    /// C macro: mextra.h:MGIVENNAME()
    pub(crate) fn monster_given_name(&self, monster: MonsterId) -> Option<&str> {
        self.get(monster)
            .extensions
            .as_ref()
            .and_then(|x| x.given_name.as_deref())
    }

    /// Takes away monster `monster`'s given name.
    /// C: do_name.c:free_mgivenname()
    pub(super) fn remove_monster_given_name(&mut self, monster: MonsterId) {
        if let Some(x) = self.get_mut(monster).extensions.as_mut() {
            x.given_name = None;
        }
    }

    fn suppress_saddle_if_named(&self, monster: MonsterId) -> NameSuppression {
        if self.monster_has_given_name(monster) {
            SUPPRESS_SADDLE
        } else {
            NameSuppression::empty()
        }
    }

    /// Names monster `monster` `name` (cut to `PL_PSIZ - 1` bytes).
    /// C: do_name.c:christen_monst()
    /// C: do_name.c:new_mgivenname()
    pub(crate) fn name_monster(&mut self, monster: MonsterId, name: &str) {
        let name = if name.len() + 1 > crate::object::artifact::PL_PSIZ {
            &name[..crate::object::artifact::PL_PSIZ - 1]
        } else {
            name
        };
        let x = self
            .get_mut(monster)
            .extensions
            .get_or_insert_with(Default::default);
        x.given_name = (!name.is_empty()).then(|| name.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_data::tables::MONSTERS;

    /// C's pmname() in do_name.c: the gendered name if the type has one,
    /// else the neutral name.
    #[test]
    fn types_are_named_for_the_gender() {
        for (species, female, expected) in [
            (PM_CAVE_DWELLER, false, "caveman"),
            (PM_CAVE_DWELLER, true, "cavewoman"),
            (PM_AMOROUS_DEMON, true, "succubus"),
            (PM_AMOROUS_DEMON, false, "incubus"),
            (PM_NEWT, false, "newt"),
            (PM_NEWT, true, "newt"),
            (PM_ELF_NOBLE, true, "elf-lady"),
        ] {
            assert_eq!(species_name(&MONSTERS[species.index()], female), expected);
        }
    }
}
