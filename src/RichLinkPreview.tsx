import { useEffect, useRef, useState } from 'react'

export type EmbedKind = 'youtube' | 'twitter' | 'spotify' | 'vimeo' | 'generic'

export interface ParsedLinkEmbed {
  url: string
  kind: EmbedKind
  title: string
  host: string
  path: string
  embedUrl?: string
  thumbUrl?: string
  aspect?: 'video' | 'tweet' | 'audio'
}

function youtubeStart(time: string | null): string {
  const match = time?.match(/^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s?)?$/i)
  if (!match) return ''
  const seconds = Number(match[1] || 0) * 3600 + Number(match[2] || 0) * 60 + Number(match[3] || 0)
  return Number.isSafeInteger(seconds) && seconds > 0 ? `&start=${seconds}` : ''
}

export function parseLinkEmbed(url: string): ParsedLinkEmbed {
  const invalid: ParsedLinkEmbed = { url, kind: 'generic', host: '', title: '', path: '' }
  let parsed: URL
  try {
    parsed = new URL(url)
  } catch {
    return invalid
  }
  if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return invalid

  const host = parsed.hostname.replace(/^www\./, '')
  const { pathname, searchParams } = parsed
  const fullPath = pathname + parsed.search
  const path = fullPath.length > 80 ? `${fullPath.slice(0, 79)}…` : fullPath
  const base = { url, host, path }

  if (host === 'youtube.com' || host === 'm.youtube.com' || host === 'youtu.be') {
    const id = host === 'youtu.be'
      ? pathname.match(/^\/([^/]+)\/?$/)?.[1]
      : /^\/watch\/?$/.test(pathname)
        ? searchParams.get('v')
        : pathname.match(/^\/(?:shorts|live|embed)\/([^/]+)\/?$/)?.[1]
    if (id && /^[\w-]{11}$/.test(id)) {
      const start = youtubeStart(searchParams.get('t'))
      return {
        ...base, kind: 'youtube', title: 'YouTube', aspect: 'video',
        embedUrl: `https://www.youtube-nocookie.com/embed/${id}?rel=0${start}`,
        thumbUrl: `https://i.ytimg.com/vi/${id}/hqdefault.jpg`
      }
    }
  }

  if (host === 'x.com' || host === 'twitter.com') {
    const tweet = pathname.match(/^\/(\w+)\/status\/(\d+)\/?$/)
    if (tweet) return {
      ...base, kind: 'twitter', title: `@${tweet[1]} on X`, aspect: 'tweet',
      embedUrl: `https://platform.twitter.com/embed/Tweet.html?id=${tweet[2]}&theme=dark&dnt=true`
    }
  }

  if (host === 'open.spotify.com') {
    const item = pathname.match(/^\/(track|album|playlist|episode|show|artist)\/([a-zA-Z0-9]+)\/?$/)
    if (item) return {
      ...base, kind: 'spotify', title: 'Spotify', aspect: 'audio',
      embedUrl: `https://open.spotify.com/embed/${item[1]}/${item[2]}?utm_source=generator&theme=0`
    }
  }

  if (host === 'vimeo.com') {
    const id = pathname.match(/^\/(\d+)\/?$/)?.[1]
    if (id) return {
      ...base, kind: 'vimeo', title: 'Vimeo', aspect: 'video',
      embedUrl: `https://player.vimeo.com/video/${id}`
    }
  }

  return { ...base, kind: 'generic', title: host }
}

const frameStyle = { display: 'block', width: '100%', border: 0, borderRadius: 12 }
const videoStyle = { ...frameStyle, aspectRatio: '16 / 9', height: 'auto' }

function VideoPreview({ link }: { link: ParsedLinkEmbed }) {
  const [playing, setPlaying] = useState(false)
  const youtube = link.kind === 'youtube'
  if (playing) return (
    <iframe
      className="rich-embed-frame" title={link.title} src={link.embedUrl} style={videoStyle}
      allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture"
      allowFullScreen
    />
  )

  return (
    <button
      type="button" className="rich-embed-play" aria-label={`Play ${link.title} video`}
      onClick={() => setPlaying(true)}
      style={{ ...videoStyle, position: 'relative', display: 'grid', placeItems: 'center', overflow: 'hidden',
        padding: 0, cursor: 'pointer', color: 'white', background: 'linear-gradient(135deg, #102634, #101116)' }}
    >
      {link.thumbUrl && (
        <img src={link.thumbUrl} alt="" loading="lazy"
          style={{ position: 'absolute', inset: 0, width: '100%', height: '100%', objectFit: 'cover' }} />
      )}
      <svg width="60" height="42" viewBox="0 0 60 42" aria-hidden="true" style={{ position: 'relative' }}>
        <rect width="60" height="42" rx="12" fill={youtube ? '#e60017' : '#0079a6'} />
        <path d="M24 12v18l16-9z" fill="currentColor" />
      </svg>
      <span className="rich-embed-badge" style={{ position: 'absolute', bottom: 10, left: 10,
        background: '#000b', padding: '3px 7px', borderRadius: 6, fontSize: 12 }}>{link.title}</span>
    </button>
  )
}

function isLightDocumentTheme(): boolean {
  if (typeof document === 'undefined') return false
  const theme = (document.documentElement.dataset.theme || '').toLowerCase()
  return ['light', 'kraft', 'github-light', 'sakura', 'antartika', 'liquid-light'].includes(theme)
}

function TweetEmbed({ link }: { link: ParsedLinkEmbed }) {
  const frameRef = useRef<HTMLIFrameElement | null>(null)
  const [height, setHeight] = useState(420)
  const [light, setLight] = useState(isLightDocumentTheme)

  useEffect(() => {
    const syncTheme = () => setLight(isLightDocumentTheme())
    const observer = new MutationObserver(syncTheme)
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
    return () => observer.disconnect()
  }, [])

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      if (event.source !== frameRef.current?.contentWindow) return
      const data = event.data as Record<string, unknown> | null
      if (!data || typeof data !== 'object') return
      const tw = data['twttr.embed'] as { method?: string; params?: Array<{ height?: number }> } | undefined
      if (tw?.method === 'twttr.private.resize') {
        const nextH = tw.params?.[0]?.height
        if (typeof nextH === 'number' && Number.isFinite(nextH) && nextH > 80) {
          setHeight(Math.min(1400, Math.ceil(nextH) + 8))
        }
      }
    }
    window.addEventListener('message', onMessage)
    return () => window.removeEventListener('message', onMessage)
  }, [])

  const themedSrc = (link.embedUrl || '').replace(/([?&])theme=(?:dark|light)/, `$1theme=${light ? 'light' : 'dark'}`)
  return (
    <iframe
      ref={frameRef}
      className="rich-embed-frame rich-embed-tweet-auto"
      title={link.title}
      src={themedSrc}
      scrolling="no"
      style={{ ...frameStyle, height, overflow: 'hidden', background: 'transparent' }}
      loading="lazy"
      sandbox="allow-scripts allow-same-origin allow-popups"
    />
  )
}

export function RichLinkPreviewCard({ url, onOpen }: { url: string; onOpen?: (url: string) => void }) {
  const link = parseLinkEmbed(url)
  if (!link.host) return null

  const external = {
    href: url, target: '_blank', rel: 'noreferrer noopener',
    onClick: (event: React.MouseEvent<HTMLAnchorElement>) => {
      if (!onOpen) return
      event.preventDefault()
      onOpen(url)
    }
  }
  const arrow = <span className="link-preview-ext" aria-hidden="true">↗</span>
  if (link.kind === 'generic') return (
    <a className="link-preview-card" {...external}>
      <img className="link-preview-icon" alt="" width="16" height="16" loading="lazy"
        src={`https://www.google.com/s2/favicons?sz=32&domain=${encodeURIComponent(link.host)}`} />
      <span className="link-preview-meta">
        <strong>{link.host}</strong>
        <small>{link.path}</small>
      </span>
      {arrow}
    </a>
  )

  const variant = { youtube: 'yt', twitter: 'tweet', spotify: 'spotify', vimeo: 'vimeo' }[link.kind]
  return (
    <div className={`rich-embed rich-embed-${variant}`} style={{ minWidth: 0, width: '100%', maxWidth: 520 }}>
      <a className="rich-embed-head" {...external} title={url}
        style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '7px 10px', color: 'inherit', textDecoration: 'none' }}>
        <span className="link-preview-meta"><strong>{link.title}</strong></span>
        {arrow}
      </a>
      {link.aspect === 'video' && <VideoPreview key={url} link={link} />}
      {link.kind === 'twitter' && <TweetEmbed key={url} link={link} />}
      {link.kind === 'spotify' && (
        <iframe className="rich-embed-frame" title={link.title} src={link.embedUrl} style={frameStyle}
          height={152} loading="lazy" allow="autoplay; clipboard-write; encrypted-media; fullscreen; picture-in-picture" />
      )}
    </div>
  )
}
