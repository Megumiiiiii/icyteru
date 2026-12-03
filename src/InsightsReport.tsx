/**
 * Rich usage insights, mirroring what `hermes insights` prints.
 *
 * The gateway's insights engine returns loose JSON (it evolves with the CLI), so
 * every field here is read defensively: a missing section collapses instead of
 * throwing, and unknown shapes are ignored rather than rendered as "undefined".
 */

type Rec = Record<string, unknown>

const rec = (value: unknown): Rec => (value && typeof value === 'object' && !Array.isArray(value) ? value as Rec : {})
const arr = (value: unknown): unknown[] => (Array.isArray(value) ? value : [])
const num = (value: unknown): number => {
  const n = typeof value === 'number' ? value : Number(value)
  return Number.isFinite(n) ? n : 0
}
const str = (value: unknown): string => (typeof value === 'string' ? value : value == null ? '' : String(value))
const int = (value: number): string => Math.round(value).toLocaleString('en-US')

function compact(value: number): string {
  if (value >= 1e9) return `${(value / 1e9).toFixed(1)}B`
  if (value >= 1e6) return `${(value / 1e6).toFixed(1)}M`
  if (value >= 1e3) return `${(value / 1e3).toFixed(1)}K`
  return int(value)
}

function duration(hours: number): string {
  if (!hours) return '—'
  if (hours >= 48) return `${(hours / 24).toFixed(1)}d`
  return `${hours.toFixed(1)}h`
}

function Stat({ label, value, hint }: { label: string; value: string; hint?: string }) {
  return (
    <div className="insights-stat">
      <span>{label}</span>
      <strong>{value}</strong>
      {hint && <span className="insights-hint">{hint}</span>}
    </div>
  )
}

function Bar({ label, value, max, suffix }: { label: string; value: number; max: number; suffix?: string }) {
  const pct = max > 0 ? Math.max(1.5, (value / max) * 100) : 0
  return (
    <div className="insights-bar-row">
      <span className="insights-bar-label" title={label}>{label}</span>
      <span className="insights-bar-track"><span className="insights-bar-fill" style={{ width: `${pct}%` }} /></span>
      <span className="insights-bar-value">{int(value)}{suffix || ''}</span>
    </div>
  )
}

export function InsightsReport({ report, firstSessionAt }: { report: Record<string, unknown>; firstSessionAt?: number }) {
  const overview = rec(report.overview)
  const models = arr(report.models).map(rec)
  const platforms = arr(report.platforms).map(rec)
  const tools = arr(report.tools).map(rec)
  const skills = rec(report.skills)
  const activity = rec(report.activity)
  const topSessions = arr(report.top_sessions).map(rec)

  if (report.empty) {
    return <p className="hint">No sessions recorded in this window yet.</p>
  }

  // The engine may return a bare label or an object ({day, count} / {hour, count}).
  const busiest = (key: 'busiest_day' | 'busiest_hour'): string => {
    const value = activity[key]
    if (typeof value === 'string') return value
    const entry = rec(value)
    const label = str(entry.day ?? entry.date ?? entry.hour ?? entry.label ?? entry.name)
    const count = num(entry.count ?? entry.sessions ?? entry.messages)
    if (!label) return ''
    return count > 0 ? `${label} (${int(count)})` : label
  }
  const uptimeDays = firstSessionAt ? Math.max(1, Math.round((Date.now() - firstSessionAt) / 86_400_000)) : 0
  const uptimeSince = firstSessionAt
    ? `since ${new Date(firstSessionAt).toLocaleDateString('en-GB', { day: '2-digit', month: 'short', year: 'numeric' })}`
    : ''
  const totalTokens = num(overview.total_tokens)
  const maxModelTokens = Math.max(0, ...models.map(m => num(m.total_tokens)))
  const maxToolCount = Math.max(0, ...tools.map(t => num(t.count)))
  const byDay = arr(activity.by_day).map(rec)
  const maxDay = Math.max(0, ...byDay.map(d => num(d.count ?? d.sessions ?? d.messages)))
  const topSkills = arr(skills.top_skills).map(rec)
  const skillSummary = rec(skills.summary)

  return (
    <div className="insights-report">
      <section>
        <h4>Overview</h4>
        <div className="insights-stats">
          <Stat label="Sessions" value={int(num(overview.total_sessions))} />
          <Stat label="Messages" value={int(num(overview.total_messages))} />
          <Stat label="Tool calls" value={int(num(overview.total_tool_calls))} />
          <Stat label="Tokens" value={compact(totalTokens)} hint={`${compact(num(overview.total_input_tokens))} in · ${compact(num(overview.total_output_tokens))} out`} />
          {num(overview.total_cache_read_tokens) > 0 && (
            <Stat label="Cache read" value={compact(num(overview.total_cache_read_tokens))} />
          )}
          <Stat label="Active time" value={duration(num(overview.total_hours))} />
          {uptimeDays > 0 && (
            <Stat label="Uptime" value={`${uptimeDays}d`} hint={uptimeSince} />
          )}
          <Stat label="Avg msgs / session" value={num(overview.avg_messages_per_session).toFixed(1)} />
        </div>
        {(num(overview.estimated_cost) > 0 || num(overview.actual_cost) > 0) && (
          <p className="insights-hint">
            Cost: ${num(overview.actual_cost || overview.estimated_cost).toFixed(2)}
            {num(overview.actual_cost) === 0 && num(overview.estimated_cost) > 0 ? ' (estimated)' : ''}
          </p>
        )}
      </section>

      {models.length > 0 && (
        <section>
          <h4>Models</h4>
          <div className="insights-table">
            <div className="insights-table-head"><span>Model</span><span>Sessions</span><span>Tokens</span></div>
            {models.slice(0, 10).map((model, index) => (
              <div className="insights-table-row" key={`${str(model.model)}:${index}`}>
                <span title={str(model.model)}>{str(model.model) || 'unknown'}</span>
                <span>{int(num(model.sessions))}</span>
                <span>{compact(num(model.total_tokens))}</span>
              </div>
            ))}
          </div>
          {maxModelTokens > 0 && (
            <div className="insights-bars">
              {models.slice(0, 5).map((model, index) => (
                <Bar
                  key={`bar-${str(model.model)}:${index}`}
                  label={str(model.model) || 'unknown'}
                  value={num(model.total_tokens)}
                  max={maxModelTokens}
                />
              ))}
            </div>
          )}
        </section>
      )}

      {tools.length > 0 && (
        <section>
          <h4>Tools</h4>
          <div className="insights-bars">
            {tools.slice(0, 8).map((tool, index) => (
              <Bar
                key={`${str(tool.tool)}:${index}`}
                label={str(tool.tool) || 'unknown'}
                value={num(tool.count)}
                max={maxToolCount}
                suffix={num(tool.percentage) > 0 ? ` · ${num(tool.percentage).toFixed(1)}%` : ''}
              />
            ))}
          </div>
        </section>
      )}

      {platforms.length > 0 && (
        <section>
          <h4>Platforms</h4>
          <div className="insights-chips">
            {platforms.slice(0, 8).map((platform, index) => (
              <span className="insights-chip" key={`${str(platform.platform ?? platform.source)}:${index}`}>
                {str(platform.platform ?? platform.source) || 'unknown'}
                <b>{int(num(platform.sessions ?? platform.count))}</b>
              </span>
            ))}
          </div>
        </section>
      )}

      {(topSkills.length > 0 || num(skillSummary.distinct_skills_used ?? skillSummary.total_skills) > 0) && (
        <section>
          <h4>Skills</h4>
          {num(skillSummary.distinct_skills_used ?? skillSummary.total_skills) > 0 && (
            <p className="insights-hint">
              {int(num(skillSummary.distinct_skills_used ?? skillSummary.total_skills))} skills · {int(num(skillSummary.total_skill_loads ?? skillSummary.total_loads))} loads · {int(num(skillSummary.total_skill_edits ?? skillSummary.total_edits))} edits
            </p>
          )}
          {topSkills.length > 0 && (
            <div className="insights-table">
              <div className="insights-table-head"><span>Skill</span><span>Loads</span><span>Edits</span></div>
              {topSkills.slice(0, 8).map((skill, index) => (
                <div className="insights-table-row" key={`${str(skill.name ?? skill.skill)}:${index}`}>
                  <span title={str(skill.name ?? skill.skill)}>{str(skill.name ?? skill.skill) || 'unknown'}</span>
                  <span>{int(num(skill.view_count ?? skill.loads ?? skill.count))}</span>
                  <span>{int(num(skill.manage_count ?? skill.edits))}</span>
                </div>
              ))}
            </div>
          )}
        </section>
      )}

      {byDay.length > 0 && (
        <section>
          <h4>Activity</h4>
          <div className="insights-days">
            {byDay.map((day, index) => {
              const value = num(day.count ?? day.sessions ?? day.messages)
              return (
                <div className="insights-day" key={`${str(day.day ?? day.date)}:${index}`} title={`${str(day.day ?? day.date)}: ${int(value)}`}>
                  <span className="insights-day-fill" style={{ height: `${maxDay > 0 ? Math.max(4, (value / maxDay) * 100) : 0}%` }} />
                </div>
              )
            })}
          </div>
          <p className="insights-hint">
            {int(num(activity.active_days))} active days
            {num(activity.max_streak) > 0 ? ` · ${int(num(activity.max_streak))} day streak` : ''}
            {busiest('busiest_day') ? ` · busiest ${busiest('busiest_day')}` : ''}
            {busiest('busiest_hour') ? ` · peak ${busiest('busiest_hour')}` : ''}
          </p>
        </section>
      )}

      {topSessions.length > 0 && (
        <section>
          <h4>Notable sessions</h4>
          <div className="insights-chips">
            {topSessions.map((session, index) => (
              <span className="insights-chip" key={`${str(session.label)}:${index}`} title={str(session.session_id)}>
                {str(session.label) || 'session'}
                <b>{str(session.value)}</b>
              </span>
            ))}
          </div>
        </section>
      )}
    </div>
  )
}
