# MCP: analyze_calls finds no Rust function, under any spelling of its name

**Environment:** RustRover 2026.2.1 (build RR-262.9437.161), its built-in MCP server, macOS 27.2.1 (arm64). Client: Claude Code.

### Steps

In a Cargo workspace whose package `nethack-rs` (crate `nethack_rs`) has, in `src/monster/shapechange.rs`:

```rust
pub(crate) fn shapeshifter_of(species: Species) -> Option<Species> { ... }
```

called from 8 places in 6 other files.

1. `search_symbol(q = "shapeshifter_of")` finds it:
   `{"items":[{"filePath":"src/monster/shapechange.rs","startLine":78,"startColumn":1,"endLine":85,"endColumn":2}]}`
2. `analyze_calls(analysisKind = "INCOMING_CALLS", depth = 1, symbolFqn = ...)` with each of
   - `nethack_rs::monster::shapechange::shapeshifter_of`
   - `crate::monster::shapechange::shapeshifter_of`
   - `shapeshifter_of`

### What happens

All three return:

```
No callable symbol found for symbolFqn `nethack_rs::monster::shapechange::shapeshifter_of`.
Pass a callable FQN such as `com.example.Service.run` or `com.example.Service.run(String)`.
Type roots are supported only when the language call hierarchy provider maps them to a callable target; use `search_symbol` to find callable symbols when needed.
```

The same happened for the other Rust functions and methods tried during the job. I have not checked whether Call Hierarchy in the IDE's own UI works for the same function.

### Expected

The callers, as the tool's description promises ("strongly prefer this tool over usage search").

### Notes

- If Rust is not supported, the error should say so, and the tool's description should name the languages it works for. Its examples are all Java.
- `search_symbol` returns only a file and a range: no name, kind or qualified name. So even where `analyze_calls` works, the agent has to guess the FQN's form. Returning the qualified name (in the form `analyze_calls` accepts) would close that gap; so would letting `analyze_calls` take a file, line and column, as `get_symbol_info` does.

### Effect

Dependency and call-graph analysis (which functions sit in the wrong module, what a visibility change would break) had to be done outside the IDE, from a rust-analyzer SCIP index and scripts.

---

Found during a large behaviour-preserving refactoring of a Rust workspace (about 265 source files, four crates) done by AI coding agents (Claude Code) under my direction, with the RustRover MCP server as the preferred tool for analysis and edits. This report was drafted by the agent from its tool calls and checked by me.
