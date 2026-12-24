#!/usr/bin/env python3
"""Lists the entries of docs/upstream-bugs.md by where upstream is with them.

The document says what each bug is and how the port handles it; the GitHub
issue an entry links says whether upstream has fixed it ("Keeping up with
upstream" in the document). This asks GitHub for the state of every linked
issue and prints the entries in groups:

- fixed in the NetHack release the port matches;
- closed upstream, with or without an **Upstream** line in the entry (an
  entry without one needs it, naming the commit);
- reported and still open;
- not reported;
- withdrawn (not a bug after all).

It reads the document and changes nothing. It needs `gh`, logged in or not:
the issues are public.
"""

import json
import pathlib
import re
import subprocess
import sys

DOCUMENT = pathlib.Path(__file__).resolve().parent.parent / "docs" / "upstream-bugs.md"
REPOSITORY = ("NetHack", "NetHack")
ENTRY = re.compile(r"^### (~~)?(UB-\d+): (.*?)(?:~~)?$")
ISSUE = re.compile(r"github\.com/NetHack/NetHack/issues/(\d+)")
FIELD = re.compile(r"^- \*\*(\w[\w ]*):\*\*")


def entries(text):
    """The entries in order: id, title, issue numbers, and which lines it has."""
    found = []
    current = None
    field = None
    for line in text.splitlines():
        heading = ENTRY.match(line)
        if heading:
            current = {
                "id": heading[2],
                "title": heading[3],
                "withdrawn": bool(heading[1]),
                "issues": [],
                "upstream": False,
                "fixed_in": None,
            }
            found.append(current)
            field = None
            continue
        if line.startswith("## "):
            current = None
        if current is None:
            continue
        named = FIELD.match(line)
        if named:
            field = named[1]
        elif line.startswith("- "):
            field = None
        if field == "Upstream":
            current["upstream"] = True
        if field == "Reported":
            for number in ISSUE.findall(line):
                if int(number) not in current["issues"]:
                    current["issues"].append(int(number))
        fixed = re.match(r"^- Fixed in NetHack (\d[\d.]*\d)", line)
        if fixed:
            current["fixed_in"] = fixed[1]
    return found


def issue_states(numbers):
    """State, and what closed it, of each issue, in one request."""
    if not numbers:
        return {}
    fields = (
        "state stateReason closedAt "
        "timelineItems(last: 1, itemTypes: CLOSED_EVENT) { nodes { ... on ClosedEvent {"
        " closer { __typename ... on Commit { abbreviatedOid messageHeadline }"
        " ... on PullRequest { number } } } } }"
    )
    issues = " ".join(f"i{n}: issue(number: {n}) {{ {fields} }}" for n in numbers)
    owner, name = REPOSITORY
    query = f'query {{ repository(owner: "{owner}", name: "{name}") {{ {issues} }} }}'
    result = subprocess.run(
        ["gh", "api", "graphql", "-f", f"query={query}"],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        sys.exit(f"upstream-status: gh failed: {result.stderr.strip()}")
    repository = json.loads(result.stdout)["data"]["repository"]
    return {int(key[1:]): value for key, value in repository.items() if value}


def closed_by(issue):
    """The commit or pull request that closed an issue, if GitHub knows."""
    for node in issue["timelineItems"]["nodes"]:
        closer = node.get("closer")
        if not closer:
            continue
        if closer["__typename"] == "Commit":
            return f'{closer["abbreviatedOid"]} "{closer["messageHeadline"]}"'
        if closer["__typename"] == "PullRequest":
            return f'pull request {closer["number"]}'
    return None


def main():
    found = entries(DOCUMENT.read_text())
    states = issue_states(sorted({n for entry in found for n in entry["issues"]}))
    groups = {
        "Fixed in the release the port matches": [],
        "Closed upstream, entry has no Upstream line": [],
        "Closed upstream, entry has its Upstream line": [],
        "Reported and open": [],
        "Not reported": [],
        "Withdrawn": [],
    }
    for entry in found:
        label = f'{entry["id"]}: {entry["title"]}'
        issues = [(n, states.get(n)) for n in entry["issues"]]
        links = ", ".join(f"#{n}" for n, _ in issues)
        if entry["withdrawn"]:
            groups["Withdrawn"].append(label)
        elif entry["fixed_in"]:
            groups["Fixed in the release the port matches"].append(
                f'{label} (NetHack {entry["fixed_in"]})'
            )
        elif not issues:
            groups["Not reported"].append(label)
        elif all(state and state["state"] == "CLOSED" for _, state in issues):
            how = []
            for number, state in issues:
                reason = (state["stateReason"] or "closed").lower().replace("_", " ")
                closer = closed_by(state)
                how.append(f"#{number} {reason} {state['closedAt'][:10]}" + (f", by {closer}" if closer else ""))
            key = "Closed upstream, entry has its Upstream line" if entry["upstream"] else "Closed upstream, entry has no Upstream line"
            groups[key].append(f"{label} ({'; '.join(how)})")
        else:
            unknown = [f"#{n}" for n, state in issues if state is None]
            note = f"; not found: {', '.join(unknown)}" if unknown else ""
            groups["Reported and open"].append(f"{label} ({links}{note})")
    for title, lines in groups.items():
        print(f"{title}: {len(lines)}")
        for line in lines:
            print(f"  {line}")
        print()
    print(f"{len(found)} entries, {len(states)} issues")


if __name__ == "__main__":
    main()
