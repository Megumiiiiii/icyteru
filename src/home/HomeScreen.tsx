import { useState } from 'react'
import { clearAllIcyHome, useIcyHomeState } from './store'
import { emptyState, sampleState, timeLabel, timeOfDayFor, timeStr, type HomeTabId, type IcyHomeState } from './types'
import HouseTab from './components/HouseTab'
import TetrisTab from './components/TetrisTab'
import { DiaryTab, FeedTab, ListsTab, TravelTab, WalletTab, WorksTab } from './components/Tabs'
import './home.css'

const TABS: ReadonlyArray<{ id: HomeTabId; label: string; icon: string }> = [
  { id: 'house', label: 'House', icon: '🏠' },
  { id: 'diary', label: 'Diary', icon: '📖' },
  { id: 'feed', label: 'Feed', icon: '💬' },
  { id: 'wallet', label: 'Wallet', icon: '👛' },
  { id: 'lists', label: 'Lists', icon: '📝' },
  { id: 'works', label: 'Works', icon: '✨' },
  { id: 'travel', label: 'Travel', icon: '🗺️' },
  { id: 'tetris', label: 'Tetris', icon: '🎮' },
]

export function HomeScreen({ onBack }: { onBack: () => void }) {
  const { state, setState } = useIcyHomeState()
  const [tab, setTab] = useState<HomeTabId>('house')
  const now = new Date()
  const tod = timeOfDayFor(now)

  function loadSample() {
    setState((s: IcyHomeState) => ({ ...sampleState(), lastDaily: s.lastDaily, dailyGranted: s.dailyGranted }))
  }

  return (
    <section className="icy-home-screen" aria-label="Icy's Pixel House">
      <header className="icy-home-bar">
        <button className="ghost tiny" type="button" onClick={onBack}>← Back to chat</button>
        <div className="icy-home-status">
          <span className="pill">● {timeStr(now)} {timeLabel(tod)}</span>
          <span className="pill gold">🪙 {state.coins} coins</span>
        </div>
      </header>

      <div className="icy-home-scroll">
        <div className="icy-home-pixel">
          <div className="app">
            <header className="header">
              <div>
                <h1>Icy&rsquo;s Pixel House ✦</h1>
                <p className="muted">3-floor pixel home &amp; personal life log</p>
              </div>
            </header>

            <nav className="tab-grid" role="tablist" aria-label="Home sections">
              {TABS.map(t => (
                <button
                  key={t.id}
                  type="button"
                  role="tab"
                  aria-selected={tab === t.id}
                  className={tab === t.id ? 'active' : ''}
                  onClick={() => setTab(t.id)}
                >
                  <span className="tab-icon" aria-hidden="true">{t.icon}</span>
                  <span>{t.label}</span>
                </button>
              ))}
            </nav>

            <main>
              {tab === 'house' && <HouseTab state={state} setState={setState} />}
              {tab === 'diary' && <DiaryTab state={state} setState={setState} />}
              {tab === 'feed' && <FeedTab state={state} setState={setState} />}
              {tab === 'wallet' && <WalletTab state={state} setState={setState} />}
              {tab === 'lists' && <ListsTab state={state} setState={setState} />}
              {tab === 'works' && <WorksTab state={state} setState={setState} />}
              {tab === 'travel' && <TravelTab state={state} setState={setState} />}
              {tab === 'tetris' && <TetrisTab setState={setState} />}

              <div className="card">
                <h3>Local Data</h3>
                <p className="muted">
                  Stored locally on this device (<code>icy-home-v1</code>).
                  {state.sampleLoaded ? ' Sample data [SAMPLE] is active.' : ' Starting fresh.'}
                </p>
                <div className="row">
                  <button className="btn small" onClick={loadSample} type="button">Load sample data</button>
                  <button className="btn small danger" onClick={() => clearAllIcyHome(setState)} type="button">Clear all data</button>
                  <button
                    className="btn small"
                    onClick={() => setState((s: IcyHomeState) => ({ ...emptyState, lastDaily: s.lastDaily }))}
                    type="button"
                  >
                    Reset house
                  </button>
                </div>
              </div>
            </main>
          </div>
        </div>
      </div>
    </section>
  )
}
