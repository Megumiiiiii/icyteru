import { useState } from 'react'
import type { Snapshot } from '../../shared/snapshot'
import { clearAllIcyHome, useIcyHomeState } from './store'
import { emptyState, sampleState, timeLabel, timeOfDayFor, timeStr, type HomeTabId, type IcyHomeState } from './types'
import HouseTab from './components/HouseTab'
import TetrisTab from './components/TetrisTab'
import { DiaryTab, FeedTab, ListsTab, TravelTab, WorksTab } from './components/Tabs'
import './home.css'

const TABS: ReadonlyArray<{ id: HomeTabId; label: string }> = [
  { id: 'house', label: 'House' },
  { id: 'diary', label: 'Diary' },
  { id: 'feed', label: 'Feed' },
  { id: 'lists', label: 'Lists' },
  { id: 'works', label: 'Works' },
  { id: 'travel', label: 'Travel' },
  { id: 'tetris', label: 'Tetris' },
]

export function HomeScreen({
  snapshot,
  onBack,
  onOpenSession,
}: {
  snapshot: Snapshot
  onBack: () => void
  onOpenSession: (id: string) => void
}) {
  const { state, setState } = useIcyHomeState()
  const [tab, setTab] = useState<HomeTabId>('house')
  const [confirmClear, setConfirmClear] = useState(false)
  const now = new Date()
  const tod = timeOfDayFor(now)
  const runningCount = snapshot.sessions.filter(s => s.running).length

  function loadSample() {
    setState((s: IcyHomeState) => ({ ...sampleState(), lastDaily: s.lastDaily, dailyGranted: s.dailyGranted }))
  }

  return (
    <section className={`icy-home-screen${tab === 'house' ? ' is-house' : ''}`} aria-label="Home">
      <header className="icy-home-bar">
        <button className="ghost tiny" type="button" onClick={onBack}>← Chat</button>
        <nav className="icy-home-tabs" role="tablist" aria-label="Home sections">
          {TABS.map(t => (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={tab === t.id}
              className={tab === t.id ? 'active' : ''}
              onClick={() => setTab(t.id)}
            >
              {t.label}
            </button>
          ))}
        </nav>
        <div className="icy-home-status">
          <span className={`pill${runningCount > 0 ? ' live' : ''}`}>
            ● {runningCount > 0 ? `${runningCount} aktif` : `${timeStr(now)} ${timeLabel(tod)}`}
          </span>
        </div>
      </header>

      {tab === 'house' ? (
        <div className="icy-home-house-wrap">
          <HouseTab
            snapshot={snapshot}
            onOpenSession={onOpenSession}
            onBackToChat={onBack}
          />
        </div>
      ) : (
        <div className="icy-home-scroll">
          <div className="icy-home-pixel">
            <div className="app">
              <main>
                {tab === 'diary' && <DiaryTab state={state} setState={setState} />}
                {tab === 'feed' && <FeedTab state={state} setState={setState} />}
                {tab === 'lists' && <ListsTab state={state} setState={setState} />}
                {tab === 'works' && <WorksTab state={state} setState={setState} />}
                {tab === 'travel' && <TravelTab state={state} setState={setState} />}
                {tab === 'tetris' && <TetrisTab setState={setState} />}

                <div className="card">
                  <h3>Local Data</h3>
                  <p className="muted">
                    Tersimpan lokal di perangkat ini (<code>icy-home-v1</code>).
                    {state.sampleLoaded ? ' Sample data aktif.' : ''}
                  </p>
                  <div className="row">
                    <button className="btn small" onClick={loadSample} type="button">Load sample data</button>
                    {confirmClear ? (
                      <>
                        <button
                          className="btn small danger"
                          onClick={() => { clearAllIcyHome(setState); setConfirmClear(false) }}
                          type="button"
                        >
                          Confirm clear
                        </button>
                        <button className="btn small" onClick={() => setConfirmClear(false)} type="button">Keep</button>
                      </>
                    ) : (
                      <button className="btn small danger" onClick={() => setConfirmClear(true)} type="button">Clear all data</button>
                    )}
                    <button
                      className="btn small"
                      onClick={() => setState((s: IcyHomeState) => ({ ...emptyState, lastDaily: s.lastDaily }))}
                      type="button"
                    >
                      Reset
                    </button>
                  </div>
                </div>
              </main>
            </div>
          </div>
        </div>
      )}
    </section>
  )
}
