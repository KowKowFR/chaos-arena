"""Tests of plan.py: which images a release builds, and with which tag."""

from __future__ import annotations

import contextlib
import io
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import testsupport  # noqa: F401  (isolates git from the developer's configuration)
import plan
from testsupport import REPOSITORY_ROOT, GitRepo, read_outputs, tool

ROOT = "/work"
# The Rust images, one per binary, and every image a release builds: those
# and the images of EXTRA_IMAGES.
ALL = {"agents", "eval", "gateway", "notifier", "referee", "tasks"}
IMAGES = ALL | {"web"}

# The workspace as it is today: who depends on whom, with the dev-dependency
# of `tasks` on `gateway` and `notifier` that must not count.
CRATES = {
    "agents": {"bin": True, "lib": True, "deps": ["common"], "tests": ["referee_http"]},
    "claude": {"lib": True, "tests": ["live"]},
    "common": {"lib": True},
    "eval": {"bin": True},
    "gateway": {"bin": True, "lib": True, "deps": ["observability"], "tests": ["proxy"]},
    "notifier": {"bin": True, "lib": True, "deps": ["observability"], "tests": ["http"]},
    "observability": {"lib": True},
    "referee": {"bin": True, "lib": True, "deps": ["common"], "build": True, "tests": ["live"]},
    "tasks": {"bin": True, "lib": True, "deps": ["observability"], "dev": ["gateway", "notifier"], "build": True},
}

DOCKERIGNORE = (REPOSITORY_ROOT / ".dockerignore").read_text(encoding="utf-8")


def metadata(crates: dict = CRATES, root: str = ROOT) -> dict:
    """The shape of `cargo metadata --no-deps --format-version 1`."""
    packages = []
    for name, spec in crates.items():
        folder = spec.get("folder", f"{root}/crates/{name}")
        targets = []
        if spec.get("lib"):
            targets.append({"kind": ["lib"], "name": name, "src_path": f"{folder}/src/lib.rs"})
        if spec.get("bin"):
            targets.append({"kind": ["bin"], "name": spec.get("bin_name", name), "src_path": spec.get("bin_path", f"{folder}/src/main.rs")})
        for test in spec.get("tests", []):
            targets.append({"kind": ["test"], "name": test, "src_path": f"{folder}/tests/{test}.rs"})
        if spec.get("build"):
            targets.append({"kind": ["custom-build"], "name": "build-script-build", "src_path": f"{folder}/build.rs"})
        dependencies = [{"name": "serde", "kind": None, "path": None}]
        dependencies += [{"name": dep, "kind": None, "path": f"{root}/crates/{dep}"} for dep in spec.get("deps", [])]
        dependencies += [{"name": dep, "kind": "build", "path": f"{root}/crates/{dep}"} for dep in spec.get("build_deps", [])]
        dependencies += [{"name": dep, "kind": "dev", "path": f"{root}/crates/{dep}"} for dep in spec.get("dev", [])]
        packages.append(
            {
                "id": f"path+file://{folder}#{name}@0.1.0",
                "name": name,
                "manifest_path": f"{folder}/Cargo.toml",
                "targets": targets,
                "dependencies": dependencies,
            }
        )
    return {"workspace_root": root, "workspace_members": [package["id"] for package in packages], "packages": packages}


def specs(crates: dict = CRATES, extra: tuple = ()) -> list[plan.ImageSpec]:
    workspace = plan.load_workspace(metadata(crates))
    return plan.image_specs(workspace, plan.context_roots(DOCKERIGNORE), extra)


def affected(path: str, image_specs: list[plan.ImageSpec] | None = None) -> set[str]:
    return {spec.name for spec in (image_specs or specs()) if spec.affects(path)}


class FakeRegistry:
    def __init__(self, tags: dict[str, set[str] | None] | None = None) -> None:
        self._tags = tags or {}
        self.asked: list[str] = []

    def tags(self, image: str) -> set[str] | None:
        self.asked.append(image)
        return self._tags.get(image.rsplit("chaos-arena-", 1)[1])


def released(revision: str, names=IMAGES) -> dict[str, set[str]]:
    return {name: {revision} for name in names}


class ContextTest(unittest.TestCase):
    def test_reads_the_allowlist_of_the_repository(self):
        self.assertEqual(plan.context_roots(DOCKERIGNORE), ("Cargo.toml", "Cargo.lock", "crates", "migrations", ".cargo"))

    def test_folder_and_dot_slash_forms(self):
        self.assertEqual(plan.context_roots("*\n!./proto/\n!a/b\n**/target/\n"), ("proto", "a/b"))

    def test_rejects_a_denylist(self):
        with self.assertRaises(plan.PlanError):
            plan.context_roots("target/\n.env\n")

    def test_rejects_wildcards_in_inclusions(self):
        for pattern in ("!crates/*/src", "!**/Cargo.toml", "!../outside", "!"):
            with self.subTest(pattern=pattern), self.assertRaises(plan.PlanError):
                plan.context_roots(f"*\n{pattern}\n")


class WorkspaceTest(unittest.TestCase):
    def test_binaries_and_their_crates(self):
        workspace = plan.load_workspace(metadata())
        self.assertEqual(
            workspace.binaries,
            {
                "agents": {"crates/agents", "crates/common"},
                "eval": {"crates/eval"},
                "gateway": {"crates/gateway", "crates/observability"},
                "notifier": {"crates/notifier", "crates/observability"},
                "referee": {"crates/referee", "crates/common"},
                # The dev-dependencies on gateway and notifier do not count.
                "tasks": {"crates/tasks", "crates/observability"},
            },
        )

    def test_dependencies_are_transitive_and_include_build_dependencies(self):
        crates = {
            "app": {"bin": True, "deps": ["middle"]},
            "middle": {"lib": True, "deps": ["leaf"]},
            "leaf": {"lib": True},
            "codegen": {"lib": True},
            "tool": {"bin": True, "build_deps": ["codegen"]},
        }
        workspace = plan.load_workspace(metadata(crates))
        self.assertEqual(workspace.binaries["app"], {"crates/app", "crates/middle", "crates/leaf"})
        self.assertEqual(workspace.binaries["tool"], {"crates/tool", "crates/codegen"})

    def test_rejects_code_compiled_from_a_test_folder(self):
        crates = {"app": {"bin": True, "bin_path": f"{ROOT}/crates/app/tests/main.rs"}}
        with self.assertRaisesRegex(plan.PlanError, "test-only"):
            plan.load_workspace(metadata(crates))

    def test_rejects_code_compiled_from_another_folder(self):
        crates = {"app": {"bin": True, "bin_path": f"{ROOT}/crates/other/src/main.rs"}, "other": {"lib": True}}
        with self.assertRaisesRegex(plan.PlanError, "outside"):
            plan.load_workspace(metadata(crates))

    def test_rejects_a_crate_at_the_root(self):
        with self.assertRaisesRegex(plan.PlanError, "root"):
            plan.load_workspace(metadata({"app": {"bin": True, "folder": ROOT}}))

    def test_rejects_a_binary_name_that_cannot_name_an_image(self):
        with self.assertRaisesRegex(plan.PlanError, "cannot name an image"):
            plan.load_workspace(metadata({"app": {"bin": True, "bin_name": "My_App"}}))

    def test_rejects_two_binaries_with_one_name(self):
        crates = {"one": {"bin": True, "bin_name": "app"}, "two": {"bin": True, "bin_name": "app"}}
        with self.assertRaisesRegex(plan.PlanError, "two crates"):
            plan.load_workspace(metadata(crates))


class InputsTest(unittest.TestCase):
    CASES = {
        # A crate's sources: the binaries built from it.
        "crates/observability/src/lib.rs": {"gateway", "notifier", "tasks"},
        "crates/common/src/round.rs": {"referee", "agents"},
        "crates/gateway/src/main.rs": {"gateway"},
        "crates/claude/src/lib.rs": set(),
        # Files embedded at compile time and build scripts.
        "crates/referee/migrations/0002_events.sql": {"referee"},
        "crates/tasks/migrations/0002_index.sql": {"tasks"},
        "crates/agents/prompts/blue-v2.md": {"agents"},
        "crates/referee/build.rs": {"referee"},
        # Test-only folders.
        "crates/referee/tests/live.rs": set(),
        "crates/claude/tests/live.rs": set(),
        "crates/gateway/benches/proxy.rs": set(),
        "crates/agents/examples/demo.rs": set(),
        # Everything: the build itself, the lock file and every manifest.
        "Dockerfile": ALL,
        ".dockerignore": ALL,
        ".github/scripts/release/build-image.sh": ALL,
        "Cargo.lock": ALL,
        "Cargo.toml": ALL,
        "crates/claude/Cargo.toml": ALL,
        "crates/eval/Cargo.toml": ALL,
        ".cargo/config.toml": ALL,
        "migrations/0001_shared.sql": ALL,
        # In the context but in no crate.
        "crates/README.md": ALL,
        # Outside the build context.
        "rust-toolchain.toml": set(),
        "clippy.toml": set(),
        "docs/release.md": set(),
        "web/src/App.tsx": set(),
        "design/tokens.css": set(),
        ".github/workflows/release.yml": set(),
        ".github/workflows/ci.yml": set(),
        ".github/scripts/release/plan.py": set(),
        "README.md": set(),
        "Cargo.toml.orig": set(),
    }

    def test_inputs_of_each_image(self):
        image_specs = specs()
        for path, expected in self.CASES.items():
            with self.subTest(path=path):
                self.assertEqual(affected(path, image_specs), expected)

    def test_a_new_context_folder_rebuilds_everything(self):
        workspace = plan.load_workspace(metadata())
        image_specs = plan.image_specs(workspace, plan.context_roots(DOCKERIGNORE + "!proto/\n"))
        self.assertEqual(affected("proto/events.proto", image_specs), ALL)

    def test_the_web_image_has_its_own_inputs(self):
        image_specs = specs(extra=plan.EXTRA_IMAGES)
        for path in ("web/src/App.tsx", "web/Dockerfile", "web/Dockerfile.dockerignore", "web/nginx/default.conf", "design/tokens.css"):
            with self.subTest(path=path):
                self.assertEqual(affected(path, image_specs), {"web"})
        self.assertEqual(affected("design/DESIGN.md", image_specs), set())
        self.assertEqual(affected("design/reference/03-live.dc.html", image_specs), set())
        self.assertEqual(affected("Dockerfile", image_specs), ALL)
        self.assertEqual(affected(".github/scripts/release/build-image.sh", image_specs), IMAGES)
        web_spec = next(spec for spec in image_specs if spec.name == "web")
        self.assertEqual(
            (web_spec.dockerfile, web_spec.context, web_spec.build_args, web_spec.cache_scope, web_spec.rust),
            ("web/Dockerfile", ".", (), "image-web", False),
        )

    def test_what_an_extra_image_copies_is_in_its_context_and_its_inputs(self):
        # A wrong context breaks the build, and a file copied from outside the
        # declared paths would change the image without a release.
        for spec in specs(extra=plan.EXTRA_IMAGES):
            if spec.rust:
                continue
            with self.subTest(image=spec.name):
                sources = []
                for line in (REPOSITORY_ROOT / spec.dockerfile).read_text(encoding="utf-8").splitlines():
                    words = line.split()
                    if words[:1] == ["COPY"] and not any(word.startswith("--from=") for word in words):
                        sources += [word for word in words[1:-1] if not word.startswith("--")]
                self.assertTrue(sources, f"{spec.dockerfile} copies nothing from its context")
                for source in sources:
                    path = (REPOSITORY_ROOT / spec.context / source).resolve()
                    self.assertTrue(path.exists(), f"{source} is not in the context {spec.context!r}")
                    relative = path.relative_to(REPOSITORY_ROOT.resolve()).as_posix()
                    self.assertTrue(spec.affects(relative), f"{relative} is copied but is not an input of {spec.name}")

    def test_rejects_an_extra_image_named_like_a_binary(self):
        with self.assertRaises(plan.PlanError):
            specs(extra=(plan.ExtraImage(name="gateway", dockerfile="x/Dockerfile", context="x", paths=("x",)),))


class Workspace:
    """A git repository shaped like chaos-arena, to replay histories of main."""

    def __init__(self, test: unittest.TestCase) -> None:
        directory = tempfile.TemporaryDirectory()
        test.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.repo = GitRepo.init(self.root / "repo")
        self.metadata = self.root / "metadata.json"
        self.metadata.write_text(json.dumps(metadata()), encoding="utf-8")
        files = {".dockerignore": DOCKERIGNORE, "Dockerfile": "FROM scratch\n", "Cargo.toml": "[workspace]\n", "Cargo.lock": "# lock\n"}
        files |= {"web/Dockerfile": "FROM scratch\n", "web/package.json": "{}\n", "design/tokens.css": ":root {}\n"}
        for name in CRATES:
            files[f"crates/{name}/Cargo.toml"] = f'[package]\nname = "{name}"\n'
            files[f"crates/{name}/src/lib.rs"] = "// v1\n"
        self.first = self.repo.commit(files, "initial")

    def commit(self, *paths: str, message: str = "change") -> str:
        return self.repo.commit({path: f"// {message} {path}\n" for path in paths}, message)

    def run(self, *args: str, registry: FakeRegistry | None = None) -> tuple[dict[str, str], list[plan.Decision], str]:
        outputs = self.root / "outputs"
        outputs.write_text("", encoding="utf-8")
        stdout = io.StringIO()
        arguments = plan.parse_args(["--repo", str(self.repo.path), "--metadata", str(self.metadata), *args])
        with mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(outputs)}), contextlib.redirect_stdout(stdout):
            decisions = plan.run(arguments, registry)
        return read_outputs(outputs), decisions, stdout.getvalue()

    def publish(self, registry: FakeRegistry, *args: str) -> tuple[dict[str, str], dict[str, plan.Decision]]:
        outputs, decisions, _ = self.run("--publish", "--head", self.repo.head(), *args, registry=registry)
        return outputs, {decision.spec.name: decision for decision in decisions}


def built(decisions: dict[str, plan.Decision]) -> set[str]:
    return {name for name, decision in decisions.items() if decision.build}


class PublishTest(unittest.TestCase):
    def setUp(self):
        self.workspace = Workspace(self)

    def test_first_release_builds_every_image(self):
        outputs, decisions = self.workspace.publish(FakeRegistry({}))
        head = self.workspace.repo.head()
        self.assertEqual(built(decisions), IMAGES)
        self.assertEqual({decision.tag for decision in decisions.values()}, {head})
        self.assertEqual(outputs["count"], "7")
        self.assertEqual(outputs["shared-deps"], "true")

    def test_a_merge_outside_the_images_builds_nothing(self):
        release = self.workspace.repo.head()
        self.workspace.commit("docs/release.md", "design/DESIGN.md", ".github/workflows/release.yml", "rust-toolchain.toml")
        outputs, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), set())
        self.assertEqual({decision.tag for decision in decisions.values()}, {release})
        self.assertEqual((outputs["count"], outputs["matrix"]), ("0", "[]"))

    def test_the_web_image_follows_the_app_and_the_design_tokens(self):
        release = self.workspace.repo.head()
        head = self.workspace.commit("web/src/App.tsx", "design/tokens.css")
        outputs, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), {"web"})
        self.assertEqual(decisions["gateway"].tag, release)
        self.assertEqual(
            json.loads(outputs["matrix"]),
            [
                {
                    "name": "web",
                    "image": "ghcr.io/kowkowfr/chaos-arena-web",
                    "tag": head,
                    "dockerfile": "web/Dockerfile",
                    "context": ".",
                    "build-args": "",
                    "cache-scope": "image-web",
                    "warm-deps": False,
                }
            ],
        )
        self.assertEqual(outputs["shared-deps"], "false")

    def test_only_the_images_of_the_changed_crates(self):
        release = self.workspace.repo.head()
        self.workspace.commit("crates/observability/src/lib.rs")
        outputs, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), {"gateway", "notifier", "tasks"})
        self.assertEqual(decisions["referee"].tag, release)
        matrix = json.loads(outputs["matrix"])
        self.assertEqual([entry["name"] for entry in matrix], ["gateway", "notifier", "tasks"])

    def test_test_only_changes_build_nothing(self):
        release = self.workspace.repo.head()
        self.workspace.commit("crates/referee/tests/live.rs", "crates/claude/src/lib.rs")
        _, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), set())

    def test_several_commits_pushed_at_once(self):
        release = self.workspace.repo.head()
        self.workspace.commit("crates/gateway/src/proxy.rs", message="one")
        self.workspace.commit("crates/common/src/round.rs", message="two")
        self.workspace.commit("docs/x.md", message="three")
        _, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), {"gateway", "referee", "agents"})

    def test_a_failed_release_is_caught_up_by_the_next_one(self):
        release = self.workspace.repo.head()
        self.workspace.commit("crates/gateway/src/proxy.rs", message="its release failed")
        head = self.workspace.commit("docs/x.md", message="unrelated")
        _, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), {"gateway"})
        self.assertEqual(decisions["gateway"].tag, head)
        self.assertIn("inputs changed in", decisions["gateway"].reason)

    def test_an_image_published_by_a_later_commit_with_the_same_inputs_is_up_to_date(self):
        release = self.workspace.repo.head()
        change = self.workspace.commit("crates/gateway/src/proxy.rs", message="its release failed")
        caught_up = self.workspace.commit("docs/x.md", message="caught up")
        self.workspace.commit("docs/y.md", message="later")
        tags = released(release)
        tags["gateway"] = {release, caught_up}
        _, decisions = self.workspace.publish(FakeRegistry(tags))
        self.assertEqual(built(decisions), set())
        self.assertEqual(decisions["gateway"].tag, caught_up)
        self.assertNotEqual(change, caught_up)

    def test_a_rerun_builds_nothing(self):
        self.workspace.commit("crates/gateway/src/proxy.rs")
        head = self.workspace.repo.head()
        _, decisions = self.workspace.publish(FakeRegistry(released(head)))
        self.assertEqual(built(decisions), set())
        self.assertEqual(decisions["gateway"].reason, "already published for this commit")

    def test_force_builds_every_image_not_yet_tagged_with_this_commit(self):
        release = self.workspace.repo.head()
        head = self.workspace.commit("docs/x.md")
        tags = released(release)
        tags["eval"] = {release, head}
        _, decisions = self.workspace.publish(FakeRegistry(tags), "--force")
        self.assertEqual(built(decisions), IMAGES - {"eval"})
        self.assertEqual({decisions[name].tag for name in IMAGES}, {head})

    def test_the_build_command_rebuilds_everything(self):
        release = self.workspace.repo.head()
        self.workspace.commit(".github/scripts/release/build-image.sh")
        _, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), IMAGES)

    def test_a_merge_commit_counts_what_it_brings_to_main(self):
        release = self.workspace.repo.head()
        repo = self.workspace.repo
        repo.git("checkout", "--quiet", "-b", "side")
        self.workspace.commit("crates/notifier/src/lib.rs", message="side")
        repo.git("checkout", "--quiet", "main")
        self.workspace.commit("docs/x.md", message="main")
        repo.git("merge", "--quiet", "--no-ff", "--message", "merge", "side")
        _, decisions = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(built(decisions), {"notifier"})

    def test_images_filter(self):
        _, decisions = self.workspace.publish(FakeRegistry({}), "--images", "tasks, gateway")
        self.assertEqual(set(decisions), {"gateway", "tasks"})

    def test_unknown_image(self):
        with self.assertRaisesRegex(plan.PlanError, "unknown image"):
            self.workspace.publish(FakeRegistry({}), "--images", "gateway,frontend")

    def test_matrix_entries(self):
        release = self.workspace.repo.head()
        head = self.workspace.commit("crates/eval/src/main.rs")
        outputs, _ = self.workspace.publish(FakeRegistry(released(release)))
        self.assertEqual(
            json.loads(outputs["matrix"]),
            [
                {
                    "name": "eval",
                    "image": "ghcr.io/kowkowfr/chaos-arena-eval",
                    "tag": head,
                    "dockerfile": "Dockerfile",
                    "context": ".",
                    "build-args": "BIN=eval",
                    "cache-scope": "image-deps",
                    "warm-deps": True,
                }
            ],
        )
        self.assertEqual(outputs["shared-deps"], "false")
        self.assertEqual(json.loads(outputs["plan"])["sha"], head)

    def test_superseded_by_a_newer_commit(self):
        release = self.workspace.repo.head()
        older = self.workspace.commit("crates/gateway/src/lib.rs")
        newer = self.workspace.commit("docs/x.md")
        registry = FakeRegistry(released(release))
        outputs, decisions, stdout = self.workspace.run("--publish", "--head", older, "--tip", newer, registry=registry)
        self.assertEqual(decisions, [])
        self.assertEqual((outputs["count"], outputs["deploy"]), ("0", "false"))
        self.assertIn("Release superseded", stdout)
        self.assertEqual(registry.asked, [])

    def test_the_tip_itself_is_released(self):
        head = self.workspace.repo.head()
        outputs, _, _ = self.workspace.run("--publish", "--head", head, "--tip", head, registry=FakeRegistry({}))
        self.assertEqual(outputs["count"], "7")

    def test_rejects_a_revision_that_is_not_a_full_sha(self):
        with self.assertRaisesRegex(plan.PlanError, "full commit SHA"):
            self.workspace.run("--publish", "--head", "main", registry=FakeRegistry({}))


class DeployDecisionTest(unittest.TestCase):
    def setUp(self):
        self.workspace = Workspace(self)
        self.release = self.workspace.repo.head()

    def test_deploys_when_this_commit_published_an_image(self):
        self.workspace.commit("crates/gateway/src/lib.rs")
        outputs, _ = self.workspace.publish(FakeRegistry(released(self.release)), "--deploy-token-set", "true")
        self.assertEqual(outputs["deploy"], "true")

    def test_nothing_new_means_no_deployment_job(self):
        self.workspace.commit("docs/x.md")
        outputs, _ = self.workspace.publish(FakeRegistry(released(self.release)), "--deploy-token-set", "true")
        self.assertEqual(outputs["deploy"], "false")

    def test_a_manual_run_always_syncs(self):
        self.workspace.commit("docs/x.md")
        outputs, _ = self.workspace.publish(
            FakeRegistry(released(self.release)), "--deploy-token-set", "true", "--deploy-mode", "sync"
        )
        self.assertEqual((outputs["deploy"], outputs["mode"]), ("true", "sync"))

    def test_without_the_token_the_images_are_published_and_a_warning_says_why(self):
        self.workspace.commit("crates/gateway/src/lib.rs")
        outputs, decisions, stdout = self.workspace.run(
            "--publish", "--head", self.workspace.repo.head(), registry=FakeRegistry(released(self.release))
        )
        self.assertEqual(outputs["deploy"], "false")
        self.assertEqual(outputs["count"], "1")
        self.assertIn("::warning title=Deployment not updated::", stdout)
        self.assertIn("ARENA_DEPLOY_TOKEN", stdout)

    def test_no_warning_when_there_is_nothing_to_deploy(self):
        self.workspace.commit("docs/x.md")
        _, _, stdout = self.workspace.run("--publish", "--head", self.workspace.repo.head(), registry=FakeRegistry(released(self.release)))
        self.assertNotIn("::warning", stdout)


class DryRunTest(unittest.TestCase):
    def setUp(self):
        self.workspace = Workspace(self)

    def dry_run(self, *args: str) -> dict[str, plan.Decision]:
        outputs, decisions, _ = self.workspace.run("--dry-run", "--head", self.workspace.repo.head(), *args)
        self.assertEqual(outputs["deploy"], "false")
        self.assertEqual(outputs["publish"], "false")
        return {decision.spec.name: decision for decision in decisions}

    def test_compares_with_the_first_parent_and_never_asks_the_registry(self):
        self.workspace.commit("crates/common/src/round.rs")
        with mock.patch.object(plan, "Registry", side_effect=AssertionError("no registry in a dry run")):
            decisions = self.dry_run()
        self.assertEqual(built(decisions), {"referee", "agents"})

    def test_compares_with_a_given_base(self):
        base = self.workspace.repo.head()
        self.workspace.commit("crates/gateway/src/lib.rs")
        self.workspace.commit("crates/eval/src/main.rs")
        self.assertEqual(built(self.dry_run("--base", base)), {"gateway", "eval"})

    def test_the_first_commit_builds_everything(self):
        self.assertEqual(built(self.dry_run()), IMAGES)

    def test_force_and_filter(self):
        self.workspace.commit("docs/x.md")
        self.assertEqual(built(self.dry_run("--force", "--images", "notifier")), {"notifier"})


class RealWorkspaceTest(unittest.TestCase):
    def test_the_binaries_of_this_repository(self):
        cargo = tool("cargo")
        result = subprocess.run(
            [cargo, "metadata", "--no-deps", "--offline", "--format-version", "1"],
            cwd=REPOSITORY_ROOT,
            capture_output=True,
            encoding="utf-8",
            env={**os.environ, "RUSTUP_TOOLCHAIN": os.environ.get("RUSTUP_TOOLCHAIN", "stable")},
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        workspace = plan.load_workspace(json.loads(result.stdout))
        self.assertTrue(ALL <= set(workspace.binaries), sorted(workspace.binaries))
        for name, crates in workspace.binaries.items():
            self.assertIn(f"crates/{name}", crates)
        roots = plan.context_roots((REPOSITORY_ROOT / ".dockerignore").read_text(encoding="utf-8"))
        image_specs = plan.image_specs(workspace, roots)
        self.assertTrue({"gateway", "notifier", "tasks"} <= affected("crates/observability/src/lib.rs", image_specs))


if __name__ == "__main__":
    unittest.main()
