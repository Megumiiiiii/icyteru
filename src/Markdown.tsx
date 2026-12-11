import { memo, useEffect, useId, useMemo, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { tokenizeMarkdownInline, type InlineToken } from '../shared/markdown-inline'
import { HighlightedCode } from './CodeHighlight'

type Align = 'left' | 'center' | 'right'
type Block =
  | { kind: 'code'; lang: string; text: string }
  | { kind: 'heading'; level: number; text: string }
  | { kind: 'list'; ordered: boolean; start?: number; items: string[] }
  | { kind: 'quote'; lines: string[] }
  | { kind: 'table'; header: string[]; align: Align[]; rows: string[][] }
  | { kind: 'hr' }
  | { kind: 'para'; lines: string[] }

export function splitPreviewSegments(source: string): Array<{ kind: 'text' | 'preview'; text: string }> {
  const lines = source.replace(/\r\n/g, '\n').split('\n')
  const segments: Array<{ kind: 'text' | 'preview'; text: string }> = []
  const textBuf: string[] = []
  let i = 0
  while (i < lines.length) {
    const fence = lines[i].match(/^\s*(`{3,}|~{3,})\s*([a-zA-Z0-9_-]*)(?:\s+.*)?$/)
    const lang = fence?.[2]?.toLowerCase() || ''
    if (fence && (lang === 'html-preview' || lang === 'widget')) {
      const marker = fence[1]
      const char = marker[0]
      const closeRe = new RegExp(`^\\s*${char}{${marker.length},}\\s*$`)
      const body: string[] = []
      let j = i + 1
      let closed = false
      while (j < lines.length) {
        if (closeRe.test(lines[j])) {
          closed = true
          break
        }
        body.push(lines[j])
        j += 1
      }
      if (closed) {
        if (textBuf.length) {
          const joined = textBuf.join('\n')
          if (joined.trim()) segments.push({ kind: 'text', text: joined })
          textBuf.length = 0
        }
        segments.push({ kind: 'preview', text: body.join('\n') })
        i = j + 1
        continue
      }
    }
    textBuf.push(lines[i])
    i += 1
  }
  if (textBuf.length) {
    const joined = textBuf.join('\n')
    if (joined.trim()) segments.push({ kind: 'text', text: joined })
  }
  return segments
}

export const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <div className="md">
      {parseBlocks(text).map((block, index) => <Block key={index} block={block} />)}
    </div>
  )
})

export function parseBlocks(source: string): Block[] {
  const lines = source.replace(/\r\n?/g, '\n').split('\n')
  const blocks: Block[] = []
  let index = 0
  while (index < lines.length) {
    const line = lines[index]
    if (!line.trim()) {
      index += 1
      continue
    }
    const fence = line.match(/^\s*(`{3,}|~{3,})\s*(.*)$/)
    if (fence) {
      const marker = fence[1]
      const fenceChar = marker[0]
      const minLength = marker.length
      const lang = fence[2].trim().split(/\s+/)[0] || ''
      const body: string[] = []
      index += 1
      const closesFence = (candidate: string) => {
        const trimmed = candidate.trim()
        return trimmed.length >= minLength && trimmed.split('').every(char => char === fenceChar)
      }
      while (index < lines.length && !closesFence(lines[index])) {
        body.push(lines[index])
        index += 1
      }
      if (index < lines.length) index += 1
      blocks.push({ kind: 'code', lang, text: body.join('\n') })
      continue
    }
    const heading = line.match(/^\s*(#{1,6})\s+(.*)$/)
    if (heading) {
      blocks.push({ kind: 'heading', level: heading[1].length, text: heading[2].trim() })
      index += 1
      continue
    }
    if (/^\s*([-*_])\1{2,}\s*$/.test(line)) {
      blocks.push({ kind: 'hr' })
      index += 1
      continue
    }
    if (isTableStart(lines, index)) {
      const header = splitTableRow(lines[index])
      const align = splitTableRow(lines[index + 1]).map((cell): Align => {
        const left = cell.startsWith(':')
        const right = cell.endsWith(':')
        return left && right ? 'center' : right ? 'right' : 'left'
      })
      index += 2
      const rows: string[][] = []
      while (index < lines.length && lines[index].trim() && lines[index].includes('|') && !isTableStart(lines, index)) {
        const cells = splitTableRow(lines[index])
        rows.push(header.map((_, cell) => cells[cell] ?? ''))
        index += 1
      }
      blocks.push({ kind: 'table', header, align, rows })
      continue
    }
    if (/^\s*>\s?/.test(line)) {
      const body: string[] = []
      while (index < lines.length && /^\s*>\s?/.test(lines[index])) {
        body.push(lines[index].replace(/^\s*>\s?/, ''))
        index += 1
      }
      blocks.push({ kind: 'quote', lines: body })
      continue
    }
    if (/^\s*[-*+]\s+/.test(line)) {
      const items: string[] = []
      while (index < lines.length) {
        if (/^\s*[-*+]\s+/.test(lines[index])) {
          items.push(lines[index].replace(/^\s*[-*+]\s+/, ''))
          index += 1
        } else if (items.length > 0 && /^\s{2,}\S/.test(lines[index]) && !startsBlock(lines[index])) {
          items[items.length - 1] += '\n' + lines[index].trim()
          index += 1
        } else if (!lines[index].trim() && index + 1 < lines.length && /^\s*[-*+]\s+/.test(lines[index + 1])) {
          index += 1
        } else {
          break
        }
      }
      blocks.push({ kind: 'list', ordered: false, items })
      continue
    }
    const olMatch = line.match(/^\s*(\d+)[.)]\s+/)
    if (olMatch) {
      const start = Math.max(1, Number(olMatch[1]) || 1)
      const items: string[] = []
      while (index < lines.length) {
        if (/^\s*\d+[.)]\s+/.test(lines[index])) {
          items.push(lines[index].replace(/^\s*\d+[.)]\s+/, ''))
          index += 1
        } else if (items.length > 0 && /^\s{2,}\S/.test(lines[index]) && !startsBlock(lines[index])) {
          items[items.length - 1] += '\n' + lines[index].trim()
          index += 1
        } else if (!lines[index].trim() && index + 1 < lines.length && /^\s*\d+[.)]\s+/.test(lines[index + 1])) {
          index += 1
        } else {
          break
        }
      }
      blocks.push({ kind: 'list', ordered: true, start, items })
      continue
    }
    const paragraph: string[] = []
    while (index < lines.length && lines[index].trim() && !startsBlock(lines[index]) && !isTableStart(lines, index)) {
      paragraph.push(lines[index])
      index += 1
    }
    if (paragraph.length === 0) {
      // A startsBlock() line that matched no branch above must still advance.
      paragraph.push(line)
      index += 1
    }
    blocks.push({ kind: 'para', lines: paragraph })
  }
  return blocks
}

function splitTableRow(line: string): string[] {
  return line.trim()
    .replace(/^\|/, '')
    .replace(/\|$/, '')
    .split(/(?<!\\)\|/)
    .map(cell => cell.replace(/\\\|/g, '|').trim())
}

function isTableStart(lines: string[], index: number): boolean {
  const headerLine = lines[index] || ''
  if (!headerLine.includes('|')) return false
  const header = splitTableRow(headerLine)
  const delimiter = splitTableRow(lines[index + 1] || '')
  if (header.length < 2 || delimiter.length !== header.length) return false
  return delimiter.every(cell => /^:?-{3,}:?$/.test(cell))
}

function startsBlock(line: string): boolean {
  return /^\s*(`{3,}|~{3,}|#{1,6}\s|>\s?|[-*+]\s+|\d+[.)]\s+)/.test(line)
    || /^\s*([-*_])\1{2,}\s*$/.test(line)
}

function Block({ block }: { block: Block }) {
  if (block.kind === 'code') {
    const kind = block.lang.toLowerCase()
    if (kind === 'html-preview' || kind === 'widget') {
      return <HtmlPreviewBlock text={block.text} />
    }
    return <CodeBlock lang={block.lang} text={block.text} />
  }
  if (block.kind === 'heading') {
    const tags = ['h1', 'h2', 'h3', 'h4', 'h5', 'h6'] as const
    const Tag = tags[Math.min(Math.max(block.level, 1), 6) - 1]
    return <Tag><Inline text={block.text} /></Tag>
  }
  if (block.kind === 'hr') return <hr />
  if (block.kind === 'quote') {
    return (
      <blockquote>
        {block.lines.map((line, index) => <p key={index}><Inline text={line} /></p>)}
      </blockquote>
    )
  }
  if (block.kind === 'table') {
    return (
      <div className="md-table-wrap">
        <table>
          <thead>
            <tr>
              {block.header.map((cell, index) => (
                <th key={index} style={{ textAlign: block.align[index] || 'left' }}><Inline text={cell} /></th>
              ))}
            </tr>
          </thead>
          <tbody>
            {block.rows.map((row, rowIndex) => (
              <tr key={rowIndex}>
                {block.header.map((_, cellIndex) => (
                  <td key={cellIndex} style={{ textAlign: block.align[cellIndex] || 'left' }}><Inline text={row[cellIndex] || ''} /></td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    )
  }
  if (block.kind === 'list') {
    const items = block.items.map((item, index) => (
      <li key={index}>
        {item.split('\n').map((sub, i) => (
          <span key={i}>{i > 0 && <br />}<Inline text={sub} /></span>
        ))}
      </li>
    ))
    return block.ordered ? <ol start={block.start && block.start !== 1 ? block.start : undefined}>{items}</ol> : <ul>{items}</ul>
  }
  return (
    <p>
      {block.lines.map((line, index) => (
        <span key={index}>{index > 0 && <br />}<Inline text={line} /></span>
      ))}
    </p>
  )
}

export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text)
      return true
    }
  } catch {
    // WebViews may expose the API but reject it without a secure context.
  }
  try {
    const area = document.createElement('textarea')
    area.value = text
    area.setAttribute('readonly', '')
    area.style.position = 'fixed'
    area.style.opacity = '0'
    area.style.pointerEvents = 'none'
    document.body.appendChild(area)
    area.select()
    const copied = document.execCommand('copy')
    area.remove()
    return copied
  } catch {
    return false
  }
}

function CopyIcon() {
  return (
    <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="8" y="8" width="11" height="11" rx="2" />
      <path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" />
    </svg>
  )
}

function CheckIcon() {
  return (
    <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="m5 12 4.5 4.5L19 6.5" />
    </svg>
  )
}

function ExpandIcon() {
  return (
    <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M9 4H4v5M15 4h5v5M9 20H4v-5M15 20h5v-5" />
      <path d="M4 9l5-5M20 9l-5-5M4 15l5 5M20 15l-5 5" />
    </svg>
  )
}

function CodeBlock({ lang, text }: { lang: string; text: string }) {
  const [copied, setCopied] = useState(false)
  const [expanded, setExpanded] = useState(false)

  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), 1600)
    return () => clearTimeout(timer)
  }, [copied])

  useEffect(() => {
    if (!expanded) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setExpanded(false)
    }
    const onBack = (event: Event) => {
      event.preventDefault()
      setExpanded(false)
    }
    window.addEventListener('keydown', onKey)
    window.addEventListener('icyteru:back', onBack)
    return () => {
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('icyteru:back', onBack)
    }
  }, [expanded])

  async function copy() {
    if (await copyText(text)) setCopied(true)
  }

  const code = (
    <pre>
      <HighlightedCode lang={lang} text={text} />
    </pre>
  )

  return (
    <>
      <div className="md-code">
        <div className="md-code-head">
          <span className="md-code-label">CODE</span>
          {lang && <span className="md-code-lang">{lang}</span>}
          <div className="md-code-actions">
            <button type="button" className="md-code-action" title="Expand code" aria-label="Expand code" onClick={() => setExpanded(true)}>
              <ExpandIcon />
            </button>
            <button type="button" className={copied ? 'md-code-action copied' : 'md-code-action'} title={copied ? 'Copied' : 'Copy code'} aria-label={copied ? 'Copied' : 'Copy code'} aria-live="polite" onClick={() => void copy()}>
              {copied ? <CheckIcon /> : <CopyIcon />}
            </button>
          </div>
        </div>
        {code}
      </div>
      {expanded && typeof document !== 'undefined' && createPortal(
        <div className="code-modal" role="dialog" aria-modal="true" aria-label="Expanded code" onPointerDown={() => setExpanded(false)}>
          <section className="code-modal-card" onPointerDown={event => event.stopPropagation()}>
            <header className="code-modal-head">
              <span className="md-code-label">CODE</span>
              {lang && <span className="md-code-lang">{lang}</span>}
              <div className="md-code-actions">
                <button type="button" className={copied ? 'md-code-action copied' : 'md-code-action'} title={copied ? 'Copied' : 'Copy code'} aria-label={copied ? 'Copied' : 'Copy code'} onClick={() => void copy()}>
                  {copied ? <CheckIcon /> : <CopyIcon />}
                </button>
                <button type="button" className="md-code-action" title="Close expanded code" aria-label="Close expanded code" onClick={() => setExpanded(false)}>
                  <span aria-hidden="true">×</span>
                </button>
              </div>
            </header>
            <div className="code-modal-body">{code}</div>
          </section>
        </div>,
        document.body
      )}
    </>
  )
}

// A preview's srcdoc bakes the theme variables once. When the user switches theme,
// every mounted preview has to rebuild it, otherwise the widget keeps the old palette
// while the rest of the app repaints.
let previewThemeTick = 0
let previewThemeObserver: MutationObserver | null = null
const previewThemeListeners = new Set<() => void>()

function watchPreviewTheme(): void {
  if (previewThemeObserver || typeof window === 'undefined') return
  previewThemeObserver = new MutationObserver(() => {
    previewThemeTick += 1
    for (const listener of previewThemeListeners) listener()
  })
  previewThemeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['data-theme', 'class', 'style', 'data-mode']
  })
}

function usePreviewThemeTick(): number {
  const [tick, setTick] = useState(previewThemeTick)
  useEffect(() => {
    watchPreviewTheme()
    const listener = () => setTick(previewThemeTick)
    previewThemeListeners.add(listener)
    return () => {
      previewThemeListeners.delete(listener)
    }
  }, [])
  return tick
}

export function HtmlPreviewBlock({ text }: { text: string }) {
  const previewId = useId()
  const themeTick = usePreviewThemeTick()
  const [mode, setMode] = useState<'preview' | 'code'>('preview')
  const [expanded, setExpanded] = useState(false)
  const [copied, setCopied] = useState(false)
  const [height, setHeight] = useState(280)

  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(false), 1600)
    return () => window.clearTimeout(timer)
  }, [copied])

  useEffect(() => {
    if (!expanded) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setExpanded(false)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [expanded])

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const data = event.data as { type?: string; id?: string; height?: number } | null
      if (!data || data.type !== 'icyteru-preview-height' || data.id !== previewId) return
      const next = Number(data.height)
      if (Number.isFinite(next) && next > 0) {
        setHeight(Math.min(560, Math.max(120, Math.ceil(next))))
      }
    }
    window.addEventListener('message', onMessage)
    return () => window.removeEventListener('message', onMessage)
  }, [previewId])

  const srcDoc = useMemo(() => {
    // Custom properties are copied as *resolved colours*: the authored value can be
    // `rgba(24, 30, 62, calc(0.24 + var(--liquid-tint) * 0.54))`, and a var() whose
    // dependency is missing inside the iframe makes the declaration invalid — the card
    // then fell back to white while the text stayed near-white.
    const readColor = (name: string, fallback: string) => {
      if (typeof document === 'undefined') return fallback
      const probe = document.createElement('span')
      probe.style.cssText = 'position:absolute;left:-9999px;top:0;width:0;height:0'
      probe.style.color = `var(${name})`
      document.body.appendChild(probe)
      const value = getComputedStyle(probe).color
      probe.remove()
      return value && value !== 'rgba(0, 0, 0, 0)' ? value : fallback
    }
    const bg = readColor('--bg', '#0f172a')
    const panel = readColor('--panel', '#1e293b')
    const surface = readColor('--surface', '#1e293b')
    const ink = readColor('--ink', '#f8fafc')
    const muted = readColor('--muted', '#94a3b8')
    const line = readColor('--line', 'rgba(255,255,255,0.16)')
    const accent = readColor('--accent', '#38bdf8')
    const accentInk = readColor('--accent-ink', '#082f49')
    const themeCss = `:root{--bg:${bg};--panel:${panel};--surface:${surface};--ink:${ink};--muted:${muted};--line:${line};--accent:${accent};--accent-ink:${accentInk};}*{box-sizing:border-box;}html,body{margin:0;padding:10px;font-family:system-ui,-apple-system,sans-serif;font-size:13px;color:${ink};background:${bg};overflow:hidden;}`
    const resizeScript = `<script>(function(){var id=${JSON.stringify(previewId)};function send(){var b=document.body;var h=Math.ceil(Math.max(b?b.scrollHeight:0,b?b.getBoundingClientRect().height:0))+2;parent.postMessage({type:'icyteru-preview-height',id:id,height:h},'*');}if(typeof ResizeObserver!=='undefined'){new ResizeObserver(send).observe(document.body);}window.addEventListener('load',send);window.addEventListener('resize',send);document.addEventListener('input',send,true);document.addEventListener('click',send,true);document.addEventListener('toggle',send,true);[60,250,800,1600].forEach(function(t){setTimeout(send,t);});})();</script>`
    if (/<html[\s>]/i.test(text) || /<!doctype/i.test(text)) {
      return text.replace(/<\/head>/i, `<style>${themeCss}</style></head>`).replace(/<\/body>/i, `${resizeScript}</body>`)
    }
    return `<!DOCTYPE html><html><head><meta charset="utf-8"><style>${themeCss}</style></head><body>${text}${resizeScript}</body></html>`
  }, [text, previewId, themeTick])

  async function copy() {
    if (await copyText(text)) setCopied(true)
  }

  return (
    <>
      <div className="md-code">
        <div className="md-code-head">
          <span className="md-code-label">PREVIEW</span>
          <div className="md-code-actions">
            <button
              type="button"
              className={mode === 'preview' ? 'md-code-tab on' : 'md-code-tab'}
              aria-pressed={mode === 'preview'}
              onClick={() => setMode('preview')}
            >
              Preview
            </button>
            <button
              type="button"
              className={mode === 'code' ? 'md-code-tab on' : 'md-code-tab'}
              aria-pressed={mode === 'code'}
              onClick={() => setMode('code')}
            >
              Code
            </button>
            <button type="button" className="md-code-action" title="Expand preview" aria-label="Expand preview" onClick={() => setExpanded(true)}>
              <ExpandIcon />
            </button>
            <button type="button" className={copied ? 'md-code-action copied' : 'md-code-action'} title={copied ? 'Copied' : 'Copy HTML'} aria-label={copied ? 'Copied' : 'Copy HTML'} onClick={() => void copy()}>
              {copied ? <CheckIcon /> : <CopyIcon />}
            </button>
          </div>
        </div>
        {mode === 'preview' ? (
          <iframe
            className="md-preview-frame"
            sandbox="allow-scripts"
            srcDoc={srcDoc}
            style={{ height: `${height}px` }}
            title="Interactive UI preview"
          />
        ) : (
          <pre><code className="language-html">{text}</code></pre>
        )}
      </div>
      {expanded && typeof document !== 'undefined' && createPortal(
        <div className="code-modal" role="dialog" aria-modal="true" aria-label="Expanded preview" onPointerDown={() => setExpanded(false)}>
          <section className="code-modal-card" onPointerDown={event => event.stopPropagation()}>
            <header className="code-modal-head">
              <span className="md-code-label">PREVIEW</span>
              <div className="md-code-actions">
                <button type="button" className={copied ? 'md-code-action copied' : 'md-code-action'} title={copied ? 'Copied' : 'Copy HTML'} aria-label={copied ? 'Copied' : 'Copy HTML'} onClick={() => void copy()}>
                  {copied ? <CheckIcon /> : <CopyIcon />}
                </button>
                <button type="button" className="md-code-action" title="Close expanded preview" aria-label="Close expanded preview" onClick={() => setExpanded(false)}>
                  <span aria-hidden="true">×</span>
                </button>
              </div>
            </header>
            <div className="code-modal-body">
              <iframe
                className="md-preview-modal-frame"
                sandbox="allow-scripts"
                srcDoc={srcDoc}
                title="Expanded interactive UI preview"
              />
            </div>
          </section>
        </div>,
        document.body
      )}
    </>
  )
}

function Inline({ text }: { text: string }): ReactNode {
  return <InlineTokens tokens={tokenizeMarkdownInline(text)} />
}

function InlineTokens({ tokens }: { tokens: InlineToken[] }): ReactNode {
  return (
    <>
      {tokens.map((token, index) => {
        switch (token.kind) {
          case 'code':
            return <code key={index}>{token.text}</code>
          case 'strong':
            return <strong key={index}><Inline text={token.text} /></strong>
          case 'em':
            return <em key={index}><Inline text={token.text} /></em>
          case 'del':
            return <del key={index}><Inline text={token.text} /></del>
          case 'link':
            return <a key={index} href={token.href} target="_blank" rel="noreferrer">{token.text}</a>
          case 'url':
            return <a key={index} href={token.text} target="_blank" rel="noreferrer">{token.text}</a>
          case 'text':
            return <span key={index}>{token.text}</span>
        }
      })}
    </>
  )
}
