# ADR-002 Vault Metadata, Conflict Handling, and Event Semantics

**Status**: Accepted

## Context

ADR-001 establishes the major runtime services, but several operational semantics remained underspecified:

1. Cold-start reconciliation needs more than file mtimes if the app must distinguish safe reindexing from possible overwrite risk.
2. Runtime file watching and UI refresh need a precise event model so the frontend can separate file-system updates, job progress, and explicit refresh requests.
3. Wikilink resolution must define a compatibility target for aliases, headings, block references, embeds, and attachments.
4. Search indexing must scale to large vaults without full rebuilds on every change.
5. Long-running jobs need queue priority, cancellation, and error-reporting rules.
6. v1 scope should be explicit about vault switching so the system is not implicitly treated as multi-vault capable.

```mermaid
flowchart LR
  Vault["Vault on Disk"] --> Watch["Debounced Watcher"]
  Vault --> Startup["StartupSyncService"]
  Startup --> Meta["Local Metadata Store"]
  Watch --> Meta
  Meta --> Index["VaultIndex + SearchIndexService"]
  Index --> Links["LinkResolutionService"]
  UI["React Frontend"] --> Refresh["Explicit refresh request"]
  Refresh --> Queue["TaskQueue"]
  Watch --> Events["Event Bridge"]
  Queue --> Events
  Events --> UI
  UI --> Conflict["Conflict review panel"]
```

## Decision

- Add a persistent local metadata store, backed by SQLite, that records per-file path, mtime, content hash, last indexed timestamp, and link/index bookkeeping needed for startup sync.
- Treat cold-start reconciliation as a classification step, not an automatic merge step:
  - files changed only on disk since the last snapshot are reindexed automatically;
  - files changed only in local persisted state are reopened normally;
  - files with both unsaved local editor state and changed on-disk content are marked as conflicts and surfaced to the user before any overwrite occurs.
- Define the Event Bridge as the unified transport for three event categories: file-system events, job lifecycle events, and explicit frontend refresh acknowledgements.
- Keep link resolution in Rust and target Obsidian-compatible handling for note aliases, heading references, block references, embeds, and attachment links; unsupported link forms must degrade explicitly rather than silently misresolve.
- Make search indexing incremental by default, with rename, delete, frontmatter-only, and content changes updating only the affected records; reserve full rebuilds for explicit maintenance or index corruption recovery.
- Give the `TaskQueue` at least two priorities in v1: interactive jobs and background maintenance jobs. Interactive jobs may preempt background indexing, while cancellation is supported only for queued or checkpointed work.
- Scope v1 to one active vault at a time. Vault switching is supported by reopening against a different root and rebuilding the metadata/index state for that root.

## Consequences

- Startup sync becomes safer because overwrite prevention no longer depends on mtimes alone.
- The app needs a small local database and migration path, but gains much faster reconciliation, search, and link lookup.
- Event handling becomes easier to reason about because each event has a defined category and consumer behavior.
- Obsidian compatibility becomes a product requirement for link behavior rather than an implementation detail.
- Queue implementation is more complex, but the system can prioritize user-visible work over maintenance.
- Multi-vault support is deferred; the architecture supports switching roots, but not concurrent active vaults in v1.
