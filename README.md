# sazare-tx

[![CI](https://github.com/fu-foo/sazare-tx/actions/workflows/ci.yml/badge.svg)](https://github.com/fu-foo/sazare-tx/actions/workflows/ci.yml)

Caching reverse proxy for FHIR terminology servers.

`sazare-tx` sits between FHIR validators (HL7 Java validator, Inferno, IG
Publisher, ...) and an upstream terminology server such as `tx.fhir.org`.
It caches `$expand`, `$validate-code`, `$lookup` responses in SQLite and
serves stale entries when the origin is unreachable.

```
[validator] ──HTTPS──> [Caddy/TLS]* ──HTTP──> [sazare-tx] ──HTTPS──> [tx.fhir.org]
                                                  │
                                              SQLite cache
                                              (TTL + canonical key)

* Caddy is only needed if the client (e.g. HL7 Java validator) requires
  HTTPS for the tx server URL. See "TLS deployment" below.
```

## Why this exists

The FHIR terminology service at `tx.fhir.org` is the de-facto default
endpoint that almost every FHIR tool talks to:

- The **HL7 Java validator** uses it to resolve `ValueSet` bindings.
- **IG Publisher** calls it during snapshot generation and validation.
- **Inferno test kits** validate resources against it.
- Many CI pipelines hit it on every push.

It is run as best-effort infrastructure for the global FHIR community,
largely as a personal project of Grahame Grieve. Under load it slows
down or returns timeouts, which produces validator errors that have
**nothing to do with the resources being checked** — the same resource
will pass and fail across re-runs depending on `tx.fhir.org`'s mood.

`sazare-tx` removes that variance from your local development and CI
workflows by caching responses, while leaving the authoritative source
(whatever upstream you choose) in place.

## What it is and isn't

It **is**:

- A pure HTTP cache, packaged as a single Rust binary (~10 MB).
- Persistent (SQLite), so cache survives restarts.
- Origin-aware: tries multiple upstreams in order, returns stale cache
  when all of them fail.
- Request-canonicalising: query parameter order and JSON object key
  order do not affect the cache key.

It **is not**:

- A terminology server. It contains no LOINC / SNOMED / RxNorm data.
- A FHIR validator. Validation logic stays in the upstream / your tools.
- A replacement for properly licensed commercial tx services
  (Ontoserver, etc.) when those constraints apply.

## Quick start (proxy only, HTTP)

```bash
cargo build --release
cp config.example.yaml config.yaml
./target/release/sazare-tx
```

Default listens on `0.0.0.0:3500` and forwards to `https://tx.fhir.org/r4`.
Sanity check:

```bash
curl http://localhost:3500/metadata
curl http://localhost:3500/_stats
```

## Configuration

```yaml
listen: 0.0.0.0:3500

origin:
  # Tried in order; the first reachable one wins.
  - https://tx.fhir.org/r4

cache:
  db: cache.sqlite
  ttl_default: 86400        # seconds, applies to 2xx responses
  ttl_failure: 300          # seconds, applies to 4xx responses
  stale_when_origin_down: true

upstream:
  timeout: 60               # seconds, per request to origin
```

`5xx` responses are not cached (treated as transient origin issues).

## TLS deployment (required for HL7 Java validator)

The HL7 Java validator and tools that wrap it (e.g. Inferno's
`inferno-resource-validator`) attempt a TLS handshake even when the
configured `txServer` URL has an `http://` scheme. To plug `sazare-tx`
into those workflows you need a TLS terminator in front of it.

The simplest option is Caddy with `tls internal`. A docker-compose
example is included under `caddy/Caddyfile`:

```
host.docker.internal:443 {
    tls internal
    reverse_proxy host.docker.internal:3500
}
```

Run Caddy alongside `sazare-tx`, then trust Caddy's locally-generated
root CA (under `caddy/data/caddy/pki/authorities/local/root.crt`) in
the validator container's Java truststore:

```bash
keytool -import -trustcacerts -cacerts -storepass changeit \
  -noprompt -alias sazare-tx-ca -file root.crt
```

Now point your validator's `txServer` (or `cliContext.txServer` in the
inferno-resource-validator wrapper) at the Caddy URL, e.g.
`https://host.docker.internal:443`.

## How the cache key works

For each request we hash:

- HTTP method (uppercased)
- URL path
- Query parameters, sorted alphabetically
- Request body, with JSON object keys recursively sorted (array order
  is preserved as it can be semantically significant in FHIR)

This means `?code=A&system=B` and `?system=B&code=A` hit the same cache
entry, and so do two `Parameters` resources with identical content but
different field ordering.

## Stats endpoint

```bash
curl http://localhost:3500/_stats
{"service":"sazare-tx","stats":{"forwarded":342,"hit_fresh":47,"hit_stale":3,"origin_failed":1}}
```

| Counter         | Meaning                                                |
| --------------- | ------------------------------------------------------ |
| `forwarded`     | Sent to origin (cache miss or expired)                 |
| `hit_fresh`     | Served from cache within TTL                           |
| `hit_stale`     | Served from cache after origin failure                 |
| `origin_failed` | All upstreams failed and no cache entry was available  |

## Status

MVP. Validated end-to-end against the [Inferno US Core v7.0.0 Test
Kit](https://github.com/inferno-framework/us-core-test-kit), routing
the HL7 Java validator's terminology calls through `sazare-tx → Caddy →
tx.fhir.org`. The previously flaky tx-related test failures stop
recurring once the cache is warm.

## Known limitations

- **Single-instance cache**: each `sazare-tx` keeps its own SQLite
  cache. Multiple replicas don't share state.
- **No ETag / If-None-Match**: cache freshness is TTL-only. We don't
  re-validate with the origin when an entry expires.
- **No origin authentication**: requests to upstream are unauthenticated.
  Origins requiring Bearer / OAuth2 are not yet supported.

## License

[Apache-2.0](LICENSE)
