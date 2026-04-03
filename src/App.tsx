import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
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

type InitialState = {
  vaultRoot: string
  tree: TreeNode[]
  activeNotePath: string | null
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

type SaveState = 'idle' | 'dirty' | 'saving' | 'saved' | 'error' | 'conflict'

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

async function createNote(
  vaultRoot: string,
  parentPath: string,
  name: string,
): Promise<CreatedPath> {
  return invoke<CreatedPath>('create_note', {
    vaultRoot,
    payload: {
      parentPath,
      name,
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

function flattenTree(nodes: TreeNode[]): number {
  let count = 0
  for (const node of nodes) {
    count += 1
    count += flattenTree(node.children)
  }
  return count
}

function TreeBranch(props: {
  nodes: TreeNode[]
  activeNotePath: string | null
  onSelectNote: (notePath: string) => void
  onCreateNote: (parentPath: string) => void
  onCreateFolder: (parentPath: string) => void
}) {
  const { nodes, activeNotePath, onSelectNote, onCreateNote, onCreateFolder } =
    props

  return (
    <ul className="tree-list">
      {nodes.map((node) => {
        const isActive = node.path === activeNotePath

        return (
          <li key={node.path}>
            {node.kind === 'directory' ? (
              <details className="tree-directory" open>
                <summary>
                  <span>{node.name}</span>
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
                  </span>
                </summary>
                {node.children.length > 0 ? (
                  <TreeBranch
                    nodes={node.children}
                    activeNotePath={activeNotePath}
                    onSelectNote={onSelectNote}
                    onCreateNote={onCreateNote}
                    onCreateFolder={onCreateFolder}
                  />
                ) : (
                  <p className="tree-empty">No notes yet</p>
                )}
              </details>
            ) : (
              <button
                className={`tree-note${isActive ? ' active' : ''}`}
                onClick={() => onSelectNote(node.path)}
                type="button"
              >
                {node.name.replace(/\.md$/i, '')}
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
  const [activeNotePath, setActiveNotePath] = useState<string | null>(null)
  const [activeNote, setActiveNote] = useState<NoteDocument | null>(null)
  const [draftContent, setDraftContent] = useState('')
  const [saveState, setSaveState] = useState<SaveState>('idle')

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

      const nextActiveNotePath =
        preferredNotePath ?? initialState.activeNotePath ?? null

      setActiveNotePath(nextActiveNotePath)

      if (!nextActiveNotePath) {
        setActiveNote(null)
        setDraftContent('')
        setSaveState('idle')
        return
      }

      const document = await loadNoteDocument(vaultRoot, nextActiveNotePath)
      setActiveNote(document)
      setDraftContent(document.content)
      setSaveState('idle')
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
      setActiveNotePath(null)
      setActiveNote(null)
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
        setActiveNotePath(initialState.activeNotePath)

        if (!initialState.activeNotePath) {
          setActiveNote(null)
          setDraftContent('')
          setSaveState('idle')
          return
        }

        const document = await loadNoteDocument(
          vaultRoot,
          initialState.activeNotePath,
        )

        if (!cancelled) {
          setActiveNote(document)
          setDraftContent(document.content)
          setSaveState('idle')
        }
      } catch (cause) {
        if (!cancelled) {
          setError(
            cause instanceof Error
              ? cause.message
              : 'Unable to load the selected vault.',
          )
          setTree([])
          setActiveNotePath(null)
          setActiveNote(null)
          setDraftContent('')
          setSaveState('error')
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

  async function handleSelectNote(notePath: string) {
    if (!vaultRoot) {
      return
    }

    setActiveNotePath(notePath)
    setWorkspaceLoading(true)
    setError(null)

    try {
      const document = await loadNoteDocument(vaultRoot, notePath)
      setActiveNote(document)
      setDraftContent(document.content)
      setSaveState('idle')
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

    setError(null)
    setWorkspaceLoading(true)

    try {
      const created = await createNote(vaultRoot, parentPath, name)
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

  useEffect(() => {
    if (!activeNote || !vaultRoot) {
      return
    }

    if (draftContent === activeNote.content) {
      return
    }

    setSaveState((current) => (current === 'saving' ? current : 'dirty'))

    const timeoutId = window.setTimeout(() => {
      setSaveState('saving')

      void (async () => {
        try {
          const savedDocument = await saveNoteDocument(
            vaultRoot,
            activeNote.path,
            draftContent,
            activeNote.diskHash,
          )
          setActiveNote(savedDocument)
          setDraftContent(savedDocument.content)
          setSaveState('saved')
        } catch (cause) {
          const message =
            cause instanceof Error
              ? cause.message
              : 'Unable to save the current note.'

          if (message.includes('Conflict detected')) {
            setSaveState('conflict')
          } else {
            setSaveState('error')
          }

          setError(message)
        }
      })()
    }, 500)

    return () => {
      window.clearTimeout(timeoutId)
    }
  }, [activeNote, draftContent, vaultRoot])

  const workspaceReady = Boolean(vaultRoot && tree.length > 0)
  const noteCount = flattenTree(tree.filter((node) => node.kind === 'directory')) +
    tree.filter((node) => node.kind === 'note').length
  const saveStateLabel =
    saveState === 'dirty'
      ? 'Unsaved changes'
      : saveState === 'saving'
        ? 'Saving…'
        : saveState === 'saved'
          ? 'All changes saved'
          : saveState === 'conflict'
            ? 'Conflict detected'
          : saveState === 'error'
            ? 'Save failed'
            : 'Ready'

  return (
    <main className="app-shell">
      <section className="hero-panel">
        <p className="eyebrow">Obsidian companion editor</p>
        <h1>Basalt keeps your vault local and your structure intact.</h1>
        <p className="lede">
          Start by choosing an existing vault folder. Basalt will remember it
          locally and use that path as the root for the editor workspace.
        </p>

        <div className="status-strip" aria-live="polite">
          <span>{loading ? 'Loading saved vault…' : 'Workspace bootstrap ready'}</span>
          <span>
            {workspaceLoading
              ? 'Scanning vault…'
              : vaultRoot
                ? 'Vault remembered'
                : 'No vault selected yet'}
          </span>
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

          {workspaceReady ? (
            <TreeBranch
              nodes={tree}
              activeNotePath={activeNotePath}
              onSelectNote={handleSelectNote}
              onCreateNote={handleCreateNote}
              onCreateFolder={handleCreateFolder}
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
            <span>{activeNote ? saveStateLabel : 'No note open'}</span>
          </div>

          {activeNote ? (
            <article className="note-surface">
              <h2>{activeNote.title}</h2>
              <p className="note-meta">{activeNote.path}</p>
              <textarea
                className="note-editor"
                value={draftContent}
                onChange={(event) => {
                  setDraftContent(event.target.value)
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
