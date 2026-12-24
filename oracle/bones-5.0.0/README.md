# Keys that find 5.0.0 bones

`just restore-corpus` (`scripts/restore-corpus.py`) restores each playground
of [`../saves-5.0.0`](../saves-5.0.0) in C and in Rust and plays the keys of
the session that followed it. None of those sessions comes to a level that
has bones, so the bones files there are never read.

The keys here play other sessions from some of those playgrounds:
`<game>/<point>.keys` starts from `../saves-5.0.0/<lane>/<game>/<point>`, on
each lane that has it, with that point's manifest.

- `Bar-1-wizard/before-session-5.keys`: declines to keep the save file,
  teleports to level 20 (`^V`), takes and unlinks the 5.0.0 bones file
  `bonD0.20` there, waits five turns and saves.

They were written by hand for C 5.0.1, from the questions its game asks; only
the macOS lane has been played with them.
