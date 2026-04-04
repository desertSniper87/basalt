use notify::{
  event::{CreateKind, ModifyKind, RemoveKind, RenameMode},
  EventKind, RecommendedWatcher, RecursiveMode, Watcher,
};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::{
  collections::{HashMap, HashSet},
  fs,
  io::Write,
  path::{Component, Path, PathBuf},
  sync::{Arc, Mutex},
  time::{Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Emitter, Manager, State};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TreeNode {
  name: String,
  path: String,
  kind: TreeNodeKind,
  children: Vec<TreeNode>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "lowercase")]
enum TreeNodeKind {
  Directory,
  Note,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct InitialState {
  vault_root: String,
  tree: Vec<TreeNode>,
  active_note_path: Option<String>,
  active_note: Option<NoteDocument>,
  recoverable_drafts: Vec<RecoverableDraft>,
  startup_sync_summary: StartupSyncSummary,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteDocument {
  path: String,
  title: String,
  content: String,
  disk_hash: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreatedPath {
  path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeletedPath {
  deleted_path: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WriteNotePayload {
  note_path: String,
  content: String,
  expected_hash: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateEntryPayload {
  parent_path: String,
  name: String,
  alias: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameEntryPayload {
  path: String,
  new_name: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveEntryPayload {
  path: String,
  target_parent_path: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteEntryPayload {
  path: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct JournalDraftPayload {
  note_path: String,
  content: String,
  disk_hash: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataviewQueryPayload {
  note_path: String,
  query: String,
}

#[derive(Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct JournalDraftRecord {
  vault_root: String,
  note_path: String,
  content: String,
  disk_hash: String,
  updated_at_ms: u128,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoverableDraft {
  note_path: String,
  content: String,
  draft_disk_hash: String,
  current_disk_hash: Option<String>,
  current_content: Option<String>,
  updated_at_ms: u128,
  note_exists: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupSyncSummary {
  unchanged_count: usize,
  reindex_count: usize,
  conflict_count: usize,
  conflict_paths: Vec<String>,
}

struct MetadataEntrySnapshot {
  relative_path: String,
  kind: String,
  mtime_ms: Option<i64>,
  content_hash: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteMetadataIndexEntry {
  path: String,
  title: String,
  alias: Option<String>,
  parent: Option<String>,
  sibling: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResultEntry {
  path: String,
  title: String,
  alias: Option<String>,
  snippet: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchNotesPayload {
  query: String,
  limit: Option<usize>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedLinkTarget {
  raw: String,
  display: String,
  resolved_path: Option<String>,
  resolved_heading: Option<String>,
  resolved_block_ref: Option<String>,
  is_attachment: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteLinkResolution {
  sibling: Option<ResolvedLinkTarget>,
  wikilinks: Vec<ResolvedLinkTarget>,
  embeds: Vec<ResolvedLinkTarget>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DataviewQueryResult {
  supported: bool,
  notes: Vec<NoteMetadataIndexEntry>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupHydration {
  initial_state: InitialState,
  note_metadata_index: Vec<NoteMetadataIndexEntry>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveNoteWorkflowResult {
  note: NoteDocument,
  note_metadata_index: Vec<NoteMetadataIndexEntry>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressiveHydration {
  readiness_tier: String,
  hydration: StartupHydration,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DebugDiagnostics {
  watcher_active: bool,
  metadata_entry_count: usize,
  metadata_note_count: usize,
  metadata_directory_count: usize,
  indexed_note_count: usize,
  recoverable_draft_count: usize,
  app_data_dir: String,
  metadata_store_path: String,
}

enum SupportedDataviewQuery {
  ParentThisFileLink,
  SiblingThisFileLink,
  AliasThisFileName,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DomainEvent {
  event_type: String,
  category: String,
  paths: Vec<String>,
  message: Option<String>,
}

struct WatchedVault {
  watcher: RecommendedWatcher,
}

struct WatcherState {
  current: Mutex<Option<WatchedVault>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GraphNote {
  path: String,
  title: String,
  alias: Option<String>,
  parent: Option<String>,
  sibling: Option<String>,
  wikilinks: Vec<String>,
  embeds: Vec<String>,
  attachments: Vec<String>,
  headings: Vec<String>,
  block_refs: Vec<String>,
  comments: Vec<String>,
  dataview_blocks: Vec<String>,
}

#[derive(Default)]
struct MetadataGraphSnapshot {
  notes: Vec<GraphNote>,
  backlinks: HashMap<String, Vec<String>>,
  attachment_paths: HashMap<String, String>,
  refreshed_at_ms: i64,
}

#[derive(Default)]
struct MetadataGraphState {
  snapshot: Mutex<MetadataGraphSnapshot>,
}

#[derive(Default)]
struct RefreshCoordinatorState {
  generations: Arc<Mutex<HashMap<String, u64>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
enum VaultJobKind {
  WorkspaceRefresh,
  MetadataGraphRefresh,
  RefactorRename,
  RefactorMove,
  RefactorDelete,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
enum VaultJobPriority {
  Interactive,
  Background,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
enum VaultJobStatus {
  Queued,
  Running,
  Completed,
  Failed,
  Cancelled,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VaultJobRecord {
  id: u64,
  kind: VaultJobKind,
  priority: VaultJobPriority,
  vault_root: String,
  status: VaultJobStatus,
  cancellation_requested: bool,
  created_at_ms: i64,
  started_at_ms: Option<i64>,
  finished_at_ms: Option<i64>,
  message: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VaultJobQueueStatus {
  jobs: Vec<VaultJobRecord>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CancelVaultJobPayload {
  job_id: u64,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnqueueRefactorJobPayload {
  kind: String,
  path: String,
  target_name: Option<String>,
  target_parent_path: Option<String>,
  priority: Option<String>,
}

#[derive(Default)]
struct JobQueueState {
  next_id: Arc<Mutex<u64>>,
  jobs: Arc<Mutex<Vec<VaultJobRecord>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataGraphSummary {
  note_count: usize,
  link_count: usize,
  backlink_count: usize,
  refreshed_at_ms: i64,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefactorPreviewPayload {
  kind: String,
  path: String,
  target_name: Option<String>,
  target_parent_path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefactorPreviewItem {
  path: String,
  action: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefactorPreview {
  title: String,
  summary: String,
  items: Vec<RefactorPreviewItem>,
}

struct FrontmatterMutationService<'a> {
  root: &'a Path,
}

struct RefactorService<'a> {
  app: &'a tauri::AppHandle,
  root: &'a Path,
  frontmatter: FrontmatterMutationService<'a>,
  job_id: Option<u64>,
}

struct MetadataStore<'a> {
  app: &'a tauri::AppHandle,
}

impl<'a> FrontmatterMutationService<'a> {
  fn new(root: &'a Path) -> Self {
    Self { root }
  }

  fn create_note_content(&self, parent_dir: &Path, alias: &str) -> String {
    let alias_line = format!("alias: {}", yaml_string(alias.trim()));

    if parent_dir == self.root {
      return format!("---\n{}\n---\n\n", alias_line);
    }

    let parent_name = parent_dir
      .file_name()
      .and_then(|name| name.to_str())
      .unwrap_or("parent");

    format!(
      "---\nparent: {}\n{}\n---\n\n",
      yaml_string(&format!("[[{}]]", parent_name)),
      alias_line
    )
  }

  fn rewrite_note_parent(&self, note_path: &Path, target_parent: &Path) -> Result<bool, String> {
    let content = fs::read_to_string(note_path).map_err(|error| error.to_string())?;
    let (frontmatter, body) = split_frontmatter(&content);
    let mut lines = frontmatter.unwrap_or_default();
    let next_parent = self.desired_parent_value(target_parent);

    upsert_frontmatter_field(&mut lines, "parent", next_parent.as_deref());

    let next_content = if lines.is_empty() {
      body
    } else {
      format!("---\n{}\n---\n{}", lines.join("\n"), body)
    };

    if next_content == content {
      return Ok(false);
    }

    write_atomic_file(note_path, &next_content)?;
    Ok(true)
  }

  fn rewrite_note_parent_from_containing_folder(&self, note_path: &Path) -> Result<bool, String> {
    let target_parent = note_path
      .parent()
      .ok_or_else(|| "Unable to resolve the note parent directory.".to_string())?;
    self.rewrite_note_parent(note_path, target_parent)
  }

  fn rewrite_directory_descendant_parents(
    &self,
    directory_path: &Path,
  ) -> Result<Vec<PathBuf>, String> {
    let mut rewritten_paths = Vec::new();

    for note_path in collect_markdown_descendants(directory_path)? {
      if self.rewrite_note_parent_from_containing_folder(&note_path)? {
        rewritten_paths.push(note_path);
      }
    }

    Ok(rewritten_paths)
  }

  fn desired_parent_value(&self, parent_dir: &Path) -> Option<String> {
    if parent_dir == self.root {
      return None;
    }

    let parent_name = parent_dir
      .file_name()
      .and_then(|name| name.to_str())
      .unwrap_or("parent");

    Some(format!("[[{}]]", parent_name))
  }
}

impl<'a> RefactorService<'a> {
  fn new(app: &'a tauri::AppHandle, root: &'a Path) -> Self {
    Self {
      app,
      root,
      frontmatter: FrontmatterMutationService::new(root),
      job_id: None,
    }
  }

  fn with_job_id(mut self, job_id: u64) -> Self {
    self.job_id = Some(job_id);
    self
  }

  fn ensure_not_cancelled(&self) -> Result<(), String> {
    if let Some(job_id) = self.job_id {
      if is_job_cancelled(self.app, job_id) {
        return Err("Job cancelled.".into());
      }
    }
    Ok(())
  }

  fn preview(&self, payload: RefactorPreviewPayload) -> Result<RefactorPreview, String> {
    build_refactor_preview(self.app, self.root, payload)
  }

  fn rename_entry(&self, payload: RenameEntryPayload) -> Result<CreatedPath, String> {
    self.ensure_not_cancelled()?;
    let current_path = resolve_existing_path(self.root, &payload.path)?;

    if current_path == self.root {
      return Err("The vault root cannot be renamed.".into());
    }

    let parent = current_path
      .parent()
      .ok_or_else(|| "Unable to resolve the parent directory.".to_string())?;
    let entry_name = normalize_note_name_for_target(
      &current_path,
      validate_entry_name(&payload.new_name)?,
    );
    let old_title = if current_path.is_file() && is_markdown_file(&current_path) {
      Some(note_title_from_path(&current_path))
    } else {
      None
    };
    let new_title = if current_path.is_file() && is_markdown_file(&current_path) {
      Some(entry_name.trim_end_matches(".md").to_string())
    } else {
      None
    };
    let target_path = parent.join(entry_name);

    if target_path.exists() {
      return Err("A file or folder with that name already exists.".into());
    }

    let old_relative_path = relative_vault_path(self.root, &current_path)?;
    fs::rename(&current_path, &target_path).map_err(|error| error.to_string())?;

    if target_path.is_dir() {
      self.frontmatter.rewrite_directory_descendant_parents(&target_path)?;
      self.ensure_not_cancelled()?;
    }

    let new_relative_path = relative_vault_path(self.root, &target_path)?;
    MetadataStore::new(self.app).rename_entry(self.root, &old_relative_path, &new_relative_path)?;
    emit_domain_event(
      self.app,
      "NoteRenamed",
      "workflow",
      vec![old_relative_path, new_relative_path.clone()],
      Some("Entry renamed.".into()),
    );
    schedule_batched_refresh(
      self.app,
      self.root,
      vec![new_relative_path.clone()],
      "Batched write-through refresh settled after rename.",
    );

    if let (Some(old_title), Some(new_title)) = (old_title, new_title) {
      if old_title != new_title {
        let entries = MetadataStore::new(self.app).list_note_metadata_index(self.root)?;
        for entry in entries {
          self.ensure_not_cancelled()?;
          if entry.path == new_relative_path {
            continue;
          }
          let note_path = resolve_note_path(self.root, &entry.path)?;
          let content = fs::read_to_string(&note_path).map_err(|error| error.to_string())?;
          if let Some(updated) = rewrite_wikilink_targets(&content, &old_title, &new_title) {
            write_atomic_file(&note_path, &updated)?;
            MetadataStore::new(self.app).upsert_note(self.root, &note_path)?;
          }
        }
      }
    }

    Ok(CreatedPath {
      path: new_relative_path,
    })
  }

  fn move_entry(&self, payload: MoveEntryPayload) -> Result<CreatedPath, String> {
    self.ensure_not_cancelled()?;
    let current_path = resolve_existing_path(self.root, &payload.path)?;

    if current_path == self.root {
      return Err("The vault root cannot be moved.".into());
    }

    let target_parent = resolve_directory_path(self.root, &payload.target_parent_path)?;

    if current_path.is_dir() && target_parent.starts_with(&current_path) {
      return Err("A folder cannot be moved into itself or its descendants.".into());
    }

    let file_name = current_path
      .file_name()
      .ok_or_else(|| "Unable to resolve the current entry name.".to_string())?;
    let target_path = target_parent.join(file_name);

    if target_path.exists() {
      return Err("A file or folder already exists at the target location.".into());
    }

    let old_relative_path = relative_vault_path(self.root, &current_path)?;
    fs::rename(&current_path, &target_path).map_err(|error| error.to_string())?;

    if target_path.is_file() && is_markdown_file(&target_path) {
      self.frontmatter.rewrite_note_parent(&target_path, &target_parent)?;
    } else if target_path.is_dir() {
      self.frontmatter.rewrite_directory_descendant_parents(&target_path)?;
      self.ensure_not_cancelled()?;
    }

    let new_relative_path = relative_vault_path(self.root, &target_path)?;
    MetadataStore::new(self.app).rename_entry(self.root, &old_relative_path, &new_relative_path)?;
    emit_domain_event(
      self.app,
      "NoteRenamed",
      "workflow",
      vec![old_relative_path, new_relative_path.clone()],
      Some("Entry moved.".into()),
    );
    schedule_batched_refresh(
      self.app,
      self.root,
      vec![new_relative_path.clone()],
      "Batched write-through refresh settled after move.",
    );

    Ok(CreatedPath {
      path: new_relative_path,
    })
  }

  fn delete_entry(&self, payload: DeleteEntryPayload) -> Result<DeletedPath, String> {
    self.ensure_not_cancelled()?;
    let current_path = resolve_existing_path(self.root, &payload.path)?;

    if current_path == self.root {
      return Err("The vault root cannot be deleted.".into());
    }

    let deleted_path = relative_vault_path(self.root, &current_path)?;

    if current_path.is_dir() {
      fs::remove_dir_all(&current_path).map_err(|error| error.to_string())?;
    } else {
      fs::remove_file(&current_path).map_err(|error| error.to_string())?;
    }

    MetadataStore::new(self.app).remove_entry(self.root, &deleted_path)?;
    emit_domain_event(
      self.app,
      "NoteDeleted",
      "workflow",
      vec![deleted_path.clone()],
      Some("Entry deleted.".into()),
    );
    schedule_batched_refresh(
      self.app,
      self.root,
      vec![deleted_path.clone()],
      "Batched write-through refresh settled after delete.",
    );

    Ok(DeletedPath { deleted_path })
  }
}

impl<'a> MetadataStore<'a> {
  fn new(app: &'a tauri::AppHandle) -> Self {
    Self { app }
  }

  fn db_path(&self) -> Result<PathBuf, String> {
    let app_data_dir = self
      .app
      .path()
      .app_data_dir()
      .map_err(|error| error.to_string())?;
    fs::create_dir_all(&app_data_dir).map_err(|error| error.to_string())?;
    Ok(app_data_dir.join("metadata-store.sqlite3"))
  }

  fn count_entries(&self, vault_root: &Path) -> Result<(usize, usize, usize), String> {
    let connection = self.connection()?;
    let mut statement = connection
      .prepare(
        "
        SELECT
          COUNT(*) as total_count,
          SUM(CASE WHEN kind = 'note' THEN 1 ELSE 0 END) as note_count,
          SUM(CASE WHEN kind = 'directory' THEN 1 ELSE 0 END) as directory_count
        FROM vault_entries
        WHERE vault_root = ?1
        ",
      )
      .map_err(|error| error.to_string())?;

    let result = statement
      .query_row(params![vault_root.to_string_lossy().to_string()], |row| {
        Ok((
          row.get::<_, i64>(0)? as usize,
          row.get::<_, Option<i64>>(1)?.unwrap_or(0) as usize,
          row.get::<_, Option<i64>>(2)?.unwrap_or(0) as usize,
        ))
      })
      .map_err(|error| error.to_string())?;

    Ok(result)
  }

  fn connection(&self) -> Result<Connection, String> {
    let db_path = self.db_path()?;
    let connection = Connection::open(db_path).map_err(|error| error.to_string())?;
    self.initialize(&connection)?;
    Ok(connection)
  }

  fn initialize(&self, connection: &Connection) -> Result<(), String> {
    connection
      .execute_batch(
        "
        CREATE TABLE IF NOT EXISTS vault_entries (
          vault_root TEXT NOT NULL,
          relative_path TEXT NOT NULL,
          kind TEXT NOT NULL,
          mtime_ms INTEGER,
          content_hash TEXT,
          title TEXT,
          alias TEXT,
          parent_link TEXT,
          sibling_link TEXT,
          last_indexed_ms INTEGER NOT NULL,
          graph_revision INTEGER NOT NULL DEFAULT 0,
          search_revision INTEGER NOT NULL DEFAULT 0,
          PRIMARY KEY (vault_root, relative_path)
        );

        CREATE TABLE IF NOT EXISTS search_documents (
          vault_root TEXT NOT NULL,
          relative_path TEXT NOT NULL,
          title TEXT NOT NULL,
          alias TEXT,
          content TEXT NOT NULL,
          updated_at_ms INTEGER NOT NULL,
          PRIMARY KEY (vault_root, relative_path)
        );

        CREATE INDEX IF NOT EXISTS idx_search_documents_vault_root
          ON search_documents (vault_root);
        ",
      )
      .map_err(|error| error.to_string())?;

    Self::ensure_column(connection, "vault_entries", "title", "TEXT")?;
    Self::ensure_column(connection, "vault_entries", "alias", "TEXT")?;
    Self::ensure_column(connection, "vault_entries", "parent_link", "TEXT")?;
    Self::ensure_column(connection, "vault_entries", "sibling_link", "TEXT")
  }

  fn ensure_column(
    connection: &Connection,
    table: &str,
    column: &str,
    column_type: &str,
  ) -> Result<(), String> {
    let pragma = format!("PRAGMA table_info({})", table);
    let mut statement = connection
      .prepare(&pragma)
      .map_err(|error| error.to_string())?;
    let rows = statement
      .query_map([], |row| row.get::<_, String>(1))
      .map_err(|error| error.to_string())?;

    for row in rows {
      if row.map_err(|error| error.to_string())? == column {
        return Ok(());
      }
    }

    connection
      .execute(
        &format!(
          "ALTER TABLE {} ADD COLUMN {} {}",
          table, column, column_type
        ),
        [],
      )
      .map_err(|error| error.to_string())?;
    Ok(())
  }

  fn current_time_ms() -> Result<i64, String> {
    Ok(
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis() as i64,
    )
  }

  fn file_mtime_ms(path: &Path) -> Result<i64, String> {
    let modified = fs::metadata(path)
      .map_err(|error| error.to_string())?
      .modified()
      .map_err(|error| error.to_string())?;
    Ok(
      modified
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis() as i64,
    )
  }

  fn upsert_directory(
    &self,
    vault_root: &Path,
    relative_path: &str,
  ) -> Result<(), String> {
    let connection = self.connection()?;
    let last_indexed_ms = Self::current_time_ms()?;
    connection
      .execute(
        "
        INSERT INTO vault_entries (
          vault_root, relative_path, kind, mtime_ms, content_hash, title, alias, parent_link, sibling_link, last_indexed_ms
        ) VALUES (?1, ?2, 'directory', NULL, NULL, NULL, NULL, NULL, NULL, ?3)
        ON CONFLICT(vault_root, relative_path) DO UPDATE SET
          kind = excluded.kind,
          mtime_ms = excluded.mtime_ms,
          content_hash = excluded.content_hash,
          title = excluded.title,
          alias = excluded.alias,
          parent_link = excluded.parent_link,
          sibling_link = excluded.sibling_link,
          last_indexed_ms = excluded.last_indexed_ms
        ",
        params![vault_root.to_string_lossy().to_string(), relative_path, last_indexed_ms],
      )
      .map_err(|error| error.to_string())?;
    Ok(())
  }

  fn upsert_note(&self, vault_root: &Path, note_path: &Path) -> Result<(), String> {
    let connection = self.connection()?;
    let relative_path = relative_vault_path(vault_root, note_path)?;
    let content = fs::read_to_string(note_path).map_err(|error| error.to_string())?;
    let content_hash = content_hash(&content);
    let indexed_frontmatter = extract_indexed_frontmatter(&content, note_path);
    let mtime_ms = Self::file_mtime_ms(note_path)?;
    let last_indexed_ms = Self::current_time_ms()?;

    connection
      .execute(
        "
        INSERT INTO vault_entries (
          vault_root, relative_path, kind, mtime_ms, content_hash, title, alias, parent_link, sibling_link, last_indexed_ms
        ) VALUES (?1, ?2, 'note', ?3, ?4, ?5, ?6, ?7, ?8, ?9)
        ON CONFLICT(vault_root, relative_path) DO UPDATE SET
          kind = excluded.kind,
          mtime_ms = excluded.mtime_ms,
          content_hash = excluded.content_hash,
          title = excluded.title,
          alias = excluded.alias,
          parent_link = excluded.parent_link,
          sibling_link = excluded.sibling_link,
          last_indexed_ms = excluded.last_indexed_ms
        ",
        params![
          vault_root.to_string_lossy().to_string(),
          relative_path,
          mtime_ms,
          content_hash,
          indexed_frontmatter.title,
          indexed_frontmatter.alias,
          indexed_frontmatter.parent,
          indexed_frontmatter.sibling,
          last_indexed_ms
        ],
      )
      .map_err(|error| error.to_string())?;

    connection
      .execute(
        "
        INSERT INTO search_documents (
          vault_root, relative_path, title, alias, content, updated_at_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
        ON CONFLICT(vault_root, relative_path) DO UPDATE SET
          title = excluded.title,
          alias = excluded.alias,
          content = excluded.content,
          updated_at_ms = excluded.updated_at_ms
        ",
        params![
          vault_root.to_string_lossy().to_string(),
          relative_path,
          indexed_frontmatter.title,
          indexed_frontmatter.alias,
          content,
          last_indexed_ms
        ],
      )
      .map_err(|error| error.to_string())?;
    Ok(())
  }

  fn remove_entry(&self, vault_root: &Path, relative_path: &str) -> Result<(), String> {
    let connection = self.connection()?;
    connection
      .execute(
        "
        DELETE FROM vault_entries
        WHERE vault_root = ?1
          AND (relative_path = ?2 OR relative_path LIKE ?3)
        ",
        params![
          vault_root.to_string_lossy().to_string(),
          relative_path,
          format!("{}/%", relative_path.trim_end_matches('/'))
        ],
      )
      .map_err(|error| error.to_string())?;
    connection
      .execute(
        "
        DELETE FROM search_documents
        WHERE vault_root = ?1
          AND (relative_path = ?2 OR relative_path LIKE ?3)
        ",
        params![
          vault_root.to_string_lossy().to_string(),
          relative_path,
          format!("{}/%", relative_path.trim_end_matches('/'))
        ],
      )
      .map_err(|error| error.to_string())?;
    Ok(())
  }

  fn search_notes(
    &self,
    vault_root: &Path,
    query: &str,
    limit: usize,
  ) -> Result<Vec<SearchResultEntry>, String> {
    let normalized_query = query.trim().to_lowercase();
    if normalized_query.is_empty() {
      return Ok(Vec::new());
    }

    let like_pattern = format!("%{}%", normalized_query);
    let connection = self.connection()?;
    let mut statement = connection
      .prepare(
        "
        SELECT relative_path, title, alias, content
        FROM search_documents
        WHERE vault_root = ?1
          AND (
            lower(title) LIKE ?2
            OR lower(COALESCE(alias, '')) LIKE ?2
            OR lower(content) LIKE ?2
          )
        ",
      )
      .map_err(|error| error.to_string())?;

    let rows = statement
      .query_map(
        params![vault_root.to_string_lossy().to_string(), like_pattern],
        |row| {
          Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
          ))
        },
      )
      .map_err(|error| error.to_string())?;

    let mut results = Vec::new();
    for row in rows {
      let (path, title, alias, content) = row.map_err(|error| error.to_string())?;
      let score = score_search_match(&title, alias.as_deref(), &content, &normalized_query);
      if score < 0 {
        continue;
      }
      results.push((score, SearchResultEntry {
        path,
        title,
        alias,
        snippet: build_search_snippet(&content, &normalized_query),
      }));
    }

    results.sort_by(|left, right| {
      right
        .0
        .cmp(&left.0)
        .then_with(|| left.1.title.to_lowercase().cmp(&right.1.title.to_lowercase()))
    });
    results.truncate(limit);

    Ok(results.into_iter().map(|(_, entry)| entry).collect())
  }

  fn rename_entry(
    &self,
    vault_root: &Path,
    old_relative_path: &str,
    new_relative_path: &str,
  ) -> Result<(), String> {
    self.remove_entry(vault_root, old_relative_path)?;
    let target_path = if new_relative_path == "/" {
      vault_root.to_path_buf()
    } else {
      let mut path = vault_root.to_path_buf();
      for segment in new_relative_path.trim_start_matches('/').split('/') {
        if !segment.is_empty() {
          path.push(segment);
        }
      }
      path
    };
    self.sync_path(vault_root, &target_path)
  }

  fn sync_path(&self, vault_root: &Path, path: &Path) -> Result<(), String> {
    let relative_path = relative_vault_path(vault_root, path)?;
    if path.is_dir() {
      self.upsert_directory(vault_root, &relative_path)?;
      for entry in fs::read_dir(path).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        self.sync_path(vault_root, &entry.path())?;
      }
      return Ok(());
    }

    if path.is_file() && is_markdown_file(path) {
      self.upsert_note(vault_root, path)?;
    }

    Ok(())
  }

  fn sync_vault_snapshot(&self, vault_root: &Path) -> Result<(), String> {
    let connection = self.connection()?;
    let mut seen_paths = Vec::new();

    self.sync_path_collect(vault_root, vault_root, &mut seen_paths)?;

    connection
      .execute(
        "DELETE FROM vault_entries WHERE vault_root = ?1",
        params![vault_root.to_string_lossy().to_string()],
      )
      .map_err(|error| error.to_string())?;

    for seen_path in seen_paths {
      let path = if seen_path == "/" {
        vault_root.to_path_buf()
      } else {
        let mut full_path = vault_root.to_path_buf();
        for segment in seen_path.trim_start_matches('/').split('/') {
          if !segment.is_empty() {
            full_path.push(segment);
          }
        }
        full_path
      };
      self.sync_path(vault_root, &path)?;
    }

    Ok(())
  }

  fn list_entries(
    &self,
    vault_root: &Path,
  ) -> Result<Vec<MetadataEntrySnapshot>, String> {
    let connection = self.connection()?;
    let mut statement = connection
      .prepare(
        "
        SELECT relative_path, kind, mtime_ms, content_hash
        FROM vault_entries
        WHERE vault_root = ?1
        ",
      )
      .map_err(|error| error.to_string())?;

    let rows = statement
      .query_map(
        params![vault_root.to_string_lossy().to_string()],
        |row| {
          Ok(MetadataEntrySnapshot {
            relative_path: row.get(0)?,
            kind: row.get(1)?,
            mtime_ms: row.get(2)?,
            content_hash: row.get(3)?,
          })
        },
      )
      .map_err(|error| error.to_string())?;

    let mut entries = Vec::new();
    for row in rows {
      entries.push(row.map_err(|error| error.to_string())?);
    }

    Ok(entries)
  }

  fn list_note_metadata_index(
    &self,
    vault_root: &Path,
  ) -> Result<Vec<NoteMetadataIndexEntry>, String> {
    let connection = self.connection()?;
    let mut statement = connection
      .prepare(
        "
        SELECT relative_path, COALESCE(title, ''), alias, parent_link, sibling_link
        FROM vault_entries
        WHERE vault_root = ?1
          AND kind = 'note'
        ORDER BY relative_path ASC
        ",
      )
      .map_err(|error| error.to_string())?;

    let rows = statement
      .query_map(
        params![vault_root.to_string_lossy().to_string()],
        |row| {
          Ok(NoteMetadataIndexEntry {
            path: row.get(0)?,
            title: row.get(1)?,
            alias: row.get(2)?,
            parent: row.get(3)?,
            sibling: row.get(4)?,
          })
        },
      )
      .map_err(|error| error.to_string())?;

    let mut entries = Vec::new();
    for row in rows {
      entries.push(row.map_err(|error| error.to_string())?);
    }

    Ok(entries)
  }

  fn sync_path_collect(
    &self,
    vault_root: &Path,
    path: &Path,
    seen_paths: &mut Vec<String>,
  ) -> Result<(), String> {
    let relative_path = relative_vault_path(vault_root, path)?;
    seen_paths.push(relative_path);

    if path.is_dir() {
      for entry in fs::read_dir(path).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let entry_path = entry.path();
        if entry_path.is_dir() || (entry_path.is_file() && is_markdown_file(&entry_path)) {
          self.sync_path_collect(vault_root, &entry_path, seen_paths)?;
        }
      }
    }

    Ok(())
  }
}

fn collect_markdown_notes(
  root: &Path,
  current_dir: &Path,
  notes: &mut Vec<PathBuf>,
) -> Result<(), String> {
  for entry in fs::read_dir(current_dir).map_err(|error| error.to_string())? {
    let entry = entry.map_err(|error| error.to_string())?;
    let path = entry.path();
    let metadata = entry.metadata().map_err(|error| error.to_string())?;

    if metadata.is_dir() {
      collect_markdown_notes(root, &path, notes)?;
      continue;
    }

    if metadata.is_file() && is_markdown_file(&path) {
      let resolved = fs::canonicalize(&path).map_err(|error| error.to_string())?;
      if resolved.starts_with(root) {
        notes.push(resolved);
      }
    }
  }

  Ok(())
}

fn watcher_event_kind_label(kind: &EventKind) -> &'static str {
  match kind {
    EventKind::Create(CreateKind::Any)
    | EventKind::Create(CreateKind::File)
    | EventKind::Create(CreateKind::Folder) => "created",
    EventKind::Modify(ModifyKind::Any)
    | EventKind::Modify(ModifyKind::Data(_))
    | EventKind::Modify(ModifyKind::Metadata(_))
    | EventKind::Modify(ModifyKind::Name(RenameMode::Any))
    | EventKind::Modify(ModifyKind::Name(RenameMode::Both))
    | EventKind::Modify(ModifyKind::Name(RenameMode::From))
    | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => "modified",
    EventKind::Remove(RemoveKind::Any)
    | EventKind::Remove(RemoveKind::File)
    | EventKind::Remove(RemoveKind::Folder) => "removed",
    _ => "other",
  }
}

fn emit_domain_event(
  app: &tauri::AppHandle,
  event_type: &str,
  category: &str,
  paths: Vec<String>,
  message: Option<String>,
) {
  let _ = app.emit(
    "vault://domain-event",
    DomainEvent {
      event_type: event_type.into(),
      category: category.into(),
      paths,
      message,
    },
  );
}

fn current_time_ms() -> i64 {
  MetadataStore::current_time_ms().unwrap_or(0)
}

fn parse_job_priority(value: Option<&str>) -> VaultJobPriority {
  match value.map(|priority| priority.trim().to_ascii_lowercase()) {
    Some(priority) if priority == "background" => VaultJobPriority::Background,
    _ => VaultJobPriority::Interactive,
  }
}

fn enqueue_vault_job<F>(
  app: &tauri::AppHandle,
  vault_root: &Path,
  kind: VaultJobKind,
  priority: VaultJobPriority,
  work: F,
) -> Result<u64, String>
where
  F: FnOnce(tauri::AppHandle, String, u64) -> Result<(), String> + Send + 'static,
{
  let state = app.state::<JobQueueState>();
  let job_id = {
    let mut next_id = state
      .next_id
      .lock()
      .map_err(|_| "Job queue id state lock poisoned.".to_string())?;
    *next_id += 1;
    *next_id
  };

  let vault_root_string = vault_root.to_string_lossy().to_string();
  let record = VaultJobRecord {
    id: job_id,
    kind: kind.clone(),
    priority,
    vault_root: vault_root_string.clone(),
    status: VaultJobStatus::Queued,
    cancellation_requested: false,
    created_at_ms: current_time_ms(),
    started_at_ms: None,
    finished_at_ms: None,
    message: Some("Queued".into()),
  };
  {
    let mut jobs = state
      .jobs
      .lock()
      .map_err(|_| "Job queue state lock poisoned.".to_string())?;
    jobs.push(record);
    if jobs.len() > 64 {
      let drop_count = jobs.len().saturating_sub(64);
      jobs.drain(0..drop_count);
    }
  }

  let app_handle = app.clone();
  let jobs = Arc::clone(&state.jobs);
  std::thread::spawn(move || {
    if let Ok(mut locked) = jobs.lock() {
      if let Some(job) = locked.iter_mut().find(|job| job.id == job_id) {
        if job.cancellation_requested {
          job.status = VaultJobStatus::Cancelled;
          job.finished_at_ms = Some(current_time_ms());
          job.message = Some("Cancelled before start".into());
          return;
        }
        job.status = VaultJobStatus::Running;
        job.started_at_ms = Some(current_time_ms());
        job.message = Some("Running".into());
      }
    }

    let result = work(app_handle, vault_root_string.clone(), job_id);

    if let Ok(mut locked) = jobs.lock() {
      if let Some(job) = locked.iter_mut().find(|job| job.id == job_id) {
        job.finished_at_ms = Some(current_time_ms());
        if job.cancellation_requested {
          job.status = VaultJobStatus::Cancelled;
          job.message = Some("Cancelled".into());
        } else {
          match result {
            Ok(()) => {
              job.status = VaultJobStatus::Completed;
              job.message = Some("Completed".into());
            }
            Err(error) => {
              job.status = VaultJobStatus::Failed;
              job.message = Some(error);
            }
          }
        }
      }
    }
  });

  Ok(job_id)
}

fn is_job_cancelled(app: &tauri::AppHandle, job_id: u64) -> bool {
  let state = app.state::<JobQueueState>();
  let result = match state.jobs.lock() {
    Ok(jobs) => jobs
      .iter()
      .find(|job| job.id == job_id)
      .map(|job| job.cancellation_requested)
      .unwrap_or(false),
    Err(_) => false,
  };
  result
}

fn schedule_batched_refresh(
  app: &tauri::AppHandle,
  vault_root: &Path,
  touched_paths: Vec<String>,
  reason: &'static str,
) {
  let state = app.state::<RefreshCoordinatorState>();
  let vault_key = vault_root.to_string_lossy().to_string();
  let generation = {
    let mut generations = match state.generations.lock() {
      Ok(value) => value,
      Err(_) => return,
    };
    let next_generation = generations.get(&vault_key).copied().unwrap_or(0) + 1;
    generations.insert(vault_key.clone(), next_generation);
    next_generation
  };

  let app_handle = app.clone();
  let generations = Arc::clone(&state.generations);

  std::thread::spawn(move || {
    std::thread::sleep(std::time::Duration::from_millis(250));

    let should_run = match generations.lock() {
      Ok(locked) => locked.get(&vault_key).copied() == Some(generation),
      Err(_) => false,
    };
    if !should_run {
      return;
    }

    let root = match ensure_vault_root(&vault_key) {
      Ok(value) => value,
      Err(error) => {
        log::warn!("batched refresh root resolution failed: {}", error);
        return;
      }
    };

    match refresh_metadata_graph_snapshot(&app_handle, &root) {
      Ok(summary) => {
        emit_domain_event(
          &app_handle,
          "IndexRefreshCompleted",
          "job",
          touched_paths,
          Some(format!(
            "{}; graph notes={}, links={}",
            reason, summary.note_count, summary.link_count
          )),
        );
      }
      Err(error) => {
        log::warn!("batched metadata graph refresh failed: {}", error);
      }
    }
  });
}

fn startup_sync_summary(
  app: &tauri::AppHandle,
  vault_root: &Path,
) -> Result<StartupSyncSummary, String> {
  let metadata_store = MetadataStore::new(app);
  let snapshot_entries = metadata_store.list_entries(vault_root)?;
  let note_snapshots = snapshot_entries
    .into_iter()
    .filter(|entry| entry.kind == "note")
    .map(|entry| (entry.relative_path.clone(), entry))
    .collect::<HashMap<_, _>>();

  let recoverable_drafts = list_recoverable_drafts(
    app.clone(),
    vault_root.to_string_lossy().to_string(),
  )?;
  let conflict_paths = recoverable_drafts
    .into_iter()
    .filter_map(|draft| {
      if draft.note_exists && draft.current_disk_hash.as_deref() != Some(&draft.draft_disk_hash) {
        Some(draft.note_path)
      } else {
        None
      }
    })
    .collect::<HashSet<_>>();

  let mut current_notes = Vec::new();
  collect_markdown_notes(vault_root, vault_root, &mut current_notes)?;

  let mut unchanged_count = 0usize;
  let mut reindex_count = 0usize;

  for note_path in current_notes {
    let relative_path = relative_vault_path(vault_root, &note_path)?;

    if conflict_paths.contains(&relative_path) {
      continue;
    }

    let content = fs::read_to_string(&note_path).map_err(|error| error.to_string())?;
    let current_hash = content_hash(&content);
    let current_mtime = MetadataStore::file_mtime_ms(&note_path)?;

    match note_snapshots.get(&relative_path) {
      Some(snapshot)
        if snapshot.mtime_ms == Some(current_mtime)
          && snapshot.content_hash.as_deref() == Some(&current_hash) =>
      {
        unchanged_count += 1;
      }
      _ => {
        reindex_count += 1;
      }
    }
  }

  let mut sorted_conflicts = conflict_paths.into_iter().collect::<Vec<_>>();
  sorted_conflicts.sort();

  Ok(StartupSyncSummary {
    unchanged_count,
    reindex_count,
    conflict_count: sorted_conflicts.len(),
    conflict_paths: sorted_conflicts,
  })
}

fn ensure_vault_root(vault_root: &str) -> Result<PathBuf, String> {
  let root = PathBuf::from(vault_root);
  if !root.is_dir() {
    return Err("Vault root must point to an existing directory.".into());
  }

  fs::canonicalize(root).map_err(|error| error.to_string())
}

fn is_markdown_file(path: &Path) -> bool {
  path
    .extension()
    .and_then(|extension| extension.to_str())
    .map(|extension| extension.eq_ignore_ascii_case("md"))
    .unwrap_or(false)
}

fn relative_vault_path(root: &Path, path: &Path) -> Result<String, String> {
  let relative = path
    .strip_prefix(root)
    .map_err(|_| "Path is outside the selected vault.".to_string())?;

  let parts = relative
    .components()
    .filter_map(|component| match component {
      Component::Normal(part) => Some(part.to_string_lossy().to_string()),
      _ => None,
    })
    .collect::<Vec<_>>();

  if parts.is_empty() {
    Ok("/".into())
  } else {
    Ok(format!("/{}", parts.join("/")))
  }
}

fn app_journal_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
  let app_data_dir = app.path().app_data_dir().map_err(|error| error.to_string())?;
  let journal_dir = app_data_dir.join("session-journal");
  fs::create_dir_all(&journal_dir).map_err(|error| error.to_string())?;
  Ok(journal_dir)
}

fn note_document_from_path(root: &Path, resolved: &Path) -> Result<NoteDocument, String> {
  if !is_markdown_file(resolved) {
    return Err("Only markdown notes can be opened.".into());
  }

  let content = fs::read_to_string(resolved).map_err(|error| error.to_string())?;
  let title = note_title_from_path(resolved);
  let disk_hash = content_hash(&content);

  Ok(NoteDocument {
    path: relative_vault_path(root, resolved)?,
    title,
    content,
    disk_hash,
  })
}

fn journal_file_path(
  app: &tauri::AppHandle,
  vault_root: &Path,
  note_path: &str,
) -> Result<PathBuf, String> {
  let journal_dir = app_journal_dir(app)?;
  let key = blake3::hash(format!("{}::{}", vault_root.display(), note_path).as_bytes())
    .to_hex()
    .to_string();
  Ok(journal_dir.join(format!("{}.json", key)))
}

fn write_atomic_file(path: &Path, content: &str) -> Result<(), String> {
  let parent = path
    .parent()
    .ok_or_else(|| "Unable to resolve the target parent directory.".to_string())?;
  let temp_path = parent.join(format!(
    ".{}.tmp",
    path.file_name()
      .and_then(|name| name.to_str())
      .unwrap_or("temp-file")
  ));

  {
    let mut temp_file = fs::File::create(&temp_path).map_err(|error| error.to_string())?;
    temp_file
      .write_all(content.as_bytes())
      .map_err(|error| error.to_string())?;
    temp_file.sync_all().map_err(|error| error.to_string())?;
  }

  fs::rename(&temp_path, path).map_err(|error| error.to_string())
}

fn resolve_note_path(root: &Path, note_path: &str) -> Result<PathBuf, String> {
  if !note_path.starts_with('/') {
    return Err("Note path must be rooted within the selected vault.".into());
  }

  let mut candidate = root.to_path_buf();
  for segment in note_path.trim_start_matches('/').split('/') {
    if segment.is_empty() || segment == "." || segment == ".." {
      return Err("Invalid note path.".into());
    }
    candidate.push(segment);
  }

  let canonical = fs::canonicalize(&candidate).map_err(|error| error.to_string())?;
  if !canonical.starts_with(root) {
    return Err("Resolved note path escapes the selected vault.".into());
  }

  Ok(canonical)
}

fn resolve_directory_path(root: &Path, directory_path: &str) -> Result<PathBuf, String> {
  if directory_path == "/" {
    return Ok(root.to_path_buf());
  }

  if !directory_path.starts_with('/') {
    return Err("Directory path must be rooted within the selected vault.".into());
  }

  let mut candidate = root.to_path_buf();
  for segment in directory_path.trim_start_matches('/').split('/') {
    if segment.is_empty() || segment == "." || segment == ".." {
      return Err("Invalid directory path.".into());
    }
    candidate.push(segment);
  }

  let canonical = fs::canonicalize(&candidate).map_err(|error| error.to_string())?;
  if !canonical.starts_with(root) {
    return Err("Resolved directory path escapes the selected vault.".into());
  }
  if !canonical.is_dir() {
    return Err("Parent path must point to a directory.".into());
  }

  Ok(canonical)
}

fn resolve_existing_path(root: &Path, entry_path: &str) -> Result<PathBuf, String> {
  if entry_path == "/" {
    return Ok(root.to_path_buf());
  }

  if !entry_path.starts_with('/') {
    return Err("Entry path must be rooted within the selected vault.".into());
  }

  let mut candidate = root.to_path_buf();
  for segment in entry_path.trim_start_matches('/').split('/') {
    if segment.is_empty() || segment == "." || segment == ".." {
      return Err("Invalid entry path.".into());
    }
    candidate.push(segment);
  }

  let canonical = fs::canonicalize(&candidate).map_err(|error| error.to_string())?;
  if !canonical.starts_with(root) {
    return Err("Resolved entry path escapes the selected vault.".into());
  }

  Ok(canonical)
}

fn note_title_from_path(path: &Path) -> String {
  path
    .file_stem()
    .and_then(|stem| stem.to_str())
    .map(|stem| stem.to_string())
    .unwrap_or_else(|| "Untitled note".into())
}

fn rewrite_wikilink_targets(
  content: &str,
  old_title: &str,
  new_title: &str,
) -> Option<String> {
  if old_title.trim().is_empty() || old_title == new_title {
    return None;
  }

  let mut output = String::with_capacity(content.len());
  let mut index = 0usize;

  while let Some(start_offset) = content[index..].find("[[") {
    let start = index + start_offset;
    let search_start = start + 2;
    let Some(end_offset) = content[search_start..].find("]]") else {
      break;
    };
    let end = search_start + end_offset;

    output.push_str(&content[index..start]);
    let inner = &content[search_start..end];

    let (target, display) = inner.split_once('|').unwrap_or((inner, ""));
    let mut split_index = None;
    for (pos, ch) in target.char_indices() {
      if ch == '#' || ch == '^' {
        split_index = Some(pos);
        break;
      }
    }

    let (base, suffix) = match split_index {
      Some(pos) => (&target[..pos], Some(&target[pos..])),
      None => (target, None),
    };

    if base.trim() == old_title {
      output.push_str("[[");
      output.push_str(new_title);
      if let Some(rest) = suffix {
        output.push_str(rest);
      }
      if !display.is_empty() {
        output.push('|');
        output.push_str(display);
      }
      output.push_str("]]");
    } else {
      output.push_str("[[");
      output.push_str(inner);
      output.push_str("]]");
    }

    index = end + 2;
  }

  output.push_str(&content[index..]);

  if output == content {
    None
  } else {
    Some(output)
  }
}

fn collect_markdown_descendants(path: &Path) -> Result<Vec<PathBuf>, String> {
  if path.is_file() {
    return Ok(if is_markdown_file(path) {
      vec![path.to_path_buf()]
    } else {
      Vec::new()
    });
  }

  let mut notes = Vec::new();
  for entry in fs::read_dir(path).map_err(|error| error.to_string())? {
    let entry = entry.map_err(|error| error.to_string())?;
    let entry_path = entry.path();
    let metadata = entry.metadata().map_err(|error| error.to_string())?;

    if metadata.is_dir() {
      notes.extend(collect_markdown_descendants(&entry_path)?);
      continue;
    }

    if metadata.is_file() && is_markdown_file(&entry_path) {
      notes.push(entry_path);
    }
  }

  Ok(notes)
}

fn collect_attachment_index(
  root: &Path,
  current_path: &Path,
  attachments: &mut HashMap<String, String>,
) -> Result<(), String> {
  for entry in fs::read_dir(current_path).map_err(|error| error.to_string())? {
    let entry = entry.map_err(|error| error.to_string())?;
    let entry_path = entry.path();
    let metadata = entry.metadata().map_err(|error| error.to_string())?;

    if metadata.is_dir() {
      collect_attachment_index(root, &entry_path, attachments)?;
      continue;
    }

    if !metadata.is_file() || is_markdown_file(&entry_path) {
      continue;
    }

    let relative_path = relative_vault_path(root, &entry_path)?;
    attachments.insert(relative_path.to_lowercase(), relative_path.clone());
    if let Some(file_name) = entry_path.file_name().and_then(|value| value.to_str()) {
      attachments.entry(file_name.to_lowercase()).or_insert(relative_path);
    }
  }

  Ok(())
}

fn content_hash(content: &str) -> String {
  blake3::hash(content.as_bytes()).to_hex().to_string()
}

fn score_search_match(
  title: &str,
  alias: Option<&str>,
  content: &str,
  normalized_query: &str,
) -> i32 {
  let title_lower = title.to_lowercase();
  if title_lower == normalized_query {
    return 500;
  }
  if title_lower.starts_with(normalized_query) {
    return 420;
  }
  if title_lower.contains(normalized_query) {
    return 320;
  }

  if let Some(alias_value) = alias {
    let alias_lower = alias_value.to_lowercase();
    if alias_lower == normalized_query {
      return 280;
    }
    if alias_lower.starts_with(normalized_query) {
      return 220;
    }
    if alias_lower.contains(normalized_query) {
      return 180;
    }
  }

  let content_lower = content.to_lowercase();
  if content_lower.contains(normalized_query) {
    return 100;
  }

  -1
}

fn build_search_snippet(content: &str, normalized_query: &str) -> String {
  let collapsed = content.replace('\n', " ");
  let collapsed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
  if collapsed.is_empty() {
    return "Empty note".into();
  }

  let lowered = collapsed.to_lowercase();
  if lowered.contains(normalized_query) {
    let snippet = collapsed.chars().take(180).collect::<String>();
    if snippet.len() < collapsed.len() {
      return format!("{}...", snippet.trim_end());
    }
    return snippet;
  }

  collapsed.chars().take(140).collect()
}

fn validate_entry_name(name: &str) -> Result<String, String> {
  let trimmed = name.trim();
  if trimmed.is_empty() {
    return Err("Name cannot be empty.".into());
  }

  if trimmed.contains('/') || trimmed.contains('\\') {
    return Err("Names cannot contain path separators.".into());
  }

  if trimmed == "." || trimmed == ".." {
    return Err("Reserved path names are not allowed.".into());
  }

  Ok(trimmed.to_string())
}

fn normalize_note_name_for_target(path: &Path, entry_name: String) -> String {
  if path.is_file() && !entry_name.to_ascii_lowercase().ends_with(".md") {
    format!("{}.md", entry_name)
  } else {
    entry_name
  }
}

fn yaml_string(value: &str) -> String {
  format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn split_frontmatter(content: &str) -> (Option<Vec<String>>, String) {
  if !content.starts_with("---\n") {
    return (None, content.to_string());
  }

  let closing_index = match content.find("\n---\n") {
    Some(index) if index >= 4 => index,
    _ => return (None, content.to_string()),
  };

  let frontmatter = content[4..closing_index]
    .split('\n')
    .map(|line| line.to_string())
    .collect::<Vec<_>>();
  let body = content[(closing_index + 5)..].to_string();

  (Some(frontmatter), body)
}

#[derive(Default)]
struct ParsedDocument {
  frontmatter: Vec<String>,
  body: String,
  wikilinks: Vec<String>,
  headings: Vec<String>,
  block_refs: Vec<String>,
  embeds: Vec<String>,
  attachments: Vec<String>,
  comments: Vec<String>,
  dataview_blocks: Vec<String>,
}

fn parse_document(content: &str) -> ParsedDocument {
  let (frontmatter, body) = split_frontmatter(content);
  let mut parsed = ParsedDocument {
    frontmatter: frontmatter.unwrap_or_default(),
    body,
    ..ParsedDocument::default()
  };

  extract_wikilinks_and_embeds(
    &parsed.body,
    &mut parsed.wikilinks,
    &mut parsed.embeds,
    &mut parsed.attachments,
  );
  parsed.headings = extract_headings(&parsed.body);
  parsed.block_refs = extract_block_refs(&parsed.body);
  parsed.comments = extract_comments(&parsed.body);
  parsed.dataview_blocks = extract_dataview_blocks(&parsed.body);

  parsed
}

fn extract_wikilinks_and_embeds(
  body: &str,
  wikilinks: &mut Vec<String>,
  embeds: &mut Vec<String>,
  attachments: &mut Vec<String>,
) {
  let mut index = 0usize;
  let bytes = body.as_bytes();

  while let Some(start_offset) = body[index..].find("[[") {
    let start = index + start_offset;
    let search_start = start + 2;
    let Some(end_offset) = body[search_start..].find("]]") else {
      break;
    };
    let end = search_start + end_offset;
    let raw = body[search_start..end].trim();
    if !raw.is_empty() {
      let is_embed = start > 0 && bytes[start - 1] == b'!';
      if is_embed {
        embeds.push(raw.to_string());
        if is_attachment_target(raw) {
          attachments.push(raw.to_string());
        }
      } else {
        wikilinks.push(raw.to_string());
      }
    }
    index = end + 2;
  }
}

fn extract_headings(body: &str) -> Vec<String> {
  body
    .lines()
    .filter_map(|line| {
      let trimmed = line.trim_start();
      if !trimmed.starts_with('#') {
        return None;
      }
      let mut chars = trimmed.chars();
      let mut count = 0usize;
      while matches!(chars.next(), Some('#')) {
        count += 1;
      }
      if count == 0 || count > 6 {
        return None;
      }
      let heading = trimmed[count..].trim();
      if heading.is_empty() {
        None
      } else {
        Some(heading.to_string())
      }
    })
    .collect()
}

fn extract_block_refs(body: &str) -> Vec<String> {
  let mut refs = Vec::new();
  for line in body.lines() {
    let bytes = line.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
      if bytes[index] == b'^' {
        let start = index + 1;
        let mut end = start;
        while end < bytes.len() {
          let ch = bytes[end] as char;
          if ch.is_ascii_alphanumeric() || ch == '-' {
            end += 1;
          } else {
            break;
          }
        }
        if end > start {
          refs.push(line[start..end].to_string());
        }
        index = end;
        continue;
      }
      index += 1;
    }
  }
  refs
}

fn extract_comments(body: &str) -> Vec<String> {
  let mut comments = Vec::new();
  let mut index = 0usize;
  while let Some(start_offset) = body[index..].find("%%") {
    let start = index + start_offset + 2;
    let Some(end_offset) = body[start..].find("%%") else {
      break;
    };
    let end = start + end_offset;
    let content = body[start..end].trim();
    if !content.is_empty() {
      comments.push(content.to_string());
    }
    index = end + 2;
  }
  comments
}

fn extract_dataview_blocks(body: &str) -> Vec<String> {
  let mut blocks = Vec::new();
  let mut current = Vec::new();
  let mut in_block = false;

  for line in body.lines() {
    if !in_block {
      let trimmed = line.trim_start();
      if trimmed.starts_with("```dataview") {
        in_block = true;
        current.clear();
      }
      continue;
    }

    if line.trim_start().starts_with("```") {
      if !current.is_empty() {
        blocks.push(current.join("\n"));
      } else {
        blocks.push(String::new());
      }
      in_block = false;
      current.clear();
      continue;
    }

    current.push(line.to_string());
  }

  blocks
}

fn is_attachment_target(target: &str) -> bool {
  let lowered = target.trim().to_ascii_lowercase();
  if lowered.ends_with(".md") {
    return false;
  }
  let Some(ext) = lowered.rsplit('.').next() else {
    return false;
  };
  matches!(
    ext,
    "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "pdf" | "mp3" | "mp4" | "mov" | "wav"
  )
}

fn upsert_frontmatter_field(
  lines: &mut Vec<String>,
  key: &str,
  value: Option<&str>,
) {
  let prefix = format!("{}:", key);
  let mut replacement_index = None;
  let mut index = 0usize;

  while index < lines.len() {
    if lines[index].trim_start().starts_with(&prefix) {
      if replacement_index.is_none() {
        replacement_index = Some(index);
        index += 1;
      } else {
        lines.remove(index);
      }
    } else {
      index += 1;
    }
  }

  match (replacement_index, value) {
    (Some(line_index), Some(next_value)) => {
      lines[line_index] = format!("{}: {}", key, yaml_string(next_value));
    }
    (Some(line_index), None) => {
      lines.remove(line_index);
    }
    (None, Some(next_value)) => {
      lines.push(format!("{}: {}", key, yaml_string(next_value)));
    }
    (None, None) => {}
  }
}

struct IndexedFrontmatter {
  title: String,
  alias: Option<String>,
  parent: Option<String>,
  sibling: Option<String>,
}

fn unquote_frontmatter_value(value: &str) -> String {
  let trimmed = value.trim();
  if trimmed.len() >= 2
    && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
      || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
  {
    let inner = &trimmed[1..trimmed.len() - 1];
    return inner
      .replace("\\n", "\n")
      .replace("\\\"", "\"")
      .replace("\\\\", "\\");
  }

  trimmed.to_string()
}

fn parse_frontmatter_fields(frontmatter: &[String]) -> (Option<String>, Option<String>, Option<String>) {
  let mut alias = None;
  let mut parent = None;
  let mut sibling = None;

  for line in frontmatter {
    let Some((raw_key, raw_value)) = line.split_once(':') else {
      continue;
    };
    let key = raw_key.trim();
    let value = unquote_frontmatter_value(raw_value);

    match key {
      "alias" if !value.trim().is_empty() => alias = Some(value),
      "parent" if !value.trim().is_empty() => parent = Some(value),
      "sibling" if !value.trim().is_empty() => sibling = Some(value),
      _ => {}
    }
  }

  (alias, parent, sibling)
}

fn extract_indexed_frontmatter(content: &str, note_path: &Path) -> IndexedFrontmatter {
  let parsed = parse_document(content);
  let (alias, parent, sibling) = parse_frontmatter_fields(&parsed.frontmatter);

  IndexedFrontmatter {
    title: note_title_from_path(note_path),
    alias,
    parent,
    sibling,
  }
}

fn build_metadata_graph(
  app: &tauri::AppHandle,
  root: &Path,
) -> Result<MetadataGraphSnapshot, String> {
  let entries = MetadataStore::new(app).list_note_metadata_index(root)?;
  let mut notes = Vec::with_capacity(entries.len());
  let mut backlinks: HashMap<String, Vec<String>> = HashMap::new();
  let mut attachment_paths = HashMap::new();

  for entry in entries {
    let note_path = resolve_note_path(root, &entry.path)?;
    let content = fs::read_to_string(&note_path).map_err(|error| error.to_string())?;
    let parsed = parse_document(&content);
    let (alias, parent, sibling) = parse_frontmatter_fields(&parsed.frontmatter);
    let title = note_title_from_path(&note_path);

    let mut note_links = Vec::new();
    note_links.extend(parsed.wikilinks.iter().cloned());
    note_links.extend(parsed.embeds.iter().cloned());

    for target in &note_links {
      backlinks
        .entry(target.clone())
        .or_default()
        .push(entry.path.clone());
    }
    notes.push(GraphNote {
      path: entry.path,
      title,
      alias,
      parent,
      sibling,
      wikilinks: parsed.wikilinks,
      embeds: parsed.embeds,
      attachments: parsed.attachments,
      headings: parsed.headings,
      block_refs: parsed.block_refs,
      comments: parsed.comments,
      dataview_blocks: parsed.dataview_blocks,
    });
  }

  collect_attachment_index(root, root, &mut attachment_paths)?;

  Ok(MetadataGraphSnapshot {
    notes,
    backlinks,
    attachment_paths,
    refreshed_at_ms: MetadataStore::current_time_ms()?,
  })
}

fn refresh_metadata_graph_snapshot(
  app: &tauri::AppHandle,
  root: &Path,
) -> Result<MetadataGraphSummary, String> {
  let snapshot = build_metadata_graph(app, root)?;
  let summary = MetadataGraphSummary {
    note_count: snapshot.notes.len(),
    link_count: snapshot
      .notes
      .iter()
      .map(|note| note.wikilinks.len() + note.embeds.len())
      .sum(),
    backlink_count: snapshot.backlinks.len(),
    refreshed_at_ms: snapshot.refreshed_at_ms,
  };

  let state = app.state::<MetadataGraphState>();
  if let Ok(mut locked) = state.snapshot.lock() {
    *locked = snapshot;
  }

  Ok(summary)
}

fn note_reference_matches(title: &str, content: &str, frontmatter: &[String]) -> bool {
  if title.trim().is_empty() {
    return false;
  }
  let needle = format!("[[{}", title.trim());
  if content.contains(&needle) {
    return true;
  }

  let (alias, parent, sibling) = parse_frontmatter_fields(frontmatter);
  let expected = format!("[[{}]]", title.trim());
  matches!(parent.as_deref(), Some(value) if value.trim() == expected)
    || matches!(sibling.as_deref(), Some(value) if value.trim() == expected)
    || matches!(alias.as_deref(), Some(value) if value.trim() == expected)
}

fn split_link_target(raw: &str) -> (&str, Option<&str>, Option<&str>) {
  let (target, _) = raw.split_once('|').unwrap_or((raw, ""));
  if let Some((base, heading)) = target.split_once('#') {
    return (base.trim(), Some(heading.trim()), None);
  }
  if let Some((base, block_ref)) = target.split_once('^') {
    return (base.trim(), None, Some(block_ref.trim()));
  }
  (target.trim(), None, None)
}

fn normalized_link_lookup(value: &str) -> String {
  value
    .trim()
    .trim_matches('[')
    .trim_matches(']')
    .trim_start_matches('/')
    .trim_end_matches(".md")
    .to_lowercase()
}

fn resolved_display(raw: &str) -> String {
  raw.split('|').nth(1).map(str::trim).filter(|value| !value.is_empty()).unwrap_or(raw).to_string()
}

fn resolve_graph_link_target(
  snapshot: &MetadataGraphSnapshot,
  raw: &str,
) -> ResolvedLinkTarget {
  let (base, heading, block_ref) = split_link_target(raw);
  let display = resolved_display(raw);
  let normalized_base = normalized_link_lookup(base);

  let matched_note = snapshot.notes.iter().find(|note| {
    normalized_link_lookup(&note.title) == normalized_base
      || note
        .alias
        .as_deref()
        .map(normalized_link_lookup)
        .as_deref()
        == Some(normalized_base.as_str())
      || normalized_link_lookup(&note.path) == normalized_base
      || normalized_link_lookup(note.path.trim_start_matches('/')) == normalized_base
  });

  if let Some(note) = matched_note {
    let resolved_heading = heading.and_then(|value| {
      note
        .headings
        .iter()
        .find(|candidate| candidate.trim().eq_ignore_ascii_case(value))
        .cloned()
    });
    let resolved_block_ref = block_ref.and_then(|value| {
      note
        .block_refs
        .iter()
        .find(|candidate| candidate.trim().eq_ignore_ascii_case(value))
        .cloned()
    });

    return ResolvedLinkTarget {
      raw: raw.to_string(),
      display,
      resolved_path: Some(note.path.clone()),
      resolved_heading,
      resolved_block_ref,
      is_attachment: false,
    };
  }

  let attachment_path = snapshot
    .attachment_paths
    .get(&base.trim().trim_start_matches('/').to_lowercase())
    .cloned()
    .or_else(|| snapshot.attachment_paths.get(&normalized_base).cloned());
  let is_attachment = attachment_path.is_some() || is_attachment_target(base);

  ResolvedLinkTarget {
    raw: raw.to_string(),
    display,
    resolved_path: attachment_path,
    resolved_heading: None,
    resolved_block_ref: None,
    is_attachment,
  }
}

fn resolve_note_links_from_snapshot(
  snapshot: &MetadataGraphSnapshot,
  note_path: &str,
) -> NoteLinkResolution {
  let Some(note) = snapshot.notes.iter().find(|entry| entry.path == note_path) else {
    return NoteLinkResolution {
      sibling: None,
      wikilinks: Vec::new(),
      embeds: Vec::new(),
    };
  };

  let sibling = note
    .sibling
    .as_deref()
    .map(|value| value.trim().trim_start_matches("[[").trim_end_matches("]]").to_string())
    .filter(|value| !value.is_empty())
    .map(|raw| resolve_graph_link_target(snapshot, &raw));

  let wikilinks = note
    .wikilinks
    .iter()
    .map(|raw| resolve_graph_link_target(snapshot, raw))
    .collect::<Vec<_>>();
  let embeds = note
    .embeds
    .iter()
    .map(|raw| resolve_graph_link_target(snapshot, raw))
    .collect::<Vec<_>>();

  NoteLinkResolution {
    sibling,
    wikilinks,
    embeds,
  }
}

fn build_refactor_preview(
  app: &tauri::AppHandle,
  root: &Path,
  payload: RefactorPreviewPayload,
) -> Result<RefactorPreview, String> {
  let current_path = resolve_existing_path(root, &payload.path)?;

  if payload.kind == "move" {
    let mut items = vec![RefactorPreviewItem {
      path: payload.path.clone(),
      action: if current_path.is_dir() {
        "move-directory".into()
      } else {
        "move-note".into()
      },
    }];

    if current_path.is_dir() {
      for note_path in collect_markdown_descendants(&current_path)? {
        items.push(RefactorPreviewItem {
          path: relative_vault_path(root, &note_path)?,
          action: "rewrite-parent-frontmatter".into(),
        });
      }
    }

    return Ok(RefactorPreview {
      title: "Move preview".into(),
      summary: if current_path.is_dir() {
        format!(
          "Move will resync derived parent frontmatter for {} markdown note(s) in the moved folder.",
          items.len().saturating_sub(1)
        )
      } else {
        "Move will update parent frontmatter for the moved note.".into()
      },
      items,
    });
  }

  if payload.kind != "rename" {
    return Err("Unsupported refactor preview kind.".into());
  }

  if current_path.is_dir() {
    let mut items = vec![RefactorPreviewItem {
      path: payload.path.clone(),
      action: "rename-directory".into(),
    }];
    for note_path in collect_markdown_descendants(&current_path)? {
      items.push(RefactorPreviewItem {
        path: relative_vault_path(root, &note_path)?,
        action: "rewrite-parent-frontmatter".into(),
      });
    }
    return Ok(RefactorPreview {
      title: "Rename preview".into(),
      summary: format!(
        "Directory rename affects child paths and will resync derived parent frontmatter for {} markdown note(s).",
        items.len().saturating_sub(1)
      ),
      items,
    });
  }

  if !is_markdown_file(&current_path) {
    return Ok(RefactorPreview {
      title: "Rename preview".into(),
      summary: "Non-markdown rename does not trigger link rewrites.".into(),
      items: vec![RefactorPreviewItem {
        path: payload.path,
        action: "rename-file".into(),
      }],
    });
  }

  let target_name = payload
    .target_name
    .ok_or_else(|| "Rename preview requires the target name.".to_string())?;
  let old_title = note_title_from_path(&current_path);
  let new_title = target_name.trim_end_matches(".md");
  let mut items = vec![RefactorPreviewItem {
    path: payload.path.clone(),
    action: "rename-note".into(),
  }];

  let entries = MetadataStore::new(app).list_note_metadata_index(root)?;
  for entry in entries {
    if entry.path == payload.path {
      continue;
    }
    let note_path = resolve_note_path(root, &entry.path)?;
    let content = fs::read_to_string(&note_path).map_err(|error| error.to_string())?;
    let parsed = parse_document(&content);
    if note_reference_matches(&old_title, &parsed.body, &parsed.frontmatter) {
      items.push(RefactorPreviewItem {
        path: entry.path,
        action: "rewrite-links".into(),
      });
    }
  }

  Ok(RefactorPreview {
    title: "Rename preview".into(),
    summary: format!(
      "Rename [[{}]] → [[{}]]. {} note(s) will be updated.",
      old_title,
      new_title,
      items.len()
    ),
    items,
  })
}

fn collect_tree(root: &Path, current_dir: &Path) -> Result<Vec<TreeNode>, String> {
  let mut entries = fs::read_dir(current_dir)
    .map_err(|error| error.to_string())?
    .filter_map(|entry| entry.ok())
    .collect::<Vec<_>>();

  entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_lowercase());

  let mut directories = Vec::new();
  let mut notes = Vec::new();

  for entry in entries {
    let path = entry.path();
    let metadata = entry.metadata().map_err(|error| error.to_string())?;
    let name = entry.file_name().to_string_lossy().to_string();

    if metadata.is_dir() {
      directories.push(TreeNode {
        name,
        path: relative_vault_path(root, &path)?,
        kind: TreeNodeKind::Directory,
        children: collect_tree(root, &path)?,
      });
      continue;
    }

    if metadata.is_file() && is_markdown_file(&path) {
      notes.push(TreeNode {
        name,
        path: relative_vault_path(root, &path)?,
        kind: TreeNodeKind::Note,
        children: Vec::new(),
      });
    }
  }

  directories.extend(notes);
  Ok(directories)
}

fn first_note_path(nodes: &[TreeNode]) -> Option<String> {
  for node in nodes {
    match node.kind {
      TreeNodeKind::Note => return Some(node.path.clone()),
      TreeNodeKind::Directory => {
        if let Some(path) = first_note_path(&node.children) {
          return Some(path);
        }
      }
    }
  }

  None
}

fn collect_tree_limited(
  root: &Path,
  current_dir: &Path,
  remaining_depth: usize,
) -> Result<Vec<TreeNode>, String> {
  let mut entries = fs::read_dir(current_dir)
    .map_err(|error| error.to_string())?
    .filter_map(|entry| entry.ok())
    .collect::<Vec<_>>();

  entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_lowercase());

  let mut directories = Vec::new();
  let mut notes = Vec::new();

  for entry in entries {
    let path = entry.path();
    let metadata = entry.metadata().map_err(|error| error.to_string())?;
    let name = entry.file_name().to_string_lossy().to_string();

    if metadata.is_dir() {
      let children = if remaining_depth > 0 {
        collect_tree_limited(root, &path, remaining_depth - 1)?
      } else {
        Vec::new()
      };
      directories.push(TreeNode {
        name,
        path: relative_vault_path(root, &path)?,
        kind: TreeNodeKind::Directory,
        children,
      });
      continue;
    }

    if metadata.is_file() && is_markdown_file(&path) {
      notes.push(TreeNode {
        name,
        path: relative_vault_path(root, &path)?,
        kind: TreeNodeKind::Note,
        children: Vec::new(),
      });
    }
  }

  directories.extend(notes);
  Ok(directories)
}

#[tauri::command]
fn list_directory_tree(vault_root: String) -> Result<Vec<TreeNode>, String> {
  let root = ensure_vault_root(&vault_root)?;
  collect_tree(&root, &root)
}

#[tauri::command]
fn start_vault_watch(
  app: tauri::AppHandle,
  state: State<'_, WatcherState>,
  vault_root: String,
) -> Result<(), String> {
  let started_at = Instant::now();
  let root = ensure_vault_root(&vault_root)?;
  let app_handle = app.clone();
  let watch_root = root.clone();
  let mut watcher = notify::recommended_watcher(
    move |result: Result<notify::Event, notify::Error>| {
    let event = match result {
      Ok(value) => value,
      Err(error) => {
        emit_domain_event(
          &app_handle,
          "WatcherError",
          "file_system",
          Vec::new(),
          Some(error.to_string()),
        );
        return;
      }
    };

    let paths = event
      .paths
      .into_iter()
      .filter_map(|path| {
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        if !canonical.starts_with(&watch_root) {
          return None;
        }
        relative_vault_path(&watch_root, &canonical).ok()
      })
      .collect::<Vec<_>>();

    if paths.is_empty() {
      return;
    }

    emit_domain_event(
      &app_handle,
      "FileSystemChanged",
      "file_system",
      paths,
      Some(watcher_event_kind_label(&event.kind).into()),
    );
    },
  )
  .map_err(|error| error.to_string())?;

  watcher
    .watch(&root, RecursiveMode::Recursive)
    .map_err(|error| error.to_string())?;

  let mut current = state.current.lock().map_err(|_| "Watcher state lock poisoned.".to_string())?;
  *current = Some(WatchedVault { watcher });
  log::info!(
    "start_vault_watch root={} elapsed_ms={}",
    root.display(),
    started_at.elapsed().as_millis()
  );
  Ok(())
}

#[tauri::command]
fn stop_vault_watch(state: State<'_, WatcherState>) -> Result<(), String> {
  let started_at = Instant::now();
  let mut current = state.current.lock().map_err(|_| "Watcher state lock poisoned.".to_string())?;
  *current = None;
  log::info!("stop_vault_watch elapsed_ms={}", started_at.elapsed().as_millis());
  Ok(())
}

#[tauri::command]
fn get_initial_state(
  app: tauri::AppHandle,
  vault_root: String,
) -> Result<InitialState, String> {
  let started_at = Instant::now();
  let root = ensure_vault_root(&vault_root)?;
  let startup_sync_summary = startup_sync_summary(&app, &root)?;
  if startup_sync_summary.conflict_count > 0 {
    emit_domain_event(
      &app,
      "ConflictDetected",
      "sync",
      startup_sync_summary.conflict_paths.clone(),
      Some("Startup sync found conflict-risk notes.".into()),
    );
  }
  MetadataStore::new(&app).sync_vault_snapshot(&root)?;
  if let Err(error) = refresh_metadata_graph_snapshot(&app, &root) {
    log::warn!("metadata graph refresh failed: {}", error);
  }
  emit_domain_event(
    &app,
    "IndexRefreshCompleted",
    "job",
    vec!["/".into()],
    Some("Initial vault snapshot refreshed.".into()),
  );
  let tree = collect_tree(&root, &root)?;
  let active_note_path = first_note_path(&tree);
  let active_note = match active_note_path.as_ref() {
    Some(note_path) => {
      let resolved = resolve_note_path(&root, note_path)?;
      Some(note_document_from_path(&root, &resolved)?)
    }
    None => None,
  };
  let recoverable_drafts =
    list_recoverable_drafts(app.clone(), root.to_string_lossy().to_string())?;

  let result = InitialState {
    vault_root: root.to_string_lossy().to_string(),
    active_note_path,
    active_note,
    recoverable_drafts,
    tree,
    startup_sync_summary,
  };
  log::info!(
    "get_initial_state root={} tree_nodes={} drafts={} conflicts={} elapsed_ms={}",
    root.display(),
    result.tree.len(),
    result.recoverable_drafts.len(),
    result.startup_sync_summary.conflict_count,
    started_at.elapsed().as_millis()
  );
  Ok(result)
}

#[tauri::command]
fn refresh_metadata_graph(
  app: tauri::AppHandle,
  vault_root: String,
) -> Result<u64, String> {
  let root = ensure_vault_root(&vault_root)?;
  enqueue_vault_job(
    &app,
    &root,
    VaultJobKind::MetadataGraphRefresh,
    VaultJobPriority::Background,
    move |app_handle, queued_root, job_id| {
      if is_job_cancelled(&app_handle, job_id) {
        return Ok(());
      }
      let resolved_root = ensure_vault_root(&queued_root)?;
      let summary = refresh_metadata_graph_snapshot(&app_handle, &resolved_root)?;
      if is_job_cancelled(&app_handle, job_id) {
        return Ok(());
      }
      emit_domain_event(
        &app_handle,
        "IndexRefreshCompleted",
        "job",
        vec!["/".into()],
        Some(format!(
          "Queued metadata graph refresh completed; notes={}, links={}",
          summary.note_count, summary.link_count
        )),
      );
      Ok(())
    },
  )
}

#[tauri::command]
fn resolve_note_links(
  app: tauri::AppHandle,
  vault_root: String,
  note_path: String,
) -> Result<NoteLinkResolution, String> {
  let root = ensure_vault_root(&vault_root)?;
  let state = app.state::<MetadataGraphState>();

  if let Ok(snapshot) = state.snapshot.lock() {
    if !snapshot.notes.is_empty() {
      return Ok(resolve_note_links_from_snapshot(&snapshot, &note_path));
    }
  }

  let snapshot = build_metadata_graph(&app, &root)?;
  Ok(resolve_note_links_from_snapshot(&snapshot, &note_path))
}

#[tauri::command]
fn preview_refactor(
  app: tauri::AppHandle,
  vault_root: String,
  payload: RefactorPreviewPayload,
) -> Result<RefactorPreview, String> {
  let root = ensure_vault_root(&vault_root)?;
  RefactorService::new(&app, &root).preview(payload)
}

#[tauri::command]
fn enqueue_refactor_job(
  app: tauri::AppHandle,
  vault_root: String,
  payload: EnqueueRefactorJobPayload,
) -> Result<u64, String> {
  let root = ensure_vault_root(&vault_root)?;
  let priority = parse_job_priority(payload.priority.as_deref());

  let (job_kind, work_kind) = match payload.kind.as_str() {
    "rename" => (VaultJobKind::RefactorRename, "rename"),
    "move" => (VaultJobKind::RefactorMove, "move"),
    "delete" => (VaultJobKind::RefactorDelete, "delete"),
    _ => return Err("Unsupported refactor job kind.".into()),
  };

  enqueue_vault_job(&app, &root, job_kind, priority, move |app_handle, queued_root, job_id| {
    let resolved_root = ensure_vault_root(&queued_root)?;
    let service = RefactorService::new(&app_handle, &resolved_root).with_job_id(job_id);

    match work_kind {
      "rename" => {
        let new_name = payload
          .target_name
          .clone()
          .ok_or_else(|| "Rename job requires the target name.".to_string())?;
        service.rename_entry(RenameEntryPayload {
          path: payload.path.clone(),
          new_name,
        })?;
      }
      "move" => {
        let target_parent_path = payload
          .target_parent_path
          .clone()
          .ok_or_else(|| "Move job requires the target parent path.".to_string())?;
        service.move_entry(MoveEntryPayload {
          path: payload.path.clone(),
          target_parent_path,
        })?;
      }
      "delete" => {
        service.delete_entry(DeleteEntryPayload {
          path: payload.path.clone(),
        })?;
      }
      _ => return Err("Unsupported refactor job kind.".into()),
    }

    Ok(())
  })
}

#[tauri::command]
fn read_note(vault_root: String, note_path: String) -> Result<NoteDocument, String> {
  let root = ensure_vault_root(&vault_root)?;
  let resolved = resolve_note_path(&root, &note_path)?;
  note_document_from_path(&root, &resolved)
}

fn normalize_dataview_query(query: &str) -> String {
  query
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
    .to_ascii_lowercase()
}

fn supported_dataview_query(query: &str) -> Option<SupportedDataviewQuery> {
  match normalize_dataview_query(query).as_str() {
    "list from [[]] where parent = this.file.link" => {
      Some(SupportedDataviewQuery::ParentThisFileLink)
    }
    "list from [[]] where sibling = this.file.link" => {
      Some(SupportedDataviewQuery::SiblingThisFileLink)
    }
    "list from [[]] where alias = this.file.name" => {
      Some(SupportedDataviewQuery::AliasThisFileName)
    }
    _ => None,
  }
}

#[tauri::command]
fn list_note_metadata_index(
  app: tauri::AppHandle,
  vault_root: String,
) -> Result<Vec<NoteMetadataIndexEntry>, String> {
  let started_at = Instant::now();
  let root = ensure_vault_root(&vault_root)?;
  let entries = MetadataStore::new(&app).list_note_metadata_index(&root)?;
  log::info!(
    "list_note_metadata_index root={} count={} elapsed_ms={}",
    root.display(),
    entries.len(),
    started_at.elapsed().as_millis()
  );
  Ok(entries)
}

#[tauri::command]
fn search_notes(
  app: tauri::AppHandle,
  vault_root: String,
  payload: SearchNotesPayload,
) -> Result<Vec<SearchResultEntry>, String> {
  let started_at = Instant::now();
  let root = ensure_vault_root(&vault_root)?;
  let limit = payload.limit.unwrap_or(20).clamp(1, 100);
  let results = MetadataStore::new(&app).search_notes(&root, &payload.query, limit)?;
  log::info!(
    "search_notes root={} query_len={} results={} elapsed_ms={}",
    root.display(),
    payload.query.len(),
    results.len(),
    started_at.elapsed().as_millis()
  );
  Ok(results)
}

#[tauri::command]
fn startup_hydrate(
  app: tauri::AppHandle,
  vault_root: String,
) -> Result<StartupHydration, String> {
  let started_at = Instant::now();
  let initial_state = get_initial_state(app.clone(), vault_root.clone())?;
  let root = ensure_vault_root(&vault_root)?;
  let note_metadata_index = MetadataStore::new(&app).list_note_metadata_index(&root)?;

  let result = StartupHydration {
    initial_state,
    note_metadata_index,
  };
  log::info!(
    "startup_hydrate root={} notes={} drafts={} elapsed_ms={}",
    root.display(),
    result.note_metadata_index.len(),
    result.initial_state.recoverable_drafts.len(),
    started_at.elapsed().as_millis()
  );
  Ok(result)
}

#[tauri::command]
fn start_progressive_hydration(
  app: tauri::AppHandle,
  vault_root: String,
) -> Result<ProgressiveHydration, String> {
  let root = ensure_vault_root(&vault_root)?;
  let startup_sync_summary = startup_sync_summary(&app, &root)?;
  let recoverable_drafts =
    list_recoverable_drafts(app.clone(), root.to_string_lossy().to_string())?;
  let note_metadata_index = MetadataStore::new(&app).list_note_metadata_index(&root)?;
  let tree = collect_tree_limited(&root, &root, 0)?;
  let active_note_path = note_metadata_index.first().map(|entry| entry.path.clone());
  let active_note = match active_note_path.as_ref() {
    Some(note_path) => {
      let resolved = resolve_note_path(&root, note_path)?;
      Some(note_document_from_path(&root, &resolved)?)
    }
    None => None,
  };

  let initial_state = InitialState {
    vault_root: root.to_string_lossy().to_string(),
    tree,
    active_note_path,
    active_note,
    recoverable_drafts,
    startup_sync_summary,
  };

  let app_handle = app.clone();
  let background_root = vault_root.clone();
  std::thread::spawn(move || {
    if let Ok(hydration) = startup_hydrate(app_handle.clone(), background_root) {
      let _ = app_handle.emit(
        "vault://hydration-event",
        ProgressiveHydration {
          readiness_tier: "workspace-ready".into(),
          hydration,
        },
      );
    }
  });

  Ok(ProgressiveHydration {
    readiness_tier: "shell-ready".into(),
    hydration: StartupHydration {
      initial_state,
      note_metadata_index,
    },
  })
}

#[tauri::command]
fn start_workspace_refresh(
  app: tauri::AppHandle,
  vault_root: String,
) -> Result<(), String> {
  let root = ensure_vault_root(&vault_root)?;
  let _ = enqueue_vault_job(
    &app,
    &root,
    VaultJobKind::WorkspaceRefresh,
    VaultJobPriority::Interactive,
    move |app_handle, queued_root, job_id| {
      if is_job_cancelled(&app_handle, job_id) {
        return Ok(());
      }
      let hydration = startup_hydrate(app_handle.clone(), queued_root)?;
      if is_job_cancelled(&app_handle, job_id) {
        return Ok(());
      }
      let _ = app_handle.emit(
        "vault://hydration-event",
        ProgressiveHydration {
          readiness_tier: "workspace-ready".into(),
          hydration,
        },
      );
      Ok(())
    },
  )?;

  Ok(())
}

#[tauri::command]
fn get_job_queue_status(
  state: State<'_, JobQueueState>,
) -> Result<VaultJobQueueStatus, String> {
  let jobs = state
    .jobs
    .lock()
    .map_err(|_| "Job queue state lock poisoned.".to_string())?
    .clone();
  Ok(VaultJobQueueStatus { jobs })
}

#[tauri::command]
fn cancel_vault_job(
  state: State<'_, JobQueueState>,
  payload: CancelVaultJobPayload,
) -> Result<(), String> {
  let mut jobs = state
    .jobs
    .lock()
    .map_err(|_| "Job queue state lock poisoned.".to_string())?;
  let Some(job) = jobs.iter_mut().find(|job| job.id == payload.job_id) else {
    return Err("Job not found.".into());
  };

  if matches!(
    job.status,
    VaultJobStatus::Completed | VaultJobStatus::Failed | VaultJobStatus::Cancelled
  ) {
    return Ok(());
  }

  job.cancellation_requested = true;
  job.message = Some("Cancellation requested".into());

  if matches!(job.status, VaultJobStatus::Queued) {
    job.status = VaultJobStatus::Cancelled;
    job.finished_at_ms = Some(current_time_ms());
    job.message = Some("Cancelled before start".into());
  }

  Ok(())
}

#[tauri::command]
fn open_note_workflow(
  vault_root: String,
  note_path: String,
) -> Result<NoteDocument, String> {
  let started_at = Instant::now();
  let result = read_note(vault_root.clone(), note_path.clone())?;
  log::info!(
    "open_note_workflow root={} note_path={} elapsed_ms={}",
    vault_root,
    note_path,
    started_at.elapsed().as_millis()
  );
  Ok(result)
}

#[tauri::command]
fn execute_dataview_query(
  app: tauri::AppHandle,
  vault_root: String,
  payload: DataviewQueryPayload,
) -> Result<DataviewQueryResult, String> {
  let started_at = Instant::now();
  let root = ensure_vault_root(&vault_root)?;
  let Some(query_kind) = supported_dataview_query(&payload.query) else {
    return Ok(DataviewQueryResult {
      supported: false,
      notes: Vec::new(),
    });
  };

  let note_path = resolve_note_path(&root, &payload.note_path)?;
  let current_title = note_title_from_path(&note_path);
  let current_link = format!("[[{}]]", current_title);

  let notes = MetadataStore::new(&app)
    .list_note_metadata_index(&root)?
    .into_iter()
    .filter(|entry| entry.path != payload.note_path)
    .filter(|entry| match query_kind {
      SupportedDataviewQuery::ParentThisFileLink => {
        entry.parent.as_deref() == Some(current_link.as_str())
      }
      SupportedDataviewQuery::SiblingThisFileLink => {
        entry.sibling.as_deref() == Some(current_link.as_str())
      }
      SupportedDataviewQuery::AliasThisFileName => {
        entry.alias.as_deref() == Some(current_title.as_str())
      }
    })
    .collect::<Vec<_>>();

  let result = DataviewQueryResult {
    supported: true,
    notes,
  };
  log::info!(
    "execute_dataview_query root={} note_path={} results={} elapsed_ms={}",
    root.display(),
    payload.note_path,
    result.notes.len(),
    started_at.elapsed().as_millis()
  );
  Ok(result)
}

#[tauri::command]
fn write_note(
  app: tauri::AppHandle,
  vault_root: String,
  payload: WriteNotePayload,
) -> Result<NoteDocument, String> {
  let root = ensure_vault_root(&vault_root)?;
  let resolved = resolve_note_path(&root, &payload.note_path)?;

  if !is_markdown_file(&resolved) {
    return Err("Only markdown notes can be saved.".into());
  }

  let current_content = fs::read_to_string(&resolved).map_err(|error| error.to_string())?;
  let current_hash = content_hash(&current_content);

  if current_hash != payload.expected_hash {
    emit_domain_event(
      &app,
      "ConflictDetected",
      "sync",
      vec![payload.note_path.clone()],
      Some("The note changed on disk since it was last loaded.".into()),
    );
    return Err(
      "Conflict detected: the note changed on disk since it was last loaded."
        .into(),
    );
  }

  write_atomic_file(&resolved, &payload.content)?;
  let saved_hash = content_hash(&payload.content);
  MetadataStore::new(&app).upsert_note(&root, &resolved)?;
  let relative_path = relative_vault_path(&root, &resolved)?;
  emit_domain_event(
    &app,
    "NoteUpdated",
    "workflow",
    vec![relative_path.clone()],
    Some("Note content saved to disk.".into()),
  );
  schedule_batched_refresh(
    &app,
    &root,
    vec![relative_path.clone()],
    "Batched write-through refresh settled after note save.",
  );

  Ok(NoteDocument {
    path: relative_path,
    title: note_title_from_path(&resolved),
    content: payload.content,
    disk_hash: saved_hash,
  })
}

#[tauri::command]
fn save_note_workflow(
  app: tauri::AppHandle,
  vault_root: String,
  payload: WriteNotePayload,
) -> Result<SaveNoteWorkflowResult, String> {
  let started_at = Instant::now();
  let note = write_note(app.clone(), vault_root.clone(), payload)?;
  let root = ensure_vault_root(&vault_root)?;
  let note_metadata_index = MetadataStore::new(&app).list_note_metadata_index(&root)?;

  let result = SaveNoteWorkflowResult {
    note,
    note_metadata_index,
  };
  log::info!(
    "save_note_workflow root={} note_path={} notes={} elapsed_ms={}",
    root.display(),
    result.note.path,
    result.note_metadata_index.len(),
    started_at.elapsed().as_millis()
  );
  Ok(result)
}

#[tauri::command]
fn get_debug_diagnostics(
  app: tauri::AppHandle,
  state: State<'_, WatcherState>,
  vault_root: String,
) -> Result<DebugDiagnostics, String> {
  let root = ensure_vault_root(&vault_root)?;
  let metadata_store = MetadataStore::new(&app);
  let (metadata_entry_count, metadata_note_count, metadata_directory_count) =
    metadata_store.count_entries(&root)?;
  let indexed_note_count = metadata_store.list_note_metadata_index(&root)?.len();
  let recoverable_draft_count =
    list_recoverable_drafts(app.clone(), root.to_string_lossy().to_string())?.len();
  let watcher_active = state
    .current
    .lock()
    .map_err(|_| "Watcher state lock poisoned.".to_string())?
    .is_some();
  let app_data_dir = app.path().app_data_dir().map_err(|error| error.to_string())?;
  let metadata_store_path = metadata_store.db_path()?;

  Ok(DebugDiagnostics {
    watcher_active,
    metadata_entry_count,
    metadata_note_count,
    metadata_directory_count,
    indexed_note_count,
    recoverable_draft_count,
    app_data_dir: app_data_dir.to_string_lossy().to_string(),
    metadata_store_path: metadata_store_path.to_string_lossy().to_string(),
  })
}

#[tauri::command]
fn create_note(
  app: tauri::AppHandle,
  vault_root: String,
  payload: CreateEntryPayload,
) -> Result<CreatedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  let frontmatter = FrontmatterMutationService::new(&root);
  let parent_dir = resolve_directory_path(&root, &payload.parent_path)?;
  let entry_name = validate_entry_name(&payload.name)?;
  let file_name = if entry_name.to_ascii_lowercase().ends_with(".md") {
    entry_name
  } else {
    format!("{}.md", entry_name)
  };
  let note_path = parent_dir.join(file_name);

  if note_path.exists() {
    return Err("A note with that name already exists.".into());
  }

  let alias = payload.alias.unwrap_or_default();
  fs::write(&note_path, frontmatter.create_note_content(&parent_dir, &alias))
    .map_err(|error| error.to_string())?;
  MetadataStore::new(&app).upsert_note(&root, &note_path)?;
  let relative_path = relative_vault_path(&root, &note_path)?;
  emit_domain_event(
    &app,
    "NoteCreated",
    "workflow",
    vec![relative_path.clone()],
    Some("New note created.".into()),
  );
  schedule_batched_refresh(
    &app,
    &root,
    vec![relative_path.clone()],
    "Batched write-through refresh settled after note creation.",
  );

  Ok(CreatedPath {
    path: relative_path,
  })
}

#[tauri::command]
fn journal_note_draft(
  app: tauri::AppHandle,
  vault_root: String,
  payload: JournalDraftPayload,
) -> Result<(), String> {
  let root = ensure_vault_root(&vault_root)?;
  let resolved = resolve_note_path(&root, &payload.note_path)?;

  if !is_markdown_file(&resolved) {
    return Err("Only markdown notes can be journaled.".into());
  }

  let draft_path = journal_file_path(&app, &root, &payload.note_path)?;
  let updated_at_ms = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_err(|error| error.to_string())?
    .as_millis();

  let record = JournalDraftRecord {
    vault_root: root.to_string_lossy().to_string(),
    note_path: payload.note_path,
    content: payload.content,
    disk_hash: payload.disk_hash,
    updated_at_ms,
  };
  let serialized = serde_json::to_string_pretty(&record).map_err(|error| error.to_string())?;
  write_atomic_file(&draft_path, &serialized)
}

#[tauri::command]
fn clear_note_draft(
  app: tauri::AppHandle,
  vault_root: String,
  note_path: String,
) -> Result<(), String> {
  let root = ensure_vault_root(&vault_root)?;
  let draft_path = journal_file_path(&app, &root, &note_path)?;

  if draft_path.exists() {
    fs::remove_file(draft_path).map_err(|error| error.to_string())?;
  }

  Ok(())
}

#[tauri::command]
fn list_recoverable_drafts(
  app: tauri::AppHandle,
  vault_root: String,
) -> Result<Vec<RecoverableDraft>, String> {
  let root = ensure_vault_root(&vault_root)?;
  let journal_dir = app_journal_dir(&app)?;
  let mut drafts = Vec::new();

  for entry in fs::read_dir(&journal_dir).map_err(|error| error.to_string())? {
    let entry = match entry {
      Ok(value) => value,
      Err(_) => continue,
    };
    let path = entry.path();

    if path.extension().and_then(|value| value.to_str()) != Some("json") {
      continue;
    }

    let raw = match fs::read_to_string(&path) {
      Ok(value) => value,
      Err(_) => continue,
    };
    let record = match serde_json::from_str::<JournalDraftRecord>(&raw) {
      Ok(value) => value,
      Err(_) => continue,
    };

    if record.vault_root != root.to_string_lossy() {
      continue;
    }

    let resolved_note = resolve_note_path(&root, &record.note_path);
    let (note_exists, current_disk_hash, current_content) = match resolved_note {
      Ok(note_path) if note_path.is_file() && is_markdown_file(&note_path) => {
        match fs::read_to_string(&note_path) {
          Ok(current) => {
            let current_hash = content_hash(&current);
            if current_hash == content_hash(&record.content) {
              continue;
            }
            (true, Some(current_hash), Some(current))
          }
          Err(_) => (false, None, None),
        }
      }
      _ => (false, None, None),
    };

    drafts.push(RecoverableDraft {
      note_path: record.note_path,
      content: record.content,
      draft_disk_hash: record.disk_hash,
      current_disk_hash,
      current_content,
      updated_at_ms: record.updated_at_ms,
      note_exists,
    });
  }

  drafts.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
  Ok(drafts)
}

#[tauri::command]
fn create_folder(
  app: tauri::AppHandle,
  vault_root: String,
  payload: CreateEntryPayload,
) -> Result<CreatedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  let parent_dir = resolve_directory_path(&root, &payload.parent_path)?;
  let entry_name = validate_entry_name(&payload.name)?;
  let folder_path = parent_dir.join(entry_name);

  if folder_path.exists() {
    return Err("A folder with that name already exists.".into());
  }

  fs::create_dir(&folder_path).map_err(|error| error.to_string())?;
  let relative_path = relative_vault_path(&root, &folder_path)?;
  MetadataStore::new(&app).upsert_directory(&root, &relative_path)?;
  emit_domain_event(
    &app,
    "FolderCreated",
    "workflow",
    vec![relative_path.clone()],
    Some("New folder created.".into()),
  );
  schedule_batched_refresh(
    &app,
    &root,
    vec![relative_path.clone()],
    "Batched write-through refresh settled after folder creation.",
  );

  Ok(CreatedPath {
    path: relative_path,
  })
}

#[tauri::command]
fn rename_entry(
  app: tauri::AppHandle,
  vault_root: String,
  payload: RenameEntryPayload,
) -> Result<CreatedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  RefactorService::new(&app, &root).rename_entry(payload)
}

#[tauri::command]
fn move_entry(
  app: tauri::AppHandle,
  vault_root: String,
  payload: MoveEntryPayload,
) -> Result<CreatedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  RefactorService::new(&app, &root).move_entry(payload)
}

#[tauri::command]
fn delete_entry(
  app: tauri::AppHandle,
  vault_root: String,
  payload: DeleteEntryPayload,
) -> Result<DeletedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  RefactorService::new(&app, &root).delete_entry(payload)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  tauri::Builder::default()
    .manage(WatcherState {
      current: Mutex::new(None),
    })
    .manage(MetadataGraphState::default())
    .manage(RefreshCoordinatorState::default())
    .manage(JobQueueState::default())
    .plugin(tauri_plugin_dialog::init())
    .plugin(tauri_plugin_store::Builder::default().build())
    .setup(|app| {
      if cfg!(debug_assertions) {
        app.handle().plugin(
          tauri_plugin_log::Builder::default()
            .level(log::LevelFilter::Info)
            .build(),
        )?;
      }
      Ok(())
    })
    .invoke_handler(tauri::generate_handler![
      get_initial_state,
      startup_hydrate,
      start_progressive_hydration,
      start_workspace_refresh,
      get_job_queue_status,
      cancel_vault_job,
      list_directory_tree,
      start_vault_watch,
      stop_vault_watch,
      refresh_metadata_graph,
      resolve_note_links,
      preview_refactor,
      enqueue_refactor_job,
      read_note,
      open_note_workflow,
      list_note_metadata_index,
      search_notes,
      execute_dataview_query,
      write_note,
      save_note_workflow,
      get_debug_diagnostics,
      journal_note_draft,
      clear_note_draft,
      list_recoverable_drafts,
      create_note,
      create_folder,
      rename_entry,
      move_entry,
      delete_entry
    ])
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}
