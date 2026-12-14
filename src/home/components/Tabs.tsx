import { useState, type Dispatch, type SetStateAction } from 'react'
import {
  BOOKMARK_CATEGORIES,
  EXPENSE_CATEGORIES,
  MOODS,
  formatMoney,
  todayStr,
  uid,
  type IcyHomeState,
  type ListItem,
  type TravelItem,
  type WorkItem,
} from '../types'

type Props = {
  state: IcyHomeState
  setState: Dispatch<SetStateAction<IcyHomeState>>
}

export function DiaryTab({ state, setState }: Props) {
  const [text, setText] = useState('')
  const [mood, setMood] = useState<string>(MOODS[0])

  function add() {
    if (!text.trim()) return
    setState(s => ({
      ...s,
      diary: [{ id: uid('diary'), date: todayStr(), text: text.trim(), mood }, ...s.diary],
    }))
    setText('')
  }

  return (
    <>
      <div className="card">
        <h3>New Diary Entry</h3>
        <div className="chips">
          {MOODS.map(m => (
            <button key={m} type="button" className={`chip${mood === m ? ' active' : ''}`} onClick={() => setMood(m)}>
              {m}
            </button>
          ))}
        </div>
        <textarea rows={3} value={text} onChange={e => setText(e.target.value)} placeholder="Write about today…"  aria-label="Write about today…"/>
        <button className="btn small" type="button" onClick={add}>Save Entry</button>
      </div>
      <div className="card">
        <h3>Entries ({state.diary.length})</h3>
        {state.diary.length === 0 && <p className="muted">No diary entries yet.</p>}
        {state.diary.map(entry => (
          <div key={entry.id} className="item">
            <div className="bar-row">
              <strong>{entry.date}</strong>
              <span className="pill-mini">{entry.mood}</span>
            </div>
            <p>{entry.text}</p>
          </div>
        ))}
      </div>
    </>
  )
}

export function FeedTab({ state, setState }: Props) {
  const [text, setText] = useState('')
  const [bmTitle, setBmTitle] = useState('')
  const [bmUrl, setBmUrl] = useState('')
  const [bmCat, setBmCat] = useState<string>(BOOKMARK_CATEGORIES[0])

  function addPost() {
    if (!text.trim()) return
    setState(s => ({
      ...s,
      posts: [{ id: uid('post'), date: todayStr(), text: text.trim(), kind: 'note' }, ...s.posts],
    }))
    setText('')
  }

  function addBookmark() {
    if (!bmTitle.trim()) return
    setState(s => ({
      ...s,
      bookmarks: [{ id: uid('bm'), title: bmTitle.trim(), url: bmUrl.trim() || 'https://', category: bmCat }, ...s.bookmarks],
    }))
    setBmTitle('')
    setBmUrl('')
  }

  return (
    <>
      <div className="card">
        <h3>Icytter Feed</h3>
        <textarea rows={2} value={text} onChange={e => setText(e.target.value)} placeholder="Share a quick thought…"  aria-label="Share a quick thought…"/>
        <button className="btn small" type="button" onClick={addPost}>Post</button>
        <div style={{ marginTop: 12 }}>
          {state.posts.length === 0 && <p className="muted">No posts yet.</p>}
          {state.posts.map(p => (
            <div key={p.id} className="item">
              <div className="bar-row"><strong className="icy-name">@icy</strong><span className="muted">{p.date}</span></div>
              <p>{p.text}</p>
            </div>
          ))}
        </div>
      </div>

      <div className="card">
        <h3>Bookmarks ({state.bookmarks.length})</h3>
        <input value={bmTitle} onChange={e => setBmTitle(e.target.value)} placeholder="Title"  aria-label="Title"/>
        <input value={bmUrl} onChange={e => setBmUrl(e.target.value)} placeholder="https://…"  aria-label="https://…"/>
        <div className="row">
          <select value={bmCat} onChange={e => setBmCat(e.target.value)}>
            {BOOKMARK_CATEGORIES.map(c => <option key={c} value={c}>{c}</option>)}
          </select>
          <button className="btn small" type="button" onClick={addBookmark}>Save Link</button>
        </div>
        <div style={{ marginTop: 10 }}>
          {state.bookmarks.map(b => (
            <div key={b.id} className="item bar-row">
              <a href={b.url} target="_blank" rel="noreferrer">{b.title}</a>
              <span className="pill-mini">{b.category}</span>
            </div>
          ))}
        </div>
      </div>
    </>
  )
}

export function WalletTab({ state, setState }: Props) {
  const [label, setLabel] = useState('')
  const [amount, setAmount] = useState('')
  const [category, setCategory] = useState<string>(EXPENSE_CATEGORIES[0])
  const total = state.expenses.reduce((sum, e) => sum + e.amount, 0)

  function addExpense() {
    const num = Number(amount)
    if (!label.trim() || !Number.isFinite(num) || num <= 0) return
    setState(s => ({
      ...s,
      expenses: [{ id: uid('exp'), date: todayStr(), label: label.trim(), amount: num, category }, ...s.expenses],
    }))
    setLabel('')
    setAmount('')
  }

  return (
    <>
      <div className="card">
        <h3>Wallet Summary</h3>
        <p className="muted">Logged spending: <strong>{formatMoney(total)}</strong></p>
        <input value={label} onChange={e => setLabel(e.target.value)} placeholder="Item or expense" aria-label="Item or expense" />
        <div className="row">
          <input type="number" step="0.01" value={amount} onChange={e => setAmount(e.target.value)} placeholder="Amount" aria-label="Amount" />
          <select value={category} onChange={e => setCategory(e.target.value)} aria-label="Expense category">
            {EXPENSE_CATEGORIES.map(c => <option key={c} value={c}>{c}</option>)}
          </select>
        </div>
        <button className="btn small" type="button" onClick={addExpense}>Add Expense</button>
      </div>
      <div className="card">
        <h3>Expenses ({state.expenses.length})</h3>
        {state.expenses.length === 0 && <p className="muted">No expenses logged yet.</p>}
        {state.expenses.map(e => (
          <div key={e.id} className="item bar-row">
            <div>
              <strong>{e.label}</strong>
              <div className="muted">{e.date} · {e.category}</div>
            </div>
            <strong>{formatMoney(e.amount)}</strong>
          </div>
        ))}
      </div>
    </>
  )
}

export function ListsTab({ state, setState }: Props) {
  const [text, setText] = useState('')
  const [category, setCategory] = useState<ListItem['category']>('To-Do')

  function add() {
    if (!text.trim()) return
    setState(s => ({
      ...s,
      lists: [{ id: uid('list'), text: text.trim(), category, done: false }, ...s.lists],
    }))
    setText('')
  }

  function toggle(id: string) {
    setState(s => ({
      ...s,
      lists: s.lists.map(item => item.id === id ? { ...item, done: !item.done } : item),
    }))
  }

  return (
    <div className="card">
      <h3>Lists &amp; Wishlist</h3>
      <input value={text} onChange={e => setText(e.target.value)} placeholder="Add a task, wishlist item, or title…"  aria-label="Add a task, wishlist item, or title…"/>
      <div className="row">
        <select value={category} onChange={e => setCategory(e.target.value as ListItem['category'])}>
          <option value="To-Do">To-Do</option>
          <option value="Wishlist">Wishlist</option>
          <option value="Watch / Read">Watch / Read</option>
        </select>
        <button className="btn small" type="button" onClick={add}>Add</button>
      </div>
      <div style={{ marginTop: 10 }}>
        {state.lists.length === 0 && <p className="muted">Your lists are empty.</p>}
        {state.lists.map(item => (
          <button
            key={item.id}
            type="button"
            className={`item list-row${item.done ? ' done' : ''}`}
            onClick={() => toggle(item.id)}
          >
            <span>{item.done ? '☑' : '☐'} {item.text}</span>
            <span className="pill-mini">{item.category}</span>
          </button>
        ))}
      </div>
    </div>
  )
}

export function WorksTab({ state, setState }: Props) {
  const [title, setTitle] = useState('')
  const [kind, setKind] = useState<WorkItem['kind']>('Code')
  const [status, setStatus] = useState<WorkItem['status']>('In Progress')
  const [note, setNote] = useState('')

  function add() {
    if (!title.trim()) return
    setState(s => ({
      ...s,
      works: [{ id: uid('work'), title: title.trim(), kind, status, note: note.trim() }, ...s.works],
    }))
    setTitle('')
    setNote('')
  }

  return (
    <div className="card">
      <h3>Works &amp; Projects</h3>
      <input value={title} onChange={e => setTitle(e.target.value)} placeholder="Project title"  aria-label="Project title"/>
      <div className="row">
        <select value={kind} onChange={e => setKind(e.target.value as WorkItem['kind'])}>
          <option value="Code">Code</option>
          <option value="Art">Art</option>
          <option value="Writing">Writing</option>
          <option value="Music">Music</option>
        </select>
        <select value={status} onChange={e => setStatus(e.target.value as WorkItem['status'])}>
          <option value="In Progress">In Progress</option>
          <option value="Completed">Completed</option>
          <option value="Idea">Idea</option>
        </select>
      </div>
      <input value={note} onChange={e => setNote(e.target.value)} placeholder="Short note (optional)"  aria-label="Short note (optional)"/>
      <button className="btn small" type="button" onClick={add}>Add Project</button>
      <div style={{ marginTop: 10 }}>
        {state.works.length === 0 && <p className="muted">No projects tracked yet.</p>}
        {state.works.map(w => (
          <div key={w.id} className="item">
            <div className="bar-row">
              <strong>{w.title}</strong>
              <span className="pill-mini">{w.kind} · {w.status}</span>
            </div>
            {w.note && <p className="muted">{w.note}</p>}
          </div>
        ))}
      </div>
    </div>
  )
}

export function TravelTab({ state, setState }: Props) {
  const [place, setPlace] = useState('')
  const [date, setDate] = useState('')
  const [status, setStatus] = useState<TravelItem['status']>('Dream')
  const [note, setNote] = useState('')

  function add() {
    if (!place.trim()) return
    setState(s => ({
      ...s,
      travels: [{ id: uid('trv'), place: place.trim(), date: date.trim() || todayStr(), status, note: note.trim() }, ...s.travels],
    }))
    setPlace('')
    setDate('')
    setNote('')
  }

  return (
    <div className="card">
      <h3>Travel Log</h3>
      <input value={place} onChange={e => setPlace(e.target.value)} placeholder="City or destination"  aria-label="City or destination"/>
      <div className="row">
        <input value={date} onChange={e => setDate(e.target.value)} placeholder="YYYY-MM"  aria-label="YYYY-MM"/>
        <select value={status} onChange={e => setStatus(e.target.value as TravelItem['status'])}>
          <option value="Dream">Dream</option>
          <option value="Visited">Visited</option>
        </select>
      </div>
      <input value={note} onChange={e => setNote(e.target.value)} placeholder="Memories or plans…"  aria-label="Memories or plans…"/>
      <button className="btn small" type="button" onClick={add}>Add Place</button>
      <div style={{ marginTop: 10 }}>
        {state.travels.length === 0 && <p className="muted">No travel entries yet.</p>}
        {state.travels.map(t => (
          <div key={t.id} className="item">
            <div className="bar-row">
              <strong>{t.place}</strong>
              <span className="pill-mini">{t.status} · {t.date}</span>
            </div>
            {t.note && <p className="muted">{t.note}</p>}
          </div>
        ))}
      </div>
    </div>
  )
}

export function CheckinTab({ state, setState }: Props) {
  const today = todayStr()
  const checkedToday = state.checkins.includes(today)

  function checkIn() {
    if (checkedToday) return
    setState(s => ({
      ...s,
      coins: s.coins + 2,
      checkins: [today, ...s.checkins],
    }))
  }

  return (
    <div className="card">
      <h3>Daily Check-in</h3>
      <p className="muted">Total check-ins: <strong>{state.checkins.length}</strong> days.</p>
      <button className="btn small" type="button" disabled={checkedToday} onClick={checkIn}>
        {checkedToday ? '✓ Checked in today' : 'Check in now'}
      </button>
      <div className="chips" style={{ marginTop: 12 }}>
        {state.checkins.slice(0, 30).map(d => (
          <span key={d} className="pill-mini">{d}</span>
        ))}
      </div>
    </div>
  )
}
