use serde::Serialize;
use std::{
  fs,
  io::Write,
  path::{Component, Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};
use tauri::Manager;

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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitialState {
  vault_root: String,
  tree: Vec<TreeNode>,
  active_note_path: Option<String>,
}

#[derive(Serialize)]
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

#[derive(Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct JournalDraftRecord {
  vault_root: String,
  note_path: String,
  content: String,
  disk_hash: String,
  updated_at_ms: u128,
}

#[derive(Serialize)]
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

struct FrontmatterMutationService<'a> {
  root: &'a Path,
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

  fn rewrite_note_parent(&self, note_path: &Path, target_parent: &Path) -> Result<(), String> {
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

    fs::write(note_path, next_content).map_err(|error| error.to_string())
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

fn content_hash(content: &str) -> String {
  blake3::hash(content.as_bytes()).to_hex().to_string()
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

#[tauri::command]
fn list_directory_tree(vault_root: String) -> Result<Vec<TreeNode>, String> {
  let root = ensure_vault_root(&vault_root)?;
  collect_tree(&root, &root)
}

#[tauri::command]
fn get_initial_state(vault_root: String) -> Result<InitialState, String> {
  let root = ensure_vault_root(&vault_root)?;
  let tree = collect_tree(&root, &root)?;

  Ok(InitialState {
    vault_root: root.to_string_lossy().to_string(),
    active_note_path: first_note_path(&tree),
    tree,
  })
}

#[tauri::command]
fn read_note(vault_root: String, note_path: String) -> Result<NoteDocument, String> {
  let root = ensure_vault_root(&vault_root)?;
  let resolved = resolve_note_path(&root, &note_path)?;

  if !is_markdown_file(&resolved) {
    return Err("Only markdown notes can be opened.".into());
  }

  let content = fs::read_to_string(&resolved).map_err(|error| error.to_string())?;
  let title = note_title_from_path(&resolved);
  let disk_hash = content_hash(&content);

  Ok(NoteDocument {
    path: relative_vault_path(&root, &resolved)?,
    title,
    content,
    disk_hash,
  })
}

#[tauri::command]
fn write_note(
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
    return Err(
      "Conflict detected: the note changed on disk since it was last loaded."
        .into(),
    );
  }

  write_atomic_file(&resolved, &payload.content)?;
  let saved_hash = content_hash(&payload.content);

  Ok(NoteDocument {
    path: relative_vault_path(&root, &resolved)?,
    title: note_title_from_path(&resolved),
    content: payload.content,
    disk_hash: saved_hash,
  })
}

#[tauri::command]
fn create_note(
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

  Ok(CreatedPath {
    path: relative_vault_path(&root, &note_path)?,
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

  Ok(CreatedPath {
    path: relative_vault_path(&root, &folder_path)?,
  })
}

#[tauri::command]
fn rename_entry(
  vault_root: String,
  payload: RenameEntryPayload,
) -> Result<CreatedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  let current_path = resolve_existing_path(&root, &payload.path)?;

  if current_path == root {
    return Err("The vault root cannot be renamed.".into());
  }

  let parent = current_path
    .parent()
    .ok_or_else(|| "Unable to resolve the parent directory.".to_string())?;
  let entry_name = normalize_note_name_for_target(
    &current_path,
    validate_entry_name(&payload.new_name)?,
  );
  let target_path = parent.join(entry_name);

  if target_path.exists() {
    return Err("A file or folder with that name already exists.".into());
  }

  fs::rename(&current_path, &target_path).map_err(|error| error.to_string())?;

  Ok(CreatedPath {
    path: relative_vault_path(&root, &target_path)?,
  })
}

#[tauri::command]
fn move_entry(
  vault_root: String,
  payload: MoveEntryPayload,
) -> Result<CreatedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  let frontmatter = FrontmatterMutationService::new(&root);
  let current_path = resolve_existing_path(&root, &payload.path)?;

  if current_path == root {
    return Err("The vault root cannot be moved.".into());
  }

  let target_parent = resolve_directory_path(&root, &payload.target_parent_path)?;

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

  fs::rename(&current_path, &target_path).map_err(|error| error.to_string())?;

  if target_path.is_file() && is_markdown_file(&target_path) {
    frontmatter.rewrite_note_parent(&target_path, &target_parent)?;
  }

  Ok(CreatedPath {
    path: relative_vault_path(&root, &target_path)?,
  })
}

#[tauri::command]
fn delete_entry(
  vault_root: String,
  payload: DeleteEntryPayload,
) -> Result<DeletedPath, String> {
  let root = ensure_vault_root(&vault_root)?;
  let current_path = resolve_existing_path(&root, &payload.path)?;

  if current_path == root {
    return Err("The vault root cannot be deleted.".into());
  }

  let deleted_path = relative_vault_path(&root, &current_path)?;

  if current_path.is_dir() {
    fs::remove_dir_all(&current_path).map_err(|error| error.to_string())?;
  } else {
    fs::remove_file(&current_path).map_err(|error| error.to_string())?;
  }

  Ok(DeletedPath { deleted_path })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  tauri::Builder::default()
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
      list_directory_tree,
      read_note,
      write_note,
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
