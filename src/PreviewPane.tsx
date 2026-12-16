import { useEffect, useMemo, useState, type FormEvent } from 'react'
import type { ToolCall } from '../shared/protocol'
import type { Snapshot } from '../shared/snapshot'
import { Markdown } from './Markdown'
import './preview-pane.css'

export interface ExtractedPreviewCall {
  url: string
  label: string
}

/** Extract `{ url, label }` from a `desktop_preview` tool call (`action === 'open'`). */
export function extractDesktopPreviewCall(tool: ToolCall): ExtractedPreviewCall | null {
  const normalizedName = (tool.name || '').trim().toLowerCase().replace(/[\s-]+/g, '_')
  if (normalizedName !== 'desktop_preview') return null
  const parseObj = (raw?: string): Record<string, unknown> => {
    if (!raw || !raw.trim()) return {}
    try {
      const parsed = JSON.parse(raw)
      return parsed && typeof parsed === 'object' && !Array.isArray(parsed)
        ? parsed as Record<string, unknown>
        : {}
    } catch {
      return {}
    }
  }
  const args = parseObj(tool.argsText)
  const result = parseObj(tool.resultText)
  const action = typeof args.action === 'string' ? args.action.trim().toLowerCase() : ''
  if (action && action !== 'open') return null
  const url = (typeof result.url === 'string' && result.url.trim())
    || (typeof args.url === 'string' && args.url.trim())
    || ''
  if (!url) return null
  const label = (typeof result.label === 'string' && result.label.trim())
    || (typeof args.label === 'string' && args.label.trim())
    || ''
  return { url, label }
}

type PreviewKind = 'web' | 'html' | 'image' | 'pdf' | 'markdown' | 'text'

function classifyTarget(rawUrl: string): { kind: PreviewKind; pathOrUrl: string } {
  const trimmed = rawUrl.trim()
  if (/^https?:\/\//i.test(trimmed)) return { kind: 'web', pathOrUrl: trimmed }
  const cleanPath = trimmed.replace(/^file:\/\//i, '').split(/[?#]/)[0]
  const lower = cleanPath.toLowerCase()
  if (/\.(html?|xhtml)$/.test(lower)) return { kind: 'html', pathOrUrl: cleanPath }
  if (/\.(png|jpe?g|webp|gif|svg|avif|bmp|ico)$/.test(lower)) return { kind: 'image', pathOrUrl: cleanPath }
  if (/\.pdf$/.test(lower)) return { kind: 'pdf', pathOrUrl: cleanPath }
  if (/\.(md|markdown|mdx)$/.test(lower)) return { kind: 'markdown', pathOrUrl: cleanPath }
  return { kind: 'text', pathOrUrl: cleanPath }
}

function basenameOf(target: string): string {
  const clean = target.replace(/^file:\/\//i, '').replace(/[?#].*$/, '').replace(/\/+$/, '')
  const parts = clean.split(/[/\\]/)
  return parts[parts.length - 1] || target
}

function decodeDataUrlText(dataUrl: string): string {
  const comma = dataUrl.indexOf(',')
  if (comma < 0) return ''
  const header = dataUrl.slice(0, comma)
  const payload = dataUrl.slice(comma + 1)
  if (/;base64/i.test(header)) {
    const binary = atob(payload)
    const bytes = new Uint8Array(binary.length)
    for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i)
    return new TextDecoder('utf-8', { fatal: false }).decode(bytes)
  }
  try {
    return decodeURIComponent(payload)
  } catch {
    return payload
  }
}

function dataUrlToBlobUrl(dataUrl: string, fallbackMime = 'application/pdf'): string {
  const comma = dataUrl.indexOf(',')
  if (comma < 0) return dataUrl
  const header = dataUrl.slice(0, comma)
  const payload = dataUrl.slice(comma + 1)
  const mimeMatch = header.match(/^data:([^;]+)/i)
  const mime = mimeMatch ? mimeMatch[1] : fallbackMime
  const binary = atob(payload)
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i)
  return URL.createObjectURL(new Blob([bytes], { type: mime }))
}

export function PreviewPane({ snapshot }: { snapshot: Snapshot }) {
  const active = snapshot.desktopPreview || null
  const [urlInput, setUrlInput] = useState(active?.url || '')
  const [reloadKey, setReloadKey] = useState(0)
  const [viewMode, setViewMode] = useState<'rendered' | 'source'>('rendered')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [htmlText, setHtmlText] = useState('')
  const [textContent, setTextContent] = useState('')
  const [imageSrc, setImageSrc] = useState('')
  const [pdfBlobUrl, setPdfBlobUrl] = useState('')
  const [truncated, setTruncated] = useState(false)

  useEffect(() => {
    setUrlInput(active?.url || '')
    setViewMode('rendered')
  }, [active?.url, active?.openedAt])

  const recentCalls = useMemo(() => {
    const out: ExtractedPreviewCall[] = []
    const seen = new Set<string>()
    for (let i = snapshot.transcript.messages.length - 1; i >= 0; i -= 1) {
      const msg = snapshot.transcript.messages[i]
      for (let j = msg.tools.length - 1; j >= 0; j -= 1) {
        const hit = extractDesktopPreviewCall(msg.tools[j])
        if (hit && !seen.has(hit.url)) {
          seen.add(hit.url)
          out.push(hit)
        }
      }
    }
    return out
  }, [snapshot.transcript.messages])

  const classified = useMemo(
    () => (active?.url ? classifyTarget(active.url) : null),
    [active?.url]
  )

  useEffect(() => {
    let cancelled = false
    let createdBlobUrl = ''
    setError('')
    setHtmlText('')
    setTextContent('')
    setImageSrc('')
    setPdfBlobUrl('')
    setTruncated(false)

    if (!active?.url || !classified || classified.kind === 'web') {
      setLoading(false)
      return
    }
    const reader = window.icyteru.readPreviewFile
    if (!reader) {
      setError('This host does not support reading preview files.')
      setLoading(false)
      return
    }

    setLoading(true)
    const run = async () => {
      try {
        if (classified.kind === 'html') {
          // Use read-data-url first so large built HTML bundles (up to 16 MB) are never truncated.
          const res = await reader(classified.pathOrUrl, 'dataUrl').catch(() => null)
          if (cancelled) return
          if (res?.dataUrl) {
            setHtmlText(decodeDataUrlText(res.dataUrl))
            return
          }
          const fallback = await reader(classified.pathOrUrl, 'text')
          if (cancelled) return
          setHtmlText(fallback.text || '')
          setTruncated(Boolean(fallback.truncated))
        } else if (classified.kind === 'image') {
          const res = await reader(classified.pathOrUrl, 'dataUrl')
          if (cancelled) return
          if (!res.dataUrl) throw new Error('Could not read image preview.')
          setImageSrc(res.dataUrl)
        } else if (classified.kind === 'pdf') {
          const res = await reader(classified.pathOrUrl, 'dataUrl')
          if (cancelled) return
          if (!res.dataUrl) throw new Error('Could not read PDF preview.')
          createdBlobUrl = dataUrlToBlobUrl(res.dataUrl, 'application/pdf')
          setPdfBlobUrl(createdBlobUrl)
        } else {
          const res = await reader(classified.pathOrUrl, 'text')
          if (cancelled) return
          if (res.binary) throw new Error('Binary file cannot be rendered as text preview.')
          setTextContent(res.text || '')
          setTruncated(Boolean(res.truncated))
        }
      } catch (err) {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : 'Could not load preview.')
        }
      } finally {
        if (!cancelled) setLoading(false)
      }
    }
    void run()
    return () => {
      cancelled = true
      if (createdBlobUrl) URL.revokeObjectURL(createdBlobUrl)
    }
  }, [active?.url, active?.openedAt, classified, reloadKey])

  function handleSubmitUrl(event: FormEvent) {
    event.preventDefault()
    const target = urlInput.trim()
    if (!target) return
    window.icyteru.openDesktopPreview?.(target, basenameOf(target))
  }

  const title = active ? (active.label || basenameOf(active.url)) : 'Preview'
  const canToggleSource = classified?.kind === 'html' || classified?.kind === 'markdown'

  return (
    <div className="preview-pane">
      <div className="preview-bar">
        <div className="preview-heading">
          <strong title={active?.url || title}>{title}</strong>
          {active?.url && <span className="preview-path" title={active.url}>{active.url}</span>}
        </div>
        <div className="preview-actions">
          {active && canToggleSource && (
            <button
              type="button"
              className="preview-btn"
              onClick={() => setViewMode(mode => (mode === 'rendered' ? 'source' : 'rendered'))}
            >
              {viewMode === 'rendered' ? 'Source' : 'Rendered'}
            </button>
          )}
          {active && (
            <button
              type="button"
              className="preview-btn"
              onClick={() => setReloadKey(k => k + 1)}
              title="Reload preview"
            >
              Reload
            </button>
          )}
          {active && classified?.kind === 'web' && (
            <button
              type="button"
              className="preview-btn"
              onClick={() => void window.icyteru.openExternal(active.url)}
              title="Open in external browser"
            >
              External
            </button>
          )}
          {active && (
            <button
              type="button"
              className="preview-btn"
              onClick={() => window.icyteru.closeDesktopPreview?.()}
              title="Close preview"
            >
              Close
            </button>
          )}
        </div>
      </div>

      <form className="preview-address" onSubmit={handleSubmitUrl}>
        <input
          type="text"
          value={urlInput}
          onChange={event => setUrlInput(event.target.value)}
          placeholder="/path/to/file.html or https://..."
          aria-label="Preview URL or file path"
        />
        <button type="submit" className="preview-btn">Open</button>
      </form>

      {error && <p className="preview-error" role="alert">{error}</p>}
      {truncated && <p className="preview-note">Preview truncated at the gateway text cap.</p>}

      {!active ? (
        <div className="preview-empty">
          <p>No active preview yet.</p>
          <p className="preview-empty-hint">
            When an agent calls <code>desktop_preview</code>, it opens here automatically — or enter any VPS file path / URL above.
          </p>
          {recentCalls.length > 0 && (
            <div className="preview-recent">
              <span className="preview-recent-title">From this chat</span>
              {recentCalls.map(item => (
                <button
                  key={item.url}
                  type="button"
                  className="preview-recent-item"
                  onClick={() => window.icyteru.openDesktopPreview?.(item.url, item.label)}
                >
                  <strong>{item.label || basenameOf(item.url)}</strong>
                  <span>{item.url}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      ) : loading ? (
        <div className="preview-empty">Loading preview…</div>
      ) : classified?.kind === 'web' ? (
        <iframe
          key={`${active.url}:${reloadKey}`}
          className="preview-frame"
          src={classified.pathOrUrl}
          title={title}
          sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-modals"
        />
      ) : classified?.kind === 'html' ? (
        viewMode === 'source' ? (
          <pre className="preview-source">{htmlText}</pre>
        ) : (
          <iframe
            key={`${active.url}:${reloadKey}:${active.openedAt}`}
            className="preview-frame"
            srcDoc={htmlText}
            title={title}
            sandbox="allow-scripts allow-forms allow-popups allow-modals"
          />
        )
      ) : classified?.kind === 'image' && imageSrc ? (
        <div className="preview-media-wrap">
          <img className="preview-image" src={imageSrc} alt={title} />
        </div>
      ) : classified?.kind === 'pdf' && pdfBlobUrl ? (
        <iframe
          key={`${active.url}:${reloadKey}`}
          className="preview-frame"
          src={pdfBlobUrl}
          title={title}
        />
      ) : classified?.kind === 'markdown' ? (
        viewMode === 'source' ? (
          <pre className="preview-source">{textContent}</pre>
        ) : (
          <div className="preview-markdown">
            <Markdown text={textContent} />
          </div>
        )
      ) : (
        <pre className="preview-source">{textContent}</pre>
      )}
    </div>
  )
}
