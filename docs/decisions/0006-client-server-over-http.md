# cog is a client/server system over HTTP

cog runs as a server (`cogd`) that owns `cog-store` and exposes it over a
loopback HTTP API on a standard port (default `http://127.0.0.1:7666`); `cog` is a
thin client that issues commands and prints JSON. The client never opens the
database directly.

## Considered Options

- **CLI opens `cog-store` directly (embedded).** Rejected: many concurrent agents
  on one machine want a single owning process behind a shared API, and a middle
  layer may later sit between the store and its clients.
- **Unix domain socket instead of HTTP.** Rejected: HTTP was preferred for tooling
  and a plausible future of remote access/observability, accepting the port and
  loopback surface.

## Consequences

Two binaries (`cogd`, `cog`). The client locates the server by URL, not by db
path — the db is server-side. Loopback-only with no auth for now; adding remote
access or auth would change the transport contract. `spec-server` owns the wire
protocol and lifecycle; `spec-cli` references it.
