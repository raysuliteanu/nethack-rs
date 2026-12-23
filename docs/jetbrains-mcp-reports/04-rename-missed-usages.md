# MCP: rename_refactoring reported 0 usages and left three calls in the same file unchanged (Rust)

**Environment:** RustRover 2026.2.1 (build RR-262.9437.161), its built-in MCP server, macOS 27.2.1 (arm64). Client: Claude Code.

**Not reduced to a small example**; filed as an observation, with what is known.

### What happened

`rename_refactoring(pathInProject = "src/object/inventory.rs", symbolName = "add_to_inventory_core0", newName = ...)` on a Rust method defined in that file reported success with 0 usages. The definition was renamed; three calls to it, in the same file, were not, and the next build failed on them. They were fixed by hand.

About 50 other renames in the same session, of functions, methods, fields, types and modules, updated all their users, including users in other crates of the workspace. Nothing obvious sets this one apart except that its name ends in a digit.

### Why it matters

The tool's description says it "will intelligently update ALL references". Here the compiler caught the miss. A missed reference inside a macro body, a doc test or a `cfg`-disabled block would not be caught that way.

### Suggested

- When a rename finds no usages of a non-private item, or of an item that text search finds elsewhere in the project, say so in the result as a warning.
- Report in every result the number of references changed and the files they are in, so that an agent can compare it with a text search.

---

Found during a large behaviour-preserving refactoring of a Rust workspace (about 265 source files, four crates) done by AI coding agents (Claude Code) under my direction, with the RustRover MCP server as the preferred tool for analysis and edits. This report was drafted by the agent from its tool calls and checked by me.
