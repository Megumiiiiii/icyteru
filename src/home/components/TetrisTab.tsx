import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react'
import { clamp, type IcyHomeState } from '../types'

const COLS = 10
const ROWS = 20
const BEST_KEY = 'icy-tetris-best'

type PieceKey = 'I' | 'O' | 'T' | 'S' | 'Z' | 'J' | 'L'
type Cell = PieceKey | null

const SHAPES: Record<PieceKey, number[][]> = {
  I: [[1, 1, 1, 1]],
  O: [[1, 1], [1, 1]],
  T: [[0, 1, 0], [1, 1, 1]],
  S: [[0, 1, 1], [1, 1, 0]],
  Z: [[1, 1, 0], [0, 1, 1]],
  J: [[1, 0, 0], [1, 1, 1]],
  L: [[0, 0, 1], [1, 1, 1]],
}

const COLORS: Record<PieceKey, string> = {
  I: '#38bdf8',
  O: '#ffd76a',
  T: '#c084fc',
  S: '#4ade80',
  Z: '#fb7185',
  J: '#60a5fa',
  L: '#fb923c',
}

const KEYS: PieceKey[] = ['I', 'O', 'T', 'S', 'Z', 'J', 'L']

interface ActivePiece {
  key: PieceKey
  shape: number[][]
  x: number
  y: number
}

function emptyBoard(): Cell[][] {
  return Array.from({ length: ROWS }, () => Array<Cell>(COLS).fill(null))
}

function randomKey(): PieceKey {
  return KEYS[Math.floor(Math.random() * KEYS.length)]
}

function spawnPiece(key: PieceKey): ActivePiece {
  const shape = SHAPES[key].map(r => [...r])
  return { key, shape, x: Math.floor((COLS - shape[0].length) / 2), y: 0 }
}

function rotateMatrix(m: number[][]): number[][] {
  const h = m.length
  const w = m[0].length
  const out = Array.from({ length: w }, () => Array<number>(h).fill(0))
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      out[x][h - 1 - y] = m[y][x]
    }
  }
  return out
}

function collides(board: Cell[][], piece: ActivePiece, dx = 0, dy = 0, shape = piece.shape): boolean {
  for (let y = 0; y < shape.length; y += 1) {
    for (let x = 0; x < shape[y].length; x += 1) {
      if (!shape[y][x]) continue
      const nx = piece.x + x + dx
      const ny = piece.y + y + dy
      if (nx < 0 || nx >= COLS || ny >= ROWS) return true
      if (ny >= 0 && board[ny][nx]) return true
    }
  }
  return false
}

export default function TetrisTab({
  setState,
}: {
  setState: Dispatch<SetStateAction<IcyHomeState>>
}) {
  const [board, setBoard] = useState<Cell[][]>(() => emptyBoard())
  const [active, setActive] = useState<ActivePiece>(() => spawnPiece(randomKey()))
  const [nextKey, setNextKey] = useState<PieceKey>(() => randomKey())
  const [running, setRunning] = useState(false)
  const [gameOver, setGameOver] = useState(false)
  const [score, setScore] = useState(0)
  const [lines, setLines] = useState(0)
  const [best, setBest] = useState(() => {
    try { return Number(localStorage.getItem(BEST_KEY)) || 0 } catch { return 0 }
  })

  const level = Math.floor(lines / 10) + 1
  const dropMs = Math.max(120, 680 - (level - 1) * 55)

  const stateRef = useRef({ board, active, nextKey, running, gameOver, score, best })
  stateRef.current = { board, active, nextKey, running, gameOver, score, best }

  const lockPiece = useCallback((piece: ActivePiece) => {
    const cur = stateRef.current
    const nextBoard = cur.board.map(r => [...r])
    for (let y = 0; y < piece.shape.length; y += 1) {
      for (let x = 0; x < piece.shape[y].length; x += 1) {
        if (!piece.shape[y][x]) continue
        const ny = piece.y + y
        const nx = piece.x + x
        if (ny >= 0 && ny < ROWS && nx >= 0 && nx < COLS) {
          nextBoard[ny][nx] = piece.key
        }
      }
    }
    const kept = nextBoard.filter(row => row.some(c => c === null))
    const cleared = ROWS - kept.length
    while (kept.length < ROWS) kept.unshift(Array<Cell>(COLS).fill(null))

    if (cleared > 0) {
      const pts = [0, 100, 300, 500, 800][cleared] ?? cleared * 200
      const nextScore = cur.score + pts
      setScore(nextScore)
      setLines(l => l + cleared)
      if (nextScore > cur.best) {
        setBest(nextScore)
        try { localStorage.setItem(BEST_KEY, String(nextScore)) } catch { /* ignore */ }
      }
      setState(s => ({
        ...s,
        coins: s.coins + cleared,
        mood: clamp(s.mood + cleared * 2),
      }))
    }

    const spawned = spawnPiece(cur.nextKey)
    const upcoming = randomKey()
    setBoard(kept)
    setNextKey(upcoming)
    if (collides(kept, spawned)) {
      setActive(spawned)
      setRunning(false)
      setGameOver(true)
    } else {
      setActive(spawned)
    }
  }, [setState])

  const stepDown = useCallback(() => {
    const cur = stateRef.current
    if (!cur.running || cur.gameOver) return
    if (!collides(cur.board, cur.active, 0, 1)) {
      setActive(p => ({ ...p, y: p.y + 1 }))
    } else {
      lockPiece(cur.active)
    }
  }, [lockPiece])

  const move = useCallback((dx: number) => {
    const cur = stateRef.current
    if (!cur.running || cur.gameOver) return
    if (!collides(cur.board, cur.active, dx, 0)) {
      setActive(p => ({ ...p, x: p.x + dx }))
    }
  }, [])

  const rotate = useCallback(() => {
    const cur = stateRef.current
    if (!cur.running || cur.gameOver) return
    const rotated = rotateMatrix(cur.active.shape)
    for (const kick of [0, -1, 1, -2, 2]) {
      if (!collides(cur.board, cur.active, kick, 0, rotated)) {
        setActive(p => ({ ...p, x: p.x + kick, shape: rotated }))
        return
      }
    }
  }, [])

  const hardDrop = useCallback(() => {
    const cur = stateRef.current
    if (!cur.running || cur.gameOver) return
    let dy = 0
    while (!collides(cur.board, cur.active, 0, dy + 1)) dy += 1
    lockPiece({ ...cur.active, y: cur.active.y + dy })
  }, [lockPiece])

  const restart = useCallback(() => {
    setBoard(emptyBoard())
    setActive(spawnPiece(randomKey()))
    setNextKey(randomKey())
    setScore(0)
    setLines(0)
    setGameOver(false)
    setRunning(true)
  }, [])

  useEffect(() => {
    if (!running || gameOver) return
    const timer = window.setInterval(stepDown, dropMs)
    return () => window.clearInterval(timer)
  }, [running, gameOver, dropMs, stepDown])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null
      if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.tagName === 'SELECT')) return
      if (e.key === 'ArrowLeft') { e.preventDefault(); move(-1) }
      else if (e.key === 'ArrowRight') { e.preventDefault(); move(1) }
      else if (e.key === 'ArrowDown') { e.preventDefault(); stepDown() }
      else if (e.key === 'ArrowUp' || e.key === 'x' || e.key === 'X') { e.preventDefault(); rotate() }
      else if (e.key === ' ') { e.preventDefault(); hardDrop() }
      else if (e.key === 'p' || e.key === 'P') { e.preventDefault(); setRunning(r => !r) }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [move, stepDown, rotate, hardDrop])

  // Compute ghost Y & merged display grid
  let ghostDy = 0
  while (!collides(board, active, 0, ghostDy + 1)) ghostDy += 1
  const ghostY = active.y + ghostDy

  const display: Array<Array<{ color: string; ghost?: boolean } | null>> = board.map(row =>
    row.map(cell => (cell ? { color: COLORS[cell] } : null))
  )
  for (let y = 0; y < active.shape.length; y += 1) {
    for (let x = 0; x < active.shape[y].length; x += 1) {
      if (!active.shape[y][x]) continue
      const gy = ghostY + y
      const gx = active.x + x
      if (gy >= 0 && gy < ROWS && gx >= 0 && gx < COLS && !display[gy][gx]) {
        display[gy][gx] = { color: COLORS[active.key], ghost: true }
      }
    }
  }
  for (let y = 0; y < active.shape.length; y += 1) {
    for (let x = 0; x < active.shape[y].length; x += 1) {
      if (!active.shape[y][x]) continue
      const ay = active.y + y
      const ax = active.x + x
      if (ay >= 0 && ay < ROWS && ax >= 0 && ax < COLS) {
        display[ay][ax] = { color: COLORS[active.key] }
      }
    }
  }

  return (
    <div className="card">
      <div className="bar-row" style={{ marginBottom: 10 }}>
        <h3 style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <rect x="3" y="3" width="7" height="7" rx="1" />
            <rect x="14" y="3" width="7" height="7" rx="1" />
            <rect x="14" y="14" width="7" height="7" rx="1" />
            <rect x="3" y="14" width="7" height="7" rx="1" />
          </svg>
          Icy Tetris
        </h3>
        <div className="actions">
          {!running && !gameOver && (
            <button className="btn small" type="button" onClick={() => setRunning(true)}>
              {score > 0 ? 'Resume' : 'Start'}
            </button>
          )}
          {running && (
            <button className="btn small" type="button" onClick={() => setRunning(false)}>Pause</button>
          )}
          <button className="btn small" type="button" onClick={restart}>Restart</button>
        </div>
      </div>

      <div className="tetris-layout">
        <div className="tetris-board" role="grid" aria-label="Tetris board">
          {display.flatMap((row, ry) =>
            row.map((cell, cx) => (
              <div
                key={`${ry}-${cx}`}
                className={`tetris-cell${cell?.ghost ? ' ghost' : ''}`}
                style={cell ? { background: cell.color, borderColor: cell.ghost ? cell.color : 'rgba(15,23,42,0.55)' } : undefined}
              />
            ))
          )}
          {gameOver && (
            <div className="tetris-overlay">
              <strong>Game Over</strong>
              <span>Score: {score}</span>
              <button className="btn small" type="button" onClick={restart}>Play Again</button>
            </div>
          )}
        </div>

        <div className="tetris-side">
          <div className="tetris-stat">
            <span>Score</span>
            <strong>{score.toLocaleString()}</strong>
          </div>
          <div className="tetris-stat">
            <span>Best</span>
            <strong>{best.toLocaleString()}</strong>
          </div>
          <div className="tetris-stat">
            <span>Lines · Lv</span>
            <strong>{lines} · {level}</strong>
          </div>
          <div className="tetris-next">
            <span>Next</span>
            <div className="tetris-next-grid" style={{ gridTemplateColumns: `repeat(${SHAPES[nextKey][0].length}, 14px)` }}>
              {SHAPES[nextKey].flatMap((r, y) =>
                r.map((v, x) => (
                  <i key={`${y}-${x}`} style={{ background: v ? COLORS[nextKey] : 'transparent' }} />
                ))
              )}
            </div>
          </div>
          <p className="muted" style={{ fontSize: 11.5 }}>Clear lines to earn +1 coin &amp; mood for Icy!</p>
        </div>
      </div>

      <div className="tetris-controls">
        <button className="btn small" type="button" onClick={() => move(-1)} aria-label="Move left">◀</button>
        <button className="btn small" type="button" onClick={rotate} aria-label="Rotate">↻</button>
        <button className="btn small" type="button" onClick={() => move(1)} aria-label="Move right">▶</button>
        <button className="btn small" type="button" onClick={stepDown} aria-label="Soft drop">▼</button>
        <button className="btn small" type="button" onClick={hardDrop} aria-label="Hard drop">⤓ Drop</button>
      </div>
      <p className="muted" style={{ fontSize: 11.5, marginTop: 8 }}>
        Keys: <code>←</code> <code>→</code> Move · <code>↑</code> Rotate · <code>↓</code> Soft drop · <code>Space</code> Hard drop · <code>P</code> Pause
      </p>
    </div>
  )
}
