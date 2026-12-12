//! The option flags: C `flags` (saved with the game) and `instance_flags` (this
//! session only). Their defaults are what `initoptions_init()` sets; option
//! parsing comes in Phase 11.

use crate::game::ObjectId;
use crate::level::Coord;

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
    pub friday13: bool,
    /// C `goldX`.
    pub gold_x: bool,
    pub help: bool,
    pub tips: bool,
    pub tutorial: bool,
    pub ignintr: bool,
    pub implicit_uncursed: bool,
    pub ins_chkpt: bool,
    pub invlet_constant: bool,
    pub legacy: bool,
    pub lit_corridor: bool,
    pub mention_decor: bool,
    pub mention_walls: bool,
    pub nap: bool,
    pub nopick_dropped: bool,
    pub null: bool,
    pub pickup: bool,
    pub pickup_stolen: bool,
    pub pickup_thrown: bool,
    pub pushweapon: bool,
    pub quick_farsight: bool,
    pub rest_on_space: bool,
    pub safe_dog: bool,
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
    pub moonphase: u32,
    pub suppress_alert: u64,
    pub paranoia_bits: u32,
    pub versinfo: u32,
    pub pickup_burden: i32,
    pub pile_limit: i32,
    pub discosort: i8,
    pub sortloot: i8,
    pub vanq_sortmode: u8,
    pub inv_order: [i8; 18],
    pub pickup_types: [i8; 18],
    pub end_disclose: [i8; 7],
    pub menu_style: i8,
    pub made_fruit: bool,
    pub initrole: i32,
    pub initrace: i32,
    pub initgend: i32,
    pub initalign: i32,
    pub randomall: i32,
    pub pantheon: i32,
    pub lootabc: bool,
    pub showrace: bool,
    pub travelcmd: bool,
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
    pub defer_plname: bool,
    pub fuzzerpending: bool,
    pub herecmd_menu: bool,
    pub idlecheckpoint: bool,
    pub invis_goldsym: bool,
    pub in_lua: bool,
    pub lua_testing: bool,
    pub term_gone: bool,
    pub nofollowers: bool,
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
    pub getdir_click: i32,
    pub getloc_filter: i32,
    pub in_lava_effects: i32,
    pub last_msg: i32,
    pub menuobjsyms: i32,
    /// C `override_ID`.
    pub override_id: i32,
    pub parse_config_file_src: i32,
    pub purge_monsters: i32,
    pub raw_printed: i32,
    pub suppress_price: i32,
    pub terrainmode: u32,
    pub bgcolors: bool,
    pub getloc_moveskip: bool,
    pub getloc_travelmode: bool,
    pub getloc_usemenu: bool,
    pub travelcc: Coord,
    pub trav_debug: bool,
    pub window_inited: bool,
    pub vision_inited: bool,
    pub sanity_check: bool,
    pub sanity_no_check: bool,
    pub debug_overwrite_stairs: bool,
    pub debug_mongen: bool,
    pub debug_hunger: bool,
    pub debug_prevent_pline: bool,
    pub mon_polycontrol: bool,
    pub mon_telecontrol: bool,
    pub in_dumplog: bool,
    pub in_parse: bool,
    pub initoptions_noterminate: bool,
    pub msg_history: u32,
    pub getpos_coords: i32,
    pub menuinvertmode: i32,
    pub terrain_typ: i32,
    pub menu_headings: ColorAttr,
    pub colorcount: u32,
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
    pub menu_head_objsym: bool,
    pub menu_overlay: bool,
    pub menu_requested: bool,
    pub menu_tab_sep: bool,
    pub news: bool,
    pub num_pad: bool,
    pub perm_invent: bool,
    pub perm_invent_pending: bool,
    pub pricequotes: bool,
    pub renameallowed: bool,
    pub renameinprogress: bool,
    pub sounds: bool,
    pub status_updates: bool,
    pub toptenwin: bool,
    pub tux_penalty: bool,
    pub use_background_glyph: bool,
    pub use_menu_color: bool,
    pub use_menu_glyphs: bool,
    pub hilite_delta: i64,
    pub unhilite_deadline: i64,
    pub voices: bool,
    pub zerocomp: bool,
    pub rlecomp: bool,
    pub ice_rating: i8,
    pub prev_decor: i8,
    pub num_pad_mode: u8,
    pub perminv_mode: u8,
    pub bouldersym: u8,
    pub prevmsg_window: i8,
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
    pub wcolors: [WindowColors; 4],
    pub wc_font_map: Option<String>,
    pub wc_font_message: Option<String>,
    pub wc_font_status: Option<String>,
    pub wc_font_menu: Option<String>,
    pub wc_font_text: Option<String>,
    pub wc_fontsiz_map: i32,
    pub wc_fontsiz_message: i32,
    pub wc_fontsiz_status: i32,
    pub wc_fontsiz_menu: i32,
    pub wc_fontsiz_text: i32,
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
    pub save_uswallow: bool,
    /// A C bitfield.
    pub save_uinwater: bool,
    /// A C bitfield.
    pub save_uburied: bool,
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

impl crate::game::Game {
    /// Applies configuration text, a statement per line, as a level script
    /// asks with `nh.parse_config()`. Only `OPTIONS=` statements of the
    /// boolean options the port has are handled so far; anything else is
    /// an error naming what is not ported (Phase 11 brings the rest).
    /// C: cfgfiles.c:parse_conf_str()
    /// C: cfgfiles.c:parse_config_line()
    pub fn parse_config(&mut self, text: &str) -> Result<(), String> {
        for line in text.split_inclusive('\n') {
            // C condenses spaces, and skips blank lines and comments.
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once(['=', ':']) else {
                return Err(format!("config line {line:?} is not ported yet"));
            };
            if !name.trim().eq_ignore_ascii_case("OPTIONS") {
                return Err(format!("config statement {name:?} is not ported yet"));
            }
            for option in value.trim().split(',') {
                self.set_boolean_option(option.trim())?;
            }
        }
        Ok(())
    }

    /// Sets a boolean option, `!name` or `noname` to turn it off.
    /// C: options.c:parseoptions(), for boolean options.
    fn set_boolean_option(&mut self, option: &str) -> Result<(), String> {
        let (name, on) = match option.strip_prefix('!') {
            Some(name) => (name, false),
            None => match option.strip_prefix("no") {
                Some(name) if !name.is_empty() => (name, false),
                _ => (option, true),
            },
        };
        let flag = match name.to_ascii_lowercase().as_str() {
            "lit_corridor" => &mut self.flags.lit_corridor,
            "mention_decor" => &mut self.flags.mention_decor,
            "mention_walls" => &mut self.flags.mention_walls,
            _ => return Err(format!("option {option:?} is not ported yet")),
        };
        *flag = on;
        Ok(())
    }
}
