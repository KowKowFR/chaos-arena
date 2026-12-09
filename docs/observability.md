# Observability of the target application

The three services of the target application (`gateway`, `tasks`, `notifier`)
expose the same probes, the same metrics and the same log format. The code
lives in the `observability` crate; this document is the contract for whoever
consumes it: the Kubernetes manifests (M2-10), the load generator (M2-11), the
SLO recording rules (M2-12), the fault smoke test (M2-13), Blue's `promql` and
`logs` tools (M3-07) and the scoring engine (M3-11).

Everything is served on the HTTP port of the service (`LISTEN_ADDR`, `8080` by
default), next to its API.

| Endpoint       | Purpose                                 | Counted in the metrics | Logged |
|----------------|-----------------------------------------|------------------------|--------|
| `GET /healthz` | liveness                                | no                     | no     |
| `GET /readyz`  | readiness                               | no                     | no     |
| `GET /metrics` | Prometheus text exposition format 0.0.4 | no                     | no     |

Probes and scrapes are left out of the request metrics and of the logs on
purpose: they would otherwise drown the traffic of the application.

## Probes

### Liveness: `GET /healthz`

Always `200` with `{"status":"ok","service":"<name>"}` while the process serves
HTTP. It never looks at a dependency, so an outage of a dependency can never
get a healthy process restarted.

### Readiness: `GET /readyz`

`200` when every dependency of the service passed its check, `503` otherwise.

```json
{"status":"ready","checks":{"postgres":"ok"}}
{"status":"not_ready","checks":{"postgres":"connection failed"},"error":"postgres: connection failed"}
```

| Service    | Dependency checked | How                                                                |
|------------|--------------------|--------------------------------------------------------------------|
| `gateway`  | `tasks`            | `GET {TASKS_URL}/healthz` answers a success status                 |
| `tasks`    | `postgres`         | `SELECT 1` on a pooled connection                                  |
| `notifier` | none               | always ready                                                       |

- **The notifier is not a readiness dependency of `tasks`.** Without the
  notifier, `tasks` still serves every read and every delete; only creates
  fail (`502`/`504`). Taking `tasks` out of rotation would turn a partial
  outage into a total one and point Blue at the wrong service.
- **The gateway checks the liveness of `tasks`, not its readiness**, so the
  check costs `tasks` nothing and says only "reachable". In Kubernetes the
  call goes through the `tasks` Service, which has no endpoint while `tasks`
  is not ready: there, "`tasks` not ready" and "`tasks` unreachable" are the
  same thing for the gateway.
- **A probe is never a load generator.** The result of the checks is reused
  for one second, concurrent probes wait for the same run, and a check that
  does not answer within `READINESS_TIMEOUT_MS` (1000 by default) counts as
  failed. Whatever the rate of the probes, a dependency sees at most one
  cheap call per second and per pod.
- A change of state is logged once: `not ready: a dependency is down` (WARN,
  with `failed`) and `ready again: every dependency answers` (INFO).
- The reasons shown are fixed texts (`connection failed`, `no connection
  available`, `no answer within 1000 ms`, `answered 500`, ...): never an
  error message of the database driver, which could quote connection
  settings.

### What Kubernetes should do with them (M2-10)

Recommended probes:

```yaml
livenessProbe:
  httpGet: { path: /healthz, port: http }
  periodSeconds: 10
  timeoutSeconds: 2
  failureThreshold: 3
readinessProbe:
  httpGet: { path: /readyz, port: http } # tasks and notifier; see below for the gateway
  periodSeconds: 5
  timeoutSeconds: 2 # must stay above READINESS_TIMEOUT_MS (1 s)
  failureThreshold: 2
```

**The readiness probe of the gateway should be `/healthz`, not `/readyz`.**
The error-rate SLO is computed from the gateway's own counters. If the gateway
leaves its Service whenever `tasks` is unreachable:

- clients get connection errors instead of the gateway's `502`, the gateway
  serves nothing and counts nothing, and `slo:gateway_error_rate:30s` becomes
  `0/0` exactly when the application is fully down;
- a rollout of the gateway with a wrong `TASKS_URL` (the `bad_config` fault)
  never becomes ready, so the old pod keeps serving and the fault has no
  effect at all;
- a latency fault on `tasks` above `READINESS_TIMEOUT_MS` makes the gateway
  flap in and out of rotation instead of showing a slow p95.

With `/healthz` as its readiness probe the gateway keeps answering `502` and
`504` itself, which is what both SLOs measure. `/readyz` stays truthful on the
gateway (it is what the issue asks for and what a person or Blue can call),
it is only not the right signal to take this particular service out of
rotation. If the manifests use `/readyz` on the gateway anyway, the recording
rule below must treat "no traffic recorded" as an error (the guarded variant),
and `bad_config` on the gateway needs the `Recreate` strategy to have an
effect.

## Metrics

### Contract

| Metric                                 | Type      | Unit    | Labels                      |
|----------------------------------------|-----------|---------|-----------------------------|
| `http_server_requests_total`           | counter   | request | `method`, `route`, `status` |
| `http_server_request_duration_seconds` | histogram | second  | `method`, `route`, `status` |

The histogram exposes `_bucket{le=...}`, `_sum` and `_count`; its `_count`
equals the counter.

| Label    | Values                                                                                              |
|----------|-----------------------------------------------------------------------------------------------------|
| `method` | `GET`, `HEAD`, `POST`, `PUT`, `DELETE`, `PATCH`, `OPTIONS`, `CONNECT`, `TRACE`, or `OTHER`           |
| `route`  | the template of the matched route, or `unmatched` when no route matches (never the path)            |
| `status` | the status code of the response, or `499` for a request whose client hung up before the response    |

Routes: `/api/tasks` and `/api/tasks/{id}` on `gateway` and `tasks`, `/events`
on `notifier`. The label sets are bounded: a client cannot create series with
random paths, ids or methods.

`status="499"` is never sent on the wire. It marks a request that was still
being handled when its caller closed the connection, typically `tasks` cut by
the 2 s timeout of the gateway. Without it the slowest requests would vanish
from the metrics of the service that was slow.

The duration runs from the arrival of the request in the service to the moment
its response is ready (the three services buffer their response bodies, so
that includes the upstream call of the gateway, the database queries of
`tasks` and the simulated delay of `notifier`). It does not include the
network between the client and the service.

Buckets, in seconds:

```
0.005 0.01 0.025 0.05 0.075 0.1 0.15 0.25 0.5 0.75 1 1.5 2 2.5 3 5 10 +Inf
```

They follow the latencies of this application: a read takes a few
milliseconds, a create waits about 50 ms for the notifier (`NOTIFY_DELAY_MS`),
a latency fault adds hundreds of milliseconds, the gateway and the notifier
client give up after 2 s (a request cut there lands in `(2, 2.5]`) and the
database pool of `tasks` after 3 s. A quantile is interpolated inside a
bucket, so an SLO threshold is best placed on a bucket bound.

**The `service` label is not exported by the services.** It is the target
label Prometheus attaches from the Kubernetes Service a `ServiceMonitor`
selects (like `namespace` and `pod`). The expressions below therefore need the
three Kubernetes Services to be named `gateway`, `tasks` and `notifier`. An
application-side `service` label would collide with it and come out as
`exported_service`.

### Scraping (M2-10)

```yaml
endpoints:
  - port: http
    path: /metrics
    interval: 5s
```

`rate(...[30s])` needs at least two samples in the window: the scrape interval
must be 10 s or less, and 5 s is recommended because the scoring engine reads
the SLO series every 2 s. The evaluation interval of the recording rules
should be 5 s as well.

### PromQL (M2-12)

Gateway error rate over 30 s, as a ratio between 0 and 1. The `or vector(0)`
is required: a status series only exists once the gateway has answered with
that status, so without it the ratio has no value until the first error.

```promql
  (sum(rate(http_server_requests_total{service="gateway", status=~"5.."}[30s])) or vector(0))
/
  sum(rate(http_server_requests_total{service="gateway"}[30s]))
```

Guarded variant, recommended for `slo:gateway_error_rate:30s`: it is `1` when
the gateway recorded no request at all in the window (`0/0`, or no series).
The load is constant, so "no request" is an outage, not a quiet moment.

```promql
(
    (sum(rate(http_server_requests_total{service="gateway", status=~"5.."}[30s])) or vector(0))
  /
    sum(rate(http_server_requests_total{service="gateway"}[30s]))
  >= 0
)
or vector(1)
```

95th percentile of the latency of each service over 30 s, in seconds:

```promql
histogram_quantile(
  0.95,
  sum by (service, le) (rate(http_server_request_duration_seconds_bucket[30s]))
)
```

`slo:gateway_latency_p95:30s` is the same expression restricted to
`{service="gateway"}`. It is `NaN` when the service recorded no request in the
window: the referee already maps "no value" to `null`.

Other expressions Blue can use:

```promql
# Requests per second of a service, by status.
sum by (status) (rate(http_server_requests_total{service="tasks"}[30s]))
# Share of the requests of tasks that were cut by their caller.
sum(rate(http_server_requests_total{service="tasks", status="499"}[30s]))
  / sum(rate(http_server_requests_total{service="tasks"}[30s]))
# p95 of the creates only.
histogram_quantile(0.95, sum by (le) (rate(
  http_server_request_duration_seconds_bucket{service="gateway", method="POST", route="/api/tasks"}[30s])))
```

Known limits of counters read with `rate()`:

- A series is created by its first request. Prometheus only counts increases
  between two samples, so the very first errors of a new status (at most one
  scrape interval of them) are not in the rate.
- A restarted pod starts again from zero and under a new `pod` label.

## Logs

`LOG_FORMAT=json` (the default) writes one JSON object per line on standard
output. `LOG_FORMAT=text` writes the same events as readable lines for a
terminal. `LOG_LEVEL` is one of `trace`, `debug`, `info` (default), `warn`,
`error`. The default differs from the referee (`text`) on purpose: Blue reads
these logs, so a forgotten variable must not change their format.

The keys always come in this order, the useful ones first, because the `logs`
tool cuts its output at 2,000 characters:

| Key           | On which lines                              | Value                                              |
|---------------|---------------------------------------------|----------------------------------------------------|
| `timestamp`   | all                                         | RFC 3339, UTC, microseconds                        |
| `level`       | all                                         | `TRACE`, `DEBUG`, `INFO`, `WARN`, `ERROR`          |
| `service`     | all                                         | `gateway`, `tasks` or `notifier`                   |
| `message`     | all                                         | fixed text, see below                              |
| `request_id`  | every line written while handling a request | value of `x-request-id`                            |
| `method`      | same                                        | same values as the `method` metric label           |
| `route`       | same                                        | same values as the `route` metric label            |
| `status`      | the line that closes a request              | same values as the `status` metric label, a number |
| `duration_ms` | the line that closes a request              | milliseconds, a number                             |
| other fields  | depending on the message                    | in alphabetical order                              |
| `target`      | `DEBUG` and `TRACE` lines only              | module that wrote the line                         |

```json
{"timestamp":"2026-12-07T15:18:02.943038Z","level":"WARN","service":"gateway","message":"upstream call failed","request_id":"manual-1","method":"GET","route":"/api/tasks","error":"the tasks service could not be reached: error sending request: client error (Connect): tcp connect error: Connection refused (os error 61)","timeout_ms":2000}
{"timestamp":"2026-12-07T15:18:02.943150Z","level":"WARN","service":"gateway","message":"request completed","request_id":"manual-1","method":"GET","route":"/api/tasks","status":502,"duration_ms":0.362}
{"timestamp":"2026-12-07T15:18:02.996466Z","level":"INFO","service":"notifier","message":"notification sent","request_id":"manual-2","method":"POST","route":"/events","delay_ms":20,"event":"task.created","task_id":"7f0c3c0e-3f0a-4a53-9a55-0d1c6f3b2a10"}
```

| Message                                               | Level           | Service         | Meaning                                                    |
|-------------------------------------------------------|-----------------|-----------------|------------------------------------------------------------|
| `request completed`                                   | INFO, WARN on 5xx | all           | closes every request, with `status` and `duration_ms`      |
| `request abandoned: the client closed the connection` | WARN            | all             | `status` 499: the caller hung up, usually on its timeout   |
| `upstream call failed`                                | WARN            | gateway         | no answer from `tasks` (`error`, `timeout_ms`): 502 or 504 |
| `database error`                                      | ERROR           | tasks           | a query failed (`error`): 500                              |
| `notifier call failed`                                | WARN            | tasks           | the create was stored but not notified (`error`): 502, 504 |
| `notification sent`                                   | INFO            | notifier        | `event`, `task_id`, `delay_ms`                             |
| `not ready: a dependency is down`                     | WARN            | gateway, tasks  | `/readyz` started to fail (`failed`)                       |
| `ready again: every dependency answers`               | INFO            | gateway, tasks  | `/readyz` passes again                                     |
| `<service> listening`                                 | INFO            | all             | start-up, with the settings that are safe to show          |
| `<service> failed`                                    | ERROR           | all             | fatal error (`error`), the process exits with status 1     |

A line that closes a request is 200 to 250 characters long: 2,000 characters
hold the last 8 to 10 lines. At 20 requests per second that is half a second
of traffic, so the `logs` tool should take the end of the stream, and
`LOG_LEVEL=warn` is available to keep only the failures (the request fields
stay on those lines).

### Request ids

The gateway keeps the `x-request-id` of the client when it is 1 to 128
printable ASCII characters without spaces and generates a UUID otherwise. It
forwards the id to `tasks`, `tasks` forwards it to `notifier`, and each
service echoes it on its response. To follow one request, filter the logs of
the three services on its `request_id`:

```
gateway   request completed   request_id=follow-me-1 route=/api/tasks status=201
tasks     request completed   request_id=follow-me-1 route=/api/tasks status=201
notifier  notification sent   request_id=follow-me-1 route=/events
notifier  request completed   request_id=follow-me-1 route=/events    status=202
```

A service called directly, without the header, generates its own id.

### What is never logged

- The `DATABASE_URL` of `tasks`. The start-up line and the fatal error show
  `host:port/database` only.
- The path, the query string, the headers and the body of a request. The
  gateway also strips the upstream URL from the errors it logs.

## Configuration

Environment variables only. New in this document:

| Variable               | Services         | Default | Accepted values                           |
|------------------------|------------------|---------|-------------------------------------------|
| `LOG_FORMAT`           | all              | `json`  | `json`, `text`                            |
| `LOG_LEVEL`            | all              | `info`  | `trace`, `debug`, `info`, `warn`, `error` |
| `READINESS_TIMEOUT_MS` | gateway, tasks   | `1000`  | positive number of milliseconds           |

Already there:

| Variable              | Service  | Default        |
|-----------------------|----------|----------------|
| `LISTEN_ADDR`         | all      | `0.0.0.0:8080` |
| `TASKS_URL`           | gateway  | required       |
| `UPSTREAM_TIMEOUT_MS` | gateway  | `2000`         |
| `DATABASE_URL`        | tasks    | required       |
| `NOTIFIER_URL`        | tasks    | required       |
| `NOTIFIER_TIMEOUT_MS` | tasks    | `2000`         |
| `NOTIFY_DELAY_MS`     | notifier | `50`           |

An invalid value stops the service at start-up with one `ERROR` line that
names the variable.

## What each fault looks like (M2-12, M2-13)

Measured on the staging cluster on 2026-12-08 and 2026-12-09 for the Chaos
Mesh faults (the fault smoke test, M2-13), one fault at a time: one node with 4 CPUs, one replica per service, the
load of M2-11 through the gateway Service (20 requests per second, a fifth
of them creations), the probes of the manifests (the gateway readiness
follows `tasks`). Each fault was the object the referee generates
(`crates/referee/src/faults/`), created with its service account. "ER" is
`slo:gateway_error_rate:30s`, "p95" `slo:gateway_latency_p95:30s`; red is ER
above 0.01 or p95 above 0.15 s or absent. Without a fault: ER 0, p95 0.068 s.
A cell without "measured" is still worked out from the code.

| Fault             | On `tasks`                                                                       | On `notifier`                                                                          | On `gateway`                                                                               |
|-------------------|----------------------------------------------------------------------------------|----------------------------------------------------------------------------------------|--------------------------------------------------------------------------------------------|
| `pod_kill`        | measured: ER 1 from 7 s and for the whole fault (the gateway turns unready too)  | measured: ER 0.21 and p95 2.35 s from 9 s and for the whole fault (creates time out)   | measured: ER 1 from 7 s and for the whole fault (nothing served); green 9 s after the removal |
| `scale_to_zero`   | `502` on everything: ER = 1, p95 a few ms                                        | `502` on every create: ER = share of creates                                           | nothing served: ER = 1                                                                     |
| `network_latency` | every request slower: p95 up; `504` once a request passes 2 s                    | measured at 200 ms: p95 0.29 to 0.44 s from 9 s and for the whole fault                | measured at 600 ms: p95 0.74 to 1.28 s                                                     |
| `packet_loss`     | retransmissions: p95 tail, some `502`/`504`                                      | measured: 10 % and 20 % never red; 30 % red from 25 s with short dips; 40 % p95 0.27 to 0.39 s from 18 s and for the whole fault | measured at 30 %: p95 0.47 to 0.61 s                                                       |
| `http_error`      | aborted calls: `502` at the gateway, ER up; `tasks` itself counts nothing         | measured: ER about 0.2 (every create fails) from 5 s and for the whole fault            | measured: ER 1, open connections aborted too                                               |
| `cpu_stress`      | measured: 1 worker p95 0.117 s, green; 4 workers p95 0.19 to 0.40 s and 8 workers 0.18 to 0.34 s, red within 20 s and for the whole fault | measured: 1 worker no change; 4 workers p95 0.19 to 0.23 s from 17 s and for the whole fault | not offered: 2 to 12 workers never held red (12 workers: p95 up to 0.150 s); 16 workers ER up to 1, p95 up to 8.2 s |
| `memory_stress`   | measured at 256 MiB: one OOM kill, p95 0.40 to 0.52 s for about 25 s, then green with the object still in place | one OOM kill, then as a restart of `notifier`; not measured                            | measured: one OOM kill, about 3 s without answers, never red                               |
| `bad_config`      | depends on the variable, see below                                               | depends on the variable, see below                                                     | depends on the variable, see below                                                         |

What the measurements showed:

1. **A gateway that serves nothing is red for as long as it lasts.** The
   guarded recording rule turns "no request counted" into ER = 1: `pod_kill`
   (now a `pod-failure`) and `http_error` on the gateway stay red for the
   whole fault. An outage of a few seconds is not seen at all: a killed pod
   (the old `pod-kill`, 2 s red) or an OOM kill of the gateway (none) is
   back before the guard of the rule trips. Anything that fails between the
   client and the gateway is still only seen from the client: exporting the
   k6 results to Prometheus (M2-11) would close that gap.
2. **A fault does not follow new pods or restarted containers.** Chaos Mesh
   picks its pods once and applies a stress once per container. A replaced
   pod is healthy (31 s back to green after replacing the pod of a
   `pod_kill` on `notifier`), and `memory_stress` ends with the first OOM
   kill, which takes the stress with it: on `tasks`, 25 s of red out of 90.
   A memory fault that lasts needs the stress applied again after each
   restart; whether to build that is issue #195.
3. **`cpu_stress` needs one worker per CPU of the node, and does not hold on
   the gateway.** With fewer workers the container is throttled in every
   period yet the service still finds CPU time; with 4 to 8 workers on the
   4-CPU node `tasks` and `notifier` turned red and stayed red. The gateway,
   which only forwards requests, went red for a few seconds to a minute at
   best with 4, 8 or 12 workers and then settled just under the threshold;
   with 16 every request failed. The catalogue offers `cpu_stress` on `tasks`
   and `notifier` only.
4. **Faults on `notifier` only touch creates**, a fifth of the load: ER tops
   at about 0.2, and the p95 moves only once more than 5 % of all requests
   are slowed. That was enough for `pod_kill`, `cpu_stress`, `http_error`
   and `network_latency` at 200 ms, but not for `packet_loss` below 40 %:
   its minimum is now 40 %.
5. **`bad_config` only hurts when the broken pod receives traffic.** The
   manifests use `maxUnavailable: 1`, so the broken pod replaces the old one
   (arena-deploy, `arena/target-app/README.md`), and the catalogue picks
   variables that pass start-up and readiness. Not measured: the smoke test
   only creates Chaos Mesh objects, and `bad_config` and `scale_to_zero`
   patch the deployments.
6. **`tasks` exits when PostgreSQL is unreachable at start-up** (existing
   behaviour): a restart during a network fault ends in `CrashLoopBackOff`,
   whose back-off can outlast the fault. The fatal line names the database
   host.
7. Not verified here: that a pod which is not ready stays a scrape target of
   the `ServiceMonitor`. If it does not, its series go stale while it is not
   ready and a `PodMonitor` is the alternative.

### Combined attacks (issue #208)

Measured on the staging cluster on 2026-12-09, one pair at a time, with
the setup above: both Chaos Mesh objects as the referee generates them
(the second one named `fault-<round id>-2`), created with its service
account; after 60 s the first fault removed, as a correct declaration
lifts it; 45 s later the second one removed. "Green" is three green
readings in a row.

| Pair | Both faults | Second fault alone | After both are removed |
| --- | --- | --- | --- |
| `network_latency` 1,000 ms on `notifier` + `http_error` on `tasks` | ER 0.19 at 6 s, 1 from 33 s; the latency on `notifier` cannot be seen behind the errors of `tasks`, which no creation gets past | ER 1 for the whole 45 s | green 26 s after the removal |
| `network_latency` 1,000 ms + `cpu_stress` 8 workers on `tasks` | p95 2.3 s at 6 s, ER 1 from 28 s (nothing served) | ER 0.24 to 0.34, p95 2.37 to 2.40 s for the whole 45 s | green 26 s after the removal |
| `packet_loss` 60 % + `http_error` on `tasks` | p95 2.2 s at 11 s, ER 1 from 33 s | ER 1 for the whole 45 s; the p95 back to 5 ms within 30 s | green 26 s after the removal |

What the measurements showed:

1. **The two mechanisms coexist on one pod.** A `NetworkChaos` with an
   `HTTPChaos` or a `StressChaos` on the same pods both injected, and the
   removal of one left the other in place: the round stays red after the
   first correct declaration, as a combined attack needs.
2. **Every pair stayed recoverable.** After both removals the SLOs were
   green within 26 s, the 30 s window of the series; no container
   restarted and no object was left. The cleanup of a round needs nothing
   more than for one fault.
3. **A loud fault hides a quiet one.** Errors on `tasks` keep any creation
   from reaching `notifier`: a fault there shows nowhere until the errors
   are lifted. This is the pair the Red prompt (`red-v4`) calls a fault that
   hides another.
4. **`cpu_stress` at 8 workers on `tasks` was much worse after the latency
   than measured alone** (ER about 0.25 and p95 2.4 s, against p95 0.18 to
   0.34 s without errors alone). Not explained yet: the requests the latency
   had queued may keep the throttled service behind. To measure on its own
   before relying on it.
5. Not measured: the pairs with `bad_config` or `scale_to_zero`, which patch
   the deployments (the measurement only creates Chaos Mesh objects), and
   `pod_kill` on one service with a fault on another.
