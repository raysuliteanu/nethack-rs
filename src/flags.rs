// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from flag.h and color.h. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Steve Linhart, Eric Raymond, 1989.
// NetHack may be freely redistributed.  See license for details.

//! The option flags: C `flags` (saved with the game) and `instance_flags` (this
//! session only). Their defaults are what `initoptions_init()` sets; the
//! options module sets them from the player's options.

use crate::game::ObjectId;
use nethack_data::support::coord::Coord;

/// The original C type is `flag`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Flags {
    pub acoustics: bool,
    pub armorstatus: bool,
    pub autodig: bool,
    pub autoquiver: bool,
    pub autoopen: bool,
    pub beginner: bool,
    pub biff: bool,
    pub bones: bool,
    pub confirm: bool,
    pub dark_room: bool,
    pub debug: bool,
    pub end_own: bool,
    pub explore: bool,
    pub female: bool,
    /// C: flags.friday13
    pub friday_13th: bool,
    /// C `goldX`.
    pub gold_x: bool,
    pub help: bool,
    pub tips: bool,
    pub tutorial: bool,
    pub ignintr: bool,
    pub implicit_uncursed: bool,
    /// C: flags.ins_chkpt
    pub insurance_checkpoint: bool,
    pub invlet_constant: bool,
    pub legacy: bool,
    pub lit_corridor: bool,
    pub mention_decor: bool,
    pub mention_walls: bool,
    pub nap: bool,
    /// C: flags.nopick_dropped
    pub no_pickup_dropped: bool,
    pub null: bool,
    /// C: flags.pickup
    pub autopickup: bool,
    pub pickup_stolen: bool,
    pub pickup_thrown: bool,
    pub pushweapon: bool,
    pub quick_farsight: bool,
    pub rest_on_space: bool,
    /// C: flags.safe_dog
    pub safe_pet: bool,
    pub safe_wait: bool,
    pub showexp: bool,
    pub showscore: bool,
    pub showvers: bool,
    pub silent: bool,
    pub sortpack: bool,
    pub sparkle: bool,
    pub standout: bool,
    pub terrainstatus: bool,
    pub time: bool,
    pub tombstone: bool,
    pub verbose: bool,
    pub weaponstatus: bool,
    pub end_top: i32,
    pub end_around: i32,
    pub autounlock: u32,
    /// C: flags.moonphase
    pub moon_phase: u32,
    pub suppress_alert: u64,
    pub paranoia_bits: ParanoidConfirmations,
    pub versinfo: u32,
    pub pickup_burden: i32,
    pub pile_limit: i32,
    /// C: flags.discosort
    pub discoveries_sort: i8,
    pub sortloot: i8,
    /// C: flags.vanq_sortmode
    pub vanquished_sort_mode: u8,
    /// C: flags.inv_order
    pub inventory_order: [i8; 18],
    pub pickup_types: [i8; 18],
    pub end_disclose: [i8; 7],
    pub menu_style: MenuStyle,
    pub made_fruit: bool,
    /// C: flags.initrole
    pub initial_role: i32,
    /// C: flags.initrace
    pub initial_race: i32,
    /// C: flags.initgend
    pub initial_gender: i32,
    /// C: flags.initalign
    pub initial_alignment: i32,
    /// C: flags.randomall
    pub random_all: i32,
    pub pantheon: i32,
    pub lootabc: bool,
    pub showrace: bool,
    /// C: flags.travelcmd
    pub travel_command: bool,
    pub runmode: i32,
    pub reserved1: i32,
    pub reserved2: i32,
    pub reserved3: i32,
    pub reserved4: i32,
    pub reserved5: i32,
    pub reserved6: i32,
    pub reserved7: i32,
    pub reserved8: i32,
}

/// The original C type is `instance_flags`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstanceFlags {
    /// C: iflags.defer_plname
    pub defer_player_name: bool,
    /// C: iflags.fuzzerpending
    pub fuzzer_pending: bool,
    pub herecmd_menu: bool,
    pub idlecheckpoint: bool,
    /// C: iflags.invis_goldsym
    pub invisible_gold_symbol: bool,
    pub in_lua: bool,
    pub lua_testing: bool,
    pub term_gone: bool,
    /// C: iflags.nofollowers
    pub no_followers: bool,
    pub partly_eaten_hack: bool,
    pub query_menu: bool,
    pub remember_getpos: bool,
    pub sad_feeling: bool,
    pub showdamage: bool,
    pub pending_customizations: bool,
    pub debug_fuzzer: i8,
    pub at_midnight: i32,
    pub at_night: i32,
    pub failing_untrap: i32,
    /// C: iflags.getdir_click
    pub get_direction_click: i32,
    /// C: iflags.getloc_filter
    pub location_filter: i32,
    pub in_lava_effects: i32,
    pub last_msg: i32,
    /// C: iflags.menuobjsyms
    pub menu_object_symbols: i32,
    /// C `override_ID`.
    pub override_id: i32,
    /// C: iflags.parse_config_file_src
    pub config_file_source: i32,
    /// C: iflags.purge_monsters
    pub monsters_to_purge: i32,
    /// C: iflags.raw_printed
    pub raw_print_count: i32,
    pub suppress_price: i32,
    /// C: iflags.terrainmode
    pub terrain_mode: u32,
    pub bgcolors: bool,
    /// C: iflags.getloc_moveskip
    pub location_move_skip: bool,
    /// C: iflags.getloc_travelmode
    pub location_travel_mode: bool,
    /// C: iflags.getloc_usemenu
    pub location_use_menu: bool,
    /// C: iflags.travelcc
    pub travel_destination: Coord,
    /// C: iflags.trav_debug
    pub travel_debug: bool,
    /// C: iflags.window_inited
    pub window_initialized: bool,
    /// C: iflags.vision_inited
    pub vision_initialized: bool,
    pub sanity_check: bool,
    pub sanity_no_check: bool,
    pub debug_overwrite_stairs: bool,
    pub debug_mongen: bool,
    pub debug_hunger: bool,
    /// C: iflags.debug_prevent_pline
    pub debug_prevent_messages: bool,
    /// C: iflags.mon_polycontrol
    pub monster_polymorph_control: bool,
    /// C: iflags.mon_telecontrol
    pub monster_teleport_control: bool,
    pub in_dumplog: bool,
    pub in_parse: bool,
    /// C: iflags.initoptions_noterminate
    pub init_options_no_terminate: bool,
    /// C: iflags.msg_history
    pub message_history: u32,
    /// C: iflags.getpos_coords
    pub position_coordinates: i32,
    pub menuinvertmode: i32,
    /// C: iflags.terrain_typ
    pub terrain_type: i32,
    pub menu_headings: ColorAttr,
    /// C: iflags.colorcount
    pub color_count: u32,
    pub use_truecolor: bool,
    pub altmeta: bool,
    pub autodescribe: bool,
    pub cbreak: bool,
    /// C `deferred_X`.
    pub deferred_x: bool,
    pub defer_decor: bool,
    pub echo: bool,
    pub force_invmenu: bool,
    pub hilite_pile: bool,
    /// C: iflags.menu_head_objsym
    pub menu_heading_object_symbol: bool,
    pub menu_overlay: bool,
    pub menu_requested: bool,
    pub menu_tab_sep: bool,
    pub news: bool,
    pub num_pad: bool,
    pub perm_invent: bool,
    /// C: iflags.perm_invent_pending
    pub permanent_inventory_pending: bool,
    /// C: iflags.pricequotes
    pub price_quotes: bool,
    /// C: iflags.renameallowed
    pub rename_allowed: bool,
    /// C: iflags.renameinprogress
    pub rename_in_progress: bool,
    pub sounds: bool,
    pub status_updates: bool,
    pub toptenwin: bool,
    pub tux_penalty: bool,
    pub use_background_glyph: bool,
    pub use_menu_color: bool,
    pub use_menu_glyphs: bool,
    /// C: iflags.hilite_delta
    pub highlight_delta: i64,
    /// C: iflags.unhilite_deadline
    pub unhighlight_deadline: i64,
    pub voices: bool,
    /// C: iflags.zerocomp
    pub zero_compression: bool,
    /// C: iflags.rlecomp
    pub rle_compression: bool,
    pub ice_rating: i8,
    /// C: iflags.prev_decor
    pub previous_decor: i8,
    pub num_pad_mode: u8,
    pub perminv_mode: u8,
    /// C: iflags.bouldersym
    pub boulder_symbol: u8,
    /// C: iflags.prevmsg_window
    pub previous_message_window: i8,
    pub extmenu: bool,
    pub cmdassist: bool,
    pub fireassist: bool,
    pub wizweight: bool,
    pub wizmgender: bool,
    pub customcolors: bool,
    pub customsymbols: bool,
    pub wc_color: bool,
    pub wc_hilite_pet: bool,
    pub wc_ascii_map: bool,
    pub wc_tiled_map: bool,
    pub wc_preload_tiles: bool,
    pub wc_tile_width: i32,
    pub wc_tile_height: i32,
    pub wc_tile_file: Option<String>,
    pub wc_inverse: bool,
    pub wc_align_status: i32,
    pub wc_align_message: i32,
    pub wc_vary_msgcount: i32,
    /// C: iflags.wcolors
    pub window_colors: [WindowColors; 4],
    pub wc_font_map: Option<String>,
    pub wc_font_message: Option<String>,
    pub wc_font_status: Option<String>,
    pub wc_font_menu: Option<String>,
    pub wc_font_text: Option<String>,
    /// C: iflags.wc_fontsiz_map
    pub wc_font_size_map: i32,
    /// C: iflags.wc_fontsiz_message
    pub wc_font_size_message: i32,
    /// C: iflags.wc_fontsiz_status
    pub wc_font_size_status: i32,
    /// C: iflags.wc_fontsiz_menu
    pub wc_font_size_menu: i32,
    /// C: iflags.wc_fontsiz_text
    pub wc_font_size_text: i32,
    pub wc_scroll_amount: i32,
    pub wc_scroll_margin: i32,
    pub wc_map_mode: i32,
    pub wc_player_selection: i32,
    pub wc_splash_screen: bool,
    pub wc_popup_dialog: bool,
    pub wc_eight_bit_input: bool,
    pub wc2_fullscreen: bool,
    pub wc2_softkeyboard: bool,
    pub wc2_wraptext: bool,
    pub wc2_selectsaved: bool,
    pub wc2_darkgray: bool,
    pub wc2_hitpointbar: bool,
    pub wc2_guicolor: bool,
    pub wc_mouse_support: i32,
    pub wc2_term_cols: i32,
    pub wc2_term_rows: i32,
    pub wc2_statuslines: i32,
    pub wc2_windowborders: i32,
    pub wc2_petattr: i32,
    pub debug: DebugFlags,
    pub windowtype_locked: bool,
    pub windowtype_deferred: bool,
    pub returning_missile: Option<ObjectId>,
    pub wiz_error_flag: bool,
    pub explore_error_flag: bool,
    pub obsolete: bool,
    /// A C bitfield.
    /// C: iflags.save_uswallow
    pub saved_swallowed: bool,
    /// A C bitfield.
    /// C: iflags.save_uinwater
    pub saved_underwater: bool,
    /// A C bitfield.
    /// C: iflags.save_uburied
    pub saved_buried: bool,
}

/// The original C type is `color_and_attr`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColorAttr {
    pub color: i32,
    /// C: attr
    pub attribute: i32,
}

/// The original C type is `windowcolors_struct`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowColors {
    /// C: fg
    pub foreground: Option<String>,
    /// C: bg
    pub background: Option<String>,
}

/// The original C type is `debug_flags`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugFlags {
    pub test: bool,
}

/// The bits of option `autounlock`: what to try on a lock without being told.
/// C: AUTOUNLOCK_UNTRAP, AUTOUNLOCK_APPLY_KEY, AUTOUNLOCK_KICK, AUTOUNLOCK_FORCE
pub(crate) const AUTOUNLOCK_UNTRAP: u32 = 1;
pub(crate) const AUTOUNLOCK_APPLY_KEY: u32 = 2;
pub(crate) const AUTOUNLOCK_KICK: u32 = 4;
pub(crate) const AUTOUNLOCK_FORCE: u32 = 8;

/// A value of option `menustyle`. A newtype, not an enum: it is saved, and a
/// save can hold any value.
/// C: flags.menu_style
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MenuStyle(pub i8);

/// The values of option `menustyle`.
/// C: MENU_TRADITIONAL, MENU_COMBINATION, MENU_FULL, MENU_PARTIAL
pub(crate) const MENU_TRADITIONAL: MenuStyle = MenuStyle(0);
pub(crate) const MENU_COMBINATION: MenuStyle = MenuStyle(1);
pub(crate) const MENU_FULL: MenuStyle = MenuStyle(2);
pub(crate) const MENU_PARTIAL: MenuStyle = MenuStyle(3);

bitflags::bitflags! {
    /// The answers that `paranoid_confirmation` wants in full, or asks for at
    /// all. Saved, and `paranoid_confirmation:all` sets every bit.
    /// C: flags.paranoia_bits
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct ParanoidConfirmations: u32 {
        const _ = !0;
    }
}

/// The bits of [`ParanoidConfirmations`].
/// C: PARANOID_*
pub(crate) const PARANOID_CONFIRM: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x1);
pub(crate) const PARANOID_QUIT: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x2);
pub(crate) const PARANOID_DIE: ParanoidConfirmations = ParanoidConfirmations::from_bits_retain(0x4);
pub(crate) const PARANOID_BONES: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x8);
pub(crate) const PARANOID_HIT: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x10);
pub(crate) const PARANOID_PRAY: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x20);
pub(crate) const PARANOID_REMOVE: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x40);
pub(crate) const PARANOID_BREAK_WAND: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x80);
pub(crate) const PARANOID_WERE_CHANGE: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x100);
pub(crate) const PARANOID_EATING: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x200);
pub(crate) const PARANOID_SWIM: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x400);
pub(crate) const PARANOID_TRAP: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x800);
pub(crate) const PARANOID_AUTO_ALL: ParanoidConfirmations =
    ParanoidConfirmations::from_bits_retain(0x1000);
