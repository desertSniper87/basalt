import { useEffect, useState } from 'react'
import { open } from '@tauri-apps/plugin-dialog'
import { LazyStore } from '@tauri-apps/plugin-store'
import './App.css'

const VAULT_ROOT_KEY = 'vaultRoot'
const store = new LazyStore('basalt-settings.json')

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

function App() {
  const [vaultRoot, setVaultRoot] = useState<string | null>(null)
  const [loading, setLoading] = useState(true)
  const [picking, setPicking] = useState(false)
  const [error, setError] = useState<string | null>(null)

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
          <span>{vaultRoot ? 'Vault remembered' : 'No vault selected yet'}</span>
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
              <p className="preview-kicker">Phase 1</p>
              <h2>Persist the vault root</h2>
              <p>
                The selected path is stored in the Tauri store and mirrored to
                local browser storage as a preview fallback.
              </p>
            </article>
            <article>
              <p className="preview-kicker">Next</p>
              <h2>Tree + editor shell</h2>
              <p>
                The next implementation step is wiring the selected root into
                the repository layer and rendering the initial workspace shell.
              </p>
            </article>
          </div>
        </div>
      </section>
    </main>
  )
}

export default App
