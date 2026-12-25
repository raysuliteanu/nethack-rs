// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from cmd.c and selvar.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) 2024 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! The menus of what can be done here or at a spot next to the hero, and
//! describing the surroundings.
//!
//! C: cmd.c

use crate::command::{
    CommandResult, MOVE_CMDS, MV_WALK, QueuedCommand, XDIR, YDIR, direction_from_delta,
};
use crate::display::{GLYPH_UNEXPLORED, object_glyph};
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{COLNO, ROWNO, Terrain, cell_index};
use crate::dungeon::level::{D_CLOSED, D_ISOPEN, D_LOCKED};
use crate::game::{Context, Game};
use crate::hero::movement::TEST_MOVE;
use crate::interface::pick_position::{GFILTER_VIEW, GLOC_INTERESTING};
use crate::interface::window::WindowKind;
use crate::interface::window_helpers::{MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_ONE};
use crate::lua::selection::Selection;
use crate::monster::names::{Article, SUPPRESS_SADDLE};
use crate::object::creation::is_container;
use nethack_data::support::coord::Coord;
use nethack_data::tables::EXTCMDLIST;
use nethack_data::tables::ids::{
    BOULDER, CREDIT_CARD, FOOD_CLASS, JUMPING, LOCK_PICK, SADDLE, SKELETON_KEY, VIBRATING_SQUARE,
};

/// The mouse buttons, as bits.
/// C: CLICK_1
const CLICK_1: i32 = 1;
/// C: CLICK_2
const CLICK_2: i32 = 2;

/// What the player can pick for a spot.
/// C: enum menucmd
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SpotAction {
    ThrowObject,
    Travel,
    LookAt,
    OpenDoor,
    LockDoor,
    UntrapDoor,
    KickDoor,
    CloseDoor,
    Search,
    LookAtTrap,
    UntrapTrap,
    Move,
    Ride,
    RemoveSaddle,
    ApplySaddle,
    Attack,
    Talk,
    Name,
    Quaff,
    Dip,
    Sit,
    Up,
    Down,
    Dismount,
    PickUp,
    Loot,
    Tip,
    Eat,
    Drop,
    Inventory,
    Rest,
    LookHere,
    Pray,
    Engrave,
    Attributes,
    PreviousMessages,
    UntrapHere,
    Offer,
    CastSpell,
    Jump,
}

/// The lines of a menu of actions.
type Choices = Vec<(SpotAction, String)>;

impl Game {
    /// The `#herecmdmenu` command. It takes no time itself.
    /// C: cmd.c:doherecmdmenu()
    /// C: cmd.c:here_cmd_menu()
    pub(super) fn here_menu_command(&mut self) -> CommandResult {
        let hero = self.hero.position;
        self.spot_menu(hero, CLICK_1);
        CommandResult::OK
    }

    /// The `#therecmdmenu` command.
    /// C: cmd.c:dotherecmdmenu()
    pub(super) fn there_menu_command(&mut self) -> CommandResult {
        let hero = self.hero.position;
        let looked_at = self.context.loop_state.click_position;
        let click = self.options.instance_flags.get_direction_click;
        if is_on_map(looked_at.x, looked_at.y) && click != 0 {
            let result = if looked_at == hero {
                self.here_menu_command()
            } else {
                self.spot_menu(looked_at, click);
                CommandResult::OK
            };
            self.options.instance_flags.get_direction_click = 0;
            return result;
        }
        // Allow a "far" click in get_direction().
        self.options.instance_flags.get_direction_click = CLICK_1 | CLICK_2;
        let given = self.get_direction(None);
        let click = std::mem::take(&mut self.options.instance_flags.get_direction_click);
        self.context.loop_state.click_position = Coord { x: -1, y: -1 };
        let (x, y) = (hero.x + self.hero.dx as i16, hero.y + self.hero.dy as i16);
        if !given || !is_on_map(x, y) {
            return CommandResult::CANCEL;
        }
        if (x, y) == (hero.x, hero.y) {
            return self.here_menu_command();
        }
        self.spot_menu(Coord { x, y }, click);
        CommandResult::OK
    }

    /// Asks what to do at `at`, clicked with mouse button `click`, and
    /// queues the commands for it.
    /// C: cmd.c:there_cmd_menu()
    /// C: cmd.c:there_cmd_menu_common()
    /// C: cmd.c:mcmd_addmenu()
    /// C: cmd.c:there_cmd_menu_far()
    /// C: cmd.c:mousebtn_has_lookat()
    fn spot_menu(&mut self, at: Coord, click: i32) {
        let Coord { x, y } = at;
        let hero = self.hero.position;
        let (dx, dy) = (x - hero.x, y - hero.y);
        let adjacent = dx.abs() <= 1 && dy.abs() <= 1;
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let mut choices = Choices::new();
        let mut automatic = None;
        if self.hero.is_at(x, y) {
            self.add_actions_here(&mut choices);
        } else if adjacent {
            automatic = self.add_actions_next_to_hero(x, y, &mut choices);
        } else {
            let distance = i32::from(dx).pow(2) + i32::from(dy).pow(2);
            if self.line_to(hero.x, hero.y, x, y, 1).is_some() && distance < 18 * 18 {
                choices.push((SpotAction::ThrowObject, "Throw something".to_owned()));
            }
            if distance > 2 {
                choices.push((SpotAction::Travel, "Travel here".to_owned()));
            }
        }
        // No "look" entry when a mouse button already looks.
        let clicklook = EXTCMDLIST.iter().position(|c| c.name == "clicklook");
        let button_looks = self
            .options
            .key_bindings
            .mouse_buttons
            .iter()
            .any(|&button| button.is_some() && button == clicklook);
        if matches!(click, CLICK_1 | CLICK_2)
            && !button_looks
            && (!self.hero.is_at(x, y)
                || self.hero.is_polymorphed()
                || self.glyph_at(x, y) != self.hero_glyph())
        {
            choices.push((SpotAction::LookAt, "Look at map symbol".to_owned()));
        }
        for (_, text) in &choices {
            self.add_choice(window, 0, text, MENU_ITEMFLAGS_NONE);
        }
        let mut chosen = None;
        match (choices.len(), automatic) {
            (0, _) => {
                // No menu options, try to move.
                if adjacent && self.test_move(hero.x, hero.y, dx, dy, TEST_MOVE) {
                    chosen = Some(SpotAction::Move);
                } else if self.flags.travel_command {
                    chosen = Some(SpotAction::Travel);
                }
            }
            (1, Some(_)) => chosen = automatic,
            _ => {
                self.window
                    .end_menu(window, Some("What do you want to do?"));
                let picks = self.select_menu(window, PICK_ONE);
                chosen = picks.and_then(|p| p.first().map(|p| choices[p.line].0));
            }
        }
        self.destroy_window(window);
        if let Some(action) = chosen {
            self.queue_action(action, dx, dy);
        }
    }

    /// What can be done where the hero is.
    /// C: cmd.c:there_cmd_menu_self()
    fn add_actions_here(&mut self, choices: &mut Choices) {
        let Coord { x, y } = self.hero.position;
        let terrain = self.level.terrain_at(x, y);
        let mut add = |action: SpotAction, text: &str| choices.push((action, text.to_owned()));
        let reach = self.can_reach_floor(false);
        if reach && terrain == Terrain::Fountain {
            add(SpotAction::Quaff, "Drink from the fountain");
            add(SpotAction::Dip, "Dip something into the fountain");
        } else if reach && terrain == Terrain::Sink {
            add(SpotAction::Quaff, "Drink from the sink");
        }
        if terrain == Terrain::Throne {
            add(SpotAction::Sit, "Sit on the throne");
        }
        if terrain == Terrain::Altar {
            add(SpotAction::Offer, "Sacrifice something on the altar");
        }
        if let Some(stairs) = self.level.stairway_at(x, y) {
            let stairs = &self.level.stairs[stairs];
            let what = if stairs.is_ladder { "ladder" } else { "stairs" };
            if stairs.up {
                add(SpotAction::Up, &format!("Go up the {what}"));
            } else {
                add(SpotAction::Down, &format!("Go down the {what}"));
            }
        }
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name_with(steed, Article::The, None, SUPPRESS_SADDLE, false);
            add(SpotAction::Dismount, &format!("Dismount {name}"));
        }
        if let Some(object) = self.level.objects_at[cell_index(x, y)] {
            let alone = self.objects.get(object).next_here.is_none();
            let name = if alone {
                self.full_object_name(object)
            } else {
                "items".to_owned()
            };
            add(SpotAction::PickUp, &format!("Pick up {name}"));
            let o = self.objects.get(object);
            let (kind, class) = (o.kind, o.class);
            if is_container(kind) {
                let name = self.full_object_name(object);
                add(SpotAction::Loot, &format!("Loot {name}"));
                let name = self.full_object_name(object);
                add(SpotAction::Tip, &format!("Tip {name}"));
            }
            if class == FOOD_CLASS {
                let name = self.full_object_name(object);
                add(SpotAction::Eat, &format!("Eat {name}"));
            }
        }
        if self.hero_extras.inventory.is_some() {
            add(SpotAction::Inventory, "Inventory");
            add(SpotAction::Drop, "Drop items");
        }
        add(SpotAction::Rest, "Rest one turn");
        add(SpotAction::Search, "Search around you");
        add(SpotAction::LookHere, "Look at what is here");
        add(SpotAction::Pray, "Pray here");
        add(SpotAction::Engrave, "Engrave here");
        add(SpotAction::Attributes, "View attributes");
        add(SpotAction::PreviousMessages, "Access memories");
        if self.hero_extras.spell_count() > 0 {
            add(SpotAction::CastSpell, "Cast a spell");
        }
        if self
            .level
            .trap_at(Coord { x, y })
            .map(|t| &self.level.traps[t])
            .is_some_and(|t| t.seen && i32::from(t.kind) != VIBRATING_SQUARE)
        {
            add(SpotAction::UntrapHere, "Attempt to disarm trap");
        }
        if self.hero.has_property(JUMPING) {
            add(SpotAction::Jump, "Jump");
        }
    }

    /// What can be done at (`x`, `y`), next to the hero. Returns what to do
    /// without asking if nothing else is possible.
    /// C: cmd.c:there_cmd_menu_next2u()
    fn add_actions_next_to_hero(
        &mut self,
        x: i16,
        y: i16,
        choices: &mut Choices,
    ) -> Option<SpotAction> {
        let (terrain, door) = (self.level.terrain_at(x, y), self.level.door_flags_at(x, y));
        let mut add = |action: SpotAction, text: &str| choices.push((action, text.to_owned()));
        if terrain == Terrain::Door {
            if door & (D_CLOSED | D_LOCKED) != 0 {
                add(SpotAction::OpenDoor, "Open the door");
                if self
                    .hero_extras
                    .carrying(&self.objects, SKELETON_KEY)
                    .is_some()
                    || self
                        .hero_extras
                        .carrying(&self.objects, LOCK_PICK)
                        .is_some()
                {
                    add(SpotAction::LockDoor, "Lock or unlock the door");
                } else if self
                    .hero_extras
                    .carrying(&self.objects, CREDIT_CARD)
                    .is_some()
                {
                    add(SpotAction::LockDoor, "Unlock the door");
                }
                add(SpotAction::UntrapDoor, "Search the door for a trap");
                add(SpotAction::KickDoor, "Kick the door");
            } else if door & D_ISOPEN != 0 {
                add(SpotAction::CloseDoor, "Close the door");
            }
        }
        if terrain <= Terrain::SecretCorridor {
            add(SpotAction::Search, "Search for secret doors");
        }
        let trap = self
            .level
            .trap_at(Coord { x, y })
            .map(|t| &self.level.traps[t]);
        if let Some(trap) = trap.filter(|t| t.seen) {
            add(SpotAction::LookAtTrap, "Examine trap");
            if i32::from(trap.kind) != VIBRATING_SQUARE {
                add(SpotAction::UntrapTrap, "Attempt to disarm trap");
            }
            add(SpotAction::Move, "Move on the trap");
        }
        let remembered = self.level.memory[cell_index(x, y)].glyph;
        if remembered == object_glyph(BOULDER) {
            add(SpotAction::Move, "Push the boulder");
        }
        let monster = self
            .level
            .monster_at_position(x, y)
            .filter(|&m| self.can_spot_monster(m));
        if let Some(monster) = monster {
            let saddled = self
                .monsters
                .which_armor(&self.objects, monster, nethack_data::tables::ids::W_SADDLE)
                .is_some();
            if saddled {
                let name =
                    self.monster_name_with(monster, Article::The, None, SUPPRESS_SADDLE, false);
                if self.hero.steed.is_none() {
                    add(SpotAction::Ride, &format!("Ride {name}"));
                }
                add(
                    SpotAction::RemoveSaddle,
                    &format!("Remove saddle from {name}"),
                );
            } else if self.monsters.can_saddle(&self.catalog, monster)
                && self.hero_extras.carrying(&self.objects, SADDLE).is_some()
            {
                let name = self.monster_name(monster);
                add(SpotAction::ApplySaddle, &format!("Put saddle on {name}"));
            }
            let m = self.monsters.get(monster);
            if m.peaceful || m.tameness != 0 {
                let verb = if m.extensions.as_ref().is_none_or(|x| x.given_name.is_none()) {
                    "Name"
                } else {
                    "Rename"
                };
                let name = self.monster_name(monster);
                add(SpotAction::Talk, &format!("Talk to {name}"));
                let name = self.monster_name(monster);
                add(SpotAction::Move, &format!("Swap places with {name}"));
                let name = self.monster_name(monster);
                add(SpotAction::Name, &format!("{verb} {name}"));
            }
        }
        let hostile = monster.is_some_and(|m| {
            let m = self.monsters.get(m);
            !m.peaceful && m.tameness == 0
        });
        if hostile || crate::display::glyph_is_invisible(self.glyph_at(x, y)) {
            let name = match monster {
                Some(monster) => self.monster_name(monster),
                None => "unseen creature".to_owned(),
            };
            add(SpotAction::Attack, &format!("Attack {name}"));
            return Some(SpotAction::Attack);
        }
        let hero = self.hero.position;
        if self.test_move(hero.x, hero.y, x - hero.x, y - hero.y, TEST_MOVE) {
            add(SpotAction::Move, "Move here");
            return Some(SpotAction::Move);
        }
        None
    }

    /// Queues the commands for `action` at the spot (`dx`, `dy`) away from
    /// the hero.
    /// C: cmd.c:act_on_act()
    fn queue_action(&mut self, action: SpotAction, dx: i16, dy: i16) {
        let hero = self.hero.position;
        let (far_x, far_y) = (dx, dy);
        let (dx, dy) = (dx.signum(), dy.signum());
        /// What answers the command's prompts.
        enum Answer {
            Nothing,
            Direction,
            Yes,
        }
        let (command, answer) = match action {
            SpotAction::Travel => {
                let destination = Coord {
                    x: hero.x + far_x,
                    y: hero.y + far_y,
                };
                self.options.instance_flags.travel_destination = destination;
                self.hero.travel_goal.x = destination.x;
                self.hero.travel_goal.y = destination.y;
                ("retravel", Answer::Nothing)
            }
            SpotAction::ThrowObject => {
                self.context.queue_extended_command("throw");
                self.context.queue_player_input();
                self.context.queue_direction(far_x, far_y, 0);
                return;
            }
            SpotAction::LookAt => {
                self.context.loop_state.click_position = Coord {
                    x: hero.x + far_x,
                    y: hero.y + far_y,
                };
                ("clicklook", Answer::Nothing)
            }
            SpotAction::LockDoor => {
                let tool = [SKELETON_KEY, LOCK_PICK, CREDIT_CARD]
                    .into_iter()
                    .find_map(|kind| self.hero_extras.carrying(&self.objects, kind));
                if let Some(tool) = tool {
                    self.context.queue_extended_command("apply");
                    self.context
                        .queue_key(self.objects.get(tool).inventory_letter as u8);
                    self.context.queue_direction(dx, dy, 0);
                    self.context.queue_key(b'y'); // "Lock it?"
                }
                return;
            }
            SpotAction::ApplySaddle => {
                if let Some(saddle) = self.hero_extras.carrying(&self.objects, SADDLE) {
                    self.context.queue_extended_command("apply");
                    self.context
                        .queue_key(self.objects.get(saddle).inventory_letter as u8);
                    self.context.queue_direction(dx, dy, 0);
                }
                return;
            }
            SpotAction::RemoveSaddle => {
                // The m prefix makes #loot skip any containers here.
                self.context.queue_extended_command("reqmenu");
                self.context.queue_extended_command("loot");
                self.context.queue_direction(dx, dy, 0);
                self.context.queue_key(b'y'); // "Do you want to remove saddle?"
                return;
            }
            SpotAction::Name => {
                self.context.queue_extended_command("call");
                self.context.queue_key(b'm'); // Name a monster.
                self.context.queue_direction(dx, dy, 0);
                return;
            }
            SpotAction::Dip => {
                self.context.queue_extended_command("dip");
                self.context.queue_player_input();
                self.context.queue_key(b'y'); // "Dip foo into the fountain?"
                return;
            }
            SpotAction::Offer => {
                self.context.queue_extended_command("offer");
                self.context.queue_player_input();
                return;
            }
            SpotAction::PreviousMessages => {
                self.context.queue_key(b'p' & 0x1f); // ^P, #prevmsg
                return;
            }
            SpotAction::UntrapHere => {
                self.context.queue_extended_command("untrap");
                self.context.queue_direction(0, 0, 1);
                return;
            }
            SpotAction::Move | SpotAction::Attack => {
                let direction = direction_from_delta(i32::from(dx), i32::from(dy))
                    .expect("the spot is next to the hero");
                (MOVE_CMDS[direction][MV_WALK], Answer::Nothing)
            }
            SpotAction::OpenDoor => ("open", Answer::Direction),
            SpotAction::UntrapDoor | SpotAction::UntrapTrap => ("untrap", Answer::Direction),
            SpotAction::KickDoor => ("kick", Answer::Direction),
            SpotAction::CloseDoor => ("close", Answer::Direction),
            SpotAction::LookAtTrap => ("showtrap", Answer::Direction),
            SpotAction::Ride => ("ride", Answer::Direction),
            SpotAction::Talk => ("chat", Answer::Direction),
            SpotAction::Quaff => ("quaff", Answer::Yes),
            SpotAction::Tip => ("tip", Answer::Yes),
            SpotAction::Eat => ("eat", Answer::Yes),
            SpotAction::Search => ("search", Answer::Nothing),
            SpotAction::Sit => ("sit", Answer::Nothing),
            SpotAction::Up => ("up", Answer::Nothing),
            SpotAction::Down => ("down", Answer::Nothing),
            SpotAction::Dismount => ("ride", Answer::Nothing),
            SpotAction::PickUp => ("pickup", Answer::Nothing),
            SpotAction::Loot => ("loot", Answer::Nothing),
            SpotAction::Drop => ("droptype", Answer::Nothing),
            SpotAction::Inventory => ("inventory", Answer::Nothing),
            SpotAction::Rest => ("wait", Answer::Nothing),
            SpotAction::LookHere => ("look", Answer::Nothing),
            SpotAction::CastSpell => ("cast", Answer::Nothing),
            SpotAction::Pray => ("pray", Answer::Nothing),
            SpotAction::Engrave => ("engrave", Answer::Nothing),
            SpotAction::Attributes => ("attributes", Answer::Nothing),
            SpotAction::Jump => ("jump", Answer::Nothing),
        };
        self.context.queue_extended_command(command);
        match answer {
            Answer::Nothing => {}
            Answer::Direction => self.context.queue_direction(dx, dy, 0),
            Answer::Yes => self.context.queue_key(b'y'),
        }
    }

    /// Describes the spot last clicked or looked at through a menu.
    /// C: cmd.c:doclicklook()
    pub(super) fn look_at_click_command(&mut self) -> CommandResult {
        let Coord { x, y } = self.context.loop_state.click_position;
        if is_on_map(x, y) {
            self.context.action.hero_moved = false;
            self.auto_describe(x, y);
            self.context.loop_state.click_position = Coord { x: -1, y: -1 };
        }
        CommandResult::OK
    }

    /// The `#lookaround` command: describes the surroundings in words.
    /// C: cmd.c:dolookaround()
    pub(crate) fn look_around_command(&mut self) -> CommandResult {
        use crate::display::{glyph_is_map_symbol, glyph_map_symbol};
        use nethack_data::tables::ids::{S_corr as DARK_CORRIDOR, S_litcorr as LIT_CORRIDOR};
        let hero = self.hero.position;
        let old_filter = self.options.instance_flags.location_filter;
        let old_locations = self.interface.message_state.tells_locations;
        self.interface.message_state.tells_locations = true;
        let terrain = self.level.terrain_at(hero.x, hero.y);
        // Next to a corridor or in a doorway, mention corridors.
        let mention_corridors = matches!(terrain, Terrain::Corridor | Terrain::Door);
        if terrain == Terrain::Door {
            // Describe the rooms next to the doorway.
            for direction in (0..crate::command::N_DIRS).step_by(2) {
                let x = hero.x + i16::from(XDIR[direction]);
                let y = hero.y + i16::from(YDIR[direction]);
                if is_on_map(x, y) && self.level.terrain_at(x, y).is_room() {
                    self.describe_known_room(Coord { x, y });
                }
            }
        } else if terrain != Terrain::Corridor {
            self.describe_known_room(hero);
        }
        self.options.instance_flags.location_filter = GFILTER_VIEW;
        for y in 0..ROWNO as i16 {
            for x in 1..COLNO as i16 {
                let glyph = self.glyph_at(x, y);
                let corridor = mention_corridors
                    && glyph_is_map_symbol(glyph)
                    && matches!(glyph_map_symbol(glyph), DARK_CORRIDOR | LIT_CORRIDOR);
                if !self.hero.is_at(x, y)
                    && (self.location_is_interesting(x, y, GLOC_INTERESTING, None) || corridor)
                {
                    let (_, _, first_match, _) =
                        self.do_screen_description(Coord { x, y }, true, 0);
                    self.print_message_at(x, y, &format!("{first_match}."));
                }
            }
        }
        self.options.instance_flags.location_filter = old_filter;
        self.interface.message_state.tells_locations = old_locations;
        CommandResult::OK
    }

    /// Says how big the area around `at` is, as far as it is known.
    /// C: cmd.c:lookaround_known_room()
    /// C: cmd.c:dolookaround_floodfill_findroom()
    /// C: cmd.c:u_can_see_whole_selection()
    /// C: cmd.c:u_have_seen_whole_selection()
    /// C: cmd.c:u_have_seen_bounds_selection()
    /// C: selvar.c:set_selection_floodfillchk()
    fn describe_known_room(&mut self, at: Coord) {
        let Coord { x, y } = at;
        let mut area = Selection::default();
        area.flood_fill(self, x, y, true, |game, x, y| {
            let terrain = game.level.terrain_at(x, y);
            !(terrain <= Terrain::DrawbridgeWall
                || matches!(
                    terrain,
                    Terrain::Door
                        | Terrain::Tree
                        | Terrain::Water
                        | Terrain::LavaWall
                        | Terrain::IronBars
                        | Terrain::SecretCorridor
                        | Terrain::SecretDoor
                        | Terrain::DrawbridgeUp
                ))
        });
        let here = self.hero.is_at(x, y);
        if !here {
            self.interface.set_message_location(x, y);
        }
        let what = if self.hero.rooms[0] != 0 {
            "room"
        } else {
            "area"
        };
        let bounds = area.bounds_of();
        let mut spots = Vec::new();
        for x in bounds.low_x..=bounds.high_x {
            for y in bounds.low_y..=bounds.high_y {
                if is_on_map(x, y) && area.get(x, y) {
                    spots.push((x, y));
                }
            }
        }
        let unseen = |&(x, y): &(i16, i16)| self.glyph_at(x, y) == GLYPH_UNEXPLORED;
        let on_bounds = |&&(x, y): &&(i16, i16)| {
            x == bounds.low_x || x == bounds.high_x || y == bounds.low_y || y == bounds.high_y
        };
        let seen_whole = !spots.iter().any(unseen);
        let seen_bounds = !spots.iter().filter(on_bounds).any(unseen);
        let size = crate::object::names::grammar::an(&area.size_description());
        if seen_whole {
            let visible = spots
                .iter()
                .all(|&(x, y)| self.display.vision.can_see_location(x, y));
            let remember = if here && area.get(x, y) && visible {
                "are in"
            } else if here {
                "remember this as"
            } else {
                "remember that as"
            };
            self.you(&format!("{remember} {size} {what}."));
        } else if seen_bounds {
            let this = if here { "this" } else { "that" };
            self.you(&format!("guess {this} to be {size} {what}."));
        } else {
            let this = if here { "this" } else { "that" };
            self.you(&format!("can't guess the size of {this} area."));
        }
    }

    /// The `#exploremode` command.
    /// C: cmd.c:enter_explore_mode()
    pub(crate) fn explore_mode_command(&mut self) -> CommandResult {
        if self.flags.explore {
            self.you("are already in explore mode.");
            return CommandResult::OK;
        }
        let old_mode = if self.options.wizard_mode {
            "debug mode"
        } else {
            "normal game"
        };
        if !self.options.may_use_explore_mode(&self.hero_extras) {
            if !self.options.wizard_mode {
                self.you("cannot access explore mode.");
                return CommandResult::OK;
            }
            self.print_message("Note: normally you wouldn't be allowed into explore mode.");
        }
        self.print_message(&format!(
            "Beware!  From explore mode there will be no return to {old_mode},"
        ));
        let enter = self.ask_if(
            crate::flags::PARANOID_QUIT,
            "Do you want to enter explore mode?",
        );
        let window = self.interface.windows.message;
        if enter {
            self.flags.explore = true;
            self.options.wizard_mode = false;
            self.clear_window(window);
            self.you("are now in non-scoring explore mode.");
        } else {
            self.clear_window(window);
            self.print_message(&format!("Continuing with {old_mode}."));
        }
        CommandResult::OK
    }
}

impl Context {
    /// Queues the direction (`dx`, `dy`, `dz`) as the next answer.
    /// C: cmd.c:cmdq_add_dir()
    pub(crate) fn queue_direction(&mut self, dx: i16, dy: i16, dz: i8) {
        self.loop_state
            .canned_queue
            .push_back(QueuedCommand::Dir(dx as i8, dy as i8, dz));
    }

    /// Queues a question that the player answers.
    /// C: cmd.c:cmdq_add_userinput()
    fn queue_player_input(&mut self) {
        self.loop_state
            .canned_queue
            .push_back(QueuedCommand::UserInput);
    }
}
