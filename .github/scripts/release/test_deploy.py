"""Tests of deploy.py: reading `images:`, and updating a deployment repository."""

from __future__ import annotations

import contextlib
import io
import tempfile
import textwrap
import unittest
from pathlib import Path

import testsupport  # noqa: F401  (isolates git from the developer's configuration)
import deploy
from testsupport import GitRepo, tool

REGISTRY = "ghcr.io/kowkowfr/chaos-arena-"

# arena/kustomization.yaml of arena-deploy as it is before the first release,
# with its resources replaced by one file of Deployments.
ARENA = """\
# Namespace `arena`: the target application that Red attacks and Blue repairs.
# Synced automatically, without self-heal, so injected faults stay visible.
# The target application is added with its own manifests.
apiVersion: kustomize.config.k8s.io/v1beta1
kind: Kustomization

# Image tags of the target application. This section is written by the
# release workflow of chaos-arena (`kustomize edit set image`), one commit per
# release: do not edit it by hand except to roll back. `unreleased` is a
# placeholder that no registry holds: a service whose image has never been
# released stays in `ImagePullBackOff` until its first release.
images:
- name: ghcr.io/kowkowfr/chaos-arena-gateway
  newTag: {gateway}
- name: ghcr.io/kowkowfr/chaos-arena-notifier
  newTag: {notifier}
- name: ghcr.io/kowkowfr/chaos-arena-tasks
  newTag: {tasks}

resources:
  - deployments.yaml
"""

DEPLOYMENT = """\
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: {name}
spec:
  selector:
    matchLabels:
      app: {name}
  template:
    metadata:
      labels:
        app: {name}
    spec:
      containers:
        - name: {name}
          image: ghcr.io/kowkowfr/chaos-arena-{name}
"""

ARENA_SYSTEM = """\
apiVersion: kustomize.config.k8s.io/v1beta1
kind: Kustomization

resources:
  - namespace.yaml
"""

NAMESPACE = "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: arena-system\n"


class ReadImagesTest(unittest.TestCase):
    def test_the_file_of_arena_deploy(self):
        text = ARENA.format(gateway="unreleased", notifier="abc1234", tasks="unreleased")
        self.assertEqual(
            deploy.read_images(text),
            [
                {"name": "ghcr.io/kowkowfr/chaos-arena-gateway", "newTag": "unreleased"},
                {"name": "ghcr.io/kowkowfr/chaos-arena-notifier", "newTag": "abc1234"},
                {"name": "ghcr.io/kowkowfr/chaos-arena-tasks", "newTag": "unreleased"},
            ],
        )

    def test_indented_list_quotes_and_comments(self):
        text = textwrap.dedent(
            """\
            kind: Kustomization
            images:
              # the gateway
              - name: "ghcr.io/kowkowfr/chaos-arena-gateway"  # quoted
                newTag: '1e23'
                digest: sha256:0123

              -
                name: plain # comment
                newName: other/image
            resources:
              - a.yaml
            """
        )
        self.assertEqual(
            deploy.read_images(text),
            [
                {"name": "ghcr.io/kowkowfr/chaos-arena-gateway", "newTag": "1e23", "digest": "sha256:0123"},
                {"name": "plain", "newName": "other/image"},
            ],
        )

    def test_no_images_section(self):
        self.assertEqual(deploy.read_images("kind: Kustomization\nresources:\n- a.yaml\n"), [])
        self.assertEqual(deploy.read_images("images: []  # none yet\nresources: []\n"), [])

    def test_a_nested_images_key_is_not_the_section(self):
        self.assertEqual(deploy.read_images("helmCharts:\n- name: x\n  images:\n  - name: y\n"), [])

    def test_refuses_what_it_cannot_read_for_sure(self):
        cases = {
            "flow style": "images: [{name: a, newTag: b}]\n",
            "two sections": "images:\n- name: a\nimages:\n- name: b\n",
            "nested value": "images:\n- name: a\n  newTag:\n    x: y\n",
            "tab": "images:\n\t- name: a\n",
            "uneven items": "images:\n  - name: a\n - name: b\n",
            "duplicate key": "images:\n- name: a\n  name: b\n",
            "anchor": "images:\n- name: &anchor a\n",
            "stray line": "images:\n  name: a\n",
        }
        for case, text in cases.items():
            with self.subTest(case=case), self.assertRaises(deploy.DeployError):
                deploy.read_images(text, case)


class FakeChecker:
    def __init__(self, existing: set[tuple[str, str]]) -> None:
        self.existing = existing

    def has_tag(self, image: str, tag: str) -> bool:
        return (image, tag) in self.existing


class Fixture:
    """A bare `remote` standing for arena-deploy, a clone of it that the
    deployment updates, and a `source` history standing for chaos-arena."""

    def __init__(self, test: unittest.TestCase) -> None:
        self.kustomize = tool("kustomize", "KUSTOMIZE")
        directory = tempfile.TemporaryDirectory()
        test.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.root = root

        self.source = GitRepo.init(root / "source")
        self.revisions = [self.source.commit({"file": str(number)}, f"commit {number}") for number in range(4)]
        # The commit being released is the third one; the fourth one comes later.
        self.head = self.revisions[2]

        self.remote = GitRepo.init(root / "remote.git", bare=True)
        seed = GitRepo.init(root / "seed")
        seed.commit(
            {
                "README.md": "arena-deploy\n",
                "arena/kustomization.yaml": ARENA.format(gateway="unreleased", notifier="unreleased", tasks="unreleased"),
                "arena/deployments.yaml": "".join(DEPLOYMENT.format(name=name) for name in ("gateway", "notifier", "tasks")),
                "arena-system/kustomization.yaml": ARENA_SYSTEM,
                "arena-system/namespace.yaml": NAMESPACE,
            },
            "seed",
        )
        seed.git("push", "--quiet", str(self.remote.path), "main")
        self.seed = seed.head()
        self.clone = GitRepo.clone(self.remote.path, root / "deploy")

    def push(self, files: dict[str, str], message: str = "change") -> str:
        """Commit to arena-deploy as a person would, before the deployment runs."""
        self.clone.commit(files, message)
        self.clone.git("push", "--quiet", "origin", "main")
        self.seed = self.clone.head()
        return self.seed

    def deployed(self, gateway="unreleased", notifier="unreleased", tasks="unreleased") -> str:
        return self.push({"arena/kustomization.yaml": ARENA.format(gateway=gateway, notifier=notifier, tasks=tasks)})

    def plan(self, **tags: str) -> dict:
        return {
            "sha": self.head,
            "images": [
                {"name": name, "image": REGISTRY + name, "tag": tag, "build": tag == self.head} for name, tag in tags.items()
            ],
        }

    def deployment(self, mode: str, tags: dict[str, str], missing: tuple[str, ...] = (), cls=deploy.Deployment, **kwargs):
        existing = {(REGISTRY + name, tag) for name, tag in tags.items() if name not in missing}
        return cls(
            self.plan(**tags),
            mode,
            self.clone.path,
            self.source.path,
            FakeChecker(existing),
            kustomize=self.kustomize,
            run_url="https://github.com/KowKowFR/chaos-arena/actions/runs/1",
            sleep=lambda seconds: None,
            **kwargs,
        )

    def run(self, mode: str, tags: dict[str, str], **kwargs) -> tuple[str | None, list[deploy.Update], str]:
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            commit, updates = self.deployment(mode, tags, **kwargs).run()
        return commit, updates, output.getvalue()

    def remote_tags(self) -> dict[str, str]:
        text = self.remote.git("show", "main:arena/kustomization.yaml")
        return {item["name"].removeprefix(REGISTRY): item.get("newTag") for item in deploy.read_images(text)}

    def remote_log(self) -> list[str]:
        return self.remote.git("log", "--format=%H %P", "main").splitlines()


class DeploymentTest(unittest.TestCase):
    def test_release_writes_the_new_tags_and_fills_the_placeholders(self):
        fixture = Fixture(self)
        head, older = fixture.head, fixture.revisions[0]
        tags = {"gateway": head, "notifier": older, "tasks": older, "referee": head, "eval": head}
        commit, updates, output = fixture.run("release", tags)

        self.assertEqual(fixture.remote_tags(), {"gateway": head, "notifier": older, "tasks": older})
        self.assertEqual({update.service for update in updates}, {"gateway", "notifier", "tasks"})
        # One commit on top of the previous tip, by the bot.
        self.assertEqual(fixture.remote_log()[0], f"{commit} {fixture.seed}")
        author = fixture.remote.git("log", "-1", "--format=%an <%ae>%n%cn <%ce>", "main").splitlines()
        self.assertEqual(author, ["github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>"] * 2)
        message = fixture.remote.git("log", "-1", "--format=%B", "main")
        self.assertTrue(message.startswith(f"chore(images): deploy chaos-arena {head[:12]}\n"))
        self.assertIn(f"for its commit {head}.", message)
        self.assertIn(f"- gateway: unreleased -> {head} (arena/kustomization.yaml)", message)
        self.assertIn("Run: https://github.com/KowKowFR/chaos-arena/actions/runs/1", message)
        # Images without an entry are reported, not invented.
        self.assertIn("::notice title=referee is not deployed::", output)
        self.assertIn("::notice title=eval is not deployed::", output)
        self.assertNotIn("referee", fixture.remote.git("show", "main:arena-system/kustomization.yaml"))
        # Only the tags changed: the rest of the file is kept, comments included.
        written = fixture.remote.git("show", "main:arena/kustomization.yaml")
        self.assertIn("# Image tags of the target application.", written)
        self.assertIn("- deployments.yaml", written)

    def test_nothing_new_means_no_commit(self):
        fixture = Fixture(self)
        tags = {"gateway": fixture.head, "notifier": fixture.revisions[0], "tasks": fixture.revisions[0]}
        fixture.run("release", tags)
        log = fixture.remote_log()
        commit, updates, _ = fixture.run("release", tags)
        self.assertIsNone(commit)
        self.assertEqual(updates, [])
        self.assertEqual(fixture.remote_log(), log)

    def test_release_leaves_alone_what_this_commit_did_not_publish(self):
        fixture = Fixture(self)
        older, middle = fixture.revisions[0], fixture.revisions[1]
        fixture.deployed(gateway=older, notifier=older, tasks=older)
        commit, _, _ = fixture.run("release", {"gateway": middle, "notifier": middle, "tasks": fixture.head})
        self.assertIsNotNone(commit)
        self.assertEqual(fixture.remote_tags(), {"gateway": older, "notifier": older, "tasks": fixture.head})

    def test_sync_moves_every_entry_forward_only(self):
        fixture = Fixture(self)
        r0, r1, _, later = fixture.revisions
        fixture.deployed(gateway=r0, notifier=later, tasks="unreleased")
        commit, updates, output = fixture.run("sync", {"gateway": r1, "notifier": r1, "tasks": r0})
        self.assertIsNotNone(commit)
        self.assertEqual(fixture.remote_tags(), {"gateway": r1, "notifier": later, "tasks": r0})
        self.assertIn("::notice title=notifier keeps a later revision::", output)
        self.assertEqual({update.service for update in updates}, {"gateway", "tasks"})

    def test_an_image_missing_from_the_registry_is_not_written(self):
        fixture = Fixture(self)
        commit, _, output = fixture.run("release", {"gateway": fixture.head}, missing=("gateway",))
        self.assertIsNone(commit)
        self.assertIn("::warning title=gateway not deployed::", output)
        self.assertEqual(fixture.remote_log(), [f"{fixture.seed} "])

    def test_a_pinned_digest_is_replaced_by_the_new_tag(self):
        fixture = Fixture(self)
        pinned = ARENA.format(gateway="old", notifier="unreleased", tasks="unreleased").replace(
            "  newTag: old\n", "  newTag: old\n  digest: sha256:" + "1" * 64 + "\n"
        )
        fixture.push({"arena/kustomization.yaml": pinned}, "roll back gateway by digest")
        fixture.run("release", {"gateway": fixture.head})
        items = deploy.read_images(fixture.remote.git("show", "main:arena/kustomization.yaml"))
        self.assertEqual(items[0], {"name": REGISTRY + "gateway", "newTag": fixture.head})

    def test_retries_on_top_of_a_branch_that_moved(self):
        fixture = Fixture(self)
        other = GitRepo.clone(fixture.remote.path, fixture.root / "other")

        class Racing(deploy.Deployment):
            raced = False

            def message(self, updates):
                if not Racing.raced:
                    Racing.raced = True
                    other.commit({"README.md": "a concurrent change\n"}, "docs: concurrent change")
                    other.git("push", "--quiet", "origin", "main")
                return super().message(updates)

        commit, _, output = fixture.run("release", {"gateway": fixture.head}, cls=Racing)
        concurrent = other.head()
        self.assertEqual(fixture.remote_log()[0], f"{commit} {concurrent}")
        self.assertEqual(fixture.remote.git("show", "main:README.md"), "a concurrent change\n")
        self.assertEqual(fixture.remote_tags()["gateway"], fixture.head)
        self.assertIn("::notice title=Deployment retried::", output)

    def test_a_concurrent_newer_release_wins(self):
        fixture = Fixture(self)
        later = fixture.revisions[3]
        other = GitRepo.clone(fixture.remote.path, fixture.root / "other")

        class Racing(deploy.Deployment):
            raced = False

            def message(self, updates):
                if not Racing.raced:
                    Racing.raced = True
                    other.commit({"arena/kustomization.yaml": ARENA.format(gateway=later, notifier="unreleased", tasks="unreleased")}, "newer release")
                    other.git("push", "--quiet", "origin", "main")
                return super().message(updates)

        commit, updates, _ = fixture.run("release", {"gateway": fixture.head}, cls=Racing)
        self.assertIsNone(commit)
        self.assertEqual(fixture.remote_tags()["gateway"], later)

    def test_a_refused_push_on_an_unmoved_branch_is_an_error(self):
        fixture = Fixture(self)
        hook = fixture.remote.path / "hooks" / "pre-receive"
        hook.write_text("#!/bin/sh\necho refused by policy >&2\nexit 1\n", encoding="utf-8")
        hook.chmod(0o755)
        with self.assertRaisesRegex(deploy.DeployError, "did not move"):
            fixture.run("release", {"gateway": fixture.head})

    def test_gives_up_when_the_branch_keeps_moving(self):
        fixture = Fixture(self)
        other = GitRepo.clone(fixture.remote.path, fixture.root / "other")

        class AlwaysRacing(deploy.Deployment):
            def message(self, updates):
                other.commit({"README.md": other.git("rev-parse", "HEAD")}, "docs: another change")
                other.git("push", "--quiet", "origin", "main")
                return super().message(updates)

        with self.assertRaisesRegex(deploy.DeployError, "gave up after 3 attempts"):
            fixture.run("release", {"gateway": fixture.head}, cls=AlwaysRacing, attempts=3)

    def test_an_unreadable_kustomization_only_matters_if_it_names_a_released_image(self):
        fixture = Fixture(self)
        fixture.push({"platform/kustomization.yaml": "images: [{name: other/image, newTag: x}]\n"}, "flow style")
        commit, _, output = fixture.run("release", {"gateway": fixture.head})
        self.assertIsNotNone(commit)
        self.assertIn("skipped platform/kustomization.yaml", output)

        fixture.clone.git("reset", "--quiet", "--hard", "origin/main")
        fixture.push({"platform/kustomization.yaml": f"images: [{{name: {REGISTRY}tasks, newTag: x}}]\n"}, "flow style")
        with self.assertRaisesRegex(deploy.DeployError, "block list"):
            fixture.run("release", {"tasks": fixture.head})


if __name__ == "__main__":
    unittest.main()
