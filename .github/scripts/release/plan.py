#!/usr/bin/env python3
"""Decide which images a release builds, and the tag of every image.

Inputs of an image
------------------
The Rust images are built by one Dockerfile from the build context that
`.dockerignore` lets through, one image per binary of the workspace. A file
is an input of the image of a binary when it is:

- the `Dockerfile` or `.dockerignore`: an input of every Rust image;
  `build-image.sh` (the build command): an input of every image;
- outside the build context: an input of no Rust image. That covers `docs/`,
  `web/`, `design/`, `rust-toolchain.toml` (the builder image provides the
  compiler) and the workflows: the build command lives in `build-image.sh`,
  so a change to the release workflow alone does not rebuild anything;
- in the context but in no crate (`Cargo.toml`, `Cargo.lock`, `.cargo/`,
  `migrations/`), or the `Cargo.toml` of a crate: an input of every image,
  because `--workspace` unifies the features of the dependencies of all crates;
- in the `tests/`, `benches/` or `examples/` folder of a crate: no image;
- anywhere else in a crate: an input of the binaries built from that crate,
  directly or through normal and build dependencies (`cargo metadata`).

The binaries, the crates and the build context are read from the commit being
released (`cargo metadata` and `.dockerignore`), so a new crate, binary or
context folder needs no change here.

The images built from another Dockerfile are declared in EXTRA_IMAGES. The
inputs of each are its Dockerfile, `build-image.sh` and the files and folders
it lists: for the web image, `web/` and `design/tokens.css`.

What a change is compared with
------------------------------
Not with the previous commit. The first-parent commits of main from HEAD back
to the commit that last changed the inputs of an image all describe the same
image. If the registry has the image under one of those commits, it is up to
date and keeps that tag. Otherwise it is built and tagged with HEAD. A failed
or cancelled release is therefore caught up by the next one, a re-run builds
nothing, and the first release builds every image. `--force` considers HEAD
only: it builds every image that has no tag for this very commit, and never
overwrites a tag.

A dry run (`--dry-run`) does not query the registry. It builds the images
whose inputs differ between --base (by default the first parent) and HEAD.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import PurePosixPath
from typing import Callable, Protocol

import workflow
from ghcr import Registry, RegistryError

DOCKERFILE = "Dockerfile"
DOCKERIGNORE = ".dockerignore"
BUILD_SCRIPT = ".github/scripts/release/build-image.sh"
TEST_ONLY_DIRS = ("tests", "benches", "examples")
IMAGE_PREFIX = "chaos-arena-"
DEPS_CACHE_SCOPE = "image-deps"
DEFAULT_REGISTRY = "ghcr.io/kowkowfr"
NAME_PATTERN = re.compile(r"^[a-z0-9]+(?:[._-][a-z0-9]+)*$")
SHA_PATTERN = re.compile(r"^(?:[0-9a-f]{40}|[0-9a-f]{64})$")


class PlanError(Exception):
    """The plan cannot be computed safely."""


@dataclass(frozen=True)
class ExtraImage:
    """An image that is not a binary of the Rust workspace, with its own Dockerfile.

    `paths` are the files and folders its build reads, relative to the root
    of the repository.
    """

    name: str
    dockerfile: str
    context: str
    paths: tuple[str, ...]
    build_args: tuple[str, ...] = ()


# Images built from another Dockerfile, each with the files and folders its
# build reads. The web image is built from the root of the repository, not from
# web/: its Dockerfile copies design/tokens.css too, and
# web/Dockerfile.dockerignore keeps everything else out of the context
# (docs/container-images.md, "The web image").
EXTRA_IMAGES: tuple[ExtraImage, ...] = (
    ExtraImage(name="web", dockerfile="web/Dockerfile", context=".", paths=("web", "design/tokens.css")),
)


@dataclass(frozen=True)
class ImageSpec:
    name: str
    dockerfile: str
    context: str
    build_args: tuple[str, ...]
    cache_scope: str
    rust: bool
    affects: Callable[[str], bool] = field(compare=False, repr=False)


@dataclass(frozen=True)
class Workspace:
    crates: frozenset[str]
    """Folder of every crate of the workspace, relative to its root."""
    binaries: dict[str, frozenset[str]]
    """Binary name -> folders of the crates it is built from, its own included."""

    def crate_of(self, path: str) -> str | None:
        owner = None
        for crate in self.crates:
            if path.startswith(crate + "/") and (owner is None or len(crate) > len(owner)):
                owner = crate
        return owner


@dataclass(frozen=True)
class Decision:
    spec: ImageSpec
    image: str
    tag: str
    build: bool
    reason: str


class TagSource(Protocol):
    def tags(self, image: str) -> set[str] | None: ...


def load_workspace(metadata: dict) -> Workspace:
    """Crates, binaries and internal dependencies from `cargo metadata --no-deps`."""
    root = PurePosixPath(metadata["workspace_root"])

    def relative(path: str) -> str | None:
        try:
            return PurePosixPath(path).relative_to(root).as_posix()
        except ValueError:
            return None

    members = set(metadata["workspace_members"])
    packages = [package for package in metadata["packages"] if package["id"] in members]
    folder: dict[str, str] = {}
    for package in packages:
        crate = relative(str(PurePosixPath(package["manifest_path"]).parent))
        if crate in (None, "."):
            raise PlanError(
                f"crate {package['name']} is at the root of the workspace or outside it: "
                "the release expects every crate in a folder of its own"
            )
        folder[package["id"]] = crate
    by_folder = {crate: package_id for package_id, crate in folder.items()}

    edges: dict[str, set[str]] = {package_id: set() for package_id in folder}
    binary_package: dict[str, str] = {}
    for package in packages:
        package_id = package["id"]
        crate = folder[package_id]
        for dependency in package["dependencies"]:
            if dependency.get("kind") == "dev" or not dependency.get("path"):
                continue
            target = relative(dependency["path"])
            if target in by_folder:
                edges[package_id].add(by_folder[target])
        for target in package["targets"]:
            kinds = set(target["kind"])
            if kinds & {"test", "bench", "example"}:
                continue
            source = relative(target["src_path"]) or ""
            if not source.startswith(crate + "/"):
                raise PlanError(
                    f"target {target['name']} of crate {package['name']} is compiled from {target['src_path']}, "
                    f"outside {crate}/: the release could not tell which images it belongs to"
                )
            if source[len(crate) + 1 :].split("/", 1)[0] in TEST_ONLY_DIRS:
                raise PlanError(
                    f"target {target['name']} of crate {package['name']} is compiled from {source}, "
                    f"in a folder the release treats as test-only ({', '.join(TEST_ONLY_DIRS)})"
                )
            if "bin" in kinds:
                name = target["name"]
                if not NAME_PATTERN.match(name):
                    raise PlanError(f"binary {name!r} cannot name an image: use lowercase letters, digits and - _ .")
                if name in binary_package:
                    raise PlanError(f"two crates build a binary named {name!r}")
                binary_package[name] = package_id

    def closure(start: str) -> frozenset[str]:
        seen = {start}
        stack = [start]
        while stack:
            for dependency in edges[stack.pop()]:
                if dependency not in seen:
                    seen.add(dependency)
                    stack.append(dependency)
        return frozenset(folder[package_id] for package_id in seen)

    return Workspace(
        crates=frozenset(folder.values()),
        binaries={name: closure(package_id) for name, package_id in binary_package.items()},
    )


def context_roots(dockerignore: str) -> tuple[str, ...]:
    """Files and folders of the build context, from an allowlist `.dockerignore`.

    Only `*` followed by `!path` lines is understood. Other exclusions only
    remove files from the context, so ignoring them can only make the release
    rebuild more, never less.
    """
    patterns = [line.strip() for line in dockerignore.splitlines()]
    patterns = [pattern for pattern in patterns if pattern and not pattern.startswith("#")]
    if not patterns or patterns[0] != "*":
        raise PlanError(".dockerignore must start with `*` and list the inputs of the build with `!path` lines")
    roots = []
    for pattern in patterns[1:]:
        if not pattern.startswith("!"):
            continue
        root = pattern[1:].strip()
        root = root[2:] if root.startswith("./") else root
        root = root.strip("/")
        if not root or re.search(r"[*?\[\]\\]", root) or ".." in root.split("/"):
            raise PlanError(f"unsupported .dockerignore pattern {pattern!r}: the release understands `!path` and `!folder/`")
        roots.append(root)
    return tuple(roots)


def _under(path: str, root: str) -> bool:
    root = root.rstrip("/")
    return path == root or path.startswith(root + "/")


def binary_inputs(workspace: Workspace, roots: tuple[str, ...], crates: frozenset[str]) -> Callable[[str], bool]:
    def affects(path: str) -> bool:
        if path in (DOCKERFILE, DOCKERIGNORE, BUILD_SCRIPT):
            return True
        if not any(_under(path, root) for root in roots):
            return False
        crate = workspace.crate_of(path)
        if crate is None:
            return True
        inner = path[len(crate) + 1 :]
        if inner == "Cargo.toml":
            return True
        if inner.split("/", 1)[0] in TEST_ONLY_DIRS:
            return False
        return crate in crates

    return affects


def extra_inputs(image: ExtraImage) -> Callable[[str], bool]:
    owned = (image.dockerfile, BUILD_SCRIPT, *image.paths)

    def affects(path: str) -> bool:
        return any(_under(path, root) for root in owned)

    return affects


def image_specs(
    workspace: Workspace, roots: tuple[str, ...], extra: tuple[ExtraImage, ...] = EXTRA_IMAGES
) -> list[ImageSpec]:
    specs = [
        ImageSpec(
            name=name,
            dockerfile=DOCKERFILE,
            context=".",
            build_args=(f"BIN={name}",),
            cache_scope=DEPS_CACHE_SCOPE,
            rust=True,
            affects=binary_inputs(workspace, roots, crates),
        )
        for name, crates in sorted(workspace.binaries.items())
    ]
    for image in extra:
        if image.name in {spec.name for spec in specs} or not NAME_PATTERN.match(image.name):
            raise PlanError(f"extra image {image.name!r} has an invalid or duplicate name")
        specs.append(
            ImageSpec(
                name=image.name,
                dockerfile=image.dockerfile,
                context=image.context,
                build_args=image.build_args,
                cache_scope=f"image-{image.name}",
                rust=False,
                affects=extra_inputs(image),
            )
        )
    return specs


def git(repo: str, *args: str) -> str:
    result = subprocess.run(
        ["git", "-C", repo, "-c", "log.showSignature=false", *args],
        capture_output=True,
        encoding="utf-8",
        errors="surrogateescape",
    )
    if result.returncode != 0:
        raise PlanError(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def first_parent_history(repo: str, head: str) -> list[tuple[str, list[str]]]:
    """Commits of the first-parent chain from `head`, newest first, with the
    files each one changed compared with its first parent."""
    output = git(
        repo,
        "log",
        "--first-parent",
        "--diff-merges=first-parent",
        "--no-renames",
        "--name-only",
        "-z",
        "--format=%x01%H",
        "--end-of-options",
        head,
    )
    history = []
    for chunk in output.split("\x01")[1:]:
        sha, _, files = chunk.partition("\0")
        if files.startswith("\n"):
            files = files[1:]
        history.append((sha.strip(), [path for path in files.split("\0") if path]))
    return history


def changed_files(repo: str, base: str | None, head: str) -> list[str]:
    if base is None:
        output = git(repo, "ls-tree", "-r", "-z", "--name-only", "--end-of-options", head)
    else:
        output = git(repo, "diff", "--name-only", "-z", "--no-renames", "--end-of-options", base, head)
    return [path for path in output.split("\0") if path]


def revisions_with_same_inputs(specs: list[ImageSpec], history: list[tuple[str, list[str]]]) -> dict[str, list[str]]:
    """For each image, the commits from HEAD back to the one that last changed
    its inputs (included): newest first, all with the same inputs."""
    ranges: dict[str, list[str]] = {}
    pending = {spec.name: spec for spec in specs}
    visited: list[str] = []
    for sha, files in history:
        visited.append(sha)
        for name, spec in list(pending.items()):
            if any(spec.affects(path) for path in files):
                ranges[name] = list(visited)
                del pending[name]
        if not pending:
            break
    for name in pending:
        # A shallow history: the inputs did not change in the visible commits.
        ranges[name] = list(visited)
    return ranges


def image_name(registry: str, spec: ImageSpec) -> str:
    return f"{registry}/{IMAGE_PREFIX}{spec.name}"


def decide_publish(
    specs: list[ImageSpec],
    history: list[tuple[str, list[str]]],
    head: str,
    tag_source: TagSource,
    force: bool,
    registry: str,
) -> list[Decision]:
    if not history or history[0][0] != head:
        raise PlanError(f"the history does not start at {head}")
    ranges = revisions_with_same_inputs(specs, history)
    decisions = []
    for spec in specs:
        image = image_name(registry, spec)
        tags = tag_source.tags(image) or set()
        candidates = [head] if force else ranges[spec.name]
        existing = next((revision for revision in candidates if revision in tags), None)
        if existing == head:
            decisions.append(Decision(spec, image, head, False, "already published for this commit"))
        elif existing is not None:
            decisions.append(Decision(spec, image, existing, False, f"up to date: {existing[:12]} has the same inputs"))
        elif not tags:
            decisions.append(Decision(spec, image, head, True, "first release: the registry has no image yet"))
        elif force:
            decisions.append(Decision(spec, image, head, True, "forced"))
        else:
            last_change = ranges[spec.name][-1]
            decisions.append(Decision(spec, image, head, True, f"inputs changed in {last_change[:12]}"))
    return decisions


def decide_dry_run(
    specs: list[ImageSpec], changes: list[str], head: str, force: bool, base: str | None, registry: str
) -> list[Decision]:
    since = f"since {base[:12]}" if base else "in the first commit"
    decisions = []
    for spec in specs:
        if force:
            build, reason = True, "forced"
        elif any(spec.affects(path) for path in changes):
            build, reason = True, f"inputs changed {since}"
        else:
            build, reason = False, f"inputs unchanged {since}"
        decisions.append(Decision(spec, image_name(registry, spec), head, build, reason))
    return decisions


def select(specs: list[ImageSpec], wanted: str) -> list[ImageSpec]:
    names = [name for name in re.split(r"[\s,]+", wanted) if name]
    if not names:
        return specs
    known = {spec.name for spec in specs}
    unknown = sorted(set(names) - known)
    if unknown:
        raise PlanError(f"unknown image(s) {', '.join(unknown)}; known: {', '.join(sorted(known))}")
    return [spec for spec in specs if spec.name in names]


def matrix(decisions: list[Decision]) -> list[dict]:
    builds = [decision for decision in decisions if decision.build]
    rust_builds = sum(1 for decision in builds if decision.spec.rust)
    return [
        {
            "name": decision.spec.name,
            "image": decision.image,
            "tag": decision.tag,
            "dockerfile": decision.spec.dockerfile,
            "context": decision.spec.context,
            "build-args": "\n".join(decision.spec.build_args),
            "cache-scope": decision.spec.cache_scope,
            # A single Rust image fills the dependency cache itself; with two
            # or more, the plan job does it once before the matrix starts.
            "warm-deps": decision.spec.rust and rust_builds == 1,
        }
        for decision in builds
    ]


def summary(decisions: list[Decision], head: str, publish: bool) -> str:
    title = "Release plan" if publish else "Release plan (dry run: nothing is pushed)"
    lines = [f"## {title}", "", f"Commit `{head}`", "", "| Image | Build | Tag | Why |", "| --- | --- | --- | --- |"]
    for decision in decisions:
        build = "yes" if decision.build else "no"
        lines.append(f"| `{decision.spec.name}` | {build} | `{decision.tag[:12]}` | {decision.reason} |")
    return "\n".join(lines)


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--repo", default=".", help="checkout of chaos-arena with the full history")
    parser.add_argument("--metadata", required=True, help="output of `cargo metadata --no-deps --format-version 1`")
    parser.add_argument("--head", required=True, help="commit to release")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--publish", action="store_true", help="query the registry; the images will be pushed")
    mode.add_argument("--dry-run", action="store_true", help="compare with --base; nothing will be pushed")
    parser.add_argument("--base", help="dry run: commit to compare with (default: the first parent of --head)")
    parser.add_argument("--force", action="store_true", help="build every image that has no tag for --head")
    parser.add_argument("--images", default="", help="comma-separated images to consider (default: all)")
    parser.add_argument("--tip", help="current tip of main: a release of an older commit is superseded")
    parser.add_argument("--deploy-mode", choices=("release", "sync"), default="release")
    parser.add_argument("--deploy-token-set", choices=("true", "false"), default="false")
    parser.add_argument("--registry", default=DEFAULT_REGISTRY)
    return parser.parse_args(argv)


def write_outputs(head: str, publish: bool, mode: str, decisions: list[Decision], deploy: bool) -> None:
    entries = matrix(decisions)
    plan = {
        "sha": head,
        "images": [
            {"name": decision.spec.name, "image": decision.image, "tag": decision.tag, "build": decision.build}
            for decision in decisions
        ],
    }
    workflow.set_output("sha", head)
    workflow.set_output("publish", str(publish).lower())
    workflow.set_output("mode", mode)
    workflow.set_output("count", str(len(entries)))
    workflow.set_output("matrix", json.dumps(entries, separators=(",", ":")))
    workflow.set_output("shared-deps", str(sum(1 for entry in entries if entry["cache-scope"] == DEPS_CACHE_SCOPE) >= 2).lower())
    workflow.set_output("plan", json.dumps(plan, separators=(",", ":")))
    workflow.set_output("deploy", str(deploy).lower())


def run(args: argparse.Namespace, tag_source: TagSource | None = None) -> list[Decision]:
    for flag, value in (("--head", args.head), ("--base", args.base), ("--tip", args.tip)):
        if value is not None and not SHA_PATTERN.match(value):
            raise PlanError(f"{flag} must be a full commit SHA, got {value!r}")
    head = args.head
    publish = args.publish

    if publish and args.tip and args.tip != head:
        workflow.notice(
            "Release superseded",
            f"main has moved to {args.tip[:12]} since {head[:12]}: the release of that commit includes this one.",
        )
        workflow.add_summary(f"## Release superseded\n\n`{head}` is no longer the tip of main (`{args.tip}`).")
        write_outputs(head, publish, args.deploy_mode, [], False)
        return []

    with open(args.metadata, encoding="utf-8") as file:
        workspace = load_workspace(json.load(file))
    roots = context_roots(git(args.repo, "show", f"{head}:{DOCKERIGNORE}"))
    specs = select(image_specs(workspace, roots), args.images)

    if publish:
        if tag_source is None:
            token = os.environ.get("GITHUB_TOKEN")
            if not token:
                raise PlanError("GITHUB_TOKEN is required to read the registry")
            tag_source = Registry(os.environ.get("GITHUB_ACTOR") or "x-access-token", token)
        history = first_parent_history(args.repo, head)
        decisions = decide_publish(specs, history, head, tag_source, args.force, args.registry)
    else:
        base = args.base
        if base is None:
            parents = git(args.repo, "rev-list", "--parents", "-n", "1", "--end-of-options", head).split()
            base = parents[1] if len(parents) > 1 else None
        decisions = decide_dry_run(specs, changed_files(args.repo, base, head), head, args.force, base, args.registry)

    for decision in decisions:
        action = "build" if decision.build else "keep "
        print(f"{action} {decision.image}:{decision.tag}  ({decision.reason})")
    workflow.add_summary(summary(decisions, head, publish))

    deploy = False
    if publish:
        wanted = args.deploy_mode == "sync" or any(decision.tag == head for decision in decisions)
        deploy = wanted and args.deploy_token_set == "true"
        if wanted and not deploy:
            workflow.warning(
                "Deployment not updated",
                "The secret ARENA_DEPLOY_TOKEN is not set, so the image tags are not written to arena-deploy. "
                "The images are still published. Create the secret (docs/release.md), then run the Release "
                "workflow manually to deploy them.",
            )
            workflow.add_summary(
                "**Deployment not updated:** the secret `ARENA_DEPLOY_TOKEN` is not set (see `docs/release.md`)."
            )
    write_outputs(head, publish, args.deploy_mode, decisions, deploy)
    return decisions


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    try:
        run(args)
    except (PlanError, RegistryError) as failure:
        workflow.error("Release plan failed", str(failure))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
