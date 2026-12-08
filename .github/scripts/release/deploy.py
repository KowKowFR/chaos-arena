#!/usr/bin/env python3
"""Write the tags of released images into arena-deploy, then commit and push.

A tag lives in the `images:` section of the kustomization that deploys the
service (README of arena-deploy). Every kustomization of the repository is
searched for an entry named after the image, and `kustomize edit set image`
updates it. No entry is ever created: an image without one is reported and
skipped, because only a pull request to arena-deploy decides where and how a
service is deployed.

Which entries are written depends on the mode:

- `release` (automatic releases): the images published for this commit, and
  the entries still at the placeholder tag `unreleased`;
- `sync` (manual runs): every image of the plan, so that a manual run brings
  the deployment up to date after a skipped or failed update.

In both modes a tag only moves forward: an entry that already names a later
commit of chaos-arena is left alone, so a late re-run never rolls back a newer
release. A tag is written only if the registry has the image. Everything
changed goes into one commit by the github-actions[bot] identity, pushed
without force. If main moved meanwhile, the update is computed again on the
new tip and pushed again. No change means no commit.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import Callable, Protocol

import workflow
from ghcr import Registry, RegistryError

PLACEHOLDER = "unreleased"
KUSTOMIZATION_FILES = ("kustomization.yaml", "kustomization.yml", "Kustomization")
BOT_NAME = "github-actions[bot]"
BOT_EMAIL = "41898282+github-actions[bot]@users.noreply.github.com"
# Environment variables win over any configured identity.
BOT_IDENTITY = {
    "GIT_AUTHOR_NAME": BOT_NAME,
    "GIT_AUTHOR_EMAIL": BOT_EMAIL,
    "GIT_COMMITTER_NAME": BOT_NAME,
    "GIT_COMMITTER_EMAIL": BOT_EMAIL,
}
REVISION_PATTERN = re.compile(r"^[0-9a-f]{7,64}$")
TOP_LEVEL_KEY = re.compile(r"^([A-Za-z_][A-Za-z0-9_-]*)\s*:(.*)$")
PAIR = re.compile(r"^([A-Za-z_][A-Za-z0-9_-]*)\s*:(?:\s+(.*))?$")


class DeployError(Exception):
    """The deployment repository cannot be updated safely."""


class ImageChecker(Protocol):
    def has_tag(self, image: str, tag: str) -> bool: ...


@dataclass(frozen=True)
class Entry:
    path: str
    """Kustomization file, relative to the root of the deployment repository."""
    image: str
    tag: str | None
    digest: str | None


@dataclass(frozen=True)
class Update:
    entry: Entry
    service: str
    tag: str


def _scalar(raw: str, where: str) -> str:
    """A plain or quoted YAML scalar, with an optional trailing comment."""
    raw = raw.strip()
    if raw.startswith('"'):
        match = re.match(r'^("(?:[^"\\]|\\.)*")\s*(?:#.*)?$', raw)
        if not match:
            raise DeployError(f"{where}: cannot read {raw!r}")
        try:
            return json.loads(match.group(1))
        except ValueError as failure:
            raise DeployError(f"{where}: cannot read {raw!r}") from failure
    if raw.startswith("'"):
        match = re.match(r"^'((?:[^']|'')*)'\s*(?:#.*)?$", raw)
        if not match:
            raise DeployError(f"{where}: cannot read {raw!r}")
        return match.group(1).replace("''", "'")
    if raw[:1] in ("{", "[", "&", "*", "!", "|", ">", "%", "@", "`"):
        raise DeployError(f"{where}: unsupported YAML value {raw!r}")
    return re.split(r"\s#", raw, maxsplit=1)[0].strip()


def read_images(text: str, where: str = "kustomization") -> list[dict[str, str]]:
    """The entries of the top-level `images:` list of a kustomization.

    Understands the block style that `kustomize edit` writes, at any
    indentation, with plain or quoted values and comments. Anything else in
    that section (flow style, nested values, tabs) is an error rather than a
    guess.
    """
    lines = text.splitlines()
    start = None
    for index, line in enumerate(lines):
        match = TOP_LEVEL_KEY.match(line)
        if not match or match.group(1) != "images":
            continue
        if start is not None:
            raise DeployError(f"{where}: more than one `images:` key")
        rest = re.split(r"\s#", " " + match.group(2), maxsplit=1)[0].strip()
        if rest == "[]":
            start = len(lines)
        elif rest:
            raise DeployError(f"{where}: `images:` must be a block list, as `kustomize edit` writes it")
        else:
            start = index + 1
    if start is None:
        return []

    items: list[dict[str, str]] = []
    current: dict[str, str] | None = None
    dash_indent = key_indent = None
    for number, line in enumerate(lines[start:], start=start + 1):
        content = line.lstrip(" ")
        if not content.strip() or content.startswith("#"):
            continue
        place = f"{where}:{number}"
        if content.startswith("\t"):
            raise DeployError(f"{place}: tabs are not allowed in YAML indentation")
        indent = len(line) - len(content)
        if indent == 0 and not content.startswith("-"):
            break
        if content == "-" or content.startswith("- "):
            if dash_indent is None:
                dash_indent = indent
            if indent != dash_indent:
                raise DeployError(f"{place}: unexpected indentation in `images:`")
            current = {}
            items.append(current)
            after = content[1:]
            content = after.strip()
            if not content:
                # `-` alone: the keys of the entry start on the next line.
                key_indent = None
                continue
            key_indent = indent + 1 + len(after) - len(after.lstrip(" "))
        elif current is None or dash_indent is None:
            raise DeployError(f"{place}: unexpected line in `images:`")
        elif key_indent is None and indent > dash_indent:
            key_indent = indent
        elif indent != key_indent:
            raise DeployError(f"{place}: unexpected line in `images:`")
        match = PAIR.match(content.rstrip())
        if not match:
            raise DeployError(f"{place}: expected `key: value` in `images:`")
        key, value = match.group(1), _scalar(match.group(2) or "", place)
        if not value:
            raise DeployError(f"{place}: `{key}` has no value")
        if key in current:
            raise DeployError(f"{place}: `{key}` appears twice in one entry")
        current[key] = value
    return items


def find_kustomizations(root: Path) -> list[Path]:
    found = []
    for folder, subfolders, files in os.walk(root):
        subfolders[:] = sorted(name for name in subfolders if name != ".git")
        found.extend(Path(folder) / name for name in KUSTOMIZATION_FILES if name in files)
    return sorted(found)


def collect_entries(root: Path, images: list[str]) -> dict[str, list[Entry]]:
    """Every `images:` entry of the repository, by image name.

    A kustomization whose `images:` section cannot be read stops the update
    only if it mentions one of `images`; any other one is skipped.
    """
    entries: dict[str, list[Entry]] = {}
    for path in find_kustomizations(root):
        relative = path.relative_to(root).as_posix()
        text = path.read_text(encoding="utf-8")
        try:
            items = read_images(text, relative)
        except DeployError as failure:
            if any(image in text for image in images):
                raise
            print(f"skipped {relative}: {failure}")
            continue
        for item in items:
            if "name" not in item:
                raise DeployError(f"{relative}: an `images:` entry has no name")
            entries.setdefault(item["name"], []).append(
                Entry(relative, item["name"], item.get("newTag"), item.get("digest"))
            )
    return entries


def run(
    command: list[str], cwd: Path | str | None = None, stdin: str | None = None, env: dict[str, str] | None = None
) -> subprocess.CompletedProcess:
    return subprocess.run(
        command, cwd=cwd, input=stdin, capture_output=True, encoding="utf-8", env={**os.environ, **(env or {})}
    )


def git(repo: Path | str, *args: str, stdin: str | None = None, env: dict[str, str] | None = None) -> str:
    result = run(["git", "-C", str(repo), *args], stdin=stdin, env=env)
    if result.returncode != 0:
        raise DeployError(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def resolve(source: Path | str, revision: str | None) -> str | None:
    """The full SHA of a commit of chaos-arena, or None if `revision` is not one."""
    if revision is None or not REVISION_PATTERN.match(revision):
        return None
    result = run(["git", "-C", str(source), "rev-parse", "--verify", "--quiet", f"{revision}^{{commit}}"])
    return result.stdout.strip() if result.returncode == 0 else None


def is_ancestor(source: Path | str, older: str, newer: str) -> bool:
    result = run(["git", "-C", str(source), "merge-base", "--is-ancestor", older, newer])
    if result.returncode not in (0, 1):
        raise DeployError(f"git merge-base failed: {result.stderr.strip()}")
    return result.returncode == 0


def compare(source: Path | str, current: str | None, new: str) -> str:
    """`same`, `keep` (the entry names a later commit) or `update`."""
    if current == new:
        return "same"
    resolved = resolve(source, current)
    if resolved is None:
        return "update"
    if resolved == new:
        return "same"
    if is_ancestor(source, new, resolved):
        return "keep"
    return "update"


class Deployment:
    def __init__(
        self,
        plan: dict,
        mode: str,
        deploy_repo: Path,
        source_repo: Path,
        registry: ImageChecker,
        kustomize: str = "kustomize",
        branch: str = "main",
        run_url: str | None = None,
        attempts: int = 5,
        sleep: Callable[[float], None] = time.sleep,
    ) -> None:
        if mode not in ("release", "sync"):
            raise DeployError(f"unknown mode {mode!r}")
        self.plan = plan
        self.head = plan["sha"]
        self.mode = mode
        self.deploy_repo = deploy_repo
        self.source_repo = source_repo
        self.registry = registry
        self.kustomize = kustomize
        self.branch = branch
        self.run_url = run_url
        self.attempts = attempts
        self.sleep = sleep
        self._available: dict[tuple[str, str], bool] = {}
        self._reported: set[tuple[str, str]] = set()

    def _report(self, key: tuple[str, str], level: str, title: str, message: str) -> None:
        if key not in self._reported:
            self._reported.add(key)
            workflow.annotate(level, title, message)

    def _exists(self, image: str, tag: str) -> bool:
        if (image, tag) not in self._available:
            self._available[(image, tag)] = self.registry.has_tag(image, tag)
        return self._available[(image, tag)]

    def updates(self, entries: dict[str, list[Entry]]) -> list[Update]:
        updates = []
        for image in self.plan["images"]:
            name, reference, tag = image["name"], image["image"], image["tag"]
            found = entries.get(reference, [])
            if not found:
                self._report(
                    ("missing", reference),
                    "notice",
                    f"{name} is not deployed",
                    f"No kustomization of arena-deploy has an `images:` entry for {reference}, so its tag is not "
                    f"written. Add the entry (with newTag: {PLACEHOLDER}) in the pull request that deploys {name}.",
                )
                continue
            for entry in found:
                if self.mode == "release" and tag != self.head and entry.tag != PLACEHOLDER:
                    continue
                verdict = compare(self.source_repo, entry.tag, tag)
                if verdict == "same":
                    continue
                if verdict == "keep":
                    self._report(
                        ("keep", entry.path + reference),
                        "notice",
                        f"{name} keeps a later revision",
                        f"{entry.path} names {entry.tag}, a later commit than {tag[:12]}: left as it is.",
                    )
                    continue
                if not self._exists(reference, tag):
                    self._report(
                        ("absent", reference),
                        "warning",
                        f"{name} not deployed",
                        f"{reference}:{tag} is not in the registry (its build failed?): {entry.path} is left as it is.",
                    )
                    continue
                updates.append(Update(entry, name, tag))
        return updates

    def _kustomize(self, *args: str, cwd: Path) -> str:
        result = run([self.kustomize, *args], cwd=cwd)
        if result.returncode != 0:
            raise DeployError(f"kustomize {' '.join(args)} failed in {cwd}: {result.stderr.strip()}")
        return result.stdout

    def apply(self, updates: list[Update]) -> None:
        for update in updates:
            folder = self.deploy_repo / PurePosixPath(update.entry.path).parent
            self._kustomize("edit", "set", "image", f"{update.entry.image}:{update.tag}", cwd=folder)
        # The files say what was asked, and every edited folder still builds.
        for path in sorted({update.entry.path for update in updates}):
            items = read_images((self.deploy_repo / path).read_text(encoding="utf-8"), path)
            folder = self.deploy_repo / PurePosixPath(path).parent
            rendered = self._kustomize("build", ".", cwd=folder)
            for update in updates:
                if update.entry.path != path:
                    continue
                written = [item for item in items if item.get("name") == update.entry.image]
                if not written or any(item.get("newTag") != update.tag or "digest" in item for item in written):
                    raise DeployError(f"{path}: the entry of {update.entry.image} does not read {update.tag} after the edit")
                if f"{update.entry.image}:{update.tag}" not in rendered:
                    workflow.warning(
                        f"{update.service} not used yet",
                        f"{path} has the new tag, but no manifest of its folder uses {update.entry.image} yet.",
                    )

    def message(self, updates: list[Update]) -> str:
        lines = [
            f"chore(images): deploy chaos-arena {self.head[:12]}",
            "",
            "Image tags written by the release workflow of kowkowfr/chaos-arena",
            f"for its commit {self.head}.",
            "",
        ]
        for update in updates:
            lines.append(f"- {update.service}: {update.entry.tag or '(none)'} -> {update.tag} ({update.entry.path})")
        if self.run_url:
            lines += ["", f"Run: {self.run_url}"]
        return "\n".join(lines) + "\n"

    def _tip(self) -> str:
        git(self.deploy_repo, "fetch", "--quiet", "origin", self.branch)
        return git(self.deploy_repo, "rev-parse", "FETCH_HEAD").strip()

    def run(self) -> tuple[str | None, list[Update]]:
        """Update, commit and push. Returns the commit (None if nothing changed)."""
        for attempt in range(1, self.attempts + 1):
            if attempt > 1:
                tip = self._tip()
                git(self.deploy_repo, "reset", "--quiet", "--hard", tip)
            base = git(self.deploy_repo, "rev-parse", "HEAD").strip()
            entries = collect_entries(self.deploy_repo, [image["image"] for image in self.plan["images"]])
            updates = self.updates(entries)
            if not updates:
                return None, []
            self.apply(updates)
            files = sorted({update.entry.path for update in updates})
            git(self.deploy_repo, "add", "--", *files)
            git(
                self.deploy_repo,
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--no-verify",
                "--file=-",
                stdin=self.message(updates),
                env=BOT_IDENTITY,
            )
            pushed = run(["git", "-C", str(self.deploy_repo), "push", "--quiet", "origin", f"HEAD:refs/heads/{self.branch}"])
            if pushed.returncode == 0:
                return git(self.deploy_repo, "rev-parse", "HEAD").strip(), updates
            tip = self._tip()
            if tip == base:
                raise DeployError(f"pushing to {self.branch} failed although it did not move: {pushed.stderr.strip()}")
            workflow.notice(
                "Deployment retried",
                f"{self.branch} moved to {tip[:12]} during the update (attempt {attempt}): computing it again on the new tip.",
            )
            self.sleep(2 * attempt)
        raise DeployError(f"{self.branch} kept moving: gave up after {self.attempts} attempts")


def summary(commit: str | None, updates: list[Update], repository: str | None) -> str:
    if commit is None:
        return "## Deployment\n\nNothing to update: arena-deploy already has these tags."
    link = f"[`{commit[:12]}`](https://github.com/{repository}/commit/{commit})" if repository else f"`{commit[:12]}`"
    lines = ["## Deployment", "", f"Commit {link} in arena-deploy:", "", "| Service | From | To | File |", "| --- | --- | --- | --- |"]
    for update in updates:
        lines.append(f"| `{update.service}` | `{update.entry.tag}` | `{update.tag[:12]}` | `{update.entry.path}` |")
    return "\n".join(lines)


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--plan", required=True, help="JSON plan written by plan.py")
    parser.add_argument("--mode", required=True, choices=("release", "sync"))
    parser.add_argument("--deploy-repo", required=True, type=Path, help="checkout of arena-deploy that can push")
    parser.add_argument("--source-repo", required=True, type=Path, help="checkout of chaos-arena with the full history")
    parser.add_argument("--branch", default="main")
    parser.add_argument("--kustomize", default="kustomize")
    parser.add_argument("--run-url")
    parser.add_argument("--repository", help="owner/name of arena-deploy, for links in the summary")
    parser.add_argument("--attempts", type=int, default=5)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None, registry: ImageChecker | None = None) -> int:
    args = parse_args(argv)
    try:
        with open(args.plan, encoding="utf-8") as file:
            plan = json.load(file)
        if registry is None:
            token = os.environ.get("GITHUB_TOKEN")
            if not token:
                raise DeployError("GITHUB_TOKEN is required to read the registry")
            registry = Registry(os.environ.get("GITHUB_ACTOR") or "x-access-token", token)
        deployment = Deployment(
            plan,
            args.mode,
            args.deploy_repo,
            args.source_repo,
            registry,
            kustomize=args.kustomize,
            branch=args.branch,
            run_url=args.run_url,
            attempts=args.attempts,
        )
        commit, updates = deployment.run()
    except (DeployError, RegistryError, OSError, ValueError, KeyError) as failure:
        workflow.error("Deployment update failed", str(failure))
        return 1
    if commit is None:
        print("arena-deploy already has these tags: nothing to commit")
    else:
        print(f"pushed {commit} to arena-deploy")
        for update in updates:
            print(f"  {update.service}: {update.entry.tag} -> {update.tag} ({update.entry.path})")
    workflow.add_summary(summary(commit, updates, args.repository))
    return 0


if __name__ == "__main__":
    sys.exit(main())
