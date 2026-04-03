# ADR-004 Session Durability and Progressive Hydration

**Status**: Accepted

## Context

The current architecture introduces `OpenDocumentSession`, `SyncConflictService`, and coarse-grained workflows, but three runtime questions remained unresolved:

1. If unsaved editor state lives only in the frontend, application crashes or forced closes can lose work.
2. Startup hydration can become noticeably slow after cache loss or for large vaults if the app waits for a full vault rebuild before becoming interactive.
3. Save, refactor, graph refresh, and search refresh need deterministic propagation rules so search and link views do not lag behind user-visible edits.

```mermaid
flowchart LR
  UI["OpenDocumentSession"] --> Journal["SessionJournalService"]
  Journal --> Meta["SQLite metadata + drafts"]
  UI --> Save["saveNoteWorkflow"]
  Save --> Repo["VaultRepository"]
  Save --> Parser["DocumentParser"]
  Parser --> Graph["MetadataGraphService"]
  Graph --> Search["SearchService"]
  Search --> Events["IndexRefreshCompleted"]
  Startup["startupHydration"] --> Progressive["ProgressiveLoadingCoordinator"]
  Progressive --> UI
  Progressive --> Graph
```

## Decision

- Add a Rust-side `SessionJournalService` that mirrors unsaved editor buffers into a crash-safe drafts table or sidecar storage. The frontend `OpenDocumentSession` remains the live editing model, but unsaved work is durably journaled outside the WebView process.
- Define save as a write-through workflow:
  - persist note content to disk through `VaultRepository`;
  - close the file handle;
  - compute the post-write disk hash;
  - parse the saved content;
  - update `MetadataGraphService`;
  - update `SearchService`;
  - emit typed domain events to refresh UI state.
- Prefer direct backend propagation for internal writes: `RefactorService` and save workflows update graph/search services directly, while the file watcher remains the reconciliation path for external changes and a safety net for missed internal updates.
- Make `startupHydration` progressively interactive:
  - hydrate shell state and last active note as early as possible;
  - index the active note and visible tree region first;
  - continue remaining graph/search rebuild work in background jobs.
- Treat the SQLite metadata store as disposable, but require the app to start without it by rebuilding progressively rather than blocking on a full rebuild.
- Extend `DocumentParser` scope explicitly to Obsidian-specific constructs needed by v1 compatibility: embeds, attachments, comments, headings, block references, and Dataview blocks as preserved structured regions rather than generic markdown loss.
- Add a dry-run refactor preview mode before destructive multi-file operations so the user can review the affected notes list before writes are applied.

## Consequences

- Unsaved work survives renderer crashes and abrupt shutdowns with much lower risk of data loss.
- Startup becomes more resilient after cache wipes because the UI can become usable before the full vault is processed.
- Internal save/refactor workflows become more deterministic because graph and search updates are not delayed behind watcher round-trips.
- The file watcher still matters, but primarily for external changes, crash recovery, and reconciliation instead of being the only propagation path.
- Parser complexity increases because Obsidian-specific syntax must be preserved intentionally rather than treated as incidental markdown.
