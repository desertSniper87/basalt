# ADR-006 Progressive Loading and Readiness Policy

**Status**: Accepted

## Context

Progressive hydration exists in ADR-004, but the readiness policy for large vaults still needed sharper definition. Without explicit priorities, the app can regress into vague "background loading" behavior that is hard to test and easy to misuse.

## Decision

- Define three readiness tiers during startup:
  - `shell-ready`: app shell, last active note identity, and basic vault selection state are available;
  - `workspace-ready`: active note content, visible tree region, and immediate navigation affordances are interactive;
  - `index-ready`: search, link graph, and background rebuild work are fully caught up.
- Return startup state as a loading plan plus initial payload, then emit typed readiness events such as `NoteLoaded`, `TreeChunkLoaded`, and `IndexReady`.
- Prioritize hydration in this order:
  - active editor note;
  - visible tree region and recent navigation context;
  - remaining vault graph and retrieval indexes.
- Allow quick-open and direct note lookup flows to bypass full tree readiness when the active workspace is still loading.

## Consequences

- Startup behavior becomes measurable and testable because each readiness tier has clear expectations.
- The frontend must support partial data and readiness transitions without assuming the entire vault is loaded.
- Search and large-tree experiences remain usable earlier in startup for large vaults.
