# The image of the web UI: the build of web/, served by unprivileged nginx,
# which also passes /api/ to the referee. Built from the root of the
# repository, because the app imports design/tokens.css:
#
#   docker build --file web/Dockerfile --tag chaos-arena-web .
#
# web/Dockerfile.dockerignore, not the .dockerignore of the root, decides what
# enters the build context.
#
# Stages:
#   build    npm ci and npm run build, on the Node version of web/.nvmrc; the
#            hash of the inline script of index.html, for the CSP
#   runtime  unprivileged nginx, its configuration (web/nginx/) and the build
#
# The base images are pinned by tag and digest. Dependabot (`docker` ecosystem
# in .github/dependabot.yml) proposes the new tags and digests.
#
# See docs/container-images.md for the build arguments and the run contract.

# The major version is the one of web/.nvmrc; the CI checks they agree.
FROM node:26.14.0-trixie-slim@sha256:0266f6c9d930c7e62881a56f737231ea23fc02b0e96703da0784a09032f71389 AS build
WORKDIR /build/web
# The dependencies first: this layer is reused until the lock file changes.
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
# The layout of the repository: web/src/styles/index.css imports
# ../../../design/tokens.css.
COPY design/tokens.css /build/design/tokens.css
COPY web/ ./
RUN npm run build

# The Content-Security-Policy of nginx/default.conf allows the inline scripts
# of index.html by their SHA-256. They are hashed here, from the file nginx
# serves, so that a change of the theme script never needs a change of the
# policy.
RUN node --input-type=module <<'EOF'
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

const html = readFileSync("dist/index.html", "utf8");
const inline = /<script\b(?![^>]*\ssrc=)[^>]*>([\s\S]*?)<\/script>/gi;
const hashes = [...html.matchAll(inline)].map(
  ([, code]) => `'sha256-${createHash("sha256").update(code).digest("base64")}'`,
);
const conf = readFileSync("nginx/default.conf", "utf8");
if (conf.split("INLINE_SCRIPT_HASHES").length !== 2) {
  throw new Error("nginx/default.conf must name INLINE_SCRIPT_HASHES exactly once");
}
writeFileSync("/build/default.conf", conf.replace("INLINE_SCRIPT_HASHES", hashes.join(" ")));
console.log(`Inline scripts allowed by the CSP: ${hashes.join(" ") || "none"}`);
EOF

# nginx 1.31 on Alpine, nothing else: user 101, port 8080, pid and temporary
# files under /tmp. Its entry point runs the scripts of /docker-entrypoint.d/,
# then nginx in the foreground; its stop signal is SIGQUIT (graceful).
FROM nginxinc/nginx-unprivileged:1.31.7-alpine-slim@sha256:a8cb0f33d51fa107c96fd2bd3a71aaf564ec131e9d2bdf8700944f0ed8b170d7 AS runtime
COPY web/nginx/nginx.conf /etc/nginx/nginx.conf
COPY --from=build /build/default.conf /etc/nginx/conf.d/default.conf
COPY --chmod=755 web/nginx/40-referee.sh /docker-entrypoint.d/40-referee.sh
# The build output only: nothing of design/ reaches the image.
COPY --from=build /build/web/dist /srv/web

# Where /api/ goes: the Service of the referee in the cluster.
ENV REFEREE_URL=http://referee.arena-system.svc.cluster.local:8080

# Stamped by the release workflow. The labels that the nginx image sets about
# itself and that would describe this one wrongly are replaced.
ARG SOURCE=https://github.com/kowkowfr/chaos-arena
ARG REVISION=unknown
LABEL org.opencontainers.image.title="web" \
      org.opencontainers.image.description="Web UI of Chaos Arena, served by nginx" \
      org.opencontainers.image.source="${SOURCE}" \
      org.opencontainers.image.url="${SOURCE}" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.version="${REVISION}" \
      org.opencontainers.image.licenses="MIT"

# The `nginx` user of the base image, by number so that Kubernetes can verify
# `runAsNonRoot`.
USER 101:101
EXPOSE 8080
