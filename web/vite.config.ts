import react from "@vitejs/plugin-react";
import { loadEnv, type ProxyOptions } from "vite";
import { defineConfig } from "vitest/config";

/**
 * Where the dev server sends `/api/*` when `REFEREE_URL` is not set: the
 * referee of `just dev`, which listens on port 8080 (`LISTEN_ADDR`). An IPv4
 * address rather than `localhost`, which Node may resolve to `::1` first.
 */
const DEFAULT_REFEREE_URL = "http://127.0.0.1:8080";

/** `REFEREE_URL` from the environment or from `web/.env.local`. */
function refereeUrl(mode: string): string {
  const value =
    loadEnv(mode, process.cwd(), "REFEREE_").REFEREE_URL || DEFAULT_REFEREE_URL;
  const url = URL.parse(value);
  if (url === null || (url.protocol !== "http:" && url.protocol !== "https:")) {
    throw new Error(
      `REFEREE_URL must be an http(s) URL such as ${DEFAULT_REFEREE_URL}, got "${value}"`,
    );
  }
  return url.origin;
}

/**
 * `/api/*` to the referee: the REST API and the live stream (`/api/live`).
 *
 * The stream is a response that never ends. The proxy passes its bytes on as
 * they come, and neither side of it has a timeout: none is set here, and
 * Node's server only limits how long a request takes to arrive. The stream
 * is asked for uncompressed, so nothing on the way holds events back to fill
 * a compression buffer.
 *
 * When the referee is not running, the proxy answers `502` with an empty
 * body (and logs `http proxy error ... ECONNREFUSED` in this terminal): the
 * screens say "The referee is not reachable", the live badge retries.
 */
function refereeProxy(target: string): ProxyOptions {
  return {
    target,
    changeOrigin: true,
    configure(proxy) {
      proxy.on("proxyReq", (proxyRequest, request) => {
        if (request.url?.startsWith("/api/live")) {
          proxyRequest.removeHeader("accept-encoding");
        }
      });
    },
  };
}

export default defineConfig(({ mode }) => ({
  plugins: [react()],
  server: {
    proxy: {
      "^/api/": refereeProxy(refereeUrl(mode)),
    },
  },
  build: {
    // Font subsets load on demand (unicode-range). Inlining the small ones
    // would ship them to everyone inside the render-blocking stylesheet.
    assetsInlineLimit: (filePath) =>
      /\.woff2?$/.test(filePath) ? false : undefined,
  },
  test: {
    environment: "jsdom",
    // Process CSS in tests so stylesheets can be read (`?raw`) and checked
    // against the design tokens.
    css: true,
    setupFiles: ["./src/test/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
    // Leaves room for the 5 s wait of src/test/setup.ts inside a test.
    testTimeout: 15000,
  },
}));
