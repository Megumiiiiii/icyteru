import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import type { AgentProfile } from '../shared/protocol'

export function GroupCreateModal({ profiles, onClose }: { profiles: AgentProfile[]; onClose: () => void }) {
  const [name, setName] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const inputRef = useRef<HTMLInputElement | null>(null)

  useEffect(() => {
    inputRef.current?.focus()
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        onClose()
      }
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [onClose])

  function toggle(profile: string) {
    setError('')
    setSelected(prev => prev.includes(profile)
      ? prev.filter(item => item !== profile)
      : (prev.length >= 6 ? prev : [...prev, profile]))
  }

  async function submit() {
    const title = name.trim()
    if (!title) {
      setError('Give the group a name.')
      return
    }
    if (selected.length < 2) {
      setError('Pick at least two agents.')
      return
    }
    if (!window.icyteru.createGroup) {
      setError('Groups need a newer Hermes gateway.')
      return
    }
    setBusy(true)
    setError('')
    try {
      await window.icyteru.createGroup(title, selected)
      onClose()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not create the group.')
    } finally {
      setBusy(false)
    }
  }

  return createPortal(
    <div className="group-modal-backdrop" role="dialog" aria-modal="true" aria-label="New group" onClick={onClose}>
      <div className="group-modal" onClick={event => event.stopPropagation()}>
        <header className="group-modal-head">
          <div>
            <h3>New group</h3>
            <p className="hint">Pick 2–6 agents. Everyone replies in the same room.</p>
          </div>
          <button type="button" className="ghost tiny" onClick={onClose}>Close</button>
        </header>
        <label className="group-field">
          <span>Group name</span>
          <input
            ref={inputRef}
            value={name}
            onChange={event => setName(event.target.value)}
            placeholder="e.g. House meeting"
            maxLength={80}
          />
        </label>
        <fieldset className="group-members">
          <legend>Members ({selected.length}/6)</legend>
          {profiles.map(profile => (
            <label key={`${profile.gatewayId}:${profile.name}`} className={selected.includes(profile.name) ? 'group-member on' : 'group-member'}>
              <input
                type="checkbox"
                checked={selected.includes(profile.name)}
                onChange={() => toggle(profile.name)}
              />
              <span>{profile.label}</span>
            </label>
          ))}
          {profiles.length < 2 && <p className="hint">You need at least two agents on this gateway to start a group.</p>}
        </fieldset>
        {error && <p className="inline-error" role="alert">{error}</p>}
        <footer className="group-modal-foot">
          <button type="button" className="ghost" onClick={onClose} disabled={busy}>Cancel</button>
          <button type="button" className="solid" onClick={() => void submit()} disabled={busy || selected.length < 2 || !name.trim()}>
            {busy ? 'Creating…' : 'Create group'}
          </button>
        </footer>
      </div>
    </div>,
    document.body
  )
}
