"""Read-only client for an OCI registry such as ghcr.io.

The release asks the registry two questions: which tags an image repository
has, and whether one tag exists. Both use the pull scope only. The password
(the `GITHUB_TOKEN` of the workflow) is sent to the token endpoint of the
registry and never printed.

A repository that does not exist and one that this token may not read look
the same from the registry (HTTP 401, 403 or 404): both are reported as
"absent". That is safe for the release: an absent image is built, and a token
that cannot read a package cannot push to it either, so nothing is ever
overwritten.
"""

from __future__ import annotations

import base64
import json
import re
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from typing import Callable

ABSENT = (401, 403, 404)
RETRIED = (429, 500, 502, 503, 504)
MANIFEST_TYPES = ", ".join(
    [
        "application/vnd.oci.image.index.v1+json",
        "application/vnd.oci.image.manifest.v1+json",
        "application/vnd.docker.distribution.manifest.list.v2+json",
        "application/vnd.docker.distribution.manifest.v2+json",
    ]
)
MAX_PAGES = 100


class RegistryError(Exception):
    """The registry gave an answer the release cannot interpret, or no answer."""


@dataclass
class Response:
    status: int
    headers: dict[str, str] = field(default_factory=dict)
    body: bytes = b""


Transport = Callable[[str, str, dict[str, str]], Response]


def urllib_transport(method: str, url: str, headers: dict[str, str]) -> Response:
    request = urllib.request.Request(url, method=method, headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=30) as answer:
            return Response(answer.status, {k.lower(): v for k, v in answer.headers.items()}, answer.read())
    except urllib.error.HTTPError as failure:
        return Response(failure.code, {k.lower(): v for k, v in failure.headers.items()}, failure.read())


def split_reference(image: str) -> tuple[str, str]:
    """`ghcr.io/kowkowfr/chaos-arena-gateway` -> (`ghcr.io`, `kowkowfr/chaos-arena-gateway`)."""
    host, _, repository = image.partition("/")
    if not host or not repository or "." not in host:
        raise RegistryError(f"not a registry image name: {image!r}")
    return host, repository


def next_page(link: str | None, base: str) -> str | None:
    """The `rel="next"` target of a `Link` header, as an absolute URL."""
    if not link:
        return None
    match = re.search(r'<([^>]+)>\s*;\s*rel="?next"?', link)
    if not match:
        return None
    return urllib.parse.urljoin(base, match.group(1))


class Registry:
    def __init__(
        self,
        username: str,
        password: str,
        transport: Transport = urllib_transport,
        sleep: Callable[[float], None] = time.sleep,
        attempts: int = 4,
    ) -> None:
        self._basic = base64.b64encode(f"{username}:{password}".encode()).decode()
        self._transport = transport
        self._sleep = sleep
        self._attempts = attempts
        self._tokens: dict[str, str | None] = {}

    def _request(self, method: str, url: str, headers: dict[str, str]) -> Response:
        for attempt in range(1, self._attempts + 1):
            try:
                response = self._transport(method, url, headers)
            except (urllib.error.URLError, TimeoutError, ConnectionError) as failure:
                if attempt == self._attempts:
                    raise RegistryError(f"{method} {url}: {failure}") from failure
            else:
                if response.status not in RETRIED or attempt == self._attempts:
                    return response
            self._sleep(2**attempt)
        raise RegistryError(f"{method} {url}: no answer")

    def _token(self, host: str, repository: str) -> str | None:
        key = f"{host}/{repository}"
        if key not in self._tokens:
            query = urllib.parse.urlencode({"scope": f"repository:{repository}:pull", "service": host})
            response = self._request("GET", f"https://{host}/token?{query}", {"Authorization": f"Basic {self._basic}"})
            if response.status in ABSENT:
                self._tokens[key] = None
            elif response.status == 200:
                try:
                    body = json.loads(response.body)
                    self._tokens[key] = body.get("token") or body["access_token"]
                except (ValueError, KeyError, AttributeError) as failure:
                    raise RegistryError(f"unexpected token answer for {key}") from failure
            else:
                raise RegistryError(f"token request for {key} failed with HTTP {response.status}")
        return self._tokens[key]

    def tags(self, image: str) -> set[str] | None:
        """Every tag of the image, or None when it is absent or not readable."""
        host, repository = split_reference(image)
        token = self._token(host, repository)
        if token is None:
            return None
        tags: set[str] = set()
        url: str | None = f"https://{host}/v2/{repository}/tags/list?n=1000"
        pages = 0
        while url is not None:
            if pages == MAX_PAGES:
                raise RegistryError(f"{image} has more than {MAX_PAGES} pages of tags")
            response = self._request("GET", url, {"Authorization": f"Bearer {token}"})
            if response.status in ABSENT and pages == 0:
                return None
            if response.status != 200:
                raise RegistryError(f"listing the tags of {image} failed with HTTP {response.status}")
            try:
                tags.update(json.loads(response.body).get("tags") or [])
            except (ValueError, AttributeError) as failure:
                raise RegistryError(f"unexpected tag list for {image}") from failure
            url = next_page(response.headers.get("link"), f"https://{host}")
            pages += 1
        return tags

    def has_tag(self, image: str, tag: str) -> bool:
        """Whether `image:tag` exists; False when absent or not readable."""
        host, repository = split_reference(image)
        token = self._token(host, repository)
        if token is None:
            return False
        response = self._request(
            "HEAD",
            f"https://{host}/v2/{repository}/manifests/{urllib.parse.quote(tag)}",
            {"Authorization": f"Bearer {token}", "Accept": MANIFEST_TYPES},
        )
        if response.status == 200:
            return True
        if response.status in ABSENT:
            return False
        raise RegistryError(f"checking {image}:{tag} failed with HTTP {response.status}")
