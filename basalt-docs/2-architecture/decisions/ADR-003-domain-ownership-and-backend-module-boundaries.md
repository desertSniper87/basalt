# ADR-003 Domain Ownership and Backend Module Boundaries

**Status**: Accepted

## Context

The earlier architecture diagrams used broad service names such as `Vault Core Services`, `VaultIndex`, and `LinkResolutionService`. That direction is workable, but the boundaries are too soft:

1. Raw file access, parsing, graph maintenance, and mutation/refactor work are distinct responsibilities and should not collapse into one backend module.
2. Search retrieval, structural link resolution, and persistent metadata snapshots must not become three overlapping indexes with unclear ownership.
3. Rename and delete are not ordinary writes; they affect graph structure, link resolution, UI selection, cached state, and potential conflicts.
4. The editor cannot be treated as implicitly in sync with disk. Dirty buffer state and last-known disk revision must be first-class concepts.
5. The Tauri bridge should expose coarse-grained workflow commands and domain events instead of encouraging the frontend to orchestrate many small CRUD calls.

```mermaid
flowchart LR
  Disk["Vault on Disk"] --> Repo["VaultRepository"]
  Repo --> Parser["DocumentParser"]
  Parser --> Graph["MetadataGraphService"]
  Graph --> Search["SearchService"]
  Graph --> Resolve["Link resolution read model"]
  UI["OpenDocumentSession + UI"] --> Writes["RefactorService / write workflows"]
  Writes --> Repo
  Writes --> Graph
  Graph --> Events["Typed domain events"]
  Events --> UI
  Disk --> Sync["SyncConflictService"]
  UI --> Sync
```

## Decision

- Split the backend into six primary modules:
  - `VaultRepository`: authoritative raw file and folder access scoped to the selected vault root;
  - `DocumentParser`: markdown and frontmatter parsing plus extracted structural facts;
  - `MetadataGraphService`: canonical note identity, path identity, frontmatter schema interpretation, structural link graph, and read models for link target resolution;
  - `SearchService`: retrieval-focused full-text index derived from parsed documents and metadata graph updates;
  - `RefactorService`: rename, move, delete, backlink rewrite, and coordinated mutation workflows;
  - `SyncConflictService`: startup/runtime reconciliation against metadata snapshots, editor sessions, and on-disk state.
- Treat the local SQLite metadata store as a disposable but rebuildable cache and snapshot database, not the user-facing source of truth. Disk remains authoritative for persisted notes; in-memory editor sessions are authoritative for unsaved edits.
- Make `MetadataGraphService` the single owner of structural resolution:
  - canonical note identity
  - canonical path identity
  - alias lookup
  - heading and block target lookup
  - backlink graph
- Restrict `SearchService` to retrieval concerns only: tokenization, ranking, and result retrieval. It may consume graph metadata, but it does not own structural resolution.
- Introduce `OpenDocumentSession` in the frontend domain model with explicit fields for current buffer, dirty state, last known disk hash, and conflict state.
- Treat rename and delete as first-class workflow commands handled by `RefactorService`, with downstream graph/search/event propagation coordinated inside the backend rather than manually sequenced by the frontend.
- Standardize typed domain events. Minimum event set for v1:
  - `NoteCreated`
  - `NoteUpdated`
  - `NoteDeleted`
  - `NoteRenamed`
  - `FrontmatterChanged`
  - `LinksChanged`
  - `IndexRefreshRequested`
  - `IndexRefreshCompleted`
  - `ConflictDetected`
  - `JobCancelled`

## Consequences

- The diagrams and implementation can now distinguish read models from write workflows instead of hiding both behind a generic core-services box.
- Structural correctness depends on one graph owner, which reduces drift between alias lookup, backlink repair, and target resolution.
- Search remains replaceable because it is downstream from parsed/graph data rather than a second structural authority.
- The frontend needs an explicit editor-session state model, but conflict handling and dirty-buffer reasoning become much clearer.
- The command bridge becomes thinner and more workflow-oriented, which reduces RPC chatter and avoids partial frontend orchestration of critical note mutations.
