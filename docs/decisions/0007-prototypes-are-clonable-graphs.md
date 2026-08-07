# Prototypes are clonable graphs, not a separate template entity

A prototype is a graph carrying a `prototype` marker; a reusable workflow is
seeded by *cloning* a prototype into a target graph — copying every non-omega
node and the edges among them as fresh, `open` nodes. There is no separate
template document, parameter schema, or substitution language.

## Considered Options

- **A templated formula entity** (beads-style: a document with typed vars and
  `{{var}}` substitution, instantiated into a graph) — rejected: it duplicates the
  graph model in a second form and adds a parameter/templating language. Cloning a
  graph and then editing it reuses the existing model and is tailored by ordinary
  mutation.

## Consequences

Prototypes need only a boolean on graphs and a `clone` mutation; no new document
format. Tailoring is done by editing the cloned nodes and wiring them in.
"Deviation from the plan" is the graph log — the clone event plus the later edits
— not a diff against a fixed template. Clone gates on the source being a prototype
(for now); the target must be unsealed; a sealed source may still be cloned.
