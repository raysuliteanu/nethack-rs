# Reports for JetBrains about RustRover's MCP server

Drafts, one file per report: a file's first line is the issue's title, the
rest is its body. They go to JetBrains' YouTrack,
<https://youtrack.jetbrains.com>, project **RUST** (RustRover), subsystem
**AI**, which is where the existing issues about RustRover's MCP tools are
(checked 2026-12-23).

| Report | Title | Status |
| --- | --- | --- |
| 01 | An agent cannot work on a worktree unless a person opens it as a project | to file; related: [IJAI-7605](https://youtrack.jetbrains.com/issue/IJAI-7605) (the same limit, seen from JetBrains Air) |
| 02 | `analyze_calls` finds no Rust function | **already reported**: [RUST-21227](https://youtrack.jetbrains.com/issue/RUST-21227), open. Vote and add the reproduction as a comment instead of filing. [GO-21767](https://youtrack.jetbrains.com/issue/GO-21767) is the same for Go |
| 03 | `rename_refactoring` fails with index-not-ready | to file; no existing issue found |
| 04 | A rename reported 0 usages and left three calls | to file, or hold until reduced to a small example |
| 05 | Expose more refactorings than rename | to file as a feature request; related: [RUST-20976](https://youtrack.jetbrains.com/issue/RUST-20976) |

Before filing, search again for duplicates. Reading needs no login:

```sh
curl -sS -G https://youtrack.jetbrains.com/api/issues \
  --data-urlencode 'query=project: RUST MCP sort by: created desc' \
  --data-urlencode 'fields=idReadable,summary' --data-urlencode '$top=20'
```

Filing needs a JetBrains account. By hand: "New Issue" in the RUST project,
paste the title and body (YouTrack takes Markdown). From the command line:
make a permanent token in the YouTrack profile (Account Security, scope
YouTrack), keep it out of files and shell history, and

```sh
f=docs/jetbrains-mcp-reports/01-worktrees.md
project=$(curl -sS -G https://youtrack.jetbrains.com/api/admin/projects \
  -H "Authorization: Bearer $YOUTRACK_TOKEN" \
  --data-urlencode 'query=RUST' --data-urlencode 'fields=id,shortName' |
  jq -r '.[] | select(.shortName == "RUST") | .id')
jq -n --arg p "$project" --arg s "$(head -n1 "$f" | sed 's/^# //')" \
  --arg d "$(tail -n +3 "$f")" \
  '{project: {id: $p}, summary: $s, description: $d}' |
  curl -sS -X POST 'https://youtrack.jetbrains.com/api/issues?fields=idReadable' \
    -H "Authorization: Bearer $YOUTRACK_TOKEN" \
    -H 'Content-Type: application/json' -d @-
```

The command has not been run: whether an ordinary account's token may read
`/api/admin/projects` on JetBrains' instance is untested. The subsystem is
set in the web page afterwards.
