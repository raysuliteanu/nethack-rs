# MCP: an agent cannot work on a worktree or second checkout unless a person opens it as a project

**Environment:** RustRover 2026.2.1 (build RR-262.9437.161), its built-in MCP server, macOS 27.2.1 (arm64). Client: Claude Code.

### What happens

Every tool takes `projectPath`, which must be a project that is already open in the IDE. Coding agents commonly work in a separate checkout of the same repository (a `git worktree`, or a `jj workspace`), so that several can edit in parallel without touching the main checkout. For such a path every tool call is refused:

```
get_project_modules(projectPath = "/work/nethack-rs-worktrees/agent-a72d")

`projectPath`=`/work/nethack-rs-worktrees/agent-a72d` doesn't correspond to any open project.
 ...
 Currently open projects: {"projects":[{"path":"/work/tracker"},{"path":"/work/nethack-rs"},{"path":"/work/texeron"}]}
```

The server has no tool that opens a project, closes one, or reports whether a project's index is ready.

### Effect

- The IDE's refactorings are unusable for any work done in a worktree. In this job that was most of it: of five phases, only one (item renames, done in the main checkout) could go through `rename_refactoring`; moves, visibility changes and type changes were done by scripts.
- Worse than unusable: an agent whose working directory is the worktree, and which passes the main checkout's path because that is the open project, gets a rename applied to the **main** checkout and not to the files it is working on. Nothing in the result says so.

### Suggested

1. A tool to open a directory as a project (and one to close it), with the trust prompt answered by a setting or by the person once per parent directory.
2. A way to wait for indexing: a `wait_for_index` tool, or a `ready` flag in a project-status tool (see the report on index-not-ready errors).
3. For worktrees of a repository that is already open: reuse of the open project's index for unchanged files, so that a short-lived worktree does not cost a full index (minutes for this code base).
4. In the error above, a line saying that the path is a worktree of an open project, when it is.

---

Found during a large behaviour-preserving refactoring of a Rust workspace (about 265 source files, four crates) done by AI coding agents (Claude Code) under my direction, with the RustRover MCP server as the preferred tool for analysis and edits. This report was drafted by the agent from its tool calls and checked by me.
