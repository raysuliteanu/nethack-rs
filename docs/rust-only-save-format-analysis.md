# Rust-only save format analysis

This is an analysis of storage efficiency and possible Rust-only formats, not
a decision to change the compatibility requirements. Save and bones files
remain exchangeable with C as required by [ADR
0005](adr/0005-platform-lanes.md).

## Short answer

The historical NetHack format is **reasonably fast, but neither compact nor
portable**. It is optimized for simplicity and exact compatibility with a
particular C build, not for efficient long-term storage.

If compatibility were not required, a good default would be:

> **Versioned, domain-specific save structures serialized with `bincode`,
> optionally compressed with `zstd` at a low compression level.**

That would likely provide the best balance of size, speed, implementation
cost, and safety. For this project, the C-compatible codec should be finished
first. A Rust-only format should be added only if measurements or
schema-evolution needs justify maintaining two persistence implementations.

## How efficient is the C format?

As described in [compatibility-baseline.md](compatibility-baseline.md#save-and-bones-files)
and [upstream-architecture.md](upstream-architecture.md#92-save-backend-abstraction),
saves and bones use the historical struct-level backend:

| Property | Assessment |
|---|---|
| **Save/restore speed** | Generally good: sequential binary I/O with little parsing or conversion |
| **Uncompressed size** | Not ideal: native-width integers, alignment/padding, and repetitive struct data |
| **Compressed size** | Potentially quite good because padding, zeroes, and repeated fields compress well |
| **Portability** | Poor: tied to type sizes, struct layout, feature flags, entity counts, and the platform lane |
| **Schema evolution** | Poor: the strict version checks intentionally reject differing builds |
| **Implementation simplicity in C** | Very good, although exact reproduction from Rust is substantial work |

It would be misleading to call the format universally slow. An uncompressed
struct dump can be faster than a compact format using variable-length integers
or compression. Its main inefficiencies are **space, portability, and
evolvability**.

NetHack persistence also includes the active game, visited-level files, and
bones, not merely one standalone save document. A second format would need to
account for that whole persistence lifecycle, including interrupted-game
recovery.

## Recommended Rust-only design

### 1. Serialize a save model, not `Game` or Rust struct memory

Define explicit structures conceptually like:

```text
SaveGameV1
LevelV1
ObjectV1
MonsterV1
```

These should contain stable integer types, object/monster IDs, explicit
ordered lists, and saved Lua data. Do not serialize pointers, intrusive links
as memory addresses, `HashMap` iteration order, `WindowPort`, or the live Lua
engine.

This avoids coupling the file to in-memory layout. Rust's default struct
layout is not a stable file format either.

### 2. Use `bincode` with an explicit configuration

`bincode` is a good default because it is compact, fast, and straightforward
with Serde. `postcard` would also be reasonable if compactness were the
primary concern.

Serde does not provide save-game migration automatically. Adding fields or
changing Rust types can break readers. Use an explicit schema version and
retain versioned readers. An outer envelope could contain:

```text
magic
format version
compression algorithm
payload length
checksum
payload
```

The checksum would detect corruption; it would not provide authentication or
protect against malicious modification.

### 3. Compress with `zstd`, but benchmark it

Compression will probably produce a larger space saving than switching integer
encodings alone. A low `zstd` level is a sensible starting point:

- **Best size/speed balance:** `bincode` + `zstd`.
- **Lowest save latency:** `bincode` without compression, or possibly a faster
  compression algorithm.
- **Maximum compression:** higher `zstd` levels, probably unnecessary for
  NetHack-sized files.

Benchmark early-, mid-, and late-game saves plus representative bones files.
Measure both save and restore time; compression can improve effective I/O time
while costing CPU.

## What about zero-copy formats?

`rkyv`, FlatBuffers, or Cap'n Proto can provide very fast access to archived
data. They are not good starting points here:

- The game needs mutable, interconnected state.
- `Game`, objects, monsters, lists, and Lua state will probably still need to
  be reconstructed.
- That reconstruction removes much of the zero-copy advantage.
- Validation, alignment, archived-type constraints, and schema evolution add
  complexity.

`rkyv` is worth benchmarking only if restore time is demonstrably important.
Protocol Buffers or MessagePack would make more sense if cross-language
consumers or schema interoperability were goals, neither of which is central
to the current project.

## Project-specific recommendation

Keep the historical codec as the default and architectural boundary required
by ADR 0005. If a second format is added later:

1. Put both behind the same persistence interface.
2. Give the Rust format distinct magic/versioning and preferably distinct
   filenames.
3. Never silently write Rust-only files into a shared C/Rust bones pool.
4. Support atomic writes, corruption detection, size limits, validation, and
   fuzzing.
5. Verify restoration by continuing a deterministic replay and comparing
   state/RNG traces, not merely by checking that deserialization succeeds.

The strongest reasons to add the Rust format would be **portability across
Rust versions and platforms, clean schema migration, and smaller files**.
Save/restore speed alone is unlikely to justify it: saves are infrequent and
small by modern standards, while maintaining and verifying two complete
persistence formats would be significant work.
