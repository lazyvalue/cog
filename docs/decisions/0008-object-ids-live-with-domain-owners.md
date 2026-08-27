# Object IDs live with their domain owners

Every independently meaningful durable Cog object has a stable stored `HashId`
owned by its domain table. We rejected a central object registry because it would
duplicate lifecycle ownership and turn every domain mutation into a cross-table
coordination problem; typed reference resolution dispatches by object kind
instead.
