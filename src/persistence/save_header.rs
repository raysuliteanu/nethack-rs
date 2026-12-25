// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from version.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2018.
// NetHack may be freely redistributed.  See license for details.

//! The start of every save and bones file: the format, the sizes of C's types
//! and the version of the game that wrote it.
//! C: version.c

use crate::game::Game;
use crate::object::artifact::ArtifactState;
use crate::persistence::save_layout::{
    LayoutFields, SaveError, SaveReader, SaveWriter, SavedLayout,
};
use nethack_data::tables::ids::{NROFARTIFACTS, NUM_OBJECTS, NUMMONS};

/// C's struct-level format, called "historical".
const FORMAT: u8 = b'h';

/// The revision of the saved structs within this version: the last of the
/// critical sizes.
/// C: SAVEFILE_REVISION_LEVEL
const SAVEFILE_REVISION_LEVEL: u8 = 0;

/// The sizes of the C types and structs in the files, each cut to a byte, on
/// all three lanes, and the revision last. `just save-sweep` compares them
/// with those in C's files.
/// C: critical_sizes[]
const CRITICAL_SIZES: [u8; 80] = {
    let mut sizes = [
        0, 2, 4, 8, 8, 8, 1, 1, 2, 2, 4, 8, 1, 8, 1, 2, 4, 8, 8, 4, 2, 2, 1, 4, 8, 32, 40, 184,
        192, 4, 32, 16, 114, 92, 4, 28, 64, 128, 8, 64, 56, 96, 48, 208, 48, 32, 16, 16, 32, 1, 4,
        4, 4, 64, 224, 192, 4, 112, 72, 32, 8, 8, 8, 24, 40, 32, 24, 8, 200, 10, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0,
    ];
    sizes[79] = SAVEFILE_REVISION_LEVEL;
    sizes
};

/// 5.0.1.
/// C: nomakedefs.version_number
const VERSION: u64 = 5 << 24 | 1 << 8;
/// The oldest version whose files this one reads: 5.0.0.
/// C: VERSION_COMPATIBILITY
const OLDEST_COMPATIBLE: u64 = 5 << 24;
/// `MAIL_STRUCTURES`, colour and `INSURANCE`.
/// C: nomakedefs.version_features
const FEATURES: u64 = 1 << 6 | 1 << 17 | 1 << 18;
/// `SCORE_ON_BOTL`, which does not matter.
/// C: nomakedefs.ignored_features
const IGNORED_FEATURES: u64 = 1 << 19;
/// The file was converted by C's `sfctool`.
/// C: SFCTOOL_BIT
const CONVERTED: u64 = 1 << 30;

/// How many kinds of artifacts, objects and monsters there are.
/// C: nomakedefs.version_sanity1
const ENTITY_COUNT: u64 =
    (NROFARTIFACTS as u64) << 24 | (NUM_OBJECTS as u64) << 12 | NUMMONS as u64;

/// The version, the features and the counts that save files must match.
/// C: version.c:dump_version_info()
pub(crate) fn version_numbers() -> (u64, u64, u64) {
    (VERSION, FEATURES & !IGNORED_FEATURES, ENTITY_COUNT)
}

/// C: struct version_info
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct VersionInfo {
    /// C: incarnation
    pub(crate) version: u64,
    /// C: feature_set
    pub(crate) features: u64,
    pub(crate) entity_count: u64,
}

impl SavedLayout for VersionInfo {
    const SIZE: usize = 24;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.u64(&mut self.version);
        f.u64(&mut self.features);
        f.u64(&mut self.entity_count);
    }
}

/// What is wrong with a file's header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum HeaderProblem {
    /// From another version or configuration of the game.
    /// C: SF_OUTDATED
    Outdated,
    /// The sizes differ: their number, or the first one that does.
    /// C: SF_CRITICAL_BYTE_COUNT_MISMATCH, SF_DM_MISMATCH
    Sizes,
}

impl SaveWriter {
    /// C: version.c:store_version()
    /// C: version.c:store_critical_bytes()
    pub(super) fn header(&mut self) {
        self.bytes(&[FORMAT, CRITICAL_SIZES.len() as u8]);
        self.bytes(&CRITICAL_SIZES);
        self.structure(&mut VersionInfo {
            version: VERSION,
            features: FEATURES,
            entity_count: ENTITY_COUNT,
        });
    }
}

impl Game {
    /// Reads the header of a save or bones file and checks that this game can
    /// use the file; `name` is what to call it in complaints, if any.
    /// C: version.c:validate()
    /// C: version.c:uptodate()
    /// C: version.c:compare_critical_bytes()
    /// C: version.c:check_version()
    pub(super) fn check_header(
        &mut self,
        reader: &mut SaveReader,
        name: Option<&str>,
    ) -> Result<Result<(), HeaderProblem>, SaveError> {
        reader.u8()?; // C does not look at the format either.
        let count = usize::from(reader.u8()?);
        let mut problem = None;
        if count > CRITICAL_SIZES.len() {
            self.raw_print_message(&format!(
                "critical byte counts do not match, file:{count}, critical_sizes:{}.",
                CRITICAL_SIZES.len()
            ));
            problem = Some(HeaderProblem::Sizes);
        } else {
            // Those that a file lacks count as zero.
            let mut sizes = reader.take(count)?.to_vec();
            sizes.resize(CRITICAL_SIZES.len(), 0);
            let differs = (1..sizes.len()).find(|&i| sizes[i] != CRITICAL_SIZES[i]);
            if let Some(index) = differs {
                self.raw_print_message(&format!(
                    "comparison of critical bytes mismatched at {} ({}).",
                    CRITICAL_SIZES[index], SIZE_NAMES[index]
                ));
                problem = Some(HeaderProblem::Sizes);
            }
        }
        let mut info: VersionInfo = reader.structure(VersionInfo::default())?;
        if info.features & CONVERTED != 0 {
            self.program.converted_save_loaded = true;
            info.features &= !CONVERTED;
        }
        let complaint = if !(OLDEST_COMPATIBLE..=VERSION).contains(&info.version) {
            "Version mismatch"
        } else if (info.features ^ FEATURES) & !IGNORED_FEATURES != 0
            || info.entity_count != ENTITY_COUNT
        {
            "Configuration incompatibility"
        } else {
            return Ok(problem.map_or(Ok(()), Err));
        };
        if let Some(name) = name {
            self.print_message(&format!("{complaint} for file \"{name}\"."));
            let messages = self.interface.windows.message;
            if messages != crate::interface::window::WindowId::ERROR {
                self.window.display_window(messages, true);
            }
            self.window.wait_synch();
        }
        Ok(Err(HeaderProblem::Outdated))
    }
}

/// The names of the sizes, for complaints.
/// C: critical_sizes[]
const SIZE_NAMES: [&str; 80] = {
    let mut names = [""; 80];
    let known = [
        "unused",
        "short",
        "int",
        "long",
        "long long",
        "genericptr_t",
        "aligntyp",
        "boolean",
        "coordxy",
        "int16",
        "int32",
        "int64",
        "schar",
        "size_t",
        "uchar",
        "uint16",
        "uint32",
        "uint64",
        "ulong",
        "unsigned",
        "ushort",
        "xint16",
        "xint8",
        "struct arti_info",
        "struct nhrect",
        "struct branch",
        "struct bubble",
        "struct cemetery",
        "struct context_info",
        "struct nhcoord",
        "struct damage",
        "struct dest_area",
        "struct dgn_topology",
        "struct dungeon",
        "struct d_level",
        "struct ebones",
        "struct edog",
        "struct egd",
        "struct emin",
        "struct engr",
        "struct epri",
        "struct eshk",
        "struct fe",
        "struct flag",
        "struct fruit",
        "struct gamelog_line",
        "struct kinfo",
        "struct levelflags",
        "struct ls_t",
        "struct linfo",
        "struct mapseen_feat",
        "struct mapseen_flags",
        "struct mapseen_rooms",
        "struct mextra",
        "struct mkroom",
        "struct monst",
        "struct mvitals",
        "struct obj",
        "struct objclass",
        "struct oextra",
        "struct q_score",
        "struct rm",
        "struct spell",
        "struct stairway",
        "struct s_level",
        "struct trap",
        "struct version_info",
        "anything",
        "you_LO",
        "you_HI",
    ];
    names[79] = "savefile_revision_level";
    let mut index = 0;
    while index < known.len() {
        names[index] = known[index];
        index += 1;
    }
    names
};

const _: () = assert!(
    ArtifactState::SIZE == CRITICAL_SIZES[23] as usize,
    "the artifact state's field list has the size that C's header gives"
);

#[cfg(test)]
mod tests {
    use super::*;

    /// What the game makes of a header after `change` to it.
    fn check(change: impl FnOnce(&mut Vec<u8>)) -> (Result<(), HeaderProblem>, Game) {
        let mut writer = SaveWriter::default();
        writer.header();
        let (mut bytes, _) = writer.finish();
        change(&mut bytes);
        let mut game = crate::program::startup::StartupOptions::default().game();
        let result = game.check_header(&mut SaveReader::new(bytes), None);
        (result.expect("a whole header"), game)
    }

    /// Where the version's struct starts.
    const INFO: usize = 2 + CRITICAL_SIZES.len();

    #[test]
    fn only_compatible_versions_and_this_configuration_are_up_to_date() {
        assert_eq!(check(|_| ()).0, Ok(()));
        let outdated = Err(HeaderProblem::Outdated);
        let version = INFO + std::mem::offset_of!(CVersionInfo, version);
        assert_eq!(check(|b| b[version] ^= 1).0, outdated);
        // 5.0.0's files are read; 5.0.2's are not.
        assert_eq!(check(|b| b[version + 1] = 0).0, Ok(()));
        assert_eq!(check(|b| b[version + 1] = 2).0, outdated);
        let count = INFO + std::mem::offset_of!(CVersionInfo, entity_count);
        assert_eq!(check(|b| b[count] ^= 1).0, outdated);
        assert_eq!(check(|b| b[10] ^= 1).0, Err(HeaderProblem::Sizes));
        // After a count that is too high, nothing is where it should be.
        assert_eq!(check(|b| b[1] += 1).0, outdated);
    }

    #[test]
    fn some_features_do_not_matter() {
        let features = INFO + std::mem::offset_of!(CVersionInfo, features);
        let flip = |mask: u64| {
            check(move |b| {
                let field: &mut [u8] = &mut b[features..features + 8];
                let value = u64::from_le_bytes(field.try_into().expect("8 bytes"));
                field.copy_from_slice(&(value ^ mask).to_le_bytes());
            })
        };
        // SCORE_ON_BOTL, and the mark of a converted file.
        assert_eq!(flip(IGNORED_FEATURES).0, Ok(()));
        let (result, game) = flip(CONVERTED);
        assert_eq!((result, game.program.converted_save_loaded), (Ok(()), true));
        assert_eq!(flip(1 << 5).0, Err(HeaderProblem::Outdated));
    }

    /// C: struct version_info
    #[repr(C)]
    struct CVersionInfo {
        version: u64,
        features: u64,
        entity_count: u64,
    }
}
