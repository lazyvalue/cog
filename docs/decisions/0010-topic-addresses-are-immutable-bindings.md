# ADR-0010: Topic Addresses are immutable bindings

**Status:** Accepted

A Topic Address uses `topic/path::leaf-key` and binds immutably to one supported
Cog Object. Bindings may be tombstoned but never reassigned or reused, preserving
the historical meaning of addresses while allowing one object to appear under
multiple derived Topic paths.

Mutable aliases and independently persisted Topic objects were rejected: the
former make durable agent references drift, while the latter add lifecycle and
metadata without a current requirement.
