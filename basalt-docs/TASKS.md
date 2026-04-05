# TASK.md — Obsidian Companion Editor

## Confirmed Facts
- Personal markdown editor that reads/writes directly to an existing Obsidian vault on disk
- Desktop app built with Tauri
- React + TypeScript frontend
- WYSIWYG editor (Milkdown or TipTap as base)
- Tree panel mirrors folder structure on disk (folder = parent, subfolder = child)
- Frontmatter fields: `parent`, `sibling`, `alias` — auto-synced with folder structure
- Moving/renaming a note auto-updates all backlinks and frontmatter across the vault (P1)
- Dataview-style live query execution is P2
- Single user, no auth required

## Assumptions Made
- Tauri (not Electron) for the desktop shell
- Milkdown or TipTap chosen as WYSIWYG base (to be finalized during implementation)
- Frontmatter is auto-generated and kept in sync on create/move/rename — not manually maintained
- Tree panel supports: create, rename, move, delete on notes and folders
- `alias` is set manually by the user at note creation time
- No cloud sync or multi-device support
- Dataview blocks render as a styled read-only placeholder in v1
- No theming system in v1 — single clean default UI

---

## Phase 1: Foundation

### Project Scaffold

- [x] **Scaffold Tauri + React + TypeScript project**
  Area: infra
  Priority: P0
  Effort: S
  Blocks: everything

- [x] **Configure Tauri file system permissions for vault read/write**
  Description: Initial app-level permissions and plugin capabilities are configured; vault-root-scoped file permissions still need to be tightened when the repository layer lands
  Area: infra
  Priority: P0
  Effort: S
  Blocks: File System Layer

- [x] **Build vault root selector on first launch**
  Description: Prompt user to pick their Obsidian vault folder; persist the path in Tauri store
  Area: frontend
  Priority: P0
  Effort: S

---

## Phase 2: File System and Repository Layer

### Vault I/O

- [x] **Build persistent local metadata store**
  Description: A SQLite-backed metadata store now persists vault entry paths, mtimes, content hashes, last-indexed timestamps, and placeholder graph/search revision bookkeeping under the app data directory
  Area: backend
  Priority: P0
  Effort: M
  Blocks: Startup Sync Service, Search Index Service, Link Resolution Service

- [x] **Build VaultRepository**
  Description: Initial read-side repository access is implemented for scoped vault traversal and note reads; write, move, and delete operations still need follow-up commands
  Area: backend
  Priority: P0
  Effort: M
  Blocks: Document Parser, Refactor Service, Startup Sync Service

- [x] **Build Rust/Tauri command: list directory tree**
  Description: Recursively list folders and `.md` files from vault root; return as a JSON tree
  Area: backend
  Priority: P0
  Effort: M
  Blocks: Tree Panel

- [x] **Build Rust/Tauri command: get initial state**
  Description: Return the initial tree, active note metadata, and startup sync summary in one payload so the frontend store can hydrate in a single call
  Area: backend
  Priority: P0
  Effort: M
  Blocks: App Shell, Tree Panel, Editor

- [x] **Build Rust/Tauri command: read note file**
  Description: Read raw markdown content of a given file path
  Area: backend
  Priority: P0
  Effort: S
  Blocks: Editor

- [x] **Build Rust/Tauri command: write note file**
  Description: Write updated markdown content back to disk atomically
  Area: backend
  Priority: P0
  Effort: S
  Blocks: Editor

- [x] **Build Rust/Tauri command: create note**
  Description: Create a new `.md` file at a given path with initial frontmatter containing `alias` and parent linkage derived from the target folder
  Area: backend
  Priority: P0
  Effort: S
  Blocks: Auto-Frontmatter Sync

- [x] **Build Rust/Tauri command: create folder**
  Area: backend
  Priority: P0
  Effort: S

- [x] **Build Rust/Tauri command: rename file or folder**
  Description: Raw vault-scoped rename is implemented; backlink and frontmatter refactors remain blocked on the later refactoring engine
  Area: backend
  Priority: P0
  Effort: S
  Blocks: Backlink Refactoring Engine

- [x] **Build Rust/Tauri command: move file or folder**
  Description: Raw vault-scoped move is implemented with basic safety checks; backlink and frontmatter refactors remain blocked on the later refactoring engine
  Area: backend
  Priority: P0
  Effort: M
  Blocks: Backlink Refactoring Engine

- [x] **Build Rust/Tauri command: delete file or folder**
  Area: backend
  Priority: P1
  Effort: S

- [x] **Set up file system watcher for external vault changes**
  Description: A single-vault runtime watcher now monitors the selected vault, emits batched file-system events through `vault://fs-event`, and is started/stopped from the frontend with the active vault
  Area: backend
  Priority: P1
  Effort: M

- [x] **Build startup sync service**
  Description: Launch now compares current markdown note mtimes and hashes against the persisted metadata snapshot and reports unchanged, reindex, and conflict-risk counts through `get initial state`
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Get Initial State, Vault-wide Note Index

- [x] **Build progressive loading coordinator**
  Description: Startup now returns a shell-ready hydration immediately with active note data and a shallow tree, then emits a background hydration event with the full workspace tree when startup hydration completes
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Get Initial State, Search Service, Metadata Graph Service

---

## Phase 2.5: Parsing and Domain Extraction

### Document Understanding

- [x] **Build DocumentParser**
  Description: Parse markdown, frontmatter, wikilinks, headings, block references, embeds, attachment references, Obsidian comments, and Dataview blocks into normalized structural facts while preserving v1-compatible syntax regions
  Area: backend
  Priority: P0
  Effort: M
  Blocks: Metadata Graph Service, Search Service, Refactor Service

- [x] **Build SessionJournalService**
  Description: Unsaved note buffers are now checkpointed into backend sidecar draft files under the app data directory so later recovery flows have crash-safe state to inspect
  Area: backend
  Priority: P0
  Effort: M
  Blocks: Open Document Session, Sync Conflict Service

- [x] **Build draft recovery flow on launch**
  Description: Launch now surfaces recoverable drafts, shows a draft-vs-disk review preview, and lets the user explicitly restore a draft into the editor session or discard it
  Area: frontend
  Priority: P1
  Effort: M
  Blocks: Session Journal Service, Open Document Session, Conflict Review Panel

---

## Phase 3: Tree Panel

### Navigation

- [x] **Build collapsible file tree component**
  Description: Renders folder/note hierarchy from the directory tree and supports expand/collapse
  Area: frontend
  Priority: P0
  Effort: M
  Blocks: all navigation

- [x] **Highlight active note in tree**
  Area: frontend
  Priority: P0
  Effort: S

- [x] **Add context menu to tree nodes**
  Description: Basic add-child actions are now available from the tree UI; richer right-click context menu behavior for rename/move/delete still needs a follow-up pass
  Area: frontend
  Priority: P1
  Effort: M

- [x] **Support drag-and-drop reordering/moving in tree**
  Description: Notes and folders can now be dragged onto folders or the root drop zone to trigger vault-scoped move operations from the tree
  Area: frontend
  Priority: P1
  Effort: L

- [x] **Add inline rename on double-click in tree**
  Description: Double-clicking a note or folder label now enters inline rename mode in the tree; Enter or blur commits and Escape cancels
  Area: frontend
  Priority: P1
  Effort: S

---

## Phase 4: Frontmatter Auto-Sync

### Note Metadata

- [x] **Auto-generate frontmatter on note creation**
  Description: New notes now start with generated frontmatter including `alias`, plus `parent` when created inside a folder
  Area: backend
  Priority: P0
  Effort: M
  Blocks: Backlink Refactoring Engine

- [x] **Parse and update `parent` frontmatter on note move**
  Description: Moving a markdown note now rewrites its own `parent` frontmatter to match the destination folder, removing the field when moved to vault root
  Area: backend
  Priority: P1
  Effort: M

- [x] **Support `sibling` frontmatter field**
  Description: The frontmatter UI now supports manual `sibling` edits and the editor renders a sibling chip that opens a matching note by title when one exists in the current tree
  Area: backend
  Priority: P1
  Effort: S

- [x] **Build FrontmatterMutationService**
  Description: Frontmatter creation and moved-note parent rewrites now flow through a dedicated backend mutation service; cross-note rename/refactor updates remain future work
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Refactor Service

- [x] **Support `alias` frontmatter field at creation time**
  Description: Note creation now prompts for an optional alias and writes it into the generated frontmatter block
  Area: frontend
  Priority: P1
  Effort: S

---

## Phase 5: Metadata Graph and Refactors

### Rename & Move Consistency

- [x] **Build MetadataGraphService**
  Description: Own canonical note identity, canonical path identity, alias lookup, heading/block resolution, and backlink graph derived from parsed documents
  Area: backend
  Priority: P1
  Effort: L
  Blocks: Link Resolution Service, Refactor Service, Search Service

- [x] **Build RefactorService**
  Description: A backend `RefactorService` now owns preview, rename, move, and delete workflow orchestration, including backlink rewrites, frontmatter mutation, metadata/search persistence updates, batched graph refresh scheduling, and workflow-domain event emission
  Area: backend
  Priority: P1
  Effort: L
  Blocks: Rename/Move Commands, Conflict Handling, Task Queue

- [x] **Add dry-run refactor preview mode**
  Description: Compute and present the affected notes/files list before multi-file rename or refactor workflows commit any disk writes
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Refactor Service, Conflict Review Panel

- [x] **Update all `[[wikilink]]` references on note rename**
  Description: When a note is renamed, scan all vault files and rewrite matching `[[old-name]]` → `[[new-name]]`
  Area: backend
  Priority: P1
  Effort: L

- [x] **Update all frontmatter `parent`/`sibling` references on rename or move**
  Description: Note renames now rewrite matching frontmatter wikilinks across the vault, and directory rename/move workflows now resync descendant notes' derived `parent` frontmatter to match the new folder structure
  Area: backend
  Priority: P1
  Effort: M

- [x] **Show confirmation dialog before rename/move listing affected files**
  Description: Rename and move actions now show a confirmation dialog that lists affected paths before running
  Area: frontend
  Priority: P1
  Effort: S

- [x] **Build Rust task queue for long-running vault jobs**
  Description: The backend now exposes a queue-backed job system with persisted job records, interactive vs background priority, cancellation requests, and status/error reporting, and routes workspace refresh, metadata graph rebuild, and queued refactor rename/move/delete workflows through it
  Area: backend
  Priority: P1
  Effort: L
  Blocks: Bulk Refactors

---

## Phase 5.5: Search and Link Resolution

### Discovery

- [x] **Build SearchService**
  Description: The backend now maintains an incremental persistent search document index for note titles, aliases, and content, updates it through create/save/rename/delete flows, and exposes a `search_notes` command for retrieval without owning link resolution
  Area: backend
  Priority: P1
  Effort: L
  Blocks: Search UI

- [x] **Add batched write-through graph and search updates**
  Description: Workflow mutations now persist note/search updates immediately and coalesce post-write graph refresh work through a debounced per-vault coordinator so save, create, rename, move, and delete flows do not trigger repeated eager rebuilds
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Search Service, Metadata Graph Service, Workflow Bridge

- [x] **Build Rust-side link resolution read model**
  Description: The backend now resolves note-side wikilinks, aliases, heading references, block references, embeds, sibling links, and attachment-style targets from the metadata graph snapshot and exposes them through a dedicated link-resolution command so the frontend no longer matches note structure directly from the tree
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Clickable Wikilinks, Backlink Refactoring Engine

- [x] **Build conflict detection and review flow**
  Description: Detect unsaved-local-vs-external file conflicts during startup sync and runtime watching, then surface them in a review panel before any overwrite occurs
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Startup Sync Service, Event Bridge

- [x] **Build unified event bridge contract**
  Description: Rust now emits typed domain events over a single `vault://domain-event` channel with stable `eventType`, `category`, `paths`, and `message` fields for watcher, sync, and workflow events
  Area: backend
  Priority: P1
  Effort: M
  Blocks: File Watcher, Task Queue, Get Initial State

---

## Phase 6: WYSIWYG Editor

### Core Editor

- [x] **Integrate Milkdown or TipTap as WYSIWYG editor**
  Description: TipTap now drives the default note body editor with preserved markdown round-tripping for headings, lists, blockquotes, fenced code blocks with language tags, standard links, wikilinks, wikilink heading/block references, embeds, and basic inline marks; rich-editor vault links route through the normal note-open path, raw markdown remains behind an explicit fallback toggle, and `dataview`/`dataviewjs` fenced blocks render through a dedicated rich-editor node view
  Area: frontend
  Priority: P0
  Effort: L
  Blocks: all editor features

- [x] **Wire editor to load note content from disk on selection**
  Area: frontend
  Priority: P0
  Effort: S

- [x] **Build OpenDocumentSession model**
  Description: The frontend editor now uses an explicit session model that owns the active note, current buffer, last known disk hash, save status, and conflict state
  Area: frontend
  Priority: P0
  Effort: M
  Blocks: Conflict Detection and Review Flow, Auto-Save

- [x] **Wire editor to auto-save on change (debounced)**
  Description: Raw markdown editing now saves through the write-note command roughly 500ms after the latest change; richer document-session durability still has follow-up tasks
  Area: frontend
  Priority: P0
  Effort: S

- [x] **Journal unsaved buffer changes during editing**
  Description: The frontend now debounces active note buffer checkpoints into SessionJournalService while edits are unsaved and clears the checkpoint after a successful save
  Area: frontend
  Priority: P0
  Effort: M
  Blocks: Session Journal Service, Open Document Session

- [x] **Hydrate frontend store from get initial state**
  Description: Initial hydration now loads tree state, active note metadata/content, recoverable drafts, and startup sync warnings from a single backend payload
  Area: frontend
  Priority: P0
  Effort: M
  Blocks: Get Initial State

- [x] **Support progressive hydration in frontend state**
  Description: The frontend now accepts shell-ready startup payloads, hydrates quick-open and the active note immediately, and promotes the workspace to full tree state when the background hydration event arrives
  Area: frontend
  Priority: P1
  Effort: M
  Blocks: Progressive Loading Coordinator, Get Initial State

- [x] **Add readiness-aware Suspense boundaries**
  Description: Tree, editor, inspector, and quick-open surfaces now sit behind readiness-tiered Suspense boundaries with fallbacks that reflect shell-ready vs workspace-ready hydration state
  Area: frontend
  Priority: P1
  Effort: M
  Blocks: Progressive Hydration in Frontend State

- [x] **Render `[[wikilink]]` as clickable links in editor**
  Description: The editor now extracts wiki-style links from the active note body and renders them as clickable navigation chips that open matching notes when they resolve in the current tree
  Area: frontend
  Priority: P1
  Effort: M

- [x] **Render frontmatter block in editor**
  Description: The editor now shows a collapsible key-value UI for `parent`, `sibling`, and `alias`, while preserving unknown frontmatter lines on save
  Area: frontend
  Priority: P1
  Effort: M

- [x] **Render Dataview code blocks as styled read-only placeholder**
  Description: Dataview and DataviewJS fenced blocks now surface a styled placeholder panel above the raw markdown editor so the future live-result area is visible without removing direct markdown editing
  Area: frontend
  Priority: P1
  Effort: S

---

## Phase 7: App Shell & UX

### Layout & Polish

- [x] **Design app shell layout**
  Description: The workspace now uses a three-region shell with a left tree sidebar, central editor surface, and right-side inspector for metadata, sibling navigation, recovery state, and conflict review
  Area: design
  Priority: P0
  Effort: S
  Blocks: Tree Panel, Editor

- [x] **Design conflict review panel**
  Description: Provide clear UI for stale/conflicting notes, including which source changed, what action is blocked, and how the user can review before proceeding
  Area: design
  Priority: P1
  Effort: S
  Blocks: Conflict Detection and Review Flow

- [x] **Show recovery and indexing status indicators**
  Description: The shell now surfaces recovered-draft counts, current save state, and whether the vault index/scan is catching up so background state is visible during editing
  Area: frontend
  Priority: P1
  Effort: S
  Blocks: Draft Recovery Flow on Launch, Progressive Hydration in Frontend State

- [x] **Design refactor preview panel**
  Description: Inspector now includes a refactor preview card placeholder for dry-run impacts before disk writes, including touched notes, rewritten links, and blocked conflicts
  Area: design
  Priority: P1
  Effort: S
  Blocks: Dry-Run Refactor Preview Mode

- [x] **Virtualize tree and search result rendering**
  Description: Tree and quick-open result lists now render inside scroll viewports and use browser-native virtualization via `content-visibility` and intrinsic sizing so large lists do not force eager WebView painting
  Area: frontend
  Priority: P1
  Effort: M
  Blocks: Tree Panel, Search UI

- [x] **Add structured logging and debug diagnostics**
  Description: Backend workflow commands now emit structured timing logs, and a debug diagnostics command exposes watcher state plus metadata/index counts and storage paths for sync/index debugging
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Startup Sync Service, Search Index Service, Task Queue

- [x] **Move indexing and rebuild work onto worker threads**
  Description: Workspace refresh now spawns a background hydrate job and notifies the UI via hydration events so indexing and consistency checks do not block the Tauri UI thread
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Progressive Loading Coordinator, Search Service, Metadata Graph Service

- [x] **Add quick-open path that bypasses full tree readiness**
  Description: Quick-open now hydrates from the backend note metadata index and can search/open notes without depending on the rendered tree as its only source
  Area: frontend
  Priority: P1
  Effort: M
  Blocks: Progressive Loading Coordinator, Search UI

- [x] **Define coarse-grained workflow commands in the Tauri bridge**
  Description: The bridge now exposes coarse-grained startup hydration, open-note, and save-note workflows so the frontend no longer chains low-level startup/read/write RPCs directly; rename-with-refactor remains blocked on the later RefactorService
  Area: backend
  Priority: P1
  Effort: M
  Blocks: Refactor Service, Open Document Session, Get Initial State

- [x] **Add keyboard shortcut: new note (Cmd/Ctrl+N)**
  Description: A global shortcut now opens the new-note flow and defaults the note location to the current note's folder when one is open
  Area: frontend
  Priority: P1
  Effort: S

- [x] **Add keyboard shortcut: quick open note (Cmd/Ctrl+P)**
  Description: A frontend quick-open overlay now searches current tree note titles and paths and opens the selected note from the keyboard
  Area: frontend
  Priority: P1
  Effort: M

- [x] **Show sibling notes as navigation chips near note title**
  Description: If `sibling` is set in frontmatter, the editor now renders a clickable sibling chip near the note title when a matching note exists in the current tree
  Area: frontend
  Priority: P1
  Effort: S

- [x] **Show breadcrumb trail reflecting folder path**
  Description: The editor header now shows the active note path as a breadcrumb trail, e.g. `protocol › transmission control › window size`
  Area: frontend
  Priority: P1
  Effort: S

---

## Phase 8: P2 — Live Dataview Queries

### Query Engine

- [x] **Build note metadata index with frontmatter fields**
  Description: The local metadata store now persists indexed note title plus parsed `alias`, `parent`, and `sibling` fields for each note row, and exposes a backend read command for later query features
  Area: backend
  Priority: P2
  Effort: L

- [x] **Implement `LIST FROM [[]] WHERE parent = this.file.link` query**
  Description: Basalt now recognizes this exact Dataview query shape, executes it against the indexed note metadata store, and renders matching child notes as a live linked list in the editor
  Area: frontend
  Priority: P2
  Effort: L

- [x] **Support additional Dataview query patterns incrementally**
  Description: Initial incremental expansion now supports exact metadata-backed query shapes for `parent = this.file.link`, `sibling = this.file.link`, and `alias = this.file.name`, while leaving unsupported Dataview blocks in placeholder mode
  Area: backend
  Priority: P2
  Effort: L
