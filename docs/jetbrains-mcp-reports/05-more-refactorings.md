# MCP: expose more of the IDE's refactorings than rename (feature request)

**Environment:** RustRover 2026.2.1 (build RR-262.9437.161), its built-in MCP server, macOS 27.2.1 (arm64). Client: Claude Code.

### Request

`rename_refactoring` is the only refactoring the server offers. For a structural refactoring of a code base, the IDE's others are what an agent most lacks, since they are exactly the edits that are tedious and error-prone as text:

1. **Move** an item (function, type, module, file) to another module, with `use` lines and paths fixed everywhere. In this job 54 commits moved functions between modules and 14 renamed or split modules; all were done by script and checked by a second script.
2. **Change signature**: reorder, add, remove or retype parameters, with every call site updated. One step of the job replaced `x, y` parameter pairs by one value in a few hundred functions.
3. **Change a field's or constant's type** and list (or migrate) the uses that no longer type-check. Replacing integer constants by newtypes and flag sets touched 100 to 160 files per type.
4. **Find usages** as a tool of its own, returning every reference with its kind (read, write, call, import). `search_symbol` finds definitions only, and `analyze_calls` covers calls only (and not Rust: see that report).
5. **Safe delete** and **inline**, for merging duplicate functions.
6. **Change visibility** to the narrowest that compiles, for one item or a whole module.

Each should report what it changed (files and counts), so that the result can be checked.

---

Found during a large behaviour-preserving refactoring of a Rust workspace (about 265 source files, four crates) done by AI coding agents (Claude Code) under my direction, with the RustRover MCP server as the preferred tool for analysis and edits. This report was drafted by the agent from its tool calls and checked by me.
