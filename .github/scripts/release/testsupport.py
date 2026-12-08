"""Helpers shared by the tests of the release scripts.

Git runs with the configuration of the developer ignored (no signing, hooks
or default branch from ~/.gitconfig), so the tests behave the same locally
and in CI.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import unittest
from pathlib import Path

os.environ["GIT_CONFIG_GLOBAL"] = os.devnull
os.environ["GIT_CONFIG_NOSYSTEM"] = "1"
for variable, value in {
    "GIT_AUTHOR_NAME": "Test",
    "GIT_AUTHOR_EMAIL": "test@example.invalid",
    "GIT_COMMITTER_NAME": "Test",
    "GIT_COMMITTER_EMAIL": "test@example.invalid",
}.items():
    os.environ[variable] = value

HERE = Path(__file__).resolve().parent
REPOSITORY_ROOT = HERE.parents[2]


def tool(name: str, variable: str | None = None) -> str:
    """Path of a tool the test needs. Missing: skipped, or failed when
    RELEASE_TESTS_REQUIRE_TOOLS=1 (as in CI)."""
    path = (os.environ.get(variable) if variable else None) or shutil.which(name)
    if path:
        return path
    if os.environ.get("RELEASE_TESTS_REQUIRE_TOOLS") == "1":
        raise AssertionError(f"{name} is required by the tests (RELEASE_TESTS_REQUIRE_TOOLS=1)")
    raise unittest.SkipTest(f"{name} not found")


def read_outputs(path: Path) -> dict[str, str]:
    """Parse a GITHUB_OUTPUT file written with `name<<delimiter` blocks."""
    outputs: dict[str, str] = {}
    lines = path.read_text(encoding="utf-8").split("\n")
    index = 0
    while index < len(lines):
        line = lines[index]
        if "<<" in line:
            name, delimiter = line.split("<<", 1)
            end = lines.index(delimiter, index + 1)
            outputs[name] = "\n".join(lines[index + 1 : end])
            index = end + 1
        else:
            index += 1
    return outputs


class GitRepo:
    def __init__(self, path: Path) -> None:
        self.path = path

    @classmethod
    def init(cls, path: Path, bare: bool = False) -> GitRepo:
        path.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            ["git", "init", "--quiet", "--initial-branch=main", *(["--bare"] if bare else []), str(path)], check=True
        )
        return cls(path)

    @classmethod
    def clone(cls, source: Path, path: Path) -> GitRepo:
        subprocess.run(["git", "clone", "--quiet", str(source), str(path)], check=True)
        return cls(path)

    def git(self, *args: str) -> str:
        result = subprocess.run(["git", "-C", str(self.path), *args], capture_output=True, encoding="utf-8")
        if result.returncode != 0:
            raise AssertionError(f"git {' '.join(args)}: {result.stderr}")
        return result.stdout

    def write(self, files: dict[str, str | None]) -> None:
        for name, content in files.items():
            target = self.path / name
            if content is None:
                target.unlink()
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(content, encoding="utf-8")

    def commit(self, files: dict[str, str | None] | None = None, message: str = "change") -> str:
        self.write(files or {})
        self.git("add", "--all")
        self.git("commit", "--quiet", "--allow-empty", "--message", message)
        return self.head()

    def head(self) -> str:
        return self.git("rev-parse", "HEAD").strip()
