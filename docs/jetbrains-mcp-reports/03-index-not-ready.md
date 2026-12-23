# MCP: rename_refactoring fails with an index-not-ready error after earlier edits; no way to wait

**Environment:** RustRover 2026.2.1 (build RR-262.9437.161), its built-in MCP server, macOS 27.2.1 (arm64). Client: Claude Code.

### What happens

During a series of about 50 `rename_refactoring` calls in one Rust project (each followed by a `cargo` build and sometimes by edits to other files from outside the IDE), three calls failed with an "index not ready" error (`IndexNotReady`). The same call, repeated a little later with the same arguments, succeeded each time.

I do not have the full error text: the calls were made by a subagent, which reported only the error's name and that the retry worked.

### Expected

Either the tool waits for the index (smart mode) before it runs, up to its timeout, or the server offers a way to ask or wait for readiness. An agent cannot tell "retry in a moment" from a real failure, and has no signal for when to retry.

### Suggested

Run refactoring tools only in smart mode (wait inside the call); and add a tool that reports or waits for index readiness, which would also serve after files change on disk outside the IDE.

---

Found during a large behaviour-preserving refactoring of a Rust workspace (about 265 source files, four crates) done by AI coding agents (Claude Code) under my direction, with the RustRover MCP server as the preferred tool for analysis and edits. This report was drafted by the agent from its tool calls and checked by me.
