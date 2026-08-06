# ADR Format

ADRs live in `docs/decisions/` with sequential numbering: `0001-slug.md`,
`0002-slug.md`, and so on. Scan the directory for the highest number and
increment.

## Template

```md
# {Short title of the decision}

{1–3 sentences: the context, what we decided, and why.}
```

That is it. An ADR can be a single paragraph. The value is recording *that* a
decision was made and *why* — not filling out sections.

## Optional sections

Include these only when they add genuine value. Most ADRs will not need them.

- **Status** frontmatter (`proposed | accepted | deprecated | superseded by ADR-NNNN`) — when a decision is revisited.
- **Considered Options** — when the rejected alternatives are worth remembering.
- **Consequences** — when non-obvious downstream effects need calling out.

## When to write one

All three must hold (see the `spec` skill):

1. **Hard to reverse** — changing your mind later costs real work.
2. **Surprising without context** — a future reader will wonder "why this way?"
3. **A real trade-off** — genuine alternatives existed and you picked one for reasons.

ADRs are append-only: do not rewrite an accepted one; supersede it with a new ADR
and set the old one's Status to "superseded by ADR-NNNN".
