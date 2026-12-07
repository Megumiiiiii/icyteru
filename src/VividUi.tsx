import { memo, useState } from 'react'
import { Markdown } from './Markdown'
import type { ResponseStyle } from './presentation'

type Trend = 'up' | 'down' | 'flat' | ''
type NoticeTone = 'info' | 'warning' | 'error' | 'success'
type ActionKind = 'copy' | 'open_url' | 'ask'

interface StatBlock {
  id: string
  type: 'stat'
  label: string
  value: string
  delta?: string
  trend?: Trend
  caption?: string
}

interface ComparisonItem {
  title: string
  subtitle?: string
  points: string[]
  highlight?: boolean
}

interface ComparisonBlock {
  id: string
  type: 'comparison'
  title?: string
  items: ComparisonItem[]
}

interface KeyValueBlock {
  id: string
  type: 'key_value'
  title?: string
  items: Array<{ key: string; value: string }>
}

interface TableBlock {
  id: string
  type: 'table'
  title?: string
  columns: string[]
  rows: string[][]
}

interface ChartSeries {
  name: string
  values: Array<number | null>
}

interface ChartBlock {
  id: string
  type: 'chart'
  kind: 'bar' | 'line'
  title?: string
  labels: string[]
  series: ChartSeries[]
  unit?: string
}

interface ListBlock {
  id: string
  type: 'list'
  title?: string
  ordered?: boolean
  items: Array<{ text: string; meta?: string }>
}

interface NoticeBlock {
  id: string
  type: 'notice'
  tone: NoticeTone
  title: string
  body?: string
}

interface DisclosureBlock {
  id: string
  type: 'disclosure'
  title: string
  body?: string
  blocks?: HauiBlock[]
}

interface ActionItem {
  label: string
  action: ActionKind
  value: string
}

interface ActionsBlock {
  id: string
  type: 'actions'
  items: ActionItem[]
}

type HauiBlock =
  | StatBlock
  | ComparisonBlock
  | KeyValueBlock
  | TableBlock
  | ChartBlock
  | ListBlock
  | NoticeBlock
  | DisclosureBlock
  | ActionsBlock

type Segment =
  | { kind: 'markdown'; id: string; text: string }
  | { kind: 'ui'; id: string; lang: 'hermes-ui' | 'vivid'; complete: boolean; body: string; raw: string }

const HAUI_ALIASES: Record<string, 'hermes-ui' | 'vivid'> = {
  'hermes-ui': 'hermes-ui',
  hermes_ui: 'hermes-ui',
  hermesui: 'hermes-ui',
  haui: 'hermes-ui',
  'hermes-adaptive-ui': 'hermes-ui',
  vivid: 'vivid',
}
const JSON_LANGS = new Set(['json', 'jsonc', 'json5'])
const SCHEMA_MARKER = /"schema"\s*:\s*"hermes\.adaptive-ui"/

const METRIC_LINE = /^\s{0,3}[-*+]\s+\*\*([^*\n]{1,40}?):?\*\*\s*:?\s*(.+?)\s*$/
// The same rows without a bullet: `**Status:** ok` and plain `Status: ok`.
const BOLD_METRIC_LINE = /^\s{0,3}\*\*([^*\n]{1,40}?):?\*\*\s*:?\s*(.+?)\s*$/
const PLAIN_METRIC_LINE = /^\s{0,3}([A-Z][^*\n:]{1,39}):\s+(.+?)\s*$/

/** A labelled row the picker can turn into a stat or key-value card. */
function metricMatch(line: string): { label: string; rest: string; plain: boolean } | null {
  const bullet = METRIC_LINE.exec(line)
  if (bullet) return { label: bullet[1], rest: bullet[2], plain: false }
  const bold = BOLD_METRIC_LINE.exec(line)
  if (bold) return { label: bold[1], rest: bold[2], plain: false }
  const plain = PLAIN_METRIC_LINE.exec(line)
  // A plain `Label: value` is only a metric in a run (the caller checks the length):
  // one stray line is prose.
  return plain ? { label: plain[1], rest: plain[2], plain: true } : null
}
const METRIC_VALUE = /^([~≈]?[+-]?[$€£¥]?\s?\d[\d,]*(?:\.\d+)?\s?(?:%|[KMBkmb]|bn|ms|s|x|×|pts|GB|MB|TB|USD|EUR)?)(?:\s*\(([^()]{1,40})\))?$/
const LINK_LINE = /^\s{0,3}[-*+]\s+\[([^\]\n]{1,120})\]\((https?:\/\/[^\s)]{1,2000})\)\s*$/
const TABLE_DIVIDER = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)+\|?\s*$/
const TEMPORAL_LABEL = /^((19|20)\d\d([-/]\d{1,2})?|q[1-4]( ?(19|20)?\d\d)?|(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?( \d{2,4})?|(mon|tue|wed|thu|fri|sat|sun)[a-z]*|(week|day|month|wk) ?\d+)$/i

function clampText(value: unknown, max = 300): string {
  const s = String(value ?? '').replace(/\s+/g, ' ').trim()
  return s.length > max ? `${s.slice(0, max - 1).trimEnd()}…` : s
}

function safeUrl(value: unknown): string {
  try {
    const parsed = new URL(String(value ?? '').trim())
    if (parsed.protocol === 'https:' || parsed.protocol === 'http:') return parsed.href
  } catch { /* ignore */ }
  return ''
}

function parseNumber(value: unknown): number | null {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null
  const raw = String(value ?? '').trim().replace(/^[$€£¥~≈+]/, '').replace(/[%x×]$/, '').replace(/,/g, '').trim()
  if (!raw) return null
  const num = Number(raw)
  return Number.isFinite(num) ? num : null
}

function isNumericColumn(rows: string[][], colIdx: number): boolean {
  let hits = 0
  for (const row of rows) {
    const cell = row[colIdx]
    if (cell == null || !String(cell).trim()) continue
    if (parseNumber(cell) === null) return false
    hits += 1
  }
  return hits >= 2
}

function tableCells(line: string): string[] {
  return line.trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map(c => c.trim().replace(/^\*\*(.*)\*\*$/, '$1'))
}

function splitAdaptiveSegments(source: string, streaming: boolean): Segment[] {
  const lines = source.replace(/\r\n/g, '\n').split('\n')
  const segments: Segment[] = []
  const prose: string[] = []
  let proseIdx = 0
  const flush = () => {
    const text = prose.join('\n')
    if (text.trim()) segments.push({ kind: 'markdown', id: `m${proseIdx}`, text })
    prose.length = 0
  }

  let i = 0
  while (i < lines.length) {
    const open = lines[i].match(/^(`{3,}|~{3,})\s*([a-zA-Z0-9_-]*)(?:\s+.*)?$/)
    if (!open) {
      if (!prose.length) proseIdx = i
      prose.push(lines[i])
      i += 1
      continue
    }
    const marker = open[1]
    const ch = marker[0]
    const rawLang = (open[2] || '').toLowerCase()
    const closeRe = new RegExp(`^\\s*${ch}{${marker.length},}\\s*$`)
    const bodyLines: string[] = []
    let j = i + 1
    let closed = false
    while (j < lines.length) {
      if (closeRe.test(lines[j])) {
        closed = true
        break
      }
      bodyLines.push(lines[j])
      j += 1
    }
    const body = bodyLines.join('\n')
    let lang: 'hermes-ui' | 'vivid' | '' = HAUI_ALIASES[rawLang] || ''
    if (!lang && closed && JSON_LANGS.has(rawLang) && body.length <= 32768 && SCHEMA_MARKER.test(body)) {
      lang = 'hermes-ui'
    }
    if (lang) {
      flush()
      const complete = closed || !streaming
      segments.push({
        kind: 'ui',
        id: `u${i}`,
        lang,
        complete,
        body: complete ? body : '',
        raw: lines.slice(i, closed ? j + 1 : lines.length).join('\n'),
      })
      i = closed ? j + 1 : lines.length
      continue
    }
    if (!prose.length) proseIdx = i
    const end = closed ? j : lines.length - 1
    for (let k = i; k <= end; k += 1) prose.push(lines[k])
    i = end + 1
  }
  flush()
  return segments
}

function validateBlock(raw: unknown, fallbackId: string, depth = 0): HauiBlock | null {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  const type = String(r.type || '').trim().toLowerCase()
  const id = typeof r.id === 'string' && r.id.trim() ? r.id.trim().slice(0, 64) : fallbackId

  if (type === 'stat') {
    const label = clampText(r.label, 80)
    const value = clampText(r.value, 60)
    if (!label || !value) return null
    const trendRaw = String(r.trend || '').toLowerCase()
    const trend: Trend = trendRaw === 'up' || trendRaw === 'down' || trendRaw === 'flat' ? trendRaw : ''
    return {
      id,
      type: 'stat',
      label,
      value,
      delta: r.delta ? clampText(r.delta, 40) : undefined,
      trend,
      caption: r.caption ? clampText(r.caption, 140) : undefined,
    }
  }

  if (type === 'key_value') {
    if (!Array.isArray(r.items)) return null
    const items = r.items
      .slice(0, 12)
      .map(item => {
        if (!item || typeof item !== 'object') return null
        const entry = item as Record<string, unknown>
        const key = clampText(entry.key ?? entry.label, 80)
        const value = clampText(entry.value, 240)
        return key && value ? { key, value } : null
      })
      .filter((x): x is { key: string; value: string } => x !== null)
    if (!items.length) return null
    return { id, type: 'key_value', title: r.title ? clampText(r.title, 100) : undefined, items }
  }

  if (type === 'comparison') {
    if (!Array.isArray(r.items)) return null
    const items = r.items
      .slice(0, 4)
      .map((item): ComparisonItem | null => {
        if (!item || typeof item !== 'object') return null
        const entry = item as Record<string, unknown>
        const title = clampText(entry.title, 80)
        if (!title) return null
        const points = Array.isArray(entry.points)
          ? entry.points.slice(0, 8).map(p => clampText(p, 160)).filter(Boolean)
          : []
        return {
          title,
          subtitle: entry.subtitle ? clampText(entry.subtitle, 100) : undefined,
          points,
          highlight: Boolean(entry.highlight),
        }
      })
      .filter((x): x is ComparisonItem => x !== null)
    if (items.length < 2) return null
    return { id, type: 'comparison', title: r.title ? clampText(r.title, 100) : undefined, items }
  }

  if (type === 'table') {
    if (!Array.isArray(r.columns) || !Array.isArray(r.rows)) return null
    const columns = r.columns.slice(0, 8).map(c => clampText(c, 60)).filter(Boolean)
    if (!columns.length) return null
    const rows = r.rows
      .slice(0, 50)
      .filter(Array.isArray)
      .map(row => columns.map((_, idx) => clampText((row as unknown[])[idx], 160)))
    if (!rows.length) return null
    return { id, type: 'table', title: r.title ? clampText(r.title, 100) : undefined, columns, rows }
  }

  if (type === 'chart') {
    if (!Array.isArray(r.labels) || !Array.isArray(r.series)) return null
    const labels = r.labels.slice(0, 24).map(l => clampText(l, 40))
    if (labels.length < 2) return null
    const kindRaw = String(r.kind || 'bar').toLowerCase()
    const kind: 'bar' | 'line' = ['line', 'lines', 'trend', 'area', 'sparkline'].includes(kindRaw) ? 'line' : 'bar'
    const series = r.series
      .slice(0, 4)
      .map(s => {
        if (!s || typeof s !== 'object') return null
        const entry = s as Record<string, unknown>
        if (!Array.isArray(entry.values)) return null
        const values = labels.map((_, idx) => parseNumber(entry.values instanceof Array ? entry.values[idx] : null))
        if (!values.some(v => v !== null)) return null
        return { name: clampText(entry.name || 'Value', 40), values }
      })
      .filter((x): x is ChartSeries => x !== null)
    if (!series.length) return null
    return {
      id,
      type: 'chart',
      kind,
      title: r.title ? clampText(r.title, 100) : undefined,
      labels,
      series,
      unit: r.unit ? clampText(r.unit, 16) : undefined,
    }
  }

  if (type === 'list') {
    if (!Array.isArray(r.items)) return null
    const items = r.items
      .slice(0, 12)
      .map(item => {
        if (typeof item === 'string') {
          const text = clampText(item, 260)
          return text ? { text } : null
        }
        if (item && typeof item === 'object') {
          const entry = item as Record<string, unknown>
          const text = clampText(entry.text ?? entry.label, 260)
          const meta = entry.meta ? clampText(entry.meta, 60) : undefined
          return text ? { text, meta } : null
        }
        return null
      })
      .filter((x): x is { text: string; meta?: string } => x !== null)
    if (!items.length) return null
    return { id, type: 'list', title: r.title ? clampText(r.title, 100) : undefined, ordered: Boolean(r.ordered), items }
  }

  if (type === 'notice') {
    const toneRaw = String(r.tone || 'info').toLowerCase()
    const tone: NoticeTone = toneRaw === 'warning' || toneRaw === 'error' || toneRaw === 'success' ? toneRaw : 'info'
    const title = clampText(r.title, 140)
    const body = r.body ? clampText(r.body, 800) : undefined
    if (!title && !body) return null
    return { id, type: 'notice', tone, title: title || tone.toUpperCase(), body }
  }

  if (type === 'disclosure' && depth < 2) {
    const title = clampText(r.title, 140)
    if (!title) return null
    const body = typeof r.body === 'string' && r.body.trim() ? r.body.slice(0, 4000) : undefined
    const blocks = Array.isArray(r.blocks)
      ? r.blocks.slice(0, 8).map((b, idx) => validateBlock(b, `${id}-${idx}`, depth + 1)).filter((x): x is HauiBlock => x !== null)
      : undefined
    return { id, type: 'disclosure', title, body, blocks: blocks?.length ? blocks : undefined }
  }

  if (type === 'actions') {
    if (!Array.isArray(r.items)) return null
    const items = r.items
      .slice(0, 6)
      .map(item => {
        if (!item || typeof item !== 'object') return null
        const entry = item as Record<string, unknown>
        const label = clampText(entry.label, 60)
        const actionRaw = String(entry.action || '').toLowerCase()
        if (!label) return null
        if (actionRaw === 'open_url') {
          const url = safeUrl(entry.value)
          return url ? { label, action: 'open_url' as const, value: url } : null
        }
        if (actionRaw === 'copy' || actionRaw === 'ask') {
          const value = clampText(entry.value, 500)
          return value ? { label, action: actionRaw as ActionKind, value } : null
        }
        return null
      })
      .filter((x): x is ActionItem => x !== null)
    if (!items.length) return null
    return { id, type: 'actions', items }
  }

  return null
}

function parseHauiFence(body: string): HauiBlock[] | null {
  try {
    const parsed = JSON.parse(body) as Record<string, unknown>
    const rawBlocks = Array.isArray(parsed?.blocks) ? parsed.blocks : Array.isArray(parsed) ? parsed : null
    if (!rawBlocks) return null
    const blocks = rawBlocks
      .slice(0, 16)
      .map((b, idx) => validateBlock(b, `b${idx}`))
      .filter((x): x is HauiBlock => x !== null)
    return blocks.length ? blocks : null
  } catch {
    return null
  }
}

type DerivedPart =
  | { kind: 'markdown'; text: string }
  | { kind: 'blocks'; blocks: HauiBlock[] }

function deriveVividParts(text: string): DerivedPart[] {
  const lines = text.split('\n')
  const parts: DerivedPart[] = []
  const mdBuf: string[] = []
  const flush = () => {
    const joined = mdBuf.join('\n')
    if (joined.trim()) parts.push({ kind: 'markdown', text: joined })
    mdBuf.length = 0
  }

  let i = 0
  while (i < lines.length) {
    const line = lines[i]
    // Preserve fenced code blocks untouched
    const fence = line.match(/^\s*(`{3,}|~{3,})/)
    if (fence) {
      const ch = fence[1][0]
      const closeRe = new RegExp(`^\\s*${ch}{${fence[1].length},}\\s*$`)
      mdBuf.push(line)
      i += 1
      while (i < lines.length) {
        mdBuf.push(lines[i])
        if (closeRe.test(lines[i])) { i += 1; break }
        i += 1
      }
      continue
    }

    const prevBlank = i === 0 || !lines[i - 1].trim()

    // 0. Quoted aside -> notice card (what the model writes for a caveat)
    if (prevBlank && /^\s{0,3}>/.test(line)) {
      const quoted: string[] = []
      let j = i
      while (j < lines.length && /^\s{0,3}>/.test(lines[j])) {
        quoted.push(lines[j].replace(/^\s{0,3}>\s?/, ''))
        j += 1
      }
      const body = quoted.join(' ').trim()
      if (body) {
        const tone: NoticeTone = /[\u26a0\u2757]|warning|peringatan|gagal|error|hati-hati/i.test(body) ? 'warning'
          : /[\u2705]|sukses|berhasil|lulus/i.test(body) ? 'success' : 'info'
        const title = quoted[0].replace(/^[^\w(\[\u2705\u26a0\u2757]+/, '').trim()
        flush()
        parts.push({
          kind: 'blocks',
          blocks: [{
            id: `nt-${i}`,
            type: 'notice',
            tone,
            title: clampText(title || 'Catatan', 120),
            body: clampText(quoted.slice(1).join(' ').trim(), 400) || undefined
          }]
        })
        i = j
        continue
      }
    }

    // 1. Metric stat cards or Key-Value list
    const firstMetric = line.length <= 160 ? metricMatch(line) : null
    if (prevBlank && firstMetric) {
      const stats: StatBlock[] = []
      const kvs: Array<{ key: string; value: string }> = []
      let j = i
      let allStats = true
      let allKv = true
      while (j < lines.length && lines[j].length <= 160 && metricMatch(lines[j])) {
        const m = metricMatch(lines[j])!
        const label = m.label.trim()
        const rest = m.rest.trim()
        const mv = METRIC_VALUE.exec(rest)
        if (mv) {
          stats.push({ id: `st-${j}`, type: 'stat', label: clampText(label, 60), value: mv[1].trim(), caption: (mv[2] || '').trim() || undefined })
        } else {
          allStats = false
        }
        if (rest && rest.length <= 120 && !/[[\]`*]|\]\(/.test(rest)) {
          kvs.push({ key: clampText(label, 60), value: clampText(rest, 200) })
        } else {
          allKv = false
        }
        j += 1
      }
      const nextBlank = j >= lines.length || !lines[j].trim()
      const enough = !firstMetric.plain || j - i >= 2
      if (nextBlank && enough && allStats && stats.length >= 2 && stats.length <= 6) {
        flush()
        parts.push({ kind: 'blocks', blocks: stats })
        i = j
        continue
      }
      if (nextBlank && enough && !allStats && allKv && kvs.length >= 3 && kvs.length <= 12) {
        flush()
        parts.push({ kind: 'blocks', blocks: [{ id: `kv-${i}`, type: 'key_value', items: kvs }] })
        i = j
        continue
      }
    }

    // 2. Link list -> Action buttons
    if (prevBlank && line.length <= 2200 && LINK_LINE.test(line)) {
      const items: ActionItem[] = []
      let j = i
      while (j < lines.length && lines[j].length <= 2200 && LINK_LINE.test(lines[j])) {
        const m = LINK_LINE.exec(lines[j])!
        const url = safeUrl(m[2])
        if (!url) break
        items.push({ label: clampText(m[1], 40), action: 'open_url', value: url })
        j += 1
      }
      const nextBlank = j >= lines.length || !lines[j].trim()
      if (nextBlank && items.length >= 2 && items.length <= 6 && j > i) {
        flush()
        parts.push({ kind: 'blocks', blocks: [{ id: `act-${i}`, type: 'actions', items }] })
        i = j
        continue
      }
    }

    // 3. Markdown table with numeric columns -> keep table + add "View as chart" disclosure
    if (line.includes('|') && i + 1 < lines.length && TABLE_DIVIDER.test(lines[i + 1])) {
      let end = i + 2
      while (end < lines.length && lines[end].includes('|') && lines[end].trim()) end += 1
      for (let k = i; k < end; k += 1) mdBuf.push(lines[k])
      const columns = tableCells(line)
      const rows = lines.slice(i + 2, end).map(tableCells)
      if (columns.length >= 2 && columns.length <= 6 && rows.length >= 3 && rows.length <= 24 && rows.every(r => r.length === columns.length) && !isNumericColumn(rows, 0)) {
        const numCols = columns.map((_, idx) => (idx > 0 && isNumericColumn(rows, idx) ? idx : -1)).filter(idx => idx > 0).slice(0, 4)
        const labels = rows.map(r => clampText(r[0], 40))
        if (numCols.length && labels.every(Boolean)) {
          const isPercent = numCols.every(idx => rows.every(r => /%\s*$/.test(r[idx])))
          const chart: ChartBlock = {
            id: `tc-${i}`,
            type: 'chart',
            kind: labels.every(l => TEMPORAL_LABEL.test(l)) ? 'line' : 'bar',
            labels,
            series: numCols.map(idx => ({ name: clampText(columns[idx], 40), values: rows.map(r => parseNumber(r[idx])) })),
            unit: isPercent ? '%' : undefined,
          }
          flush()
          parts.push({ kind: 'blocks', blocks: [{ id: `td-${i}`, type: 'disclosure', title: 'View as chart', blocks: [chart] }] })
        }
      }
      i = end
      continue
    }

    mdBuf.push(line)
    i += 1
  }
  flush()
  return parts
}

function stripInlineMarkdown(line: string): string {
  let text = line
    .replace(/^\s{0,3}#{1,6}\s+/, '')
    .replace(/^\s{0,3}>\s?/, '')
    .replace(/^(\s*)[-*+]\s+\[[ xX]\]\s+/, '$1• ')
    .replace(/^(\s*)[-*+]\s+/, '$1• ')
    .replace(/^\s*(-{3,}|\*{3,}|_{3,})\s*$/, '')
  if (/^\s*\|.*\|\s*$/.test(text)) text = tableCells(text).join(' · ')
  return text
    .replace(/!\[([^\]]*)\]\(([^)\s]+)\)/g, '$1')
    .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, '$1 ($2)')
    .replace(/(\*\*|__)(?=\S)(.+?)(?<=\S)\1/g, '$2')
    .replace(/(^|[^\w*])\*(?=\S)([^*\n]+?)(?<=\S)\*(?!\w)/g, '$1$2')
    .replace(/(^|[^\w_])_(?=\S)([^_\n]+?)(?<=\S)_(?!\w)/g, '$1$2')
    .replace(/~~(?=\S)(.+?)(?<=\S)~~/g, '$1')
    .replace(/`([^`\n]+)`/g, '$1')
}

function PlainResponse({ text }: { text: string }) {
  const segments = splitAdaptiveSegments(text, false)
  const plainSource = segments.filter(s => s.kind === 'markdown').map(s => s.text).join('\n\n')
  const lines = plainSource.replace(/\r\n/g, '\n').split('\n')
  const nodes: Array<{ kind: 'para'; lines: string[] } | { kind: 'code'; text: string }> = []
  let para: string[] = []
  const flush = () => {
    if (para.length) {
      nodes.push({ kind: 'para', lines: [...para] })
      para = []
    }
  }
  let i = 0
  while (i < lines.length) {
    const fence = lines[i].match(/^\s*(`{3,}|~{3,})/)
    if (fence) {
      flush()
      const ch = fence[1][0]
      const closeRe = new RegExp(`^\\s*${ch}{${fence[1].length},}\\s*$`)
      const code: string[] = []
      i += 1
      while (i < lines.length && !closeRe.test(lines[i])) {
        code.push(lines[i])
        i += 1
      }
      if (i < lines.length) i += 1
      nodes.push({ kind: 'code', text: code.join('\n') })
      continue
    }
    if (!lines[i].trim()) { flush(); i += 1; continue }
    if (TABLE_DIVIDER.test(lines[i])) { i += 1; continue }
    const cleaned = stripInlineMarkdown(lines[i])
    if (cleaned.trim()) para.push(cleaned)
    i += 1
  }
  flush()

  return (
    <div className="plain-response-wrap">
      {nodes.map((node, idx) =>
        node.kind === 'code'
          ? <pre className="plain-response-code" key={idx}>{node.text}</pre>
          : (
            <p className="plain-response" key={idx}>
              {node.lines.map((l, li) => <span key={li}>{li > 0 && <br />}{l}</span>)}
            </p>
          )
      )}
    </div>
  )
}

function ChartView({ block }: { block: ChartBlock }) {
  const [view, setView] = useState<'chart' | 'table'>('chart')
  const allVals = block.series.flatMap(s => s.values.filter((v): v is number => v !== null))
  const rawMin = allVals.length ? Math.min(0, ...allVals) : 0
  const rawMax = allVals.length ? Math.max(0, ...allVals) : 1
  const span = rawMax - rawMin || 1
  const W = 420
  const H = 180
  const padL = 42
  const padR = 14
  const padT = 14
  const padB = 30
  const plotW = W - padL - padR
  const plotH = H - padT - padB
  const toY = (v: number) => padT + plotH - ((v - rawMin) / span) * plotH
  const zeroY = toY(0)
  const n = block.labels.length
  const stepX = plotW / Math.max(1, block.kind === 'line' ? Math.max(1, n - 1) : n)
  const ticks = [rawMin, rawMin + span / 2, rawMax]
  const fmt = (v: number) => {
    const rounded = Math.abs(v) >= 100 ? Math.round(v).toString() : Number(v.toFixed(1)).toString()
    return block.unit ? `${rounded}${block.unit}` : rounded
  }

  return (
    <figure className="haui-block haui-chart">
      <div className="haui-chart-head">
        {block.title ? <figcaption className="haui-title">{block.title}</figcaption> : <span />}
        <div className="haui-view-toggle" role="group" aria-label="Chart view">
          <button type="button" aria-pressed={view === 'chart'} onClick={() => setView('chart')}>Chart</button>
          <button type="button" aria-pressed={view === 'table'} onClick={() => setView('table')}>Table</button>
        </div>
      </div>
      {view === 'chart' ? (
        <div className="haui-chart-canvas">
          <svg className="haui-chart-svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={block.title || 'Chart'}>
            {ticks.map((t, idx) => {
              const y = toY(t)
              return (
                <g key={idx}>
                  <line x1={padL} x2={W - padR} y1={y} y2={y} className={t === 0 ? 'haui-grid haui-zero' : 'haui-grid'} />
                  <text x={padL - 6} y={y + 3} textAnchor="end" className="haui-axis">{fmt(t)}</text>
                </g>
              )
            })}
            {block.kind === 'bar'
              ? block.labels.map((label, li) => {
                const groupW = stepX * 0.72
                const barW = Math.max(4, groupW / block.series.length - 2)
                const groupX = padL + li * stepX + (stepX - groupW) / 2
                return (
                  <g key={li}>
                    {block.series.map((s, si) => {
                      const val = s.values[li]
                      if (val === null) return null
                      const y = toY(Math.max(val, 0))
                      const h = Math.max(2, Math.abs(toY(val) - zeroY))
                      return (
                        <rect
                          key={si}
                          x={groupX + si * (barW + 2)}
                          y={val >= 0 ? y : zeroY}
                          width={barW}
                          height={h}
                          rx={3}
                          className={`haui-s${si}`}
                        >
                          <title>{`${label} · ${s.name}: ${fmt(val)}`}</title>
                        </rect>
                      )
                    })}
                    {(n <= 8 || li % Math.ceil(n / 6) === 0 || li === n - 1) && (
                      <text x={padL + li * stepX + stepX / 2} y={H - 8} textAnchor="middle" className="haui-axis">
                        {label.length > 10 ? `${label.slice(0, 9)}…` : label}
                      </text>
                    )}
                  </g>
                )
              })
              : (
                <>
                  {block.series.map((s, si) => {
                    const pts = s.values
                      .map((v, li) => (v === null ? null : { x: padL + li * stepX, y: toY(v), v, label: block.labels[li] }))
                      .filter((p): p is { x: number; y: number; v: number; label: string } => p !== null)
                    const d = pts.map((p, idx) => `${idx === 0 ? 'M' : 'L'} ${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join(' ')
                    return (
                      <g key={si}>
                        <path d={d} className={`haui-line haui-s${si}`} />
                        {pts.map((p, pi) => (
                          <circle key={pi} cx={p.x} cy={p.y} r={3} className={`haui-dot haui-s${si}`}>
                            <title>{`${p.label} · ${s.name}: ${fmt(p.v)}`}</title>
                          </circle>
                        ))}
                      </g>
                    )
                  })}
                  {block.labels.map((label, li) =>
                    (n <= 8 || li % Math.ceil(n / 6) === 0 || li === n - 1) ? (
                      <text key={li} x={padL + li * stepX} y={H - 8} textAnchor="middle" className="haui-axis">
                        {label.length > 10 ? `${label.slice(0, 9)}…` : label}
                      </text>
                    ) : null
                  )}
                </>
              )}
          </svg>
          {block.series.length > 1 && (
            <div className="haui-legend">
              {block.series.map((s, si) => (
                <span key={si} className="haui-legend-item">
                  <i className={`haui-swatch haui-s${si}`} />
                  {s.name}
                </span>
              ))}
            </div>
          )}
        </div>
      ) : (
        <div className="haui-table-scroll">
          <table className="haui-data-table">
            <thead>
              <tr>
                <th>Label</th>
                {block.series.map((s, si) => <th key={si} className="haui-num">{s.name}</th>)}
              </tr>
            </thead>
            <tbody>
              {block.labels.map((label, li) => (
                <tr key={li}>
                  <td>{label}</td>
                  {block.series.map((s, si) => (
                    <td key={si} className="haui-num">{s.values[li] === null ? '—' : fmt(s.values[li]!)}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </figure>
  )
}

function ActionsView({ block, onAsk }: { block: ActionsBlock; onAsk?: (question: string) => void }) {
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null)
  return (
    <div className="haui-block haui-actions">
      {block.items.map((item, idx) => {
        if (item.action === 'open_url') {
          return (
            <a key={idx} className="haui-action" href={item.value} target="_blank" rel="noreferrer noopener">
              <span>{item.label}</span>
              <span className="haui-action-ext" aria-hidden="true">↗</span>
            </a>
          )
        }
        if (item.action === 'copy') {
          return (
            <button
              key={idx}
              type="button"
              className="haui-action"
              onClick={() => {
                void navigator.clipboard?.writeText(item.value)
                setCopiedIdx(idx)
                window.setTimeout(() => setCopiedIdx(curr => (curr === idx ? null : curr)), 1400)
              }}
            >
              {copiedIdx === idx ? 'Copied' : item.label}
            </button>
          )
        }
        return (
          <button
            key={idx}
            type="button"
            className="haui-action"
            onClick={() => onAsk?.(item.value)}
            title="Puts this question in the message box"
          >
            {item.label}
          </button>
        )
      })}
    </div>
  )
}

function BlockList({ blocks, onAsk }: { blocks: HauiBlock[]; onAsk?: (question: string) => void }) {
  const grouped: Array<HauiBlock | { kind: 'stat-group'; stats: StatBlock[] }> = []
  for (const block of blocks) {
    if (block.type === 'stat') {
      const prev = grouped[grouped.length - 1]
      if (prev && 'kind' in prev && prev.kind === 'stat-group') prev.stats.push(block)
      else grouped.push({ kind: 'stat-group', stats: [block] })
    } else {
      grouped.push(block)
    }
  }

  return (
    <>
      {grouped.map((entry, idx) => {
        if ('kind' in entry && entry.kind === 'stat-group') {
          return (
            <div className="haui-block haui-stat-grid" key={`sg-${idx}`}>
              {entry.stats.map(stat => (
                <div className="haui-stat" key={stat.id} data-trend={stat.trend || undefined}>
                  <span className="haui-stat-label">{stat.label}</span>
                  <strong className="haui-stat-value">{stat.value}</strong>
                  {stat.delta && <span className="haui-stat-delta">{stat.delta}</span>}
                  {stat.caption && <span className="haui-stat-caption">{stat.caption}</span>}
                </div>
              ))}
            </div>
          )
        }

        const block = entry as HauiBlock
        if (block.type === 'key_value') {
          return (
            <div className="haui-block" key={block.id}>
              {block.title && <div className="haui-title">{block.title}</div>}
              <dl className="haui-kv">
                {block.items.map((item, i) => (
                  <div key={i}>
                    <dt>{item.key}</dt>
                    <dd>{item.value}</dd>
                  </div>
                ))}
              </dl>
            </div>
          )
        }

        if (block.type === 'comparison') {
          return (
            <div className="haui-block" key={block.id}>
              {block.title && <div className="haui-title">{block.title}</div>}
              <div className="haui-compare-track" data-count={block.items.length}>
                {block.items.map((item, i) => (
                  <div className="haui-compare-card" key={i} data-highlight={item.highlight ? 'true' : undefined}>
                    <div className="haui-card-title">{item.title}</div>
                    {item.subtitle && <div className="haui-sub">{item.subtitle}</div>}
                    {item.points.length > 0 && (
                      <ul>
                        {item.points.map((pt, pi) => <li key={pi}>{pt}</li>)}
                      </ul>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )
        }

        if (block.type === 'table') {
          return (
            <div className="haui-block" key={block.id}>
              {block.title && <div className="haui-title">{block.title}</div>}
              <div className="haui-table-scroll">
                <table className="haui-data-table">
                  <thead>
                    <tr>
                      {block.columns.map((col, ci) => (
                        <th key={ci} className={isNumericColumn(block.rows, ci) ? 'haui-num' : undefined}>{col}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {block.rows.map((row, ri) => (
                      <tr key={ri}>
                        {row.map((cell, ci) => (
                          <td key={ci} className={isNumericColumn(block.rows, ci) ? 'haui-num' : undefined}>{cell}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )
        }

        if (block.type === 'chart') return <ChartView key={block.id} block={block} />

        if (block.type === 'list') {
          const Tag = block.ordered ? 'ol' : 'ul'
          return (
            <div className="haui-block haui-list-card" key={block.id}>
              {block.title && <div className="haui-title">{block.title}</div>}
              <Tag className="haui-list">
                {block.items.map((item, i) => (
                  <li key={i}>
                    <span>{item.text}</span>
                    {item.meta && <span className="haui-meta">{item.meta}</span>}
                  </li>
                ))}
              </Tag>
            </div>
          )
        }

        if (block.type === 'notice') {
          return (
            <div className="haui-block haui-notice" key={block.id} data-tone={block.tone}>
              <div className="haui-notice-title">{block.title}</div>
              {block.body && <div className="haui-notice-body">{block.body}</div>}
            </div>
          )
        }

        if (block.type === 'disclosure') {
          return (
            <details className="haui-block haui-disclosure" key={block.id}>
              <summary>{block.title}</summary>
              <div className="haui-disclosure-body">
                {block.body && <Markdown text={block.body} />}
                {block.blocks && <BlockList blocks={block.blocks} onAsk={onAsk} />}
              </div>
            </details>
          )
        }

        if (block.type === 'actions') return <ActionsView key={block.id} block={block} onAsk={onAsk} />

        return null
      })}
    </>
  )
}

export const AssistantContent = memo(function AssistantContent({ text, style, streaming = false, onAsk }: {
  text: string
  style: ResponseStyle
  streaming?: boolean
  onAsk?: (question: string) => void
}) {
  if (style === 'plain') {
    return <PlainResponse text={text} />
  }

  const segments = splitAdaptiveSegments(text, streaming)
  const hasExplicitUi = segments.some(s => s.kind === 'ui')

  if (style === 'rich' && !hasExplicitUi) {
    return <Markdown text={text} />
  }

  return (
    <div className={style === 'vivid' ? 'vivid-content' : 'rich-content'}>
      {segments.map(seg => {
        if (seg.kind === 'ui') {
          if (!seg.complete) {
            return (
              <div key={seg.id} className="haui-pending" role="status" aria-label="Building view…">
                <span /><span /><span />
              </div>
            )
          }
          const blocks = parseHauiFence(seg.body)
          if (blocks) return <BlockList key={seg.id} blocks={blocks} onAsk={onAsk} />
          return <Markdown key={seg.id} text={seg.raw} />
        }

        if (style === 'vivid') {
          const parts = deriveVividParts(seg.text)
          return (
            <div key={seg.id}>
              {parts.map((part, idx) =>
                part.kind === 'markdown'
                  ? <Markdown key={idx} text={part.text} />
                  : <BlockList key={idx} blocks={part.blocks} onAsk={onAsk} />
              )}
            </div>
          )
        }

        return <Markdown key={seg.id} text={seg.text} />
      })}
    </div>
  )
})
