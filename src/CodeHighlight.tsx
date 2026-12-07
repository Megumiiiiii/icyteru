import { memo } from 'react'

type TokenKind = 'plain' | 'comment' | 'string' | 'keyword' | 'number' | 'type' | 'fn' | 'prop' | 'tag' | 'op'
interface Token { kind: TokenKind; text: string }

const KEYWORDS_BY_FAMILY: Record<string, Set<string>> = {
  js: new Set([
    'async', 'await', 'break', 'case', 'catch', 'class', 'const', 'continue', 'debugger', 'default', 'delete',
    'do', 'else', 'enum', 'export', 'extends', 'false', 'finally', 'for', 'from', 'function', 'if', 'implements',
    'import', 'in', 'instanceof', 'interface', 'let', 'new', 'null', 'of', 'private', 'protected', 'public',
    'readonly', 'return', 'static', 'super', 'switch', 'this', 'throw', 'true', 'try', 'type', 'typeof',
    'undefined', 'var', 'void', 'while', 'yield', 'as', 'keyof', 'satisfies',
  ]),
  py: new Set([
    'False', 'None', 'True', 'and', 'as', 'assert', 'async', 'await', 'break', 'class', 'continue', 'def',
    'del', 'elif', 'else', 'except', 'finally', 'for', 'from', 'global', 'if', 'import', 'in', 'is', 'lambda',
    'nonlocal', 'not', 'or', 'pass', 'raise', 'return', 'try', 'while', 'with', 'yield', 'match', 'case',
  ]),
  sh: new Set([
    'if', 'then', 'else', 'elif', 'fi', 'for', 'in', 'do', 'done', 'while', 'until', 'case', 'esac', 'function',
    'return', 'local', 'export', 'unset', 'echo', 'exit', 'true', 'false', 'sudo', 'cd', 'git', 'npm', 'npx',
    'curl', 'grep', 'sed', 'awk', 'foreach', 'param',
  ]),
  rust: new Set([
    'as', 'async', 'await', 'break', 'const', 'continue', 'crate', 'else', 'enum', 'extern', 'false', 'fn',
    'for', 'if', 'impl', 'in', 'let', 'loop', 'match', 'mod', 'move', 'mut', 'pub', 'ref', 'return', 'self',
    'Self', 'static', 'struct', 'super', 'trait', 'true', 'type', 'unsafe', 'use', 'where', 'while',
  ]),
  go: new Set([
    'break', 'case', 'chan', 'const', 'continue', 'default', 'defer', 'else', 'fallthrough', 'false', 'for',
    'func', 'go', 'goto', 'if', 'import', 'interface', 'map', 'nil', 'package', 'range', 'return', 'select',
    'struct', 'switch', 'true', 'type', 'var',
  ]),
  sql: new Set([
    'SELECT', 'FROM', 'WHERE', 'INSERT', 'INTO', 'VALUES', 'UPDATE', 'SET', 'DELETE', 'CREATE', 'TABLE', 'DROP',
    'ALTER', 'JOIN', 'LEFT', 'RIGHT', 'INNER', 'OUTER', 'ON', 'AS', 'AND', 'OR', 'NOT', 'NULL', 'IS', 'IN',
    'ORDER', 'BY', 'GROUP', 'HAVING', 'LIMIT', 'OFFSET', 'DISTINCT', 'COUNT', 'SUM', 'AVG', 'MIN', 'MAX',
    'select', 'from', 'where', 'insert', 'into', 'values', 'update', 'set', 'delete', 'create', 'table', 'join',
    'on', 'as', 'and', 'or', 'not', 'null', 'order', 'by', 'group', 'limit',
  ]),
  json: new Set(['true', 'false', 'null']),
}

function langFamily(raw: string): string {
  const l = raw.trim().toLowerCase()
  if (['js', 'jsx', 'ts', 'tsx', 'javascript', 'typescript', 'mjs', 'cjs', 'java', 'c', 'cpp', 'csharp', 'cs', 'swift', 'kotlin'].includes(l)) return 'js'
  if (['py', 'python', 'rb', 'ruby'].includes(l)) return 'py'
  if (['sh', 'bash', 'zsh', 'shell', 'ps1', 'powershell', 'pwsh'].includes(l)) return 'sh'
  if (['rs', 'rust'].includes(l)) return 'rust'
  if (['go', 'golang'].includes(l)) return 'go'
  if (['sql', 'postgres', 'postgresql', 'sqlite', 'mysql'].includes(l)) return 'sql'
  if (['json', 'jsonc', 'json5'].includes(l)) return 'json'
  if (['html', 'xml', 'svg', 'vue', 'svelte'].includes(l)) return 'html'
  if (['css', 'scss', 'less'].includes(l)) return 'css'
  if (['yaml', 'yml', 'toml', 'ini'].includes(l)) return 'yaml'
  return ''
}

function tokenizeCode(source: string, lang: string): Token[] {
  const family = langFamily(lang)
  if (!family || source.length > 40000) return [{ kind: 'plain', text: source }]

  const tokens: Token[] = []
  const push = (kind: TokenKind, text: string) => {
    if (!text) return
    const prev = tokens[tokens.length - 1]
    if (prev && prev.kind === kind) prev.text += text
    else tokens.push({ kind, text })
  }

  const hashComment = family === 'py' || family === 'sh' || family === 'yaml'
  const dashComment = family === 'sql'
  const slashComment = family === 'js' || family === 'rust' || family === 'go' || family === 'css' || family === 'json'
  const keywords = KEYWORDS_BY_FAMILY[family]

  let i = 0
  const len = source.length
  while (i < len) {
    const ch = source[i]
    const next = source[i + 1] || ''

    // HTML/XML comments
    if (family === 'html' && source.startsWith('<!--', i)) {
      const end = source.indexOf('-->', i + 4)
      const stop = end < 0 ? len : end + 3
      push('comment', source.slice(i, stop))
      i = stop
      continue
    }

    // Block comments /* ... */
    if (slashComment && ch === '/' && next === '*') {
      const end = source.indexOf('*/', i + 2)
      const stop = end < 0 ? len : end + 2
      push('comment', source.slice(i, stop))
      i = stop
      continue
    }

    // Line comments //, #, --
    if ((slashComment && ch === '/' && next === '/') || (hashComment && ch === '#') || (dashComment && ch === '-' && next === '-')) {
      const end = source.indexOf('\n', i)
      const stop = end < 0 ? len : end
      push('comment', source.slice(i, stop))
      i = stop
      continue
    }

    // Strings: ", ', `
    if (ch === '"' || ch === "'" || (ch === '`' && family !== 'html')) {
      let j = i + 1
      while (j < len) {
        if (source[j] === '\\') { j += 2; continue }
        if (source[j] === ch) { j += 1; break }
        if (ch !== '`' && source[j] === '\n') break
        j += 1
      }
      const str = source.slice(i, j)
      // JSON property key detection
      if (family === 'json' && ch === '"') {
        let k = j
        while (k < len && (source[k] === ' ' || source[k] === '\t')) k += 1
        push(source[k] === ':' ? 'prop' : 'string', str)
      } else {
        push('string', str)
      }
      i = j
      continue
    }

    // HTML tags
    if (family === 'html' && ch === '<') {
      const m = source.slice(i).match(/^<\/?[A-Za-z][A-Za-z0-9:-]*/)
      if (m) {
        push('tag', m[0])
        i += m[0].length
        continue
      }
    }

    // CSS properties & selectors
    if (family === 'css') {
      if (ch === '@' || (ch === '-' && next === '-')) {
        const m = source.slice(i).match(/^(@[a-z-]+|--[A-Za-z0-9_-]+)/)
        if (m) {
          push(ch === '@' ? 'keyword' : 'prop', m[0])
          i += m[0].length
          continue
        }
      }
      if (ch === '#') {
        const m = source.slice(i).match(/^#[0-9a-fA-F]{3,8}\b/)
        if (m) {
          push('number', m[0])
          i += m[0].length
          continue
        }
      }
    }

    // YAML keys
    if (family === 'yaml' && (i === 0 || source[i - 1] === '\n')) {
      const m = source.slice(i).match(/^(\s*)([A-Za-z0-9_.-]+)(?=\s*:)/)
      if (m) {
        push('plain', m[1])
        push('prop', m[2])
        i += m[0].length
        continue
      }
    }

    // Numbers
    if (/[0-9]/.test(ch) && (i === 0 || !/[A-Za-z0-9_$]/.test(source[i - 1]))) {
      const m = source.slice(i).match(/^(?:0x[0-9a-fA-F_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?(?:px|rem|em|vh|vw|%|ms|s|deg)?)/)
      if (m) {
        push('number', m[0])
        i += m[0].length
        continue
      }
    }

    // Identifiers / keywords / types / functions
    if (/[A-Za-z_$]/.test(ch)) {
      const m = source.slice(i).match(/^[A-Za-z_$][A-Za-z0-9_$-]*/)
      if (m) {
        const word = m[0]
        const after = source[i + word.length] || ''
        if (family === 'css' && after === ':') {
          push('prop', word)
        } else if (keywords?.has(word)) {
          push('keyword', word)
        } else if (after === '(') {
          push('fn', word)
        } else if (/^[A-Z][A-Za-z0-9_]*$/.test(word) && family !== 'sh') {
          push('type', word)
        } else {
          push('plain', word)
        }
        i += word.length
        continue
      }
    }

    // Operators / punctuation
    if (/[=<>!+\-*/%&|^~?:]/.test(ch)) {
      push('op', ch)
      i += 1
      continue
    }

    push('plain', ch)
    i += 1
  }

  return tokens
}

export const HighlightedCode = memo(function HighlightedCode({ lang, text }: { lang: string; text: string }) {
  const tokens = tokenizeCode(text, lang)
  return (
    <code className={lang ? `language-${lang}` : undefined}>
      {tokens.map((tok, idx) =>
        tok.kind === 'plain' ? tok.text : <span key={idx} className={`hl-${tok.kind}`}>{tok.text}</span>
      )}
    </code>
  )
})
