//! The generated bindings have libnh's layouts: every size in libnh's own
//! `critical_sizes[]` (version.c, the sizes a save file header records)
//! matches `size_of` of the generated type.

use std::ffi::{CStr, c_char, c_int, c_long, c_longlong, c_short, c_uint};
use std::mem::size_of;

use nethack_oracle_sys::*;

/// C: struct critical_sizes_with_names (version.c, not in a header)
#[repr(C)]
struct CriticalSize {
    size: uchar,
    name: *const c_char,
}

unsafe extern "C" {
    // Really an array of get_critical_size_count() entries.
    static critical_sizes: CriticalSize;
}

/// The Rust size for a `critical_sizes[]` name, truncated to `uchar` as C
/// stores it.
fn rust_size(name: &str) -> Option<u8> {
    let you = size_of::<you>();
    let size = match name {
        "short" => size_of::<c_short>(),
        "int" => size_of::<c_int>(),
        "long" => size_of::<c_long>(),
        "long long" => size_of::<c_longlong>(),
        "genericptr_t" => size_of::<genericptr_t>(),
        "aligntyp" => size_of::<aligntyp>(),
        "boolean" => size_of::<boolean>(),
        "coordxy" => size_of::<coordxy>(),
        "int16" => size_of::<int16>(),
        "int32" => size_of::<int32>(),
        "int64" => size_of::<int64>(),
        "schar" => size_of::<schar>(),
        "size_t" => size_of::<usize>(),
        "uchar" => size_of::<uchar>(),
        "uint16" => size_of::<uint16>(),
        "uint32" => size_of::<uint32>(),
        "uint64" => size_of::<uint64>(),
        "ulong" => size_of::<ulong>(),
        "unsigned" => size_of::<c_uint>(),
        "ushort" => size_of::<ushort>(),
        "xint16" => size_of::<xint16>(),
        "xint8" => size_of::<xint8>(),
        "struct arti_info" => size_of::<arti_info>(),
        "struct nhrect" => size_of::<nhrect>(),
        "struct branch" => size_of::<branch>(),
        "struct bubble" => size_of::<bubble>(),
        "struct cemetery" => size_of::<cemetery>(),
        "struct context_info" => size_of::<context_info>(),
        "struct nhcoord" => size_of::<nhcoord>(),
        "struct damage" => size_of::<damage>(),
        "struct dest_area" => size_of::<dest_area>(),
        "struct dgn_topology" => size_of::<dgn_topology>(),
        "struct dungeon" => size_of::<dungeon>(),
        "struct d_level" => size_of::<d_level>(),
        "struct ebones" => size_of::<ebones>(),
        "struct edog" => size_of::<edog>(),
        "struct egd" => size_of::<egd>(),
        "struct emin" => size_of::<emin>(),
        "struct engr" => size_of::<engr>(),
        "struct epri" => size_of::<epri>(),
        "struct eshk" => size_of::<eshk>(),
        "struct fe" => size_of::<fe>(),
        "struct flag" => size_of::<flag>(),
        "struct fruit" => size_of::<fruit>(),
        "struct gamelog_line" => size_of::<gamelog_line>(),
        "struct kinfo" => size_of::<kinfo>(),
        "struct levelflags" => size_of::<levelflags>(),
        "struct ls_t" => size_of::<ls_t>(),
        "struct linfo" => size_of::<linfo>(),
        "struct mapseen_feat" => size_of::<mapseen_feat>(),
        "struct mapseen_flags" => size_of::<mapseen_flags>(),
        "struct mapseen_rooms" => size_of::<mapseen_rooms>(),
        "struct mextra" => size_of::<mextra>(),
        "struct mkroom" => size_of::<mkroom>(),
        "struct monst" => size_of::<monst>(),
        "struct mvitals" => size_of::<mvitals>(),
        "struct obj" => size_of::<obj>(),
        "struct objclass" => size_of::<objclass>(),
        "struct oextra" => size_of::<oextra>(),
        "struct q_score" => size_of::<q_score>(),
        "struct rm" => size_of::<rm>(),
        "struct spell" => size_of::<spell>(),
        "struct stairway" => size_of::<stairway>(),
        "struct s_level" => size_of::<s_level>(),
        "struct trap" => size_of::<trap>(),
        "struct version_info" => size_of::<version_info>(),
        "anything" => size_of::<anything>(),
        // struct you takes two entries, low byte then high byte.
        "you_LO" => you & 0xff,
        "you_HI" => (you >> 8) & 0xff,
        // Not a size: the port's files are of revision 0, as 5.0.1's.
        // C: SAVEFILE_REVISION_LEVEL
        "savefile_revision_level" => 0,
        _ => return None,
    };
    // C stores `(uchar) sizeof(...)`.
    Some(size as u8)
}

#[test]
fn bindings_match_libnh_critical_sizes() {
    nethack_oracle_sys::claim_process();
    // SAFETY: get_critical_size_count() returns the length of the C array
    // critical_sizes[], which is initialized at load time and never written.
    let entries = unsafe {
        let count = usize::try_from(get_critical_size_count()).expect("count is positive");
        std::slice::from_raw_parts(&raw const critical_sizes, count)
    };
    let mut checked = 0;
    for entry in entries {
        // SAFETY: every entry's name is a string literal.
        let name = unsafe { CStr::from_ptr(entry.name) }
            .to_str()
            .expect("names are ASCII");
        if name.is_empty() || name == "unused" {
            continue;
        }
        let rust = rust_size(name)
            .unwrap_or_else(|| panic!("critical_sizes[] has new entry {name:?}; add it here"));
        assert_eq!(rust, entry.size, "size of {name}");
        checked += 1;
    }
    assert!(checked > 60, "only {checked} sizes checked");
}
