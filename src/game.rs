//! The game context: the engine state that C keeps in globals
//! ([ADR 0004](../docs/adr/0004-game-state-model.md)).
//!
//! Ported functions take `&mut Game` and must not hold a borrow of one field
//! across a call into another subsystem. Leaf helpers that only need a few
//! fields, such as level generation, take those fields directly.

use std::path::Path;

use crate::dungeon::{DungeonError, DungeonTopology, LevelAddress};
use crate::level::{Coord, Level, LevelError};
use crate::lua::LuaEngine;
use crate::monster::MonsterStore;
use crate::object::ObjectStore;
use crate::object_types::ObjectTypes;
use crate::rng::GameRng;
use crate::role::{NUM_ROLES, QuestStatus, RoleFilter};
use crate::tables::ids::G_NOCORPSE;
use crate::tables::{MONSTERS, MonsterType, RACES, ROLES, Race, Role};

/// An object's identity: C `o_id`. Objects refer to each other by id
/// rather than by pointer ([ADR 0004](../docs/adr/0004-game-state-model.md)).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ObjectId(pub u32);

/// A monster's identity: C `m_id` (ADR 0004).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MonsterId(pub u32);

/// The hero; the original C type is `struct you`. Fields are added as the
/// code that reads them is ported. The default is C's zeroed `u`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hero {
    /// C `u.uz`: the level the hero is on.
    pub level: LevelAddress,
    /// C `u.ux`, `u.uy`.
    pub position: Coord,
    /// C `u.ulevel`: the experience level.
    pub ulevel: i32,
    /// C `u.ualign`.
    pub ualign: HeroAlignment,
    /// C `u.uhave`.
    pub uhave: HeroSpecialItems,
    /// C `u.ualignbase`: the hero's current and original alignments,
    /// which `u_init()` sets.
    pub ualignbase: [i8; 2],
    /// C `u.umonster`: the hero's original monster type, which `u_init()`
    /// sets from the role.
    pub umonster: i16,
    /// C `u.uenmax`: the hero's maximum magical energy.
    pub uenmax: i32,
    /// C `u.ucamefrom`: the level the hero entered the tutorial from, where
    /// its magic portals lead; zero if none.
    pub ucamefrom: LevelAddress,
    /// C `u.umonnum`: the hero's current monster type.
    pub umonnum: i16,
    /// C `u.acurr` (the base values, `ABASE()`), `u.aexe`, `u.abon`,
    /// `u.amax`, `u.atemp` and `u.atime`.
    pub acurr: crate::attributes::Attributes,
    pub aexe: crate::attributes::Attributes,
    pub abon: crate::attributes::Attributes,
    pub amax: crate::attributes::Attributes,
    pub atemp: crate::attributes::Attributes,
    pub atime: crate::attributes::Attributes,
    /// C `u.uhp`, `u.uhpmax`, `u.uhppeak`: hit points.
    pub uhp: i32,
    pub uhpmax: i32,
    pub uhppeak: i32,
    /// C `u.uen`, `u.uenpeak`: magical energy (`uenmax` is above).
    pub uen: i32,
    pub uenpeak: i32,
    /// C `u.uhpinc`, `u.ueninc`: what each level gain added to `uhpmax`
    /// and `uenmax`.
    pub uhpinc: [i16; crate::tables::ids::MAXULEV],
    pub ueninc: [i16; crate::tables::ids::MAXULEV],
    /// C `u.uprops`: the hero's properties, by `prop_types` index.
    pub uprops: crate::attributes::Properties,
    /// C `u.uroleplay`: the options that change how the game starts.
    pub uroleplay: crate::new_hero::RoleplayOptions,
    /// C `u.uz0`, `u.utolev`: the level of the previous turn, and where a
    /// level change takes the hero.
    pub uz0: LevelAddress,
    pub utolev: LevelAddress,
    /// C `u.umoved`: the hero changed position this move.
    pub umoved: bool,
    /// C `u.umortality`: how many times the hero has died.
    pub umortality: i32,
    /// C `u.ugrave_arise`: what the hero rises as after death.
    pub ugrave_arise: i16,
    /// C `u.ulycn`: the lycanthropy the hero has, or `NON_PM`.
    pub ulycn: i16,
    /// C `u.ulevelmax`: the highest experience level reached.
    pub ulevelmax: i32,
    /// C `u.ulevelpeak`.
    pub ulevelpeak: i32,
    /// C `u.weapon_slots`: unused skill slots.
    pub weapon_slots: i32,
    /// C `u.skills_advanced` and `u.skill_record[]`: the skills advanced,
    /// in order.
    pub skills_advanced: i32,
    pub skill_record: crate::new_hero::SkillRecord,
    /// C `u.uhunger`, `u.uhs`: nutrition and hunger state.
    pub uhunger: i32,
    pub uhs: u32,
    /// C `u.ublesscnt`: turns until prayer is safe; `u.ublessed`: divine
    /// protection.
    pub ublesscnt: i32,
    pub ublessed: i32,
    /// C `u.nv_range`, `u.xray_range`, `u.unblind_telepat_range`.
    pub nv_range: i32,
    pub xray_range: i32,
    pub unblind_telepat_range: i32,
    /// C `u.uhandedness`: `RIGHT_HANDED` or `LEFT_HANDED`.
    pub uhandedness: u8,
    /// C `u.uhitinc`, `u.udaminc`: bonuses to hit and to damage.
    pub uhitinc: i8,
    pub udaminc: i8,
    /// C `u.uspellprot`: protection from the protection spell.
    pub uspellprot: u8,
    /// C `gy.youmonst.cham` and `u.mcham`: the vampire the hero is when
    /// shapeshifted, or `NON_PM`.
    pub youmonst_cham: i16,
    pub mcham: i16,
    /// C `u.utrap`, `u.utraptype`: how long and in what the hero is stuck.
    pub utrap: u32,
    pub utraptype: u32,
    /// C `u.umoney0`: the gold the hero started with.
    pub umoney0: i64,
    /// C `u.twoweap`: fighting with two weapons.
    pub twoweap: bool,
    /// C `u.weapon_skills`.
    pub weapon_skills: crate::new_hero::Skills,
    /// C `u.uac`: armor class.
    pub uac: i8,
    /// C `u.uconduct`.
    pub uconduct: crate::pet::Conduct,
    /// C `u.uluck`, `u.moreluck`: luck, and the bonus from a luckstone.
    pub uluck: i8,
    pub moreluck: i8,
    /// C `u.urooms`, `u.urooms0`, `u.uentered`, `u.ushops`, `u.ushops0`,
    /// `u.ushops_entered`, `u.ushops_left`: room numbers (plus
    /// `ROOMOFFSET`), NUL-terminated.
    pub urooms: crate::hero_movement::RoomString,
    pub urooms0: crate::hero_movement::RoomString,
    pub uentered: crate::hero_movement::RoomString,
    pub ushops: crate::hero_movement::RoomString,
    pub ushops0: crate::hero_movement::RoomString,
    pub ushops_entered: crate::hero_movement::RoomString,
    pub ushops_left: crate::hero_movement::RoomString,
    /// C `u.umovement`: movement points left this turn.
    pub umovement: i16,
    /// C `u.ux0`, `u.uy0`: the hero's previous position.
    pub ux0: i16,
    pub uy0: i16,
    /// C `u.uexp`: experience points.
    pub uexp: i64,
    /// C `u.urexp`: the score's experience component.
    pub urexp: i64,
    /// C `u.uswallow` and `u.ustuck`: the hero is engulfed by, or stuck
    /// to (or holding), a monster.
    pub uswallow: bool,
    pub ustuck: Option<MonsterId>,
    /// C `u.usteed`: the monster the hero rides.
    pub usteed: Option<MonsterId>,
    /// C `u.uinwater`, `u.uburied`, `u.uundetected`: the hero is under
    /// water, buried, or hiding.
    pub uinwater: bool,
    pub uburied: bool,
    pub uundetected: bool,
    /// C `u.bc_felt`: the ball and chain the blind hero has felt
    /// (`BC_BALL`, `BC_CHAIN`).
    pub bc_felt: u8,
    /// C `u.dx`, `u.dy`, `u.dz`: the direction of the hero's current
    /// command.
    pub dx: i32,
    pub dy: i32,
    pub dz: i32,
    /// C `u.uevent`: events that have happened to the hero.
    pub uevent: HeroEvents,
    /// C `u.uinvulnerable`: praying; nothing can hurt the hero.
    pub uinvulnerable: bool,
    /// C `u.usleep`: the turn the hero fell asleep, or 0.
    pub usleep: i64,
    /// C `u.last_str_turn`: how far running has turned the hero
    /// (`lookaround()`).
    pub last_str_turn: i32,
    /// C `u.utotype`: a pending level change's `UTOTYPE_*` flags, or 0.
    pub utotype: i32,
    /// C `u.uinvault`: turns spent in a vault.
    pub uinvault: i32,
    /// C `u.umconf`: how often the hero's touch will confuse monsters.
    pub umconf: u32,
    /// C `u.usick_type`: `SICK_*` bits.
    pub usick_type: u32,
    /// C `u.uedibility`: blessed food detection smells out bad food.
    pub uedibility: bool,
    /// C `u.ucreamed`: turns of cream pie on the face.
    pub ucreamed: u32,
    /// C `u.usptime`, `u.uspmtime`: turns until the protection spell
    /// weakens, and the period it weakens at.
    pub usptime: u32,
    pub uspmtime: u32,
    /// C `u.ugallop`: turns the steed keeps galloping.
    pub ugallop: i64,
    /// C `u.mtimedone`: turns left in a polymorphed form.
    pub mtimedone: i32,
    /// C `u.mh`, `u.mhmax`: hit points in a polymorphed form.
    pub mh: i32,
    pub mhmax: i32,
    /// C `u.ugangr`: how angry the hero's god is.
    pub ugangr: i32,
    /// C `u.tx`, `u.ty`: where travel goes.
    pub tx: i16,
    pub ty: i16,
    /// C `u.ucleansed`: when the hero was last cured of lycanthropy.
    pub ucleansed: i64,
    /// C `u.uachieved[]`: the achievements (`ACH_*`) in the order reached;
    /// C ends the list with a zero.
    pub uachieved: [i8; 32],
}

/// What has happened to the hero; the original C type is `struct u_event`,
/// a set of bitfields.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroEvents {
    pub minor_oracle: bool,
    pub major_oracle: bool,
    pub read_tribute: bool,
    pub qcalled: bool,
    pub qexpelled: bool,
    pub qcompleted: bool,
    /// Two bits.
    pub uheard_tune: u8,
    pub uopened_dbridge: bool,
    pub invoked: bool,
    pub gehennom_entered: bool,
    /// Two bits.
    pub uhand_of_elbereth: u8,
    pub udemigod: bool,
    pub uvibrated: bool,
    pub ascended: bool,
    pub amulet_wish: bool,
}

/// The hero's alignment; the original C type is `struct align`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroAlignment {
    /// C `type`: `A_CHAOTIC` (-1), `A_NEUTRAL` (0) or `A_LAWFUL` (1).
    pub type_: i8,
    /// C `record`: the alignment record.
    pub record: i32,
    /// C `abuse`: how often the hero has abused the alignment.
    pub abuse: u32,
}

/// The special items the hero carries; the original C type is
/// `struct u_have`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroSpecialItems {
    pub amulet: bool,
    pub bell: bool,
    pub book: bool,
    pub menorah: bool,
    pub questart: bool,
}

/// C `sizeof(struct tribute_info)`, which C saves in the context as
/// `tributesz` so that later versions can skip the tribute data.
pub const TRIBUTE_INFO_C_SIZE: usize = 16;

/// What the game has recorded about one monster type; the original C type
/// is `struct mvitals`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MonsterVitals {
    /// C `born`, `died`: how many were created and killed (at most 255).
    pub born: u8,
    pub died: u8,
    /// C `mvflags`: `G_GENOD`, `G_EXTINCT` and `G_NOCORPSE` (`G_*`).
    pub mvflags: u8,
    pub seen_close: bool,
    pub photographed: bool,
}

/// C `disp`: which parts of the screen need updating.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DisplayState {
    /// C `botl`, `botlx`, `time_botl`: redo the status lines, all of
    /// them, or only the time.
    pub botl: bool,
    pub botlx: bool,
    pub time_botl: bool,
}

/// The ids of the game's windows; `WindowId::ERROR` until created.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameWindows {
    pub message: crate::window::WindowId,
    pub status: crate::window::WindowId,
    pub map: crate::window::WindowId,
    pub inven: crate::window::WindowId,
}

impl Default for GameWindows {
    fn default() -> Self {
        use crate::window::WindowId;
        Self {
            message: WindowId::ERROR,
            status: WindowId::ERROR,
            map: WindowId::ERROR,
            inven: WindowId::ERROR,
        }
    }
}

/// C `program_state`: where the program is in its run.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProgramState {
    /// C `in_moveloop`: the game has started its main loop.
    pub in_moveloop: bool,
    /// C `in_docrt`: the screen is being redrawn.
    pub in_docrt: bool,
    /// C `something_worth_saving`: the game has started.
    pub something_worth_saving: bool,
    /// C `beyond_savefile_load`: a new game is past where a restore would
    /// have loaded its save file.
    pub beyond_savefile_load: bool,
    /// C `gameover`: the game has ended (Phase 10.6 sets it).
    pub gameover: bool,
    /// C `in_getlin`: a line of text is being asked for.
    pub in_getlin: bool,
}

/// A callback run before each key is read (`Game::input_hook`).
pub type InputHook = Box<dyn FnMut(&mut Game)>;

/// Why a new game could not start.
#[derive(Debug, thiserror::Error)]
pub enum NewGameError {
    #[error(transparent)]
    Dungeon(#[from] DungeonError),
    #[error(transparent)]
    Lua(#[from] crate::lua::LuaError),
    #[error(transparent)]
    Level(#[from] crate::level_generation::LevelGenerationError),
}

/// All engine state. Fields are added as the C state they hold is ported.
pub struct Game {
    /// The core and display streams of C `rnd.c`.
    pub rng: GameRng,
    /// C `svd.dungeons`, `svb.branches`, `svs.sp_levchn` and the tune.
    pub topology: DungeonTopology,
    /// C `svl.level`: the active level.
    pub level: Level,
    /// C `u`.
    pub hero: Hero,
    /// C `flags`: the options saved with the game.
    pub flags: crate::flags::Flags,
    /// C `iflags`: the options of this session only.
    pub iflags: crate::flags::InstanceFlags,
    /// C `svc.context`.
    pub context: crate::action_context::ActionContext,
    /// C `svm.moves`: the turn counter.
    pub moves: i64,
    /// C `objects[]` with `svb.bases` and `go.oclass_prob_totals`.
    pub objects: ObjectTypes,
    /// C `mons[]`: the monster types; `role_init()` changes the quest
    /// monsters for each game.
    pub monsters: Vec<MonsterType>,
    /// C `svm.mvitals`, one per monster type.
    pub mvitals: Vec<MonsterVitals>,
    /// C `gu.urole`, `gu.urace`: the hero's role and race, which
    /// `role_init()` copies from the tables and adjusts.
    pub urole: Role,
    pub urace: Race,
    /// C `svq.quest_status`.
    pub quest_status: QuestStatus,
    /// C `svp.plname`: the player's name.
    pub plname: String,
    /// C `svp.pl_character`: the role name, or what the player gave for it.
    pub pl_character: String,
    /// C `gr.rfilter`.
    pub rfilter: RoleFilter,
    /// Every object and monster, by id; the lists below and in `Level`
    /// link them.
    pub objs: ObjectStore,
    pub monsts: MonsterStore,
    /// C `gi.invent`: the hero's inventory.
    pub invent: Option<ObjectId>,
    /// C `uarm`, `uwep` and the hero's other worn and wielded objects.
    pub uworn: crate::worn::HeroWorn,
    /// C `svs.spl_book`: the spells the hero knows.
    pub spl_book: Vec<crate::new_hero::Spell>,
    /// C `gl.lastinvnr`: the last inventory letter given, as 0..51.
    pub lastinvnr: i32,
    /// C `gn.nocreate`..`gn.nocreate4`: types `ini_inv()` must not make.
    pub nocreate: [i16; 4],
    /// C `gu.unweapon`: the wielded object is not a melee weapon.
    pub unweapon: bool,
    /// C `gm.mrank_sz`: the longest rank title of the role.
    pub mrank_sz: i32,
    /// C `gw.wc`: the hero's weight capacity as last computed.
    pub wc: i32,
    /// C `gl.loot_reset_justpicked`.
    pub loot_reset_justpicked: bool,
    /// C `gp.preferred_pet` (the `pettype` option: `c`, `d`, `h`, `n` or
    /// unset) and the pet name options `gd.dogname`, `gc.catname`,
    /// `gh.horsename`; `gp.petname_used`: a starting pet took its name.
    pub preferred_pet: u8,
    pub dogname: String,
    pub catname: String,
    pub horsename: String,
    pub petname_used: i32,
    /// C `gb.bhitpos`: where a thrown, zapped or kicked thing is now.
    pub bhitpos: crate::level::Coord,
    /// C `gn.notonhead`: an attack hit a long worm's tail, not its head.
    pub notonhead: bool,
    /// The clock, in seconds since the epoch (C `getnow()`): the oracle
    /// fixes it, so a new game reads the same moment throughout.
    pub now: i64,
    /// C `go.oldcap`: the hero's load level when last told.
    pub oldcap: i32,
    /// C `gi.initial_don`: the starting gear is being put on.
    pub initial_don: bool,
    /// C `gd.defer_see_monsters`.
    pub defer_see_monsters: bool,
    /// C `utrack[]`, `utcnt`, `utpnt` (`track.c`): the hero's trail.
    pub utrack: [crate::level::Coord; crate::game_loop::UTSZ],
    pub utcnt: i32,
    pub utpnt: i32,
    /// The window port, and the ids of the game's windows (C
    /// `WIN_MESSAGE`, `WIN_STATUS`, `WIN_MAP`, `WIN_INVEN`).
    pub window: Box<dyn crate::window::WindowPort>,
    pub windows: GameWindows,
    /// Called each time the game is about to ask for a key; the replay
    /// driver uses it to record the state and to end the run when its
    /// script is done (ADR 0011).
    pub input_hook: Option<InputHook>,
    /// The message state (`pline.c`).
    pub pline_state: crate::message::MessageState,
    /// The status lines' state (`botl.c`).
    pub botl: Box<crate::status_line::StatusLines>,
    /// C `gg.gbuf`: what the map window shows.
    pub gbuf: Box<crate::display::GlyphBuffer>,
    /// C `flush_screen()`'s `flushing` static.
    pub flushing: bool,
    /// The hero's vision (`vision.c`'s state and C `gv.viz_array`).
    pub vision: Box<crate::vision::Vision>,
    /// C `disp` and `program_state`.
    pub disp: DisplayState,
    pub program_state: ProgramState,
    /// C `gm.migrating_objs`, `gb.billobjs`: objects moving to another
    /// level, and used-up objects on a shop bill.
    pub migrating_objs: Option<ObjectId>,
    pub billobjs: Option<ObjectId>,
    /// C `gm.migrating_mons`, `gm.mydogs`: monsters moving to another level,
    /// and those following the hero there.
    pub migrating_mons: Option<MonsterId>,
    pub mydogs: Option<MonsterId>,
    /// C `gt.timer_base` (in timeout order) and `svt.timer_id`, the next
    /// timer's id.
    pub timers: Vec<crate::timer::Timer>,
    pub timer_id: u64,
    /// C `gl.luathemes[]`: each dungeon's themed-room Lua state, kept
    /// from the first level that loads it.
    pub(crate) luathemes: Vec<Option<crate::lua::LuaThemes>>,
    /// C `gl.luacore`: the core Lua state, kept from `newgame()` until
    /// the game ends; `nhcore_call_available` (`nhlua.c`) marks the
    /// `nhcore` callbacks still worth looking up.
    pub(crate) luacore: Option<crate::lua::core_state::LuaCore>,
    pub nhcore_call_available: [bool; crate::lua::core_state::NUM_NHCORE_CALLS],
    /// C `nhcb_counts[]` (`nhlua.c`): how many callbacks Lua registered
    /// for each `NHCB_*` event.
    pub nhcb_counts: [i32; crate::lua::core_state::NUM_NHCB],
    /// C `gc.Cmd`: the key bindings.
    pub cmd: crate::command::KeyBindings,
    /// The artifacts of this game.
    pub artifacts: crate::artifact::Artifacts,
    /// C `gi.in_mklev`: a level is being made.
    pub in_mklev: bool,
    /// C `gi.in_mk_themerooms` and `gt.themeroom_failed`.
    pub in_mk_themerooms: bool,
    pub themeroom_failed: bool,
    /// C's global `wizard` mode flag.
    pub wizard: bool,
    /// C's global `discover` flag: explore mode.
    pub discover: bool,
    /// C `gc.coder->croom`: the room whose contents callback is running.
    pub current_room: Option<crate::level::RoomRef>,
    /// C `gz.zombify`: a corpse being made may rise as a zombie.
    pub zombify: bool,
    /// C `gm.mkcorpstat_norevive`: corpses made now never revive.
    pub mkcorpstat_norevive: bool,
    /// C `gl.light_base`: the light sources, first first.
    pub lights: Vec<crate::light::LightSource>,
    /// The objects Lua scripts refer to: each `obj` userdata holds an index
    /// here. `Some(id)` names a live object; `None` one freed while the
    /// script held it (C's `OBJ_LUAFREE`) or no object.
    pub lua_obj_slots: Vec<Option<Option<ObjectId>>>,
    /// Selection userdata holds an index here, like `obj` holds object ids.
    pub lua_selection_slots: Vec<Option<crate::lua::selection::Selection>>,
    /// C `container_obj[]` (`sp_lev.c`), the containers that `des.object`
    /// contents functions are filling, innermost last; `None` is one that
    /// was freed. Its length is C `container_idx`.
    pub container_obj: Vec<Option<ObjectId>>,
    /// C `invent_carrying_monster` (`sp_lev.c`): the monster whose custom
    /// inventory `des.object` is filling.
    pub invent_carrying_monster: Option<MonsterId>,
    /// C `gc.coder` and its file-level companions while a level script
    /// runs; `None` otherwise.
    pub sp_coder: Option<crate::special_level::LevelScriptState>,
    /// C `gl.lregions`: the level regions a level script asked for.
    pub lregions: Vec<crate::special_level::LevelRegion>,
    /// C `gl.lev_message`: shown when the hero arrives on the level.
    pub lev_message: Option<String>,
    /// C `gr.ransacked`: this Minetown is Orcish Town.
    pub ransacked: bool,
    /// C `svu.updest`, `svd.dndest`: where arrivals from below and above
    /// land on this level.
    pub updest: crate::special_level::DestArea,
    pub dndest: crate::special_level::DestArea,
    /// C `gf.ffruit`: the names given to slime molds, newest first.
    pub ffruit: Vec<crate::object_names::Fruit>,
    /// C `gx.xstart`, `gy.ystart`: the origin of the map part a level
    /// script is placing, which script coordinates are relative to.
    pub xstart: i16,
    pub ystart: i16,
    /// C `gx.xsize`, `gy.ysize`: dimensions of the map part being placed.
    pub xsize: i16,
    pub ysize: i16,
    /// C `ubirthday`: when the game started, in seconds since the epoch.
    pub ubirthday: i64,
    /// Where the game's data files (`dat/`) are.
    pub data_dir: std::path::PathBuf,
    /// Data files built from `data_dir` as C's `makedefs` builds them, by
    /// name, read when first needed.
    pub data_files: std::collections::HashMap<String, std::rc::Rc<Vec<u8>>>,
    /// C `gm.made_branch`: the level's branch stairs or portal exist.
    pub made_branch: bool,
    /// C `gl.launchplace`: a teleport trap destination a level script gave,
    /// relative to the map being placed.
    pub launchplace: crate::level::Coord,
    /// C `gx.x_maze_max`, `gy.y_maze_max`: the maze area's far corner.
    pub x_maze_max: i16,
    pub y_maze_max: i16,
    /// C `align_shift()`'s statics: the turn it last looked up whether the
    /// hero's level is special, and the special level it found. Like C, it
    /// is not refreshed when the hero changes level within a turn.
    pub align_shift_cache: Option<(i64, Option<LevelAddress>)>,
    /// C `gm.multi`: commands still to repeat (positive) or turns the hero
    /// cannot move (negative).
    pub multi: i32,
    /// C `gc.command_count`, `gl.last_command_count` and `gc.cmd_key`: the
    /// count typed before the command, the previous one, and its key.
    pub command_count: i32,
    pub last_command_count: i32,
    pub cmd_key: u8,
    /// C `gd.domove_attempting`: the `DOMOVE_*` kind of move being tried.
    pub domove_attempting: i64,
    /// C `gd.distantname`: objects are being named from afar, so naming
    /// them does not count as seeing them up close.
    pub distantname: i32,
    /// C `gc.cached_pickinv_win`: the menu window inventory picks use.
    pub cached_pickinv_win: crate::window::WindowId,
    /// The map symbols in use (`symbols.c`).
    pub symbols: Box<crate::symbols::Symbols>,
    /// C `glyphmap[]` and `gg.glyphmap_perlevel_flags`: how each glyph
    /// is drawn on this level.
    pub glyphmap: Vec<crate::display::GlyphMap>,
    pub glyphmap_perlevel_flags: u32,
    /// `display.c`'s function statics.
    pub display_statics: crate::display::DisplayStatics,
    /// C `gw.warn_obj_cnt`: monsters an artifact like Sting warns of.
    pub warn_obj_cnt: i32,
    /// C `CapMons` (`rumors.c`): capitalized monster names that take
    /// "the", read when first needed.
    pub capmons: Option<Vec<String>>,
    /// `getpos.c`'s state.
    pub getpos_state: crate::pick_position::PositionPickerState,
    /// The move loop's state outside `struct you` and the context.
    pub ml: crate::game_loop::LoopState,
    /// The levels the hero has left, by ledger number; C writes them to
    /// level files (Phase 10 writes the same data).
    pub saved_levels: std::collections::HashMap<i32, crate::save::SavedLevel>,
    /// The game's seed when C has a strong one, which it reseeds from on
    /// each level change.
    pub strong_seed: Option<u64>,
}

impl Game {
    /// Creates the state before `newgame()`: seeded RNG streams, the
    /// built-in option defaults and otherwise empty globals.
    pub fn new(core_seed: u64, display_seed: u64) -> Self {
        Self {
            rng: GameRng::new(core_seed, display_seed),
            topology: DungeonTopology::default(),
            level: Level::default(),
            hero: Hero::default(),
            flags: crate::option_defaults::flags(),
            iflags: crate::option_defaults::iflags(),
            context: crate::option_defaults::context(),
            moves: crate::option_defaults::moves(),
            objects: ObjectTypes::default(),
            monsters: MONSTERS.to_vec(),
            mvitals: vec![MonsterVitals::default(); MONSTERS.len() - 1],
            // C's zeroed globals; the tables' terminators are all zero.
            urole: ROLES[NUM_ROLES],
            urace: RACES[RACES.len() - 1],
            quest_status: QuestStatus::default(),
            plname: String::new(),
            pl_character: String::new(),
            rfilter: RoleFilter::default(),
            objs: ObjectStore::default(),
            monsts: MonsterStore::default(),
            invent: None,
            uworn: crate::worn::HeroWorn::default(),
            spl_book: vec![crate::new_hero::Spell::default(); crate::new_hero::MAXSPELL + 1],
            lastinvnr: 51,
            nocreate: [0; 4],
            unweapon: false,
            mrank_sz: 0,
            wc: 0,
            loot_reset_justpicked: false,
            preferred_pet: 0,
            dogname: String::new(),
            catname: String::new(),
            horsename: String::new(),
            petname_used: 0,
            bhitpos: crate::level::Coord { x: 0, y: 0 },
            notonhead: false,
            now: 0,
            oldcap: 0,
            initial_don: false,
            defer_see_monsters: false,
            utrack: [crate::level::Coord { x: 0, y: 0 }; crate::game_loop::UTSZ],
            utcnt: 0,
            utpnt: 0,
            window: Box::new(crate::window::HeadlessWindowPort::new()),
            windows: GameWindows::default(),
            input_hook: None,
            pline_state: Default::default(),
            botl: Box::default(),
            gbuf: Box::default(),
            flushing: false,
            vision: Box::default(),
            disp: DisplayState::default(),
            program_state: ProgramState::default(),
            migrating_objs: None,
            billobjs: None,
            migrating_mons: None,
            mydogs: None,
            timers: Vec::new(),
            timer_id: 1,
            luathemes: Vec::new(),
            luacore: None,
            nhcore_call_available: [false; crate::lua::core_state::NUM_NHCORE_CALLS],
            nhcb_counts: [0; crate::lua::core_state::NUM_NHCB],
            cmd: crate::command::KeyBindings::default(),
            artifacts: crate::artifact::Artifacts::default(),
            in_mklev: false,
            in_mk_themerooms: false,
            themeroom_failed: false,
            wizard: false,
            discover: false,
            current_room: None,
            zombify: false,
            mkcorpstat_norevive: false,
            lights: Vec::new(),
            lua_obj_slots: Vec::new(),
            lua_selection_slots: Vec::new(),
            container_obj: Vec::new(),
            invent_carrying_monster: None,
            ffruit: Vec::new(),
            sp_coder: None,
            lregions: Vec::new(),
            ransacked: false,
            lev_message: None,
            updest: Default::default(),
            dndest: Default::default(),
            xstart: 0,
            ystart: 0,
            xsize: 0,
            ysize: 0,
            ubirthday: 0,
            data_dir: std::path::PathBuf::from(crate::REFERENCE_DAT_DIR),
            data_files: std::collections::HashMap::new(),
            made_branch: false,
            launchplace: crate::level::Coord { x: 0, y: 0 },
            x_maze_max: (crate::level::COLNO as i16 - 1) & !1,
            y_maze_max: (crate::level::ROWNO as i16 - 1) & !1,
            align_shift_cache: None,
            multi: 0,
            command_count: 0,
            last_command_count: 0,
            cmd_key: 0,
            domove_attempting: 0,
            distantname: 0,
            cached_pickinv_win: crate::window::WindowId::ERROR,
            symbols: Box::default(),
            // C's zeroed table until the first reset_glyphmap().
            glyphmap: vec![
                crate::display::GlyphMap::default();
                crate::tables::ids::MAX_GLYPH as usize
            ],
            glyphmap_perlevel_flags: 0,
            display_statics: Default::default(),
            warn_obj_cnt: 0,
            capmons: None,
            getpos_state: Default::default(),
            ml: Default::default(),
            saved_levels: std::collections::HashMap::new(),
            strong_seed: None,
        }
    }

    /// Returns the next object or monster id and advances the counter by 1
    /// or 2, so that a player cannot predict the low bit of the next id.
    /// Id 1 is reserved, so a counter that wraps to 0 restarts at 2 or 3.
    /// C: mkobj.c:next_ident()
    pub fn next_ident(&mut self) -> u32 {
        let id = self.context.ident;
        self.context.ident = id.wrapping_add(self.rng.rnd(2) as u32);
        if self.context.ident == 0 {
            self.context.ident = self.rng.rnd(2) as u32 + 1;
        }
        id
    }

    /// Starts a new game as C `newgame()` does: the dungeon, level 1, the
    /// hero on its up stairs, the starting pet, inventory and attributes; `strong_seed` is the game seed when C
    /// reseeds around making a level (`has_strong_rngseed`), as the oracle
    /// does. Vision, the display and messages, which C also starts here,
    /// are Phase 5.5.4 to 5.5.6.
    ///
    /// C also turns off monster noticing, redraws the status line and
    /// resets the glyph map (display, not ported yet), and reads the game's
    /// UUID, which the oracle build leaves empty (see the compatibility
    /// baseline).
    /// C: allmain.c:newgame()
    pub fn newgame(
        &mut self,
        data_dir: &Path,
        wizard: bool,
        strong_seed: Option<u64>,
    ) -> Result<(), NewGameError> {
        self.strong_seed = strong_seed;
        self.newgame_prelude(data_dir, wizard)?;
        self.init_artifacts();
        self.u_init_misc();
        self.l_nhcore_init(data_dir)?;
        self.reset_glyphmap(crate::display::GlyphmapTrigger::NewGame);
        self.mklev(data_dir, strong_seed)?;
        self.u_on_upstairs();
        self.vision_reset();
        self.check_special_room(false);
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        if let Some(mtmp) = self.m_at(ux, uy) {
            self.mnexto(mtmp);
        }
        self.makedog();
        self.newgame_after_pet(data_dir)
    }

    /// The steps of C `newgame()` before the artifacts: resets the counters
    /// and monster records, shuffles the object descriptions, settles the
    /// hero's role and builds the dungeon. Tests that compare a game with
    /// C at that point start here.
    /// C: allmain.c:newgame()
    pub fn newgame_prelude(&mut self, data_dir: &Path, wizard: bool) -> Result<(), DungeonError> {
        self.rng.trace_mark("begin newgame");
        self.wizard = wizard;
        self.data_dir = data_dir.to_path_buf();
        self.context.ident = 2; // id 1 is the hero's (C gy.youmonst)
        self.context.warnlevel = 1;
        self.context.next_attrib_check = 600;
        self.context.tribute.enabled = true;
        self.context.tribute.tributesz = TRIBUTE_INFO_C_SIZE;

        for (vitals, monster) in self.mvitals.iter_mut().zip(&self.monsters) {
            vitals.mvflags = (monster.geno & G_NOCORPSE) as u8;
        }
        self.objects.init_objects(&mut self.rng);
        self.flags.pantheon = -1; // role_init() sets it
        self.role_init();

        let filecode = self.urole.filecode.expect("role_init() chose a role");
        self.rng.trace_mark("begin init_dungeons");
        let result = self.init_dungeons(data_dir, wizard, filecode);
        self.rng.trace_mark("end init_dungeons");
        result
    }

    /// Loads `dungeon.lua` from `data_dir` in a temporary Lua state, as C
    /// does, and builds the dungeon topology from the game RNG.
    /// C: dungeon.c:init_dungeons()
    pub fn init_dungeons(
        &mut self,
        data_dir: &Path,
        wizard: bool,
        role_filecode: &str,
    ) -> Result<(), DungeonError> {
        let topology = {
            let mut engine = LuaEngine::new(self)?;
            engine.load_baseline_data(data_dir)?;
            let game = engine.game_mut();
            if game.iflags.window_inited {
                let map = game.windows.map;
                game.window.clear_window(map);
            }
            DungeonTopology::from_lua(&mut engine, wizard, role_filecode)?
        };
        self.topology = topology;
        Ok(())
    }

    /// Checks for bones in an empty playground. Reading an existing bones
    /// file belongs to Phase 10.
    /// C: bones.c:getbones()
    pub fn getbones_from_empty_playground(&mut self) -> bool {
        if !self.flags.bones {
            return false;
        }
        if self.rng.rn2(3) != 0 && !self.wizard {
            return false;
        }
        false
    }

    /// Makes `level` level 1 of the Dungeons of Doom, generates its stairs and
    /// puts the hero on the up stairs, continuing the game RNG stream as
    /// C `newgame()` does after `mklev()` has made the rooms.
    pub fn enter_first_level(&mut self, level: Level) -> Result<(), LevelError> {
        let address = LevelAddress {
            dungeon: 0,
            level: 1,
        };
        let mut level = level;
        level.generate_stairs(address, self.topology.dungeons[0].num_levels, &mut self.rng)?;
        self.hero.level = address;
        self.hero.position = level.place_hero_upstairs(address, &mut self.rng)?;
        self.level = level;
        Ok(())
    }
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use crate::level::{Room, Terrain};

    #[test]
    fn first_level_continues_the_rng_stream_after_dungeon_init() {
        let mut game = Game::new(1, 1);
        game.rng.start_trace();
        game.init_dungeons(Path::new(crate::REFERENCE_DAT_DIR), false, "Arc")
            .expect("initialize dungeons");
        let mut level = Level::default();
        level.add_room(Room::ordinary(2, 7, 2, 7));
        level.add_room(Room::ordinary(10, 15, 3, 8));
        game.enter_first_level(level).expect("enter level 1");
        let trace = game.rng.take_trace();

        // Seed 1 makes 100 draws during dungeon init (see the oracle
        // comparison); stairs and hero placement draw after them.
        assert!(trace.len() > 100);
        assert!(
            trace[..100]
                .iter()
                .all(|draw| draw.caller.file() != "src/level.rs")
        );
        assert!(
            trace[100..]
                .iter()
                .all(|draw| draw.caller.file() == "src/level.rs")
        );

        assert_eq!(
            game.hero.level,
            LevelAddress {
                dungeon: 0,
                level: 1
            }
        );
        assert_eq!(game.level.stairs.len(), 1, "level 1 has no up stairs");
        assert!(!game.level.stairs[0].up);
        let hero_cell = game.level.cell(game.hero.position).expect("hero in bounds");
        assert_eq!(hero_cell.terrain, Terrain::Room);
    }
}
