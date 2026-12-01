# Upstream bugs to report

Bugs found in NetHack 5.0.0 (`16ff591`, see
[compatibility-baseline.md](compatibility-baseline.md)) during the port: code,
build, data, and documentation that disagrees with the code. Each entry should
be enough to file a report without re-investigating.

The port reproduces gameplay bugs faithfully, because drop-in compatibility
needs the same behaviour ([ADR 0001](adr/0001-porting-strategy.md)). Each entry
says how the port handles the bug.

Each entry has a permanent ID, `UB-NNN`, numbered in the order found and
never reused. Rust code that reproduces a bug says so in a comment at that
spot, naming the ID, for example:

```rust
// Upstream bug UB-007 (docs/upstream-bugs.md): bug-compatible with C,
// which checks the wrong bound here.
```

`rg UB-007` then finds the entry and every place the port depends on it.

## Open

### UB-001: groff check treats "no nroff" as groff

- **Where:** `sys/unix/hints/include/misc.500`, lines 75 and 92.
- **Bug:** line 75 sets `NROFFISGROFF` to the `grep -c` count, which is `0`
  when `nroff` is missing or not groff. Line 77 correctly tests `"0"`, but
  line 92 tests `ifneq "$(NROFFISGROFF)" ""`, which is true for `0`. The
  groff-only block then runs `expr $(GROFFMINORVERSION) \>= 23` with an empty
  version.
- **Symptom:** a build without `USE_MANDOC` on a host without nroff prints
  `nroff: command not found` and `expr: syntax error`, and adds `-Tascii` to
  `MAN2TXTPRE` for a non-groff nroff.
- **Fix:** compare against `"0"` on line 92, as line 77 does.
- **Port:** no Rust code is affected. `scripts/build-shim-oracle.sh` passes
  `USE_MANDOC=1` to every make step, which avoids the probe.

## Reported

None yet. Move an entry here with a link to its report once it is filed.
