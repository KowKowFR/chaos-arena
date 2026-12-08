"""Workflow commands, step outputs and the job summary of GitHub Actions.

Outside GitHub Actions (tests, local runs) annotations are printed as plain
lines, outputs go to standard error and the summary is dropped.
"""

from __future__ import annotations

import os
import sys
import uuid


def _escape_data(text: str) -> str:
    return text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def _escape_property(text: str) -> str:
    return _escape_data(text).replace(":", "%3A").replace(",", "%2C")


def annotate(level: str, title: str, message: str) -> None:
    """Print an annotation (`notice`, `warning` or `error`) shown on the run page."""
    print(f"::{level} title={_escape_property(title)}::{_escape_data(message)}", flush=True)


def notice(title: str, message: str) -> None:
    annotate("notice", title, message)


def warning(title: str, message: str) -> None:
    annotate("warning", title, message)


def error(title: str, message: str) -> None:
    annotate("error", title, message)


def set_output(name: str, value: str) -> None:
    """Set a step output; the random delimiter allows any value, even multiline."""
    path = os.environ.get("GITHUB_OUTPUT")
    if not path:
        print(f"output {name}={value}", file=sys.stderr)
        return
    delimiter = f"EOF_{uuid.uuid4().hex}"
    with open(path, "a", encoding="utf-8") as file:
        file.write(f"{name}<<{delimiter}\n{value}\n{delimiter}\n")


def add_summary(markdown: str) -> None:
    """Append Markdown to the summary of the job."""
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not path:
        return
    with open(path, "a", encoding="utf-8") as file:
        file.write(markdown.rstrip("\n") + "\n\n")
