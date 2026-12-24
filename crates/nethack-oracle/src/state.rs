//! Reads C's option flags and game context as the port's types, after the
//! startup steps that set their defaults: `just gen-tables` writes them out
//! as the port's defaults, and the state tests compare those with C.

use std::ffi::{CStr, c_char};

use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::WornSlots;
use nethack_data::tables::{ObjectTypeId, Species};
use nethack_oracle_sys as cc;
use nethack_oracle_sys::globals as g;
use nethack_rs::action_context::*;
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::flags::*;
use nethack_rs::game::{MonsterId, ObjectId};

use crate::tables::c_char_value;

/// Claims the C engine and runs C startup up to the built-in option
/// defaults: the global-state steps of `early_init()`, the window port
/// choice of the libnh `main()`, then `initoptions_init()`, which sets the
/// defaults and reads the system configuration file. `$TERM` is cleared,
/// because a "vt" or "AT" terminal changes the default symbols.
pub fn load_option_defaults() {
    cc::claim_process();
    run_startup_to_option_defaults();
}

/// The startup steps of [`load_option_defaults`], for a process that has
/// already claimed the engine.
pub fn run_startup_to_option_defaults() {
    // initoptions_init() requires the SYSCF_FILE this oracle build names;
    // the oracle scripts create the same empty one.
    let sysconf =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/oracle/sysconf");
    if !sysconf.exists() {
        std::fs::create_dir_all(sysconf.parent().expect("has a parent"))
            .expect("create the oracle directory");
        std::fs::write(&sysconf, "# Oracle system configuration\nWIZARDS=*\n")
            .expect("write the oracle sysconf");
    }
    // SAFETY: the caller owns the engine and runs no other threads yet, so
    // changing the environment and C globals is safe.
    unsafe {
        std::env::remove_var("TERM");
        cc::program_state_init();
        cc::decl_globals_init();
        cc::objects_globals_init();
        cc::monst_globals_init();
        cc::sys_early_init();
        cc::runtime_info_init();
        cc::choose_windows(c"shim".as_ptr());
        cc::initoptions_init();
    }
}

/// C `flags`, after [`load_option_defaults`].
pub fn c_flags() -> Flags {
    // SAFETY: the oracle owns the C globals.
    flags(unsafe { &*(&raw const g::flags) })
}

/// C `iflags`, after [`load_option_defaults`].
pub fn c_iflags() -> InstanceFlags {
    // SAFETY: the oracle owns the C globals.
    instance_flags(unsafe { &*(&raw const g::iflags) })
}

/// C `svc.context`, after [`load_option_defaults`].
pub fn c_context() -> ActionContext {
    // SAFETY: the oracle owns the C globals.
    context_info(unsafe { &(*(&raw const g::svc)).context })
}

/// C `svm.moves`, after [`load_option_defaults`].
pub fn c_moves() -> i64 {
    // SAFETY: the oracle owns the C globals.
    unsafe { (*(&raw const g::svm)).moves }
}

fn coord(c: &cc::coord) -> Coord {
    Coord { x: c.x, y: c.y }
}

fn level_address(c: &cc::d_level) -> LevelAddress {
    LevelAddress {
        dungeon: c.dnum,
        level: c.dlevel,
    }
}

fn owned_string(text: *const c_char) -> Option<String> {
    // SAFETY: C keeps these strings NUL-terminated or null.
    (!text.is_null()).then(|| {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    })
}

fn object_id(object: *const cc::obj) -> Option<ObjectId> {
    // SAFETY: a non-null object pointer points at a live C object.
    (!object.is_null()).then(|| ObjectId(unsafe { (*object).o_id }))
}

fn monster_id(monster: *const cc::monst) -> Option<MonsterId> {
    // SAFETY: a non-null monster pointer points at a live C monster.
    (!monster.is_null()).then(|| MonsterId(unsafe { (*monster).m_id }))
}

/// A `mons[]` entry's index.
fn monster_index(entry: *const cc::permonst) -> Option<usize> {
    let first = (&raw const g::mons).cast::<cc::permonst>();
    // SAFETY: a non-null pointer points into mons[].
    (!entry.is_null()).then(|| unsafe { entry.offset_from(first) } as usize)
}

/// A position in an engraving's text.
fn text_offset(text: &[c_char], at: *const c_char) -> Option<usize> {
    // SAFETY: a non-null cursor points into the text it belongs to.
    (!at.is_null()).then(|| unsafe { at.offset_from(text.as_ptr()) } as usize)
}

fn flags(c: &cc::flag) -> Flags {
    Flags {
        acoustics: c.acoustics != 0,
        armorstatus: c.armorstatus != 0,
        autodig: c.autodig != 0,
        autoquiver: c.autoquiver != 0,
        autoopen: c.autoopen != 0,
        beginner: c.beginner != 0,
        biff: c.biff != 0,
        bones: c.bones != 0,
        confirm: c.confirm != 0,
        dark_room: c.dark_room != 0,
        debug: c.debug != 0,
        end_own: c.end_own != 0,
        explore: c.explore != 0,
        female: c.female != 0,
        friday_13th: c.friday13 != 0,
        gold_x: c.goldX != 0,
        help: c.help != 0,
        tips: c.tips != 0,
        tutorial: c.tutorial != 0,
        ignintr: c.ignintr != 0,
        implicit_uncursed: c.implicit_uncursed != 0,
        insurance_checkpoint: c.ins_chkpt != 0,
        invlet_constant: c.invlet_constant != 0,
        legacy: c.legacy != 0,
        lit_corridor: c.lit_corridor != 0,
        mention_decor: c.mention_decor != 0,
        mention_walls: c.mention_walls != 0,
        nap: c.nap != 0,
        no_pickup_dropped: c.nopick_dropped != 0,
        null: c.null != 0,
        autopickup: c.pickup != 0,
        pickup_stolen: c.pickup_stolen != 0,
        pickup_thrown: c.pickup_thrown != 0,
        pushweapon: c.pushweapon != 0,
        quick_farsight: c.quick_farsight != 0,
        rest_on_space: c.rest_on_space != 0,
        safe_pet: c.safe_dog != 0,
        safe_wait: c.safe_wait != 0,
        showexp: c.showexp != 0,
        showscore: c.showscore != 0,
        showvers: c.showvers != 0,
        silent: c.silent != 0,
        sortpack: c.sortpack != 0,
        sparkle: c.sparkle != 0,
        standout: c.standout != 0,
        terrainstatus: c.terrainstatus != 0,
        time: c.time != 0,
        tombstone: c.tombstone != 0,
        verbose: c.verbose != 0,
        weaponstatus: c.weaponstatus != 0,
        end_top: c.end_top,
        end_around: c.end_around,
        autounlock: c.autounlock,
        moon_phase: c.moonphase,
        suppress_alert: c.suppress_alert,
        paranoia_bits: ParanoidConfirmations::from_bits_retain(c.paranoia_bits),
        versinfo: c.versinfo,
        pickup_burden: c.pickup_burden,
        pile_limit: c.pile_limit,
        discoveries_sort: c_char_value(c.discosort),
        sortloot: c_char_value(c.sortloot),
        vanquished_sort_mode: c.vanq_sortmode,
        inventory_order: c.inv_order.map(c_char_value),
        pickup_types: c.pickup_types.map(c_char_value),
        end_disclose: c.end_disclose.map(c_char_value),
        menu_style: MenuStyle(c_char_value(c.menu_style)),
        made_fruit: c.made_fruit != 0,
        initial_role: c.initrole,
        initial_race: c.initrace,
        initial_gender: c.initgend,
        initial_alignment: c.initalign,
        random_all: c.randomall,
        pantheon: c.pantheon,
        lootabc: c.lootabc != 0,
        showrace: c.showrace != 0,
        travel_command: c.travelcmd != 0,
        runmode: c.runmode,
        reserved1: c.reserved1,
        reserved2: c.reserved2,
        reserved3: c.reserved3,
        reserved4: c.reserved4,
        reserved5: c.reserved5,
        reserved6: c.reserved6,
        reserved7: c.reserved7,
        reserved8: c.reserved8,
    }
}

fn instance_flags(c: &cc::instance_flags) -> InstanceFlags {
    InstanceFlags {
        defer_player_name: c.defer_plname != 0,
        fuzzer_pending: c.fuzzerpending != 0,
        herecmd_menu: c.herecmd_menu != 0,
        idlecheckpoint: c.idlecheckpoint != 0,
        invisible_gold_symbol: c.invis_goldsym != 0,
        in_lua: c.in_lua != 0,
        lua_testing: c.lua_testing != 0,
        term_gone: c.term_gone != 0,
        no_followers: c.nofollowers != 0,
        partly_eaten_hack: c.partly_eaten_hack != 0,
        query_menu: c.query_menu != 0,
        remember_getpos: c.remember_getpos != 0,
        sad_feeling: c.sad_feeling != 0,
        showdamage: c.showdamage != 0,
        pending_customizations: c.pending_customizations != 0,
        debug_fuzzer: c.debug_fuzzer,
        at_midnight: c.at_midnight,
        at_night: c.at_night,
        failing_untrap: c.failing_untrap,
        get_direction_click: c.getdir_click,
        location_filter: c.getloc_filter,
        in_lava_effects: c.in_lava_effects,
        last_msg: c.last_msg,
        menu_object_symbols: c.menuobjsyms,
        override_id: c.override_ID,
        config_file_source: c.parse_config_file_src,
        monsters_to_purge: c.purge_monsters,
        raw_print_count: c.raw_printed,
        suppress_price: c.suppress_price,
        terrain_mode: c.terrainmode,
        bgcolors: c.bgcolors != 0,
        location_move_skip: c.getloc_moveskip != 0,
        location_travel_mode: c.getloc_travelmode != 0,
        location_use_menu: c.getloc_usemenu != 0,
        travel_destination: coord(&c.travelcc),
        travel_debug: c.trav_debug != 0,
        window_initialized: c.window_inited != 0,
        vision_initialized: c.vision_inited != 0,
        sanity_check: c.sanity_check != 0,
        sanity_no_check: c.sanity_no_check != 0,
        debug_overwrite_stairs: c.debug_overwrite_stairs != 0,
        debug_mongen: c.debug_mongen != 0,
        debug_hunger: c.debug_hunger != 0,
        debug_prevent_messages: c.debug_prevent_pline != 0,
        monster_polymorph_control: c.mon_polycontrol != 0,
        monster_teleport_control: c.mon_telecontrol != 0,
        in_dumplog: c.in_dumplog != 0,
        in_parse: c.in_parse != 0,
        init_options_no_terminate: c.initoptions_noterminate != 0,
        message_history: c.msg_history,
        position_coordinates: c.getpos_coords,
        menuinvertmode: c.menuinvertmode,
        terrain_type: c.terrain_typ,
        menu_headings: color_attr(&c.menu_headings),
        color_count: c.colorcount,
        use_truecolor: c.use_truecolor != 0,
        altmeta: c.altmeta != 0,
        autodescribe: c.autodescribe != 0,
        cbreak: c.cbreak != 0,
        deferred_x: c.deferred_X != 0,
        defer_decor: c.defer_decor != 0,
        echo: c.echo != 0,
        force_invmenu: c.force_invmenu != 0,
        hilite_pile: c.hilite_pile != 0,
        menu_heading_object_symbol: c.menu_head_objsym != 0,
        menu_overlay: c.menu_overlay != 0,
        menu_requested: c.menu_requested != 0,
        menu_tab_sep: c.menu_tab_sep != 0,
        news: c.news != 0,
        num_pad: c.num_pad != 0,
        perm_invent: c.perm_invent != 0,
        permanent_inventory_pending: c.perm_invent_pending != 0,
        price_quotes: c.pricequotes != 0,
        rename_allowed: c.renameallowed != 0,
        rename_in_progress: c.renameinprogress != 0,
        sounds: c.sounds != 0,
        status_updates: c.status_updates != 0,
        toptenwin: c.toptenwin != 0,
        tux_penalty: c.tux_penalty != 0,
        use_background_glyph: c.use_background_glyph != 0,
        use_menu_color: c.use_menu_color != 0,
        use_menu_glyphs: c.use_menu_glyphs != 0,
        highlight_delta: c.hilite_delta,
        unhighlight_deadline: c.unhilite_deadline,
        voices: c.voices != 0,
        zero_compression: c.zerocomp != 0,
        rle_compression: c.rlecomp != 0,
        ice_rating: c.ice_rating,
        previous_decor: c.prev_decor,
        num_pad_mode: c.num_pad_mode,
        perminv_mode: c.perminv_mode,
        boulder_symbol: c.bouldersym,
        previous_message_window: c_char_value(c.prevmsg_window),
        extmenu: c.extmenu != 0,
        cmdassist: c.cmdassist != 0,
        fireassist: c.fireassist != 0,
        wizweight: c.wizweight != 0,
        wizmgender: c.wizmgender != 0,
        customcolors: c.customcolors != 0,
        customsymbols: c.customsymbols != 0,
        wc_color: c.wc_color != 0,
        wc_hilite_pet: c.wc_hilite_pet != 0,
        wc_ascii_map: c.wc_ascii_map != 0,
        wc_tiled_map: c.wc_tiled_map != 0,
        wc_preload_tiles: c.wc_preload_tiles != 0,
        wc_tile_width: c.wc_tile_width,
        wc_tile_height: c.wc_tile_height,
        wc_tile_file: owned_string(c.wc_tile_file),
        wc_inverse: c.wc_inverse != 0,
        wc_align_status: c.wc_align_status,
        wc_align_message: c.wc_align_message,
        wc_vary_msgcount: c.wc_vary_msgcount,
        window_colors: c.wcolors.each_ref().map(window_colors),
        wc_font_map: owned_string(c.wc_font_map),
        wc_font_message: owned_string(c.wc_font_message),
        wc_font_status: owned_string(c.wc_font_status),
        wc_font_menu: owned_string(c.wc_font_menu),
        wc_font_text: owned_string(c.wc_font_text),
        wc_font_size_map: c.wc_fontsiz_map,
        wc_font_size_message: c.wc_fontsiz_message,
        wc_font_size_status: c.wc_fontsiz_status,
        wc_font_size_menu: c.wc_fontsiz_menu,
        wc_font_size_text: c.wc_fontsiz_text,
        wc_scroll_amount: c.wc_scroll_amount,
        wc_scroll_margin: c.wc_scroll_margin,
        wc_map_mode: c.wc_map_mode,
        wc_player_selection: c.wc_player_selection,
        wc_splash_screen: c.wc_splash_screen != 0,
        wc_popup_dialog: c.wc_popup_dialog != 0,
        wc_eight_bit_input: c.wc_eight_bit_input != 0,
        wc2_fullscreen: c.wc2_fullscreen != 0,
        wc2_softkeyboard: c.wc2_softkeyboard != 0,
        wc2_wraptext: c.wc2_wraptext != 0,
        wc2_selectsaved: c.wc2_selectsaved != 0,
        wc2_darkgray: c.wc2_darkgray != 0,
        wc2_hitpointbar: c.wc2_hitpointbar != 0,
        wc2_guicolor: c.wc2_guicolor != 0,
        wc_mouse_support: c.wc_mouse_support,
        wc2_term_cols: c.wc2_term_cols,
        wc2_term_rows: c.wc2_term_rows,
        wc2_statuslines: c.wc2_statuslines,
        wc2_windowborders: c.wc2_windowborders,
        wc2_petattr: c.wc2_petattr,
        debug: debug_flags(&c.debug),
        windowtype_locked: c.windowtype_locked != 0,
        windowtype_deferred: c.windowtype_deferred != 0,
        returning_missile: object_id(c.returning_missile.cast()),
        wiz_error_flag: c.wiz_error_flag != 0,
        explore_error_flag: c.explore_error_flag != 0,
        obsolete: c.obsolete != 0,
        saved_swallowed: c.save_uswallow() != 0,
        saved_underwater: c.save_uinwater() != 0,
        saved_buried: c.save_uburied() != 0,
    }
}

fn color_attr(c: &cc::color_and_attr) -> ColorAttr {
    ColorAttr {
        color: c.color,
        attribute: c.attr,
    }
}

fn window_colors(c: &cc::windowcolors_struct) -> WindowColors {
    WindowColors {
        foreground: owned_string(c.fg),
        background: owned_string(c.bg),
    }
}

fn debug_flags(c: &cc::debug_flags) -> DebugFlags {
    DebugFlags { test: c.test != 0 }
}

fn context_info(c: &cc::context_info) -> ActionContext {
    ActionContext {
        next_id: c.ident,
        wizard_count: c.no_of_wizards,
        run_mode: c.run,
        starting_pet_id: c.startingpet_mid,
        current_fruit: c.current_fruit,
        mysterious_force: c.mysteryforce,
        random_encoding: c.rndencode,
        starting_pet_species: c.startingpet_typ,
        warning_level: c.warnlevel,
        next_attribute_check: c.next_attrib_check,
        seer_turn: c.seer_turn,
        snickersnee_turn: c.snickersnee_turn,
        stethoscope_sequence: c.stethoscope_seq,
        travel: c.travel != 0,
        travel_first_step: c.travel1 != 0,
        force_fight: c.forcefight != 0,
        no_pickup: c.nopick != 0,
        made_amulet: c.made_amulet != 0,
        monster_moving: c.mon_moving != 0,
        hero_moved: c.move_ != 0,
        multi_turn_move: c.mv != 0,
        bypasses: c.bypasses != 0,
        door_opened: c.door_opened != 0,
        resume_wish: c.resume_wish != 0,
        tips: c.tips,
        digging: dig_info(&c.digging),
        meal: victual_info(&c.victual),
        engraving: engrave_info(&c.engraving),
        tin: tin_info(&c.tin),
        spellbook: book_info(&c.spbook),
        takeoff: takeoff_info(&c.takeoff),
        warning_type: warntype_info(&c.warntype),
        polearm: polearm_info(&c.polearm),
        object_split: obj_split(&c.objsplit),
        tribute: tribute_info(&c.tribute),
        novel: novel_tracking(&c.novel),
        achievements: achievement_tracking(&c.achieveo),
        lifelist: lifelists(&c.lifelist),
        jingle: c.jingle.map(c_char_value),
    }
}

fn dig_info(c: &cc::dig_info) -> DigInfo {
    DigInfo {
        effort: c.effort,
        level: level_address(&c.level),
        position: coord(&c.pos),
        last_dig_time: c.lastdigtime,
        down: c.down != 0,
        chew: c.chew != 0,
        warned: c.warned != 0,
        quiet: c.quiet != 0,
    }
}

fn tin_info(c: &cc::tin_info) -> TinInfo {
    TinInfo {
        tin: object_id(c.tin.cast()),
        tin_id: c.o_id,
        used_time: c.usedtime,
        required_time: c.reqtime,
    }
}

fn book_info(c: &cc::book_info) -> BookInfo {
    BookInfo {
        book: object_id(c.book.cast()),
        book_id: c.o_id,
        delay: c.delay,
    }
}

fn takeoff_info(c: &cc::takeoff_info) -> TakeoffInfo {
    TakeoffInfo {
        mask: WornSlots::from_bits_retain(c.mask),
        what: WornSlots::from_bits_retain(c.what),
        delay: c.delay,
        cancelled_donning: c.cancelled_don != 0,
        disrobing: c.disrobing.map(c_char_value),
    }
}

fn victual_info(c: &cc::victual_info) -> MealInfo {
    MealInfo {
        piece: object_id(c.piece.cast()),
        piece_id: c.o_id,
        used_time: c.usedtime,
        required_time: c.reqtime,
        nutrition_modifier: c.nmod,
        can_choke: c.canchoke() != 0,
        full_warning: c.fullwarn() != 0,
        eating: c.eating() != 0,
        do_reset: c.doreset() != 0,
    }
}

fn engrave_info(c: &cc::engrave_info) -> EngraveInfo {
    EngraveInfo {
        text: c.text.map(c_char_value),
        next_char: text_offset(&c.text, c.nextc),
        stylus: object_id(c.stylus.cast()),
        kind: c.type_,
        position: coord(&c.pos),
        action_count: c.actionct,
    }
}

fn warntype_info(c: &cc::warntype_info) -> WarningTypeInfo {
    WarningTypeInfo {
        object: MonsterFlags2::from_bits_retain(c.obj),
        polymorphed: MonsterFlags2::from_bits_retain(c.polyd),
        species: monster_index(c.species),
        species_index: Species(c.speciesidx),
    }
}

fn polearm_info(c: &cc::polearm_info) -> PolearmInfo {
    PolearmInfo {
        hit_monster: monster_id(c.hitmon),
        monster_id: c.m_id,
    }
}

fn obj_split(c: &cc::obj_split) -> ObjectSplit {
    ObjectSplit {
        parent_id: c.parent_oid,
        child_id: c.child_oid,
    }
}

fn tribute_info(c: &cc::tribute_info) -> TributeInfo {
    TributeInfo {
        tribute_size: c.tributesz,
        enabled: c.enabled != 0,
        book_stocked: c.bookstock() != 0,
        death_notice: c.Deathnotice() != 0,
    }
}

fn novel_tracking(c: &cc::novel_tracking) -> NovelTracking {
    NovelTracking {
        id: c.id,
        count: c.count,
        passages: c.pasg.map(|v| v),
    }
}

fn achievement_tracking(c: &cc::achievement_tracking) -> AchievementTracking {
    AchievementTracking {
        mines_prize_id: c.mines_prize_oid,
        sokoban_prize_id: c.soko_prize_oid,
        castle_prize_id: c.castle_prize_old,
        mines_prize_type: ObjectTypeId(c.mines_prize_otyp),
        sokoban_prize_type: ObjectTypeId(c.soko_prize_otyp),
        castle_prize_type: ObjectTypeId(c.castle_prize_otyp),
        minetown_reached: c.minetn_reached != 0,
    }
}

fn lifelists(c: &cc::lifelists) -> Lifelists {
    Lifelists {
        total_seen_upclose: c.total_seen_upclose,
        total_photographed: c.total_photographed,
    }
}
