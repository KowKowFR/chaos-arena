# Web app

The React UI of Chaos Arena. It follows `design/DESIGN.md`; the commands are in the `justfile` at the root.

## Running it against the referee

```sh
just dev        # PostgreSQL, then the referee on port 8080
just web-dev    # the Vite dev server, http://localhost:5173
```

The dev server sends every request under `/api/` to the referee: the REST API and the live stream (`/api/live`). The stream goes through as it comes, never buffered, compressed or cut.

The referee is at `http://127.0.0.1:8080` unless `REFEREE_URL` says otherwise, in the environment or in `web/.env.local` (ignored by Git):

```sh
REFEREE_URL=http://127.0.0.1:9090 npm run dev
```

Without a referee the dev server answers `502` to `/api/` and logs `http proxy error ... ECONNREFUSED`: the screens say "The referee is not reachable" and the live badge keeps retrying until it is back. An endpoint the referee does not serve yet answers `404 not_found`, which the screens show as "Not found".

`vite preview` has no proxy. In the cluster, the web container (M5-16) does the same job: `/api/` to the referee, with the error bodies passed through untouched, no fallback to `index.html` under `/api/`, and for `/api/live` no buffering (`proxy_buffering off`), no compression and a read timeout longer than the 15 s heartbeat.

## Reading the referee's API

`src/api/` is the only place that talks to the REST API (`docs/read-api.md`). Screens use its hooks, typed by the bindings generated from Rust, and show their result with `QueryView`, which renders the loading, error, empty and out-of-date states the same way on every screen:

```tsx
const results = useTournamentResults(tournamentId);
return (
  <QueryView query={results}>{(data) => <Matchups results={data} />}</QueryView>
);
```

What is retried, how long an answer stays fresh and what is polled is decided once, in `src/api/policy.ts`. The live stream has its own store, `src/live/`; `useUsageWithLive` adds its `llm.usage` events to a usage report.

In tests, `renderApp(path, { api })` and `apiWrapper(api)` (`src/test/renderApp.tsx`) give the app a fake referee whose answers come from the generated samples: `fakeApi(sampleAnswers())`, or one answer per endpoint with `answer.json(...)`, `answer.unreachable()`, `answer.refereeError(code)`, `answer.pending()` and the others in `src/api/fakeApi.ts`.
