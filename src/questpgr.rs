//! Quest and common texts (`questpgr.c`), as far as a new game needs:
//! fetching the legacy text. Converting its `%` escapes and showing it
//! are Phase 5.5.6.

use std::path::Path;

use crate::game::Game;
use crate::lua::{LuaEngine, LuaError, quest::QuestText};

/// C `QTEXT_FILE`.
const QTEXT_FILE: &str = "quest.lua";

impl Game {
    /// The common text `msgid` from `quest.lua`, loaded in a new Lua
    /// state as C does (which, through `nhlib.lua`, draws from the RNG).
    /// C: questpgr.c:com_pager()
    pub fn com_pager(
        &mut self,
        data_dir: &Path,
        msgid: &str,
    ) -> Result<Option<QuestText>, LuaError> {
        self.com_pager_core(data_dir, "common", msgid)
    }

    /// C reports an error and shows nothing when the text is missing;
    /// `None` here.
    /// C: questpgr.c:com_pager_core()
    /// C: questpgr.c:skip_pager()
    fn com_pager_core(
        &mut self,
        data_dir: &Path,
        section: &str,
        msgid: &str,
    ) -> Result<Option<QuestText>, LuaError> {
        let mut engine = LuaEngine::new(self)?;
        engine.load_nhlib(data_dir)?;
        engine.load_file(&data_dir.join(QTEXT_FILE))?;
        engine.questtext(section, msgid)
    }
}
