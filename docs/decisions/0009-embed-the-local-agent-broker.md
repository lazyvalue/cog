# Embed the local agent broker in cogd

For Cog's current single-host deployment, `cogd` embeds the broker and separate
Codex and Claude provider drivers. This gives presence and delivery one durable
local owner without a second process or cursor protocol; the driver boundary is
retained so a future multi-host design can extract the broker without changing
Mail or Agent Address semantics.
