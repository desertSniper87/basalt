# ADR-001 Runtime Services and Initialization Flow

**Status**: Accepted

## Context

The current concept diagrams establish a Tauri desktop application with a React frontend, a Rust core, and a vault on disk. As the feature set expands, five gaps become architectural constraints rather than optional polish:

1. Full-text search is a core navigation feature for a knowledge-base editor and needs a dedicated indexing and query service.
2. Wikilink resolution should not be duplicated in the frontend because the Rust side already owns the vault index and file-path knowledge.
3. The file watcher only covers edits made while the application is running, so cold-start reconciliation is needed when the app reopens.
4. Initial frontend hydration should minimize chatty command traffic between the WebView and Tauri during launch.
5. Bulk refactors such as rename and move operations can touch many files and should not monopolize the UI thread.

```mermaid
flowchart LR
  UI["React Frontend"] --> Init["GetInitialState command"]
  Init --> Startup["StartupSyncService"]
  Startup --> Index["VaultIndex"]
  Index --> Links["LinkResolutionService"]
  Index --> Search["SearchIndexService"]
  UI --> Queue["TaskQueue"]
  Queue --> Refactor["BacklinkRefactorEngine"]
  Refactor --> Vault["Vault on Disk"]
  Search --> UI
  Links --> UI
```

## Decision

- Add a dedicated `SearchIndexService` in the Rust core for indexing and full-text search.
- Keep wikilink resolution in the Rust core through a `LinkResolutionService` layered on top of the vault index.
- Introduce a `StartupSyncService` that reconciles on-disk note timestamps and index state on launch before the frontend is hydrated.
- Expose a single `GetInitialState` command that returns the initial tree, last active note metadata, and any startup-sync results needed by the frontend store.
- Route bulk rename, move, backlink, and reindex work through a Rust-side `TaskQueue` so long-running jobs can be serialized and reported without freezing the UI.

## Consequences

- The Rust core becomes the canonical owner of vault indexing, search, and link resolution logic.
- Frontend state hydration is simpler and should require fewer round trips during launch.
- Startup time includes a reconciliation pass, which adds some work up front but prevents stale index state after the app was previously closed.
- Bulk operations become easier to monitor and cancel, but the command layer now needs job status reporting in addition to direct request-response commands.
