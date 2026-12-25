# Architecture decision records

| ADR | Title | Status |
| ----- | ------- | -------- |
| [0001](0001-porting-strategy.md) | Clean-room rewrite verified against an in-process C oracle | accepted |
| [0002](0002-compatibility-scope.md) | Compatibility scope, with saves and bones exchangeable with C | superseded by 0003 |
| [0003](0003-compatibility-surfaces.md) | Compatibility surfaces, with saves and bones exchangeable with C | superseded by 0005 |
| [0004](0004-game-state-model.md) | One game context with ID-linked objects and monsters | accepted; superseded in part by 0016 |
| [0005](0005-platform-lanes.md) | Platform lanes: add Linux x86-64 in CI | accepted; tty byte stream row superseded by 0014 |
| [0006](0006-static-tables.md) | Static tables generated from the compiled C tables | accepted |
| [0007](0007-libc-qsort-order.md) | Sort with the platform's own qsort() where C does | accepted |
| [0008](0008-kept-lua-states.md) | Lua states kept in the game reach it through a cell they own | accepted |
| [0009](0009-save-codec.md) | Saved structs go through one field list that follows C's layout rules | accepted |
| [0010](0010-terminal-library.md) | Link ncurses for the drop-in release, behind one module | accepted |
| [0011](0011-blocking-input.md) | Input blocks in the window port; the replay driver exits at the end of its script | accepted |
| [0012](0012-gate-oracle-instrumentation.md) | Gate C-oracle instrumentation behind an opt-in feature | superseded by 0013 |
| [0013](0013-separate-compatibility-verification.md) | Separate compatibility verification from the game | accepted |
| [0014](0014-tty-byte-stream.md) | The tty byte stream is a required surface | accepted |
| [0015](0015-game-data-files.md) | The port keeps C's built data files and writes the archive itself | accepted |
| [0016](0016-stage-2-frees-structure.md) | Stage 2 frees the shape of state and functions, not the order of effects | accepted |
| [0017](0017-c-markers-many-to-many.md) | The C: markers become a many-to-many index | accepted |
| [0018](0018-c-widths-stay-in-stage-2.md) | C's integer widths and capacities stay through stage 2 | accepted |
| [0019](0019-three-crates.md) | Three crates for the game in stage 2 | accepted |
| [0020](0020-move-to-nethack-5.0.1.md) | The port moves to NetHack 5.0.1 outright | accepted |
| [0021](0021-message-output-in-phase-c.md) | Message output keeps taking the game in phase C | accepted |
| [0022](0022-tty-port-crate.md) | The tty port is the third crate; the command line stays in the engine | accepted |
