import { useEffect, useEffectEvent, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import { LazyStore } from '@tauri-apps/plugin-store'
import './App.css'

const VAULT_ROOT_KEY = 'vaultRoot'
const store = new LazyStore('basalt-settings.json')

type TreeNodeKind = 'directory' | 'note'

type TreeNode = {
  name: string
  path: string
  kind: TreeNodeKind
  children: TreeNode[]
}

type StartupSyncSummary = {
  unchangedCount: number
  reindexCount: number
  conflictCount: number
  conflictPaths: string[]
}

type InitialState = {
  vaultRoot: string
  tree: TreeNode[]
  activeNotePath: string | null
  activeNote: NoteDocument | null
  recoverableDrafts: RecoverableDraft[]
  startupSyncSummary: StartupSyncSummary
}

type NoteDocument = {
  path: string
  title: string
  content: string
  diskHash: string
}

type CreatedPath = {
  path: string
}

type DeletedPath = {
  deletedPath: string
}

type RecoverableDraft = {
  notePath: string
  content: string
  draftDiskHash: string
  currentDiskHash: string | null
  currentContent: string | null
  updatedAtMs: number
  noteExists: boolean
}

type SaveState = 'idle' | 'dirty' | 'saving' | 'saved' | 'error' | 'conflict'

type OpenDocumentSession = {
  note: NoteDocument | null
  draftContent: string
  saveState: SaveState
  lastKnownDiskHash: string | null
  conflictMessage: string | null
}

type ManagedFrontmatter = {
  parent: string
  sibling: string
  alias: string
}

type FrontmatterView = {
  fields: ManagedFrontmatter
  extraLines: string[]
  body: string
}

type QuickOpenItem = {
  title: string
  path: string
}

type DomainEvent = {
  eventType: string
  category: string
  paths: string[]
  message: string | null
}

const managedFrontmatterKeys = ['parent', 'sibling', 'alias'] as const

function createEmptySession(): OpenDocumentSession {
  return {
    note: null,
    draftContent: '',
    saveState: 'idle',
    lastKnownDiskHash: null,
    conflictMessage: null,
  }
}

function createSessionFromDocument(document: NoteDocument): OpenDocumentSession {
  return {
    note: document,
    draftContent: document.content,
    saveState: 'idle',
    lastKnownDiskHash: document.diskHash,
    conflictMessage: null,
  }
}

function updateSessionDraft(
  current: OpenDocumentSession,
  draftContent: string,
): OpenDocumentSession {
  if (!current.note) {
    return current
  }

  return {
    ...current,
    draftContent,
    saveState:
      draftContent === current.note.content
        ? 'idle'
        : 'dirty',
    conflictMessage: null,
  }
}

function createEmptyFrontmatter(): ManagedFrontmatter {
  return {
    parent: '',
    sibling: '',
    alias: '',
  }
}

function unquoteFrontmatterValue(value: string): string {
  const trimmed = value.trim()
  if (
    trimmed.length >= 2 &&
    ((trimmed.startsWith('"') && trimmed.endsWith('"')) ||
      (trimmed.startsWith("'") && trimmed.endsWith("'")))
  ) {
    const inner = trimmed.slice(1, -1)
    return inner
      .replace(/\\n/g, '\n')
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, '\\')
  }

  return trimmed
}

function quoteFrontmatterValue(value: string): string {
  return JSON.stringify(value)
}

function splitManagedFrontmatter(content: string): FrontmatterView {
  const defaultView: FrontmatterView = {
    fields: createEmptyFrontmatter(),
    extraLines: [],
    body: content,
  }

  if (!content.startsWith('---\n')) {
    return defaultView
  }

  const closingIndex = content.indexOf('\n---\n', 4)
  if (closingIndex === -1) {
    return defaultView
  }

  const rawFrontmatter = content.slice(4, closingIndex)
  const body = content.slice(closingIndex + 5)
  const fields = createEmptyFrontmatter()
  const extraLines: string[] = []

  for (const line of rawFrontmatter.split('\n')) {
    const match = line.match(/^([A-Za-z0-9_-]+):\s*(.*)$/)
    if (!match) {
      extraLines.push(line)
      continue
    }

    const [, key, rawValue] = match
    if ((managedFrontmatterKeys as readonly string[]).includes(key)) {
      fields[key as keyof ManagedFrontmatter] = unquoteFrontmatterValue(rawValue)
    } else {
      extraLines.push(line)
    }
  }

  return {
    fields,
    extraLines,
    body,
  }
}

function buildManagedDocument(view: FrontmatterView): string {
  const lines: string[] = []

  if (view.fields.parent.trim().length > 0) {
    lines.push(`parent: ${quoteFrontmatterValue(view.fields.parent.trim())}`)
  }

  if (view.fields.sibling.trim().length > 0) {
    lines.push(`sibling: ${quoteFrontmatterValue(view.fields.sibling.trim())}`)
  }

  lines.push(`alias: ${quoteFrontmatterValue(view.fields.alias.trim())}`)

  for (const line of view.extraLines) {
    lines.push(line)
  }

  const normalizedBody = view.body.replace(/^\n+/, '')
  return `---\n${lines.join('\n')}\n---\n\n${normalizedBody}`
}

async function readVaultRoot(): Promise<string | null> {
  try {
    const value = await store.get<string>(VAULT_ROOT_KEY)
    if (typeof value === 'string' && value.length > 0) {
      return value
    }
  } catch {
    // Fall back to localStorage when the app is opened in a browser-only context.
  }

  const fallback = window.localStorage.getItem(VAULT_ROOT_KEY)
  return fallback && fallback.length > 0 ? fallback : null
}

async function persistVaultRoot(path: string): Promise<void> {
  try {
    await store.set(VAULT_ROOT_KEY, path)
    await store.save()
  } catch {
    // Keep browser preview usable without Tauri plugins.
  }

  window.localStorage.setItem(VAULT_ROOT_KEY, path)
}

async function loadInitialState(vaultRoot: string): Promise<InitialState> {
  return invoke<InitialState>('get_initial_state', { vaultRoot })
}

async function loadNoteDocument(
  vaultRoot: string,
  notePath: string,
): Promise<NoteDocument> {
  return invoke<NoteDocument>('read_note', { vaultRoot, notePath })
}

async function saveNoteDocument(
  vaultRoot: string,
  notePath: string,
  content: string,
  expectedHash: string,
): Promise<NoteDocument> {
  return invoke<NoteDocument>('write_note', {
    vaultRoot,
    payload: {
      notePath,
      content,
      expectedHash,
    },
  })
}

async function startVaultWatch(vaultRoot: string): Promise<void> {
  await invoke('start_vault_watch', { vaultRoot })
}

async function stopVaultWatch(): Promise<void> {
  await invoke('stop_vault_watch')
}

async function journalNoteDraft(
  vaultRoot: string,
  notePath: string,
  content: string,
  diskHash: string,
): Promise<void> {
  await invoke('journal_note_draft', {
    vaultRoot,
    payload: {
      notePath,
      content,
      diskHash,
    },
  })
}

async function clearNoteDraft(
  vaultRoot: string,
  notePath: string,
): Promise<void> {
  await invoke('clear_note_draft', {
    vaultRoot,
    notePath,
  })
}

async function createNote(
  vaultRoot: string,
  parentPath: string,
  name: string,
  alias: string,
): Promise<CreatedPath> {
  return invoke<CreatedPath>('create_note', {
    vaultRoot,
    payload: {
      parentPath,
      name,
      alias,
    },
  })
}

async function createFolder(
  vaultRoot: string,
  parentPath: string,
  name: string,
): Promise<CreatedPath> {
  return invoke<CreatedPath>('create_folder', {
    vaultRoot,
    payload: {
      parentPath,
      name,
    },
  })
}

async function renameEntry(
  vaultRoot: string,
  path: string,
  newName: string,
): Promise<CreatedPath> {
  return invoke<CreatedPath>('rename_entry', {
    vaultRoot,
    payload: {
      path,
      newName,
    },
  })
}

async function moveEntry(
  vaultRoot: string,
  path: string,
  targetParentPath: string,
): Promise<CreatedPath> {
  return invoke<CreatedPath>('move_entry', {
    vaultRoot,
    payload: {
      path,
      targetParentPath,
    },
  })
}

async function deleteEntry(
  vaultRoot: string,
  path: string,
): Promise<DeletedPath> {
  return invoke<DeletedPath>('delete_entry', {
    vaultRoot,
    payload: { path },
  })
}

function flattenTree(nodes: TreeNode[]): number {
  let count = 0
  for (const node of nodes) {
    count += 1
    count += flattenTree(node.children)
  }
  return count
}

function normalizeLinkTarget(value: string): string {
  const trimmed = value.trim()
  const wikiMatch = trimmed.match(/^\[\[(.+?)\]\]$/)
  const unwrapped = wikiMatch ? wikiMatch[1] : trimmed
  return unwrapped.split('#')[0].split('|')[0].trim().toLowerCase()
}

function findNotePathByTitle(nodes: TreeNode[], target: string): string | null {
  const normalizedTarget = normalizeLinkTarget(target)
  if (!normalizedTarget) {
    return null
  }

  for (const node of nodes) {
    if (node.kind === 'note') {
      const noteTitle = node.name.replace(/\.md$/i, '').trim().toLowerCase()
      if (noteTitle === normalizedTarget) {
        return node.path
      }
      continue
    }

    const childMatch = findNotePathByTitle(node.children, target)
    if (childMatch) {
      return childMatch
    }
  }

  return null
}

function previewSnippet(content: string | null): string {
  if (!content) {
    return 'No current disk content available.'
  }

  return content.replace(/\s+/g, ' ').trim().slice(0, 180) || 'Empty note'
}

function flattenNotes(nodes: TreeNode[]): QuickOpenItem[] {
  const notes: QuickOpenItem[] = []

  for (const node of nodes) {
    if (node.kind === 'note') {
      notes.push({
        title: node.name.replace(/\.md$/i, ''),
        path: node.path,
      })
      continue
    }

    notes.push(...flattenNotes(node.children))
  }

  return notes
}

function scoreQuickOpen(item: QuickOpenItem, query: string): number {
  const normalizedQuery = query.trim().toLowerCase()
  if (!normalizedQuery) {
    return 0
  }

  const title = item.title.toLowerCase()
  const path = item.path.toLowerCase()

  if (title === normalizedQuery) {
    return 400
  }
  if (title.startsWith(normalizedQuery)) {
    return 300
  }
  if (title.includes(normalizedQuery)) {
    return 200
  }
  if (path.includes(normalizedQuery)) {
    return 100
  }

  return -1
}

function parentDirectoryPathForNote(notePath: string | null): string {
  if (!notePath || notePath === '/') {
    return '/'
  }

  const segments = notePath.split('/').filter(Boolean)
  if (segments.length <= 1) {
    return '/'
  }

  return `/${segments.slice(0, -1).join('/')}`
}

function breadcrumbParts(notePath: string | null): string[] {
  if (!notePath || notePath === '/') {
    return []
  }

  return notePath
    .split('/')
    .filter(Boolean)
    .map((segment) => segment.replace(/\.md$/i, ''))
}

function displayTreeName(node: TreeNode): string {
  return node.kind === 'note' ? node.name.replace(/\.md$/i, '') : node.name
}

function TreeBranch(props: {
  nodes: TreeNode[]
  activeNotePath: string | null
  inlineRenamePath: string | null
  inlineRenameValue: string
  draggedEntryPath: string | null
  dropTargetPath: string | null
  onSelectNote: (notePath: string) => void
  onCreateNote: (parentPath: string) => void
  onCreateFolder: (parentPath: string) => void
  onStartInlineRename: (path: string, currentName: string) => void
  onInlineRenameValueChange: (value: string) => void
  onCommitInlineRename: () => void
  onCancelInlineRename: () => void
  onDragStartEntry: (path: string) => void
  onDragEndEntry: () => void
  onSetDropTarget: (path: string | null) => void
  onDropEntryInto: (targetParentPath: string) => void
  onRenameEntry: (path: string) => void
  onMoveEntry: (path: string) => void
  onDeleteEntry: (path: string) => void
}) {
  const {
    nodes,
    activeNotePath,
    inlineRenamePath,
    inlineRenameValue,
    draggedEntryPath,
    dropTargetPath,
    onSelectNote,
    onCreateNote,
    onCreateFolder,
    onStartInlineRename,
    onInlineRenameValueChange,
    onCommitInlineRename,
    onCancelInlineRename,
    onDragStartEntry,
    onDragEndEntry,
    onSetDropTarget,
    onDropEntryInto,
    onRenameEntry,
    onMoveEntry,
    onDeleteEntry,
  } = props

  return (
    <ul className="tree-list">
      {nodes.map((node) => {
        const isActive = node.path === activeNotePath
        const isInlineRename = node.path === inlineRenamePath
        const isDragging = node.path === draggedEntryPath
        const isDropTarget = node.path === dropTargetPath

        return (
          <li key={node.path}>
            {node.kind === 'directory' ? (
              <details
                className={`tree-directory${isDragging ? ' dragging' : ''}${isDropTarget ? ' drop-target' : ''}`}
                open
                draggable
                onDragStart={(event) => {
                  event.stopPropagation()
                  event.dataTransfer.effectAllowed = 'move'
                  onDragStartEntry(node.path)
                }}
                onDragEnd={() => {
                  onDragEndEntry()
                }}
                onDragOver={(event) => {
                  if (!draggedEntryPath || draggedEntryPath === node.path) {
                    return
                  }
                  event.preventDefault()
                  event.dataTransfer.dropEffect = 'move'
                  onSetDropTarget(node.path)
                }}
                onDragLeave={(event) => {
                  if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
                    onSetDropTarget(null)
                  }
                }}
                onDrop={(event) => {
                  event.preventDefault()
                  event.stopPropagation()
                  onDropEntryInto(node.path)
                }}
              >
                <summary>
                  {isInlineRename ? (
                    <input
                      autoFocus
                      className="tree-inline-rename"
                      type="text"
                      value={inlineRenameValue}
                      onClick={(event) => {
                        event.stopPropagation()
                      }}
                      onChange={(event) => {
                        onInlineRenameValueChange(event.target.value)
                      }}
                      onBlur={() => {
                        void onCommitInlineRename()
                      }}
                      onKeyDown={(event) => {
                        if (event.key === 'Enter') {
                          event.preventDefault()
                          void onCommitInlineRename()
                        }
                        if (event.key === 'Escape') {
                          event.preventDefault()
                          onCancelInlineRename()
                        }
                      }}
                    />
                  ) : (
                    <span
                      onDoubleClick={(event) => {
                        event.preventDefault()
                        event.stopPropagation()
                        onStartInlineRename(node.path, displayTreeName(node))
                      }}
                    >
                      {node.name}
                    </span>
                  )}
                  <span className="tree-actions">
                    <button
                      type="button"
                      onClick={(event) => {
                        event.preventDefault()
                        event.stopPropagation()
                        onCreateNote(node.path)
                      }}
                    >
                      + note
                    </button>
                    <button
                      type="button"
                      onClick={(event) => {
                        event.preventDefault()
                        event.stopPropagation()
                        onCreateFolder(node.path)
                      }}
                    >
                      + folder
                    </button>
                    <button
                      type="button"
                      onClick={(event) => {
                        event.preventDefault()
                        event.stopPropagation()
                        onRenameEntry(node.path)
                      }}
                    >
                      rename
                    </button>
                    <button
                      type="button"
                      onClick={(event) => {
                        event.preventDefault()
                        event.stopPropagation()
                        onMoveEntry(node.path)
                      }}
                    >
                      move
                    </button>
                    <button
                      type="button"
                      onClick={(event) => {
                        event.preventDefault()
                        event.stopPropagation()
                        onDeleteEntry(node.path)
                      }}
                    >
                      delete
                    </button>
                  </span>
                </summary>
                {node.children.length > 0 ? (
                  <TreeBranch
                    nodes={node.children}
                    activeNotePath={activeNotePath}
                    inlineRenamePath={inlineRenamePath}
                    inlineRenameValue={inlineRenameValue}
                    draggedEntryPath={draggedEntryPath}
                    dropTargetPath={dropTargetPath}
                    onSelectNote={onSelectNote}
                    onCreateNote={onCreateNote}
                    onCreateFolder={onCreateFolder}
                    onStartInlineRename={onStartInlineRename}
                    onInlineRenameValueChange={onInlineRenameValueChange}
                    onCommitInlineRename={onCommitInlineRename}
                    onCancelInlineRename={onCancelInlineRename}
                    onDragStartEntry={onDragStartEntry}
                    onDragEndEntry={onDragEndEntry}
                    onSetDropTarget={onSetDropTarget}
                    onDropEntryInto={onDropEntryInto}
                    onRenameEntry={onRenameEntry}
                    onMoveEntry={onMoveEntry}
                    onDeleteEntry={onDeleteEntry}
                  />
                ) : (
                  <p className="tree-empty">No notes yet</p>
                )}
              </details>
            ) : (
              <button
                className={`tree-note${isActive ? ' active' : ''}${isDragging ? ' dragging' : ''}`}
                onClick={() => onSelectNote(node.path)}
                type="button"
                draggable
                onDragStart={(event) => {
                  event.stopPropagation()
                  event.dataTransfer.effectAllowed = 'move'
                  onDragStartEntry(node.path)
                }}
                onDragEnd={() => {
                  onDragEndEntry()
                }}
              >
                {isInlineRename ? (
                  <input
                    autoFocus
                    className="tree-inline-rename"
                    type="text"
                    value={inlineRenameValue}
                    onClick={(event) => {
                      event.preventDefault()
                      event.stopPropagation()
                    }}
                    onChange={(event) => {
                      onInlineRenameValueChange(event.target.value)
                    }}
                    onBlur={() => {
                      void onCommitInlineRename()
                    }}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter') {
                        event.preventDefault()
                        void onCommitInlineRename()
                      }
                      if (event.key === 'Escape') {
                        event.preventDefault()
                        onCancelInlineRename()
                      }
                    }}
                  />
                ) : (
                  <span
                    onDoubleClick={(event) => {
                      event.preventDefault()
                      event.stopPropagation()
                      onStartInlineRename(node.path, displayTreeName(node))
                    }}
                  >
                    {displayTreeName(node)}
                  </span>
                )}
                <span className="tree-actions inline-note-actions">
                  <button
                    type="button"
                    onClick={(event) => {
                      event.preventDefault()
                      event.stopPropagation()
                      onRenameEntry(node.path)
                    }}
                  >
                    rename
                  </button>
                  <button
                    type="button"
                    onClick={(event) => {
                      event.preventDefault()
                      event.stopPropagation()
                      onMoveEntry(node.path)
                    }}
                  >
                    move
                  </button>
                  <button
                    type="button"
                    onClick={(event) => {
                      event.preventDefault()
                      event.stopPropagation()
                      onDeleteEntry(node.path)
                    }}
                  >
                    delete
                  </button>
                </span>
              </button>
            )}
          </li>
        )
      })}
    </ul>
  )
}

function App() {
  const [vaultRoot, setVaultRoot] = useState<string | null>(null)
  const [loading, setLoading] = useState(true)
  const [picking, setPicking] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [workspaceLoading, setWorkspaceLoading] = useState(false)
  const [tree, setTree] = useState<TreeNode[]>([])
  const [recoverableDrafts, setRecoverableDrafts] = useState<RecoverableDraft[]>([])
  const [startupSyncSummary, setStartupSyncSummary] = useState<StartupSyncSummary | null>(null)
  const [activeNotePath, setActiveNotePath] = useState<string | null>(null)
  const [lastFsEvent, setLastFsEvent] = useState<string | null>(null)
  const [inlineRenamePath, setInlineRenamePath] = useState<string | null>(null)
  const [inlineRenameValue, setInlineRenameValue] = useState('')
  const [draggedEntryPath, setDraggedEntryPath] = useState<string | null>(null)
  const [dropTargetPath, setDropTargetPath] = useState<string | null>(null)
  const [quickOpenVisible, setQuickOpenVisible] = useState(false)
  const [quickOpenQuery, setQuickOpenQuery] = useState('')
  const [openSession, setOpenSession] = useState<OpenDocumentSession>(
    createEmptySession(),
  )
  const noteView = openSession.note
    ? splitManagedFrontmatter(openSession.draftContent)
    : null
  const siblingTargetPath =
    noteView?.fields.sibling.trim()
      ? findNotePathByTitle(tree, noteView.fields.sibling)
      : null
  const activeBreadcrumb = breadcrumbParts(activeNotePath)
  const quickOpenItems = flattenNotes(tree)
  const quickOpenResults = quickOpenItems
    .map((item) => ({
      item,
      score: scoreQuickOpen(item, quickOpenQuery),
    }))
    .filter((entry) => (quickOpenQuery.trim() ? entry.score >= 0 : true))
    .sort((left, right) => right.score - left.score || left.item.title.localeCompare(right.item.title))
    .slice(0, 12)
    .map((entry) => entry.item)
  const handleKeyboardNewNote = useEffectEvent(() => {
    void handleCreateNote(parentDirectoryPathForNote(activeNotePath))
  })
  const handleKeyboardQuickOpen = useEffectEvent(() => {
    setQuickOpenVisible(true)
    setQuickOpenQuery('')
  })

  function remapActivePath(
    currentActivePath: string | null,
    sourcePath: string,
    targetPath: string | null,
  ) {
    if (!currentActivePath) {
      return currentActivePath
    }

    if (currentActivePath === sourcePath) {
      return targetPath
    }

    if (
      sourcePath !== '/' &&
      currentActivePath.startsWith(`${sourcePath}/`) &&
      targetPath
    ) {
      return currentActivePath.replace(sourcePath, targetPath)
    }

    return currentActivePath
  }

  useEffect(() => {
    let cancelled = false

    void (async () => {
      try {
        const savedRoot = await readVaultRoot()
        if (!cancelled) {
          setVaultRoot(savedRoot)
        }
      } catch (cause) {
        if (!cancelled) {
          setError(
            cause instanceof Error
              ? cause.message
              : 'Failed to load the saved vault root.',
          )
        }
      } finally {
        if (!cancelled) {
          setLoading(false)
        }
      }
    })()

    return () => {
      cancelled = true
    }
  }, [])

  async function handlePickVaultRoot() {
    setPicking(true)
    setError(null)

    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Select your Obsidian vault',
      })

      if (typeof selected !== 'string' || selected.length === 0) {
        return
      }

      await persistVaultRoot(selected)
      setVaultRoot(selected)
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to select a vault folder.',
      )
    } finally {
      setPicking(false)
    }
  }

  async function refreshWorkspace(preferredNotePath?: string | null) {
    if (!vaultRoot) {
      return
    }

    setWorkspaceLoading(true)

    try {
      const initialState = await loadInitialState(vaultRoot)
      setTree(initialState.tree)
      setStartupSyncSummary(initialState.startupSyncSummary)
      setRecoverableDrafts(initialState.recoverableDrafts)
      setInlineRenamePath(null)
      setInlineRenameValue('')
      setDraggedEntryPath(null)
      setDropTargetPath(null)

      const nextActiveNotePath =
        preferredNotePath ?? initialState.activeNotePath ?? null

      setActiveNotePath(nextActiveNotePath)

      if (!nextActiveNotePath) {
        setOpenSession(createEmptySession())
        return
      }

      if (
        initialState.activeNote &&
        nextActiveNotePath === initialState.activeNote.path
      ) {
        setOpenSession(createSessionFromDocument(initialState.activeNote))
      } else {
        const document = await loadNoteDocument(vaultRoot, nextActiveNotePath)
        setOpenSession(createSessionFromDocument(document))
      }
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to refresh the workspace.',
      )
    } finally {
      setWorkspaceLoading(false)
    }
  }

  useEffect(() => {
    if (!vaultRoot) {
      setTree([])
      setStartupSyncSummary(null)
      setActiveNotePath(null)
      setLastFsEvent(null)
      setInlineRenamePath(null)
      setInlineRenameValue('')
      setDraggedEntryPath(null)
      setDropTargetPath(null)
      setOpenSession(createEmptySession())
      return
    }

    let cancelled = false
    setWorkspaceLoading(true)
    setError(null)

    void (async () => {
      try {
        const initialState = await loadInitialState(vaultRoot)
        if (cancelled) {
          return
        }

        setTree(initialState.tree)
        setStartupSyncSummary(initialState.startupSyncSummary)
        setRecoverableDrafts(initialState.recoverableDrafts)
        setInlineRenamePath(null)
        setInlineRenameValue('')
        setDraggedEntryPath(null)
        setDropTargetPath(null)
        setActiveNotePath(initialState.activeNotePath)

        if (!initialState.activeNotePath) {
          setOpenSession(createEmptySession())
          return
        }

        if (!cancelled) {
          if (initialState.activeNote) {
            setOpenSession(createSessionFromDocument(initialState.activeNote))
          } else {
            setOpenSession(createEmptySession())
          }
        }
      } catch (cause) {
        if (!cancelled) {
          setError(
            cause instanceof Error
              ? cause.message
              : 'Unable to load the selected vault.',
          )
          setTree([])
          setStartupSyncSummary(null)
          setActiveNotePath(null)
          setOpenSession({
            ...createEmptySession(),
            saveState: 'error',
          })
        }
      } finally {
        if (!cancelled) {
          setWorkspaceLoading(false)
        }
      }
    })()

    return () => {
      cancelled = true
    }
  }, [vaultRoot])

  useEffect(() => {
    let unlisten: UnlistenFn | null = null
    let cancelled = false

    if (!vaultRoot) {
      void stopVaultWatch().catch(() => {})
      return
    }

    void (async () => {
      try {
        await startVaultWatch(vaultRoot)
        unlisten = await listen<DomainEvent>('vault://domain-event', (event) => {
          const payload = event.payload
          if (!payload) {
            return
          }
          const pathSummary =
            payload.paths.length > 0 ? payload.paths.slice(0, 2).join(', ') : 'no paths'
          setLastFsEvent(
            `${payload.eventType} [${payload.category}]: ${payload.message ?? pathSummary}`,
          )
        })
      } catch {
        if (!cancelled) {
          setLastFsEvent('Watcher unavailable')
        }
      }
    })()

    return () => {
      cancelled = true
      if (unlisten) {
        void unlisten()
      }
      void stopVaultWatch().catch(() => {})
    }
  }, [vaultRoot])

  async function handleRestoreDraft(draft: RecoverableDraft) {
    if (!vaultRoot) {
      return
    }

    if (!draft.noteExists) {
      setError(
        'This recovery draft belongs to a note that no longer exists on disk. Discard it or restore support for deleted notes later.',
      )
      return
    }

    setWorkspaceLoading(true)
    setError(null)

    try {
      const document = await loadNoteDocument(vaultRoot, draft.notePath)
      setActiveNotePath(draft.notePath)
      setOpenSession({
        note: document,
        draftContent: draft.content,
        saveState: 'dirty',
        lastKnownDiskHash: document.diskHash,
        conflictMessage: 'Recovered unsaved draft loaded into the editor.',
      })
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to restore the selected draft.',
      )
    } finally {
      setWorkspaceLoading(false)
    }
  }

  async function handleDiscardDraft(notePath: string) {
    if (!vaultRoot) {
      return
    }

    try {
      await clearNoteDraft(vaultRoot, notePath)
      setRecoverableDrafts((current) =>
        current.filter((draft) => draft.notePath !== notePath),
      )
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to discard the selected draft.',
      )
    }
  }

  async function handleSelectNote(notePath: string) {
    if (!vaultRoot) {
      return
    }

    setActiveNotePath(notePath)
    setWorkspaceLoading(true)
    setError(null)

    try {
      const document = await loadNoteDocument(vaultRoot, notePath)
      setOpenSession(createSessionFromDocument(document))
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to read the selected note.',
      )
    } finally {
      setWorkspaceLoading(false)
    }
  }

  async function handleCreateNote(parentPath: string) {
    if (!vaultRoot) {
      return
    }

    const name = window.prompt('New note name')
    if (!name) {
      return
    }

    const alias = window.prompt('Optional alias', '') ?? ''

    setError(null)
    setWorkspaceLoading(true)

    try {
      const created = await createNote(vaultRoot, parentPath, name, alias)
      await refreshWorkspace(created.path)
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to create the note.',
      )
      setWorkspaceLoading(false)
    }
  }

  async function handleCreateFolder(parentPath: string) {
    if (!vaultRoot) {
      return
    }

    const name = window.prompt('New folder name')
    if (!name) {
      return
    }

    setError(null)
    setWorkspaceLoading(true)

    try {
      await createFolder(vaultRoot, parentPath, name)
      await refreshWorkspace(activeNotePath)
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to create the folder.',
      )
      setWorkspaceLoading(false)
    }
  }

  async function handleRenameEntry(path: string) {
    if (!vaultRoot) {
      return
    }

    const nextName = window.prompt('Rename to')
    if (!nextName) {
      return
    }

    setError(null)
    setWorkspaceLoading(true)

    try {
      const renamed = await renameEntry(vaultRoot, path, nextName)
      await refreshWorkspace(remapActivePath(activeNotePath, path, renamed.path))
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to rename the selected entry.',
      )
      setWorkspaceLoading(false)
    }
  }

  function handleStartInlineRename(path: string, currentName: string) {
    setInlineRenamePath(path)
    setInlineRenameValue(currentName)
  }

  function handleCancelInlineRename() {
    setInlineRenamePath(null)
    setInlineRenameValue('')
  }

  async function handleCommitInlineRename() {
    if (!vaultRoot || !inlineRenamePath) {
      return
    }

    const nextName = inlineRenameValue.trim()
    const renamePath = inlineRenamePath
    handleCancelInlineRename()

    if (!nextName) {
      return
    }

    setError(null)
    setWorkspaceLoading(true)

    try {
      const renamed = await renameEntry(vaultRoot, renamePath, nextName)
      await refreshWorkspace(remapActivePath(activeNotePath, renamePath, renamed.path))
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to rename the selected entry.',
      )
      setWorkspaceLoading(false)
    }
  }

  async function handleMoveEntry(path: string) {
    if (!vaultRoot) {
      return
    }

    const targetParentPath = window.prompt('Move to parent path', '/')
    if (!targetParentPath) {
      return
    }

    setError(null)
    setWorkspaceLoading(true)

    try {
      const moved = await moveEntry(vaultRoot, path, targetParentPath)
      await refreshWorkspace(remapActivePath(activeNotePath, path, moved.path))
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to move the selected entry.',
      )
      setWorkspaceLoading(false)
    }
  }

  async function handleDeleteEntry(path: string) {
    if (!vaultRoot) {
      return
    }

    const confirmed = window.confirm(`Delete ${path}?`)
    if (!confirmed) {
      return
    }

    setError(null)
    setWorkspaceLoading(true)

    try {
      const deleted = await deleteEntry(vaultRoot, path)
      const nextActivePath = remapActivePath(activeNotePath, deleted.deletedPath, null)
      await refreshWorkspace(nextActivePath)
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to delete the selected entry.',
      )
      setWorkspaceLoading(false)
    }
  }

  async function handleDropEntryInto(targetParentPath: string) {
    if (!vaultRoot || !draggedEntryPath) {
      return
    }

    const sourcePath = draggedEntryPath
    setDraggedEntryPath(null)
    setDropTargetPath(null)
    setError(null)
    setWorkspaceLoading(true)

    try {
      const moved = await moveEntry(vaultRoot, sourcePath, targetParentPath)
      await refreshWorkspace(remapActivePath(activeNotePath, sourcePath, moved.path))
    } catch (cause) {
      setError(
        cause instanceof Error
          ? cause.message
          : 'Unable to move the dragged entry.',
      )
      setWorkspaceLoading(false)
    }
  }

  useEffect(() => {
    if (!openSession.note || !vaultRoot) {
      return
    }

    const sessionNote = openSession.note
    const expectedHash =
      openSession.lastKnownDiskHash ?? sessionNote.diskHash

    if (openSession.draftContent === sessionNote.content) {
      return
    }

    if (
      openSession.saveState === 'saving' ||
      openSession.saveState === 'conflict'
    ) {
      return
    }

    setOpenSession((current) => ({
      ...current,
      saveState: current.saveState === 'saving' ? current.saveState : 'dirty',
    }))

    const timeoutId = window.setTimeout(() => {
      setOpenSession((current) => ({
        ...current,
        saveState: 'saving',
        conflictMessage: null,
      }))

      void (async () => {
        try {
          const savedDocument = await saveNoteDocument(
            vaultRoot,
            sessionNote.path,
            openSession.draftContent,
            expectedHash,
          )
          setOpenSession({
            note: savedDocument,
            draftContent: savedDocument.content,
            saveState: 'saved',
            lastKnownDiskHash: savedDocument.diskHash,
            conflictMessage: null,
          })
          void clearNoteDraft(vaultRoot, savedDocument.path).catch(() => {
            // Draft cleanup should not turn a successful save into a visible failure.
          })
        } catch (cause) {
          const message =
            cause instanceof Error
              ? cause.message
              : 'Unable to save the current note.'

          if (message.includes('Conflict detected')) {
            setOpenSession((current) => ({
              ...current,
              saveState: 'conflict',
              conflictMessage: message,
            }))
          } else {
            setOpenSession((current) => ({
              ...current,
              saveState: 'error',
              conflictMessage: null,
            }))
          }

          setError(message)
        }
      })()
    }, 500)

    return () => {
      window.clearTimeout(timeoutId)
    }
  }, [openSession, vaultRoot])

  useEffect(() => {
    function handleKeyDown(event: KeyboardEvent) {
      if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) {
        return
      }

      if (event.key.toLowerCase() !== 'n') {
        return
      }

      const target = event.target
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT')
      ) {
        return
      }

      event.preventDefault()
      handleKeyboardNewNote()
    }

    window.addEventListener('keydown', handleKeyDown)
    return () => {
      window.removeEventListener('keydown', handleKeyDown)
    }
  }, [])

  useEffect(() => {
    function handleKeyDown(event: KeyboardEvent) {
      if (
        (event.metaKey || event.ctrlKey) &&
        !event.shiftKey &&
        !event.altKey &&
        event.key.toLowerCase() === 'p'
      ) {
        event.preventDefault()
        handleKeyboardQuickOpen()
        return
      }

      if (event.key === 'Escape') {
        setQuickOpenVisible(false)
      }
    }

    window.addEventListener('keydown', handleKeyDown)
    return () => {
      window.removeEventListener('keydown', handleKeyDown)
    }
  }, [])

  useEffect(() => {
    if (!openSession.note || !vaultRoot) {
      return
    }

    const sessionNote = openSession.note
    const expectedHash =
      openSession.lastKnownDiskHash ?? sessionNote.diskHash

    if (openSession.draftContent === sessionNote.content) {
      return
    }

    const timeoutId = window.setTimeout(() => {
      void journalNoteDraft(
        vaultRoot,
        sessionNote.path,
        openSession.draftContent,
        expectedHash,
      ).catch((cause) => {
        setError(
          cause instanceof Error
            ? cause.message
            : 'Unable to checkpoint the current draft.',
        )
      })
    }, 900)

    return () => {
      window.clearTimeout(timeoutId)
    }
  }, [openSession, vaultRoot])

  const workspaceReady = Boolean(vaultRoot && tree.length > 0)
  const noteCount = flattenTree(tree.filter((node) => node.kind === 'directory')) +
    tree.filter((node) => node.kind === 'note').length
  const saveStateLabel =
    openSession.saveState === 'dirty'
      ? 'Unsaved changes'
      : openSession.saveState === 'saving'
        ? 'Saving…'
        : openSession.saveState === 'saved'
          ? 'All changes saved'
          : openSession.saveState === 'conflict'
            ? 'Conflict detected'
          : openSession.saveState === 'error'
            ? 'Save failed'
            : 'Ready'
  const systemStatuses = [
    loading
      ? 'Loading saved vault…'
      : vaultRoot
        ? 'Vault remembered'
        : 'No vault selected yet',
    workspaceLoading
      ? 'Background indexing: scanning vault'
      : startupSyncSummary
        ? `Startup sync: ${startupSyncSummary.unchangedCount} unchanged, ${startupSyncSummary.reindexCount} reindex`
        : workspaceReady
          ? `Index ready: ${noteCount} items`
          : 'Index idle',
    startupSyncSummary?.conflictCount
      ? `Startup conflicts: ${startupSyncSummary.conflictCount}`
      : 'Startup conflicts: clear',
    recoverableDrafts.length > 0
      ? `Recovered drafts: ${recoverableDrafts.length} need review`
      : 'Recovery clear',
    lastFsEvent ? `Watcher: ${lastFsEvent}` : 'Watcher active',
    openSession.note
      ? `Editor: ${saveStateLabel}`
      : 'Editor: no note open',
  ]

  return (
    <main className="app-shell">
      {quickOpenVisible ? (
        <div className="quick-open-overlay" onClick={() => setQuickOpenVisible(false)}>
          <section
            className="quick-open-dialog"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="panel-heading">
              <p className="card-label">Quick open</p>
              <span>{quickOpenResults.length} matches</span>
            </div>
            <input
              autoFocus
              className="quick-open-input"
              placeholder="Search note title or path"
              type="text"
              value={quickOpenQuery}
              onChange={(event) => setQuickOpenQuery(event.target.value)}
            />
            <div className="quick-open-results">
              {quickOpenResults.length > 0 ? (
                quickOpenResults.map((item) => (
                  <button
                    key={item.path}
                    className="quick-open-item"
                    type="button"
                    onClick={() => {
                      setQuickOpenVisible(false)
                      void handleSelectNote(item.path)
                    }}
                  >
                    <strong>{item.title}</strong>
                    <span>{item.path}</span>
                  </button>
                ))
              ) : (
                <p className="workspace-placeholder">No matching notes.</p>
              )}
            </div>
          </section>
        </div>
      ) : null}
      <section className="hero-panel">
        <p className="eyebrow">Obsidian companion editor</p>
        <h1>Basalt keeps your vault local and your structure intact.</h1>
        <p className="lede">
          Start by choosing an existing vault folder. Basalt will remember it
          locally and use that path as the root for the editor workspace.
        </p>

        <div className="status-strip" aria-live="polite">
          {systemStatuses.map((status) => (
            <span key={status}>{status}</span>
          ))}
        </div>
      </section>

      <section className="picker-panel">
        <div className="picker-card">
          <p className="card-label">Vault root</p>
          <div className="vault-path" title={vaultRoot ?? 'No vault selected'}>
            {vaultRoot ?? 'Choose an Obsidian vault folder to continue.'}
          </div>

          <div className="actions">
            <button
              className="primary-action"
              onClick={() => void handlePickVaultRoot()}
              disabled={loading || picking}
            >
              {picking
                ? 'Opening picker…'
                : vaultRoot
                  ? 'Change vault root'
                  : 'Select vault root'}
            </button>
          </div>

          {error ? <p className="message error">{error}</p> : null}
          {recoverableDrafts.length > 0 ? (
            <section className="recovery-panel">
              <p className="preview-kicker">Recovered drafts</p>
              <h2>{recoverableDrafts.length} draft{recoverableDrafts.length === 1 ? '' : 's'} need review</h2>
              <div className="recovery-list">
                {recoverableDrafts.map((draft) => (
                  <article key={draft.notePath} className="recovery-card">
                    <div className="recovery-header">
                      <strong>{draft.notePath}</strong>
                      <span>
                        {new Date(draft.updatedAtMs).toLocaleString()}
                      </span>
                    </div>
                    <div className="recovery-diff">
                      <div>
                        <p className="preview-kicker">Recovered draft</p>
                        <p>{previewSnippet(draft.content)}</p>
                      </div>
                      <div>
                        <p className="preview-kicker">Current disk</p>
                        <p>
                          {draft.noteExists
                            ? previewSnippet(draft.currentContent)
                            : 'Note no longer exists on disk.'}
                        </p>
                      </div>
                    </div>
                    <div className="tree-actions">
                      <button
                        type="button"
                        onClick={() => void handleRestoreDraft(draft)}
                        disabled={!draft.noteExists}
                      >
                        Restore into editor
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleDiscardDraft(draft.notePath)}
                      >
                        Discard draft
                      </button>
                    </div>
                  </article>
                ))}
              </div>
            </section>
          ) : null}
          {startupSyncSummary?.conflictCount ? (
            <section className="recovery-panel startup-sync-panel">
              <p className="preview-kicker">Startup sync</p>
              <h2>{startupSyncSummary.conflictCount} note{startupSyncSummary.conflictCount === 1 ? '' : 's'} need conflict review</h2>
              <p>
                These notes changed on disk while a recoverable unsaved draft also exists.
                Basalt blocked automatic overwrite and left them for explicit review.
              </p>
              <div className="conflict-path-list">
                {startupSyncSummary.conflictPaths.map((path) => (
                  <span key={path} className="note-chip unresolved">{path}</span>
                ))}
              </div>
            </section>
          ) : null}

          <div className="preview-grid">
            <article>
              <p className="preview-kicker">Repository</p>
              <h2>{workspaceReady ? `${noteCount} nodes indexed` : 'Awaiting vault load'}</h2>
              <p>
                Basalt now asks the Rust side for the tree structure and opens
                the first markdown note as the initial workspace document.
              </p>
            </article>
            <article>
              <p className="preview-kicker">Next</p>
              <h2>Mutations + frontmatter</h2>
              <p>
                The next implementation step is write commands, frontmatter
                sync, and tree interactions such as rename and add-child flows.
              </p>
            </article>
          </div>
        </div>
      </section>

      <section className="workspace-shell">
        <aside className="tree-panel">
          <div className="panel-heading">
            <p className="card-label">Tree</p>
            <span>{tree.length > 0 ? `${noteCount} items` : 'No notes yet'}</span>
          </div>

          <div className="root-actions">
            <button type="button" onClick={() => void handleCreateNote('/')}>
              New root note
            </button>
            <button type="button" onClick={() => void handleCreateFolder('/')}>
              New root folder
            </button>
          </div>
          <div
            className={`tree-root-dropzone${dropTargetPath === '/' ? ' active' : ''}`}
            onDragOver={(event) => {
              if (!draggedEntryPath) {
                return
              }
              event.preventDefault()
              event.dataTransfer.dropEffect = 'move'
              setDropTargetPath('/')
            }}
            onDragLeave={(event) => {
              if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
                setDropTargetPath(null)
              }
            }}
            onDrop={(event) => {
              event.preventDefault()
              event.stopPropagation()
              void handleDropEntryInto('/')
            }}
          >
            Drop here to move into vault root
          </div>

          {workspaceReady ? (
            <TreeBranch
              nodes={tree}
              activeNotePath={activeNotePath}
              inlineRenamePath={inlineRenamePath}
              inlineRenameValue={inlineRenameValue}
              draggedEntryPath={draggedEntryPath}
              dropTargetPath={dropTargetPath}
              onSelectNote={handleSelectNote}
              onCreateNote={handleCreateNote}
              onCreateFolder={handleCreateFolder}
              onStartInlineRename={handleStartInlineRename}
              onInlineRenameValueChange={setInlineRenameValue}
              onCommitInlineRename={handleCommitInlineRename}
              onCancelInlineRename={handleCancelInlineRename}
              onDragStartEntry={setDraggedEntryPath}
              onDragEndEntry={() => {
                setDraggedEntryPath(null)
                setDropTargetPath(null)
              }}
              onSetDropTarget={setDropTargetPath}
              onDropEntryInto={(targetParentPath) => {
                void handleDropEntryInto(targetParentPath)
              }}
              onRenameEntry={handleRenameEntry}
              onMoveEntry={handleMoveEntry}
              onDeleteEntry={handleDeleteEntry}
            />
          ) : (
            <p className="workspace-placeholder">
              Select a vault that contains markdown notes to populate the tree.
            </p>
          )}
        </aside>

        <section className="editor-panel">
          <div className="panel-heading">
            <p className="card-label">Editor shell</p>
            <span>{openSession.note ? saveStateLabel : 'No note open'}</span>
          </div>
          <div className="editor-status-strip" aria-live="polite">
            <span>{workspaceLoading ? 'Index catching up' : 'Index idle'}</span>
            <span>
              {recoverableDrafts.length > 0
                ? `${recoverableDrafts.length} recovered draft${recoverableDrafts.length === 1 ? '' : 's'} pending`
                : 'No recovered drafts pending'}
            </span>
            <span>
              {openSession.conflictMessage
                ? 'External or recovered state needs review'
                : 'Session in sync'}
            </span>
          </div>

          {openSession.note ? (
            <article className="note-surface">
              {activeBreadcrumb.length > 0 ? (
                <p className="note-breadcrumb" aria-label="Note path">
                  {activeBreadcrumb.map((segment, index) => (
                    <span key={`${segment}-${index}`}>
                      {index > 0 ? <span className="breadcrumb-separator">›</span> : null}
                      <span>{segment}</span>
                    </span>
                  ))}
                </p>
              ) : null}
              <h2>{openSession.note.title}</h2>
              <p className="note-meta">{openSession.note.path}</p>
              {openSession.conflictMessage ? (
                <p className="message error">{openSession.conflictMessage}</p>
              ) : null}
              {noteView?.fields.sibling.trim() ? (
                <div className="note-links">
                  <span className="note-links-label">Sibling</span>
                  {siblingTargetPath ? (
                    <button
                      className="note-chip"
                      type="button"
                      onClick={() => void handleSelectNote(siblingTargetPath)}
                    >
                      ↔ {noteView.fields.sibling}
                    </button>
                  ) : (
                    <span className="note-chip unresolved">
                      ↔ {noteView.fields.sibling}
                    </span>
                  )}
                </div>
              ) : null}
              {noteView ? (
                <details className="frontmatter-panel" open>
                  <summary>Frontmatter</summary>
                  <div className="frontmatter-grid">
                    {managedFrontmatterKeys.map((key) => (
                      <label key={key} className="frontmatter-field">
                        <span>{key}</span>
                        <input
                          type="text"
                          value={noteView.fields[key]}
                          onChange={(event) => {
                            setOpenSession((current) =>
                              updateSessionDraft(current, buildManagedDocument({
                                ...noteView,
                                fields: {
                                  ...noteView.fields,
                                  [key]: event.target.value,
                                },
                              })),
                            )
                          }}
                        />
                      </label>
                    ))}
                  </div>
                </details>
              ) : null}
              <textarea
                className="note-editor"
                value={noteView?.body ?? openSession.draftContent}
                onChange={(event) => {
                  setOpenSession((current) =>
                    updateSessionDraft(current, buildManagedDocument({
                      fields: noteView?.fields ?? createEmptyFrontmatter(),
                      extraLines: noteView?.extraLines ?? [],
                      body: event.target.value,
                    })),
                  )
                }}
                spellCheck={false}
              />
            </article>
          ) : (
            <p className="workspace-placeholder">
              Open a note from the tree to inspect its raw markdown content.
            </p>
          )}
        </section>
      </section>
    </main>
  )
}

export default App
