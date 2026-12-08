"""Tests of ghcr.py against a scripted registry."""

from __future__ import annotations

import base64
import json
import unittest
import urllib.error

import ghcr
from ghcr import Registry, RegistryError, Response

IMAGE = "ghcr.io/kowkowfr/chaos-arena-gateway"


class ScriptedTransport:
    """Answers requests from a list of (method, URL prefix, response) in order."""

    def __init__(self, *script: tuple[str, str, Response | Exception]) -> None:
        self.script = list(script)
        self.requests: list[tuple[str, str, dict[str, str]]] = []

    def __call__(self, method: str, url: str, headers: dict[str, str]) -> Response:
        self.requests.append((method, url, headers))
        if not self.script:
            raise AssertionError(f"unexpected request {method} {url}")
        expected_method, prefix, answer = self.script.pop(0)
        if method != expected_method or not url.startswith(prefix):
            raise AssertionError(f"expected {expected_method} {prefix}..., got {method} {url}")
        if isinstance(answer, Exception):
            raise answer
        return answer


def token(value: str = "registry-token") -> Response:
    return Response(200, {}, json.dumps({"token": value}).encode())


def tags(*names: str, link: str | None = None) -> Response:
    headers = {"link": link} if link else {}
    return Response(200, headers, json.dumps({"name": "kowkowfr/chaos-arena-gateway", "tags": list(names)}).encode())


TOKEN_URL = "https://ghcr.io/token?scope=repository%3Akowkowfr%2Fchaos-arena-gateway%3Apull"
TAGS_URL = "https://ghcr.io/v2/kowkowfr/chaos-arena-gateway/tags/list"
MANIFEST_URL = "https://ghcr.io/v2/kowkowfr/chaos-arena-gateway/manifests/"


def registry(transport: ScriptedTransport, sleeps: list[float] | None = None) -> Registry:
    return Registry("ci", "secret-token", transport=transport, sleep=(sleeps if sleeps is not None else []).append)


class TagsTest(unittest.TestCase):
    def test_follows_every_page(self):
        transport = ScriptedTransport(
            ("GET", TOKEN_URL, token()),
            ("GET", TAGS_URL, tags("a", "b", link='</v2/kowkowfr/chaos-arena-gateway/tags/list?last=b&n=1000>; rel="next"')),
            ("GET", f"{TAGS_URL}?last=b&n=1000", tags("c")),
        )
        self.assertEqual(registry(transport).tags(IMAGE), {"a", "b", "c"})

    def test_password_only_goes_to_the_token_endpoint(self):
        transport = ScriptedTransport(("GET", TOKEN_URL, token("short-lived")), ("GET", TAGS_URL, tags()))
        registry(transport).tags(IMAGE)
        (_, token_url, token_headers), (_, tags_url, tags_headers) = transport.requests
        self.assertEqual(token_headers["Authorization"], "Basic " + base64.b64encode(b"ci:secret-token").decode())
        self.assertEqual(tags_headers["Authorization"], "Bearer short-lived")
        for url in (token_url, tags_url):
            self.assertNotIn("secret-token", url)

    def test_a_repository_without_tags(self):
        transport = ScriptedTransport(("GET", TOKEN_URL, token()), ("GET", TAGS_URL, Response(200, {}, b'{"tags": null}')))
        self.assertEqual(registry(transport).tags(IMAGE), set())

    def test_absent_or_unreadable_repository(self):
        for answers in (
            [("GET", TOKEN_URL, Response(403))],
            [("GET", TOKEN_URL, Response(401))],
            [("GET", TOKEN_URL, token()), ("GET", TAGS_URL, Response(404))],
            [("GET", TOKEN_URL, token()), ("GET", TAGS_URL, Response(403))],
        ):
            with self.subTest(answers=[answer[2].status for answer in answers]):
                self.assertIsNone(registry(ScriptedTransport(*answers)).tags(IMAGE))

    def test_retries_rate_limits_and_server_errors(self):
        sleeps: list[float] = []
        transport = ScriptedTransport(
            ("GET", TOKEN_URL, Response(503)),
            ("GET", TOKEN_URL, urllib.error.URLError("connection reset")),
            ("GET", TOKEN_URL, token()),
            ("GET", TAGS_URL, Response(429)),
            ("GET", TAGS_URL, tags("a")),
        )
        self.assertEqual(registry(transport, sleeps).tags(IMAGE), {"a"})
        self.assertEqual(sleeps, [2, 4, 2])

    def test_gives_up_after_the_last_attempt(self):
        transport = ScriptedTransport(*[("GET", TOKEN_URL, Response(502))] * 4)
        with self.assertRaisesRegex(RegistryError, "HTTP 502"):
            registry(transport).tags(IMAGE)

    def test_an_unexpected_status_is_an_error(self):
        transport = ScriptedTransport(("GET", TOKEN_URL, token()), ("GET", TAGS_URL, Response(400)))
        with self.assertRaisesRegex(RegistryError, "HTTP 400"):
            registry(transport).tags(IMAGE)

    def test_a_later_page_that_disappears_is_an_error(self):
        transport = ScriptedTransport(
            ("GET", TOKEN_URL, token()),
            ("GET", TAGS_URL, tags("a", link='</v2/kowkowfr/chaos-arena-gateway/tags/list?last=a>; rel="next"')),
            ("GET", TAGS_URL, Response(404)),
        )
        with self.assertRaises(RegistryError):
            registry(transport).tags(IMAGE)


class HasTagTest(unittest.TestCase):
    def test_existing_and_missing_tags(self):
        transport = ScriptedTransport(
            ("GET", TOKEN_URL, token()),
            ("HEAD", MANIFEST_URL + "abc", Response(200)),
            ("HEAD", MANIFEST_URL + "def", Response(404)),
        )
        client = registry(transport)
        self.assertTrue(client.has_tag(IMAGE, "abc"))
        self.assertFalse(client.has_tag(IMAGE, "def"))
        self.assertIn("application/vnd.oci.image.index.v1+json", transport.requests[1][2]["Accept"])

    def test_unreadable_repository(self):
        self.assertFalse(registry(ScriptedTransport(("GET", TOKEN_URL, Response(403)))).has_tag(IMAGE, "abc"))


class HelpersTest(unittest.TestCase):
    def test_split_reference(self):
        self.assertEqual(ghcr.split_reference(IMAGE), ("ghcr.io", "kowkowfr/chaos-arena-gateway"))
        for bad in ("gateway", "kowkowfr/gateway", "ghcr.io/"):
            with self.subTest(bad=bad), self.assertRaises(RegistryError):
                ghcr.split_reference(bad)

    def test_next_page(self):
        self.assertEqual(
            ghcr.next_page('</v2/x/tags/list?last=b&n=2>; rel="next"', "https://ghcr.io"),
            "https://ghcr.io/v2/x/tags/list?last=b&n=2",
        )
        self.assertIsNone(ghcr.next_page(None, "https://ghcr.io"))
        self.assertIsNone(ghcr.next_page('</v2/x>; rel="prev"', "https://ghcr.io"))


if __name__ == "__main__":
    unittest.main()
