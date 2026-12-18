#!/usr/bin/env python3
"""Takes out of the given window traces what differs because the port is built
as C's tty game is, and the oracle with a window system of its own: when the game
was built, from which commit and with which options, the directory of the options
file, and in the help for options those that only the tty game has."""

import json
import re
import sys

BUILD = re.compile(r"(NetHack Version \S+) - last build [A-Z][a-z]{2} .\d \d{4} [\d:]{8}")
COMMIT = re.compile(r" \([0-9a-f]{40}\)\.?")
OPTIONS_FILE = re.compile(r"/\S+/\.nethackrc")
OPTIONS_HELP = "NetHack Options Help:"
TTY_OPTION = re.compile(r"menu_overlay, |(?<=`msg_window' - )[^`]*")


def normalize(events):
    in_options = False
    help_text = None
    for event in events:
        text = event.get("text")
        if text is None:
            if help_text:
                # One text, since the lines wrap at other places.
                joined = " ".join(" ".join(help_text["text"]).split())
                yield help_text | {"text": TTY_OPTION.sub("", joined)}
            in_options, help_text = False, None
        elif text.strip() == OPTIONS_HELP:
            help_text = event | {"text": []}
        elif text == "Options compiled into this edition:":
            in_options = True
        if in_options or (text and COMMIT.fullmatch(text)):
            continue
        if text and BUILD.search(text):
            text = COMMIT.sub("", BUILD.sub(r"\1", text)).rstrip(".")
        if text:
            event["text"] = text = OPTIONS_FILE.sub(".nethackrc", text)
        if help_text:
            help_text["text"].append(text)
        else:
            yield event


for name in sys.argv[1:]:
    with open(name, encoding="utf-8") as trace:
        lines = trace.read().splitlines()
    marks = ("last build", OPTIONS_HELP, ".nethackrc")
    if not any(mark in line for line in lines for mark in marks):
        continue
    with open(name, "w", encoding="utf-8") as trace:
        for seq, event in enumerate(normalize(map(json.loads, lines))):
            event["seq"] = seq
            trace.write(json.dumps(event, separators=(",", ":")) + "\n")
