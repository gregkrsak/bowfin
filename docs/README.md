# Bowfin documentation

This prototype directory is intentionally small.

Planned public documentation areas:

- Language tour
- Ownership and borrowing
- Domain-aware types
- Contracts and invariants
- Effects
- `safe` / `checked` / `verified`
- Trust and unsafe boundaries
- Embedded and realtime profiles
- Compiler architecture
- RFCs

## Documentation placement

The root `README.md` is Bowfin's public front door. Keep it readable without
project-internal decision history or implementation-process context. Describe the
current executable capability in ordinary language and link to deeper material.

Use the established documentation layers consistently:

- `README.md`: public purpose, design direction, concise current capability,
  basic commands, contribution posture, and project principles;
- `compiler/README.md`: first-time installation and quickstart guide for new
  users;
- `compiler/REFERENCE.md`: exact implemented syntax, semantic boundaries,
  diagnostics, examples, and known exclusions;
- `docs/ai/LANGUAGE_DECISIONS.md` and `docs/ai/decisions/`: compact entrypoint,
  `decisions/INDEX.md` summary table, and verbatim accepted/directional language
  and engineering decision range files;
- `docs/ai/BOWFIN_CONTEXT.md`, `docs/ai/ARCHITECTURE.md`, and
  `docs/ai/boundaries/`: evergreen AI project context and compiler architecture
  overviews plus chronological `BED-*` implementation boundary appendices;
- `docs/ai/TOOLCHAIN_CONSTRAINTS.md`: active host compiler and build-tool
  restrictions, mechanical gates, and retirement conditions;
- `docs/engineering/`: implementation ledgers, milestone identities, test
  evidence, and exact review state;
- GitHub issues and pull requests: drafts, pressure reviews, branch lifecycle,
  acceptance, and merge history.

Do not place BED/BD identifiers, draft or freeze history, branch-specific status,
pending-review language, or implementation-ledger prose in the root README.
`scripts/verify-readme.py` enforces this public-documentation boundary, keeps
the branded footer as the final section, and enforces a 60 KiB (`61,440` bytes)
per-file size limit across tracked Markdown files under `docs/ai/`.
