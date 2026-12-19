import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { setPetSettings, type PetPosition, type PetState } from './petStore'
import { spokenProgress } from '../spokenProgress'

const STATE_LABELS: Record<PetState, string> = {
  idle: 'Idle',
  review: 'Thinking',
  run: 'Working',
  wave: 'Done!',
  jump: 'Plan complete!',
  failed: 'Oops…',
}

const VERT_SRC = `
attribute vec2 aPos;
varying vec2 vUv;
void main() {
  vUv = aPos * 0.5 + 0.5;
  gl_Position = vec4(aPos, 0.0, 1.0);
}
`

const FRAG_SRC = `
precision highp float;

varying vec2 vUv;

uniform vec2 uRes;
uniform float uTime;
uniform float uBobPhase;
uniform float uCapePhase;
uniform float uLegPhase;
uniform float uAuroraPhase;
uniform vec2 uGaze;
uniform float uBlink;
uniform float uHappy;
uniform float uSad;
uniform float uThink;
uniform float uWork;
uniform float uWave;
uniform float uJump;
uniform float uVoice;

float smin(float a, float b, float k) {
  float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
  return mix(b, a, h) - k * h * (1.0 - h);
}

vec2 rot2(vec2 p, float a) {
  float c = cos(a), s = sin(a);
  return mat2(c, -s, s, c) * p;
}

float sdCircle(vec2 p, float r) {
  return length(p) - r;
}

float sdEllipse(vec2 p, vec2 r) {
  float k0 = length(p / r);
  float k1 = length(p / (r * r));
  return k0 * (k0 - 1.0) / max(k1, 1e-4);
}

float sdCapsule(vec2 p, vec2 a, vec2 b, float r) {
  vec2 pa = p - a, ba = b - a;
  float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-5), 0.0, 1.0);
  return length(pa - ba * h) - r;
}

float sdHalo(vec2 p, vec2 rad, float thick) {
  return abs(sdEllipse(p, rad)) - thick;
}

// Smooth flowing nebula noise (lightweight trigonometric domain warp)
float auroraField(vec2 p, float t) {
  vec2 q = p * 2.4;
  q += vec2(sin(q.y * 1.4 + t * 0.7), cos(q.x * 1.3 - t * 0.6)) * 0.55;
  q += vec2(cos(q.y * 2.1 - t * 0.9), sin(q.x * 1.9 + t * 0.8)) * 0.35;
  float v = 0.5 + 0.5 * sin(q.x * 1.5 + q.y * 1.2 + t * 0.5);
  return v;
}

void main() {
  // Normalized coordinates centered at (0, 0), Y up, aspect-corrected
  vec2 p = (vUv - 0.5) * vec2(uRes.x / uRes.y, 1.0) * 2.25;

  float t = uTime;
  float floatAmp = mix(0.042, 0.068, max(uJump, uHappy * 0.5));
  float bobY = sin(uBobPhase) * floatAmp + uVoice * 0.022;
  float swayX = cos(uBobPhase * 0.62) * 0.020;

  // Body-wide float & gentle lean
  vec2 bp = p - vec2(swayX, bobY);
  float bodyTilt = sin(uBobPhase * 0.65) * 0.036 - uWork * 0.09 + uSad * 0.09;
  bp = rot2(bp, bodyTilt);

  // --- Head (tilts slightly with gaze / thinking / happy) ---
  vec2 headCenter = vec2(0.0, 0.34);
  float headTilt = -uGaze.x * 0.10 + uThink * 0.16 + uWave * sin(t * 6.5) * 0.08 - uSad * 0.12;
  vec2 hp = rot2(bp - headCenter, headTilt);
  // Subtle squash & stretch with voice / happy
  vec2 headRad = vec2(0.315 + uHappy * 0.015 + uVoice * 0.012, 0.295 - uHappy * 0.01 + uVoice * 0.015);
  float dHead = sdEllipse(hp, headRad);

  // Subtle wispy chibi hair side-tufts blended softly into head silhouette
  float dTuftL = sdCapsule(hp, vec2(-0.24, 0.05), vec2(-0.31, -0.17), 0.068);
  float dTuftR = sdCapsule(hp, vec2(0.24, 0.05), vec2(0.31, -0.17), 0.068);
  float dCrown = sdCapsule(hp, vec2(0.0, 0.26), vec2(0.06, 0.35), 0.032);
  dHead = smin(dHead, dTuftL, 0.065);
  dHead = smin(dHead, dTuftR, 0.065);
  dHead = smin(dHead, dCrown, 0.045);

  // --- Floating Halo / Crown Ring (Paimon silhouette signature) ---
  vec2 haloP = hp - vec2(0.0, 0.42 + sin(t * 2.6 + 0.8) * 0.02);
  haloP = rot2(haloP, sin(t * 1.5) * 0.08);
  float dHalo = sdHalo(haloP, vec2(0.21, 0.052), 0.017);
  // Small glowing 4-point star atop halo
  vec2 sp = haloP - vec2(0.0, 0.065);
  float dHaloStar = length(sp) - (0.026 + 0.012 * cos(4.0 * atan(sp.y, sp.x)));
  dHalo = min(dHalo, dHaloStar);

  // --- Torso (chibi floating fairy body) ---
  float dTorso = sdCapsule(bp, vec2(0.0, 0.05), vec2(0.0, -0.25), 0.145);
  // Slightly flared tunic hem
  float dHem = sdEllipse(bp - vec2(0.0, -0.24), vec2(0.20, 0.12));
  dTorso = smin(dTorso, dHem, 0.08);

  // --- Flowing Starry Cape (behind body, gently waving) ---
  float capeSway = sin(uCapePhase - bp.y * 3.0) * (0.042 + uWork * 0.028);
  vec2 cp = bp - vec2(capeSway, -0.22);
  float dCapeL = sdCapsule(cp, vec2(-0.11, 0.24), vec2(-0.34, -0.30), 0.105);
  float dCapeR = sdCapsule(cp, vec2(0.11, 0.24), vec2(0.34, -0.30), 0.105);
  float dCapeMid = sdEllipse(cp - vec2(0.0, -0.10), vec2(0.29, 0.30));
  float dCape = smin(dCapeMid, min(dCapeL, dCapeR), 0.10);

  // --- Luminous Starlight Wings (unfurl smoothly in Working mode like a Visi form-shift) ---
  float wingScale = smoothstep(0.02, 0.95, uWork);
  float wingFlap = sin(uBobPhase * 1.8) * 0.14 * wingScale;
  vec2 wpL = rot2(bp - vec2(-0.18, 0.02), 0.35 + wingFlap);
  vec2 wpR = rot2(bp - vec2(0.18, 0.02), -0.35 - wingFlap);
  float wRad = max(0.001, wingScale);
  float dWingL = smin(
    sdEllipse(wpL - vec2(-0.22 * wRad, 0.08 * wRad), vec2(0.22 * wRad, 0.11 * wRad)),
    sdEllipse(wpL - vec2(-0.16 * wRad, -0.07 * wRad), vec2(0.15 * wRad, 0.075 * wRad)),
    0.05
  );
  float dWingR = smin(
    sdEllipse(wpR - vec2(0.22 * wRad, 0.08 * wRad), vec2(0.22 * wRad, 0.11 * wRad)),
    sdEllipse(wpR - vec2(0.16 * wRad, -0.07 * wRad), vec2(0.15 * wRad, 0.075 * wRad)),
    0.05
  );
  float dWings = min(dWingL, dWingR);

  // --- Floating Chibi Arms ---
  vec2 shL = vec2(-0.16, -0.02);
  vec2 shR = vec2(0.16, -0.02);

  float armAngL = -0.75 + sin(uBobPhase * 1.1) * 0.12 + uJump * 1.95 + uWork * 0.55;
  float armAngR = 0.75 - sin(uBobPhase * 1.1 + 0.7) * 0.12
    - uWave * (1.75 + sin(t * 10.5) * 0.32)
    - uJump * 1.95
    - uThink * 1.35
    - uWork * 0.55;

  vec2 handL = shL + rot2(vec2(-0.20, -0.08), armAngL);
  vec2 handR = shR + rot2(vec2(0.20, -0.08), armAngR);
  float dArmL = sdCapsule(bp, shL, handL, 0.058);
  float dArmR = sdCapsule(bp, shR, handR, 0.058);

  // --- Floating Chibi Legs (dangling & kicking gently in air) ---
  vec2 hipL = vec2(-0.085, -0.32);
  vec2 hipR = vec2(0.085, -0.32);
  float legAmp = 0.15 + uWork * 0.08 + uJump * 0.12;
  float legAngL = 0.10 + sin(uLegPhase) * legAmp;
  float legAngR = -0.10 + sin(uLegPhase + 1.5) * legAmp;
  vec2 footL = hipL + rot2(vec2(-0.03, -0.28), legAngL);
  vec2 footR = hipR + rot2(vec2(0.03, -0.28), legAngR);
  float dLegL = sdCapsule(bp, hipL, footL, 0.058);
  float dLegR = sdCapsule(bp, hipR, footR, 0.058);

  // Combine foreground body silhouette smoothly
  float dBody = smin(dTorso, dArmL, 0.055);
  dBody = smin(dBody, dArmR, 0.055);
  dBody = smin(dBody, dLegL, 0.05);
  dBody = smin(dBody, dLegR, 0.05);
  float dChar = smin(dHead, dBody, 0.045);

  // --- Aurora Nebula Palette (Visi-style glowing cobalt / sky / mint, shifts with mood) ---
  float f1 = auroraField(bp + vec2(0.0, 0.2), uAuroraPhase);
  float f2 = auroraField(bp * 1.45 - vec2(1.2, -0.6), -uAuroraPhase * 0.78);

  vec3 colIndigo = vec3(0.32, 0.36, 0.96);
  vec3 colSky    = vec3(0.36, 0.74, 1.00);
  vec3 colMint   = vec3(0.46, 0.96, 0.84);

  // Mood tint shifts (Working shifts to vibrant electric cyan + emerald + solar-gold)
  vec3 colWorkA  = vec3(0.10, 0.82, 0.94);
  vec3 colWorkB  = vec3(0.22, 0.96, 0.68);
  vec3 colWorkC  = vec3(1.00, 0.82, 0.34);
  vec3 colWarm   = vec3(0.98, 0.62, 0.86);
  vec3 colGold   = vec3(1.00, 0.86, 0.48);
  vec3 colSad    = vec3(0.42, 0.45, 0.68);

  vec3 cA = mix(colIndigo, colWorkA, uWork * 0.85);
  cA = mix(cA, colWarm, uHappy * 0.65);
  vec3 cB = mix(colSky, colWorkB, uWork * 0.80);
  cB = mix(cB, colGold, uHappy * 0.45);
  vec3 cC = mix(colMint, colSky, uThink * 0.5);
  cC = mix(cC, colWorkC, uWork * 0.55);

  vec3 aurora = mix(cA, cB, f1);
  aurora = mix(aurora, cC, smoothstep(0.35, 0.85, f2) * 0.68);
  aurora = mix(aurora, colSad, uSad * 0.55);

  // Inner 3D-like spherical shading (bright center & soft rim)
  float innerGlow = smoothstep(0.02, -0.24, dChar);
  float rim = smoothstep(-0.08, 0.0, dChar) * smoothstep(0.03, -0.01, dChar);
  vec3 bodyCol = aurora * (0.72 + 0.38 * innerGlow) + vec3(0.55, 0.82, 1.0) * rim * 0.28;
  bodyCol *= (1.0 + uVoice * 0.22);

  // Cape is slightly deeper & dreamier behind the body
  vec3 capeCol = mix(aurora * 0.52, vec3(0.18, 0.26, 0.68), 0.45);
  // Subtle twinkling star motes inside the cape
  float st1 = exp(-length(cp - vec2(-0.18, -0.14)) * 38.0);
  float st2 = exp(-length(cp - vec2(0.19, -0.18)) * 38.0);
  float st3 = exp(-length(cp - vec2(0.05, -0.28)) * 42.0);
  capeCol += vec3(0.85, 0.95, 1.0) * (st1 + st2 + st3) * (0.55 + 0.45 * sin(t * 4.0));

  // Anti-aliased masks
  float aa = 0.018;
  float charAlpha = 1.0 - smoothstep(-aa, aa, dChar);
  float capeAlpha = (1.0 - smoothstep(-aa * 1.4, aa * 1.4, dCape)) * 0.62;
  // Soft fade at very bottom of cape/legs like Visi
  float bottomFade = smoothstep(-0.88, -0.46, bp.y);
  capeAlpha *= bottomFade;

  // Halo mask + golden-ice glow
  float haloAlpha = 1.0 - smoothstep(-aa * 0.9, aa * 0.9, dHalo);
  float haloGlow = exp(-max(dHalo, 0.0) * 18.0) * 0.55;
  vec3 haloCol = mix(vec3(0.75, 0.92, 1.0), vec3(1.0, 0.90, 0.58), 0.65);

  // Ambient outer aura around character
  float outerAura = exp(-max(dChar, 0.0) * 7.5) * (0.24 + uVoice * 0.14 + uHappy * 0.08);

  // Composite layers (back to front): aura -> wings -> cape -> body -> halo -> sparks
  vec3 col = aurora * outerAura;
  float alpha = outerAura;

  if (wingScale > 0.01) {
    float wingAlpha = (1.0 - smoothstep(-aa * 1.6, aa * 1.6, dWings)) * 0.72 * wingScale;
    float wingGlow = exp(-max(dWings, 0.0) * 14.0) * 0.42 * wingScale;
    vec3 wingCol = mix(vec3(0.45, 0.95, 1.0), vec3(1.0, 0.90, 0.52), 0.35 + 0.35 * sin(uAuroraPhase * 1.4));
    col += wingCol * wingGlow;
    alpha = max(alpha, wingGlow * 0.65);
    col = mix(col, wingCol, wingAlpha);
    alpha = max(alpha, wingAlpha);
  }

  col = mix(col, capeCol, capeAlpha);
  alpha = max(alpha, capeAlpha);

  col = mix(col, bodyCol, charAlpha);
  alpha = max(alpha, charAlpha);

  col += haloCol * haloGlow;
  alpha = max(alpha, haloGlow * 0.7);
  col = mix(col, haloCol, haloAlpha);
  alpha = max(alpha, haloAlpha);

  // Orbiting energy sparks while Working
  if (uWork > 0.02) {
    vec2 orb1 = bp - vec2(cos(uBobPhase * 1.2) * 0.50, 0.08 + sin(uBobPhase * 1.2) * 0.24);
    vec2 orb2 = bp - vec2(cos(uBobPhase * 1.2 + 3.14159) * 0.50, 0.08 + sin(uBobPhase * 1.2 + 3.14159) * 0.24);
    float spk = (exp(-length(orb1) * 24.0) + exp(-length(orb2) * 24.0)) * uWork;
    col += vec3(0.75, 1.0, 0.92) * spk;
    alpha = max(alpha, spk * 0.85);
  }

  // --- Iconic Glowing White Expressive Eyes (Visi style!) ---
  vec2 gazeOff = uGaze * vec2(0.068, 0.048);
  vec2 eyeLPos = vec2(-0.108, 0.015) + gazeOff;
  vec2 eyeRPos = vec2(0.108, 0.015) + gazeOff;

  vec2 eL = hp - eyeLPos;
  vec2 eR = hp - eyeRPos;

  // Slight expressive slant on sad / happy
  eL = rot2(eL, -uSad * 0.25);
  eR = rot2(eR, uSad * 0.25);

  float openY = mix(0.064, 0.008, uBlink);
  openY += uVoice * 0.008;
  vec2 eyeRad = vec2(0.056, openY);

  float dEyeL = sdEllipse(eL, eyeRad);
  float dEyeR = sdEllipse(eR, eyeRad);

  // Happy curved squint (^ ^): carve lower half upward into a smiling arc
  if (uHappy > 0.01) {
    float carveL = sdEllipse(eL - vec2(0.0, -0.052), vec2(0.064, 0.052 * uHappy));
    float carveR = sdEllipse(eR - vec2(0.0, -0.052), vec2(0.064, 0.052 * uHappy));
    dEyeL = max(dEyeL, -carveL);
    dEyeR = max(dEyeR, -carveR);
  }

  float dEyes = min(dEyeL, dEyeR);
  float eyeCore = (1.0 - smoothstep(-0.012, 0.010, dEyes)) * charAlpha;
  float eyeBloom = exp(-max(dEyes, 0.0) * 19.0) * 0.72 * charAlpha;

  col = mix(col, vec3(1.0), eyeCore);
  col += vec3(0.86, 0.96, 1.0) * eyeBloom;

  // Subtle glowing voice pulse on cheeks/chin while speaking
  if (uVoice > 0.02) {
    float mouthD = sdEllipse(hp - vec2(0.0, -0.115) + gazeOff * 0.4, vec2(0.032 + uVoice * 0.018, 0.010 + uVoice * 0.026));
    float mouthGlow = (1.0 - smoothstep(-0.01, 0.012, mouthD)) * 0.85 * charAlpha;
    col = mix(col, vec3(0.95, 0.99, 1.0), mouthGlow);
  }

  gl_FragColor = vec4(col, clamp(alpha, 0.0, 1.0));
}
`

function compileShader(gl: WebGLRenderingContext, type: number, src: string): WebGLShader | null {
  const sh = gl.createShader(type)
  if (!sh) return null
  gl.shaderSource(sh, src)
  gl.compileShader(sh)
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    gl.deleteShader(sh)
    return null
  }
  return sh
}

export default function FairyPetOverlay({
  state,
  scale,
  position,
  x,
  y,
}: {
  state: PetState
  scale: number
  position: PetPosition
  x: number | null
  y: number | null
}) {
  const wrapRef = useRef<HTMLDivElement | null>(null)
  const canvasRef = useRef<HTMLCanvasElement | null>(null)
  const dragRef = useRef<{
    pointerId: number
    offsetX: number
    offsetY: number
    startX: number
    startY: number
    moved: boolean
  } | null>(null)
  const petTimerRef = useRef<number | null>(null)
  const [coords, setCoords] = useState<{ x: number; y: number } | null>(() =>
    x != null && y != null ? { x, y } : null
  )
  const [dragging, setDragging] = useState(false)
  const [petted, setPetted] = useState(false)
  const [speaking, setSpeaking] = useState(false)

  // Live shader animation refs
  const pointerRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 })
  const gazeRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 })
  const blinkRef = useRef(0)
  const voiceLevelRef = useRef<number | null>(null)
  const speakingRef = useRef(false)
  const stateRef = useRef<PetState>(state)
  const pettedRef = useRef(false)
  stateRef.current = state
  pettedRef.current = petted

  const width = Math.round(174 * scale)
  const height = Math.round(212 * scale)

  // Track mouse pointer globally for gaze
  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const el = wrapRef.current
      if (!el) return
      const rect = el.getBoundingClientRect()
      const cx = rect.left + rect.width * 0.5
      const cy = rect.top + rect.height * 0.34
      const dx = Math.max(-1, Math.min(1, (e.clientX - cx) / 260))
      const dy = Math.max(-1, Math.min(1, -(e.clientY - cy) / 220))
      pointerRef.current = { x: dx, y: dy }
    }
    window.addEventListener('pointermove', onMove, { passive: true })
    return () => window.removeEventListener('pointermove', onMove)
  }, [])

  // Natural blinking
  useEffect(() => {
    let closedTimer: number | null = null
    let nextTimer: number | null = null
    let alive = true
    const schedule = () => {
      if (!alive) return
      const wait = 2500 + Math.random() * 3400
      nextTimer = window.setTimeout(() => {
        if (!alive) return
        if (!document.hidden) {
          blinkRef.current = 1
          closedTimer = window.setTimeout(() => {
            if (alive) blinkRef.current = 0
            schedule()
          }, 125)
        } else {
          schedule()
        }
      }, wait)
    }
    schedule()
    return () => {
      alive = false
      if (nextTimer != null) window.clearTimeout(nextTimer)
      if (closedTimer != null) window.clearTimeout(closedTimer)
    }
  }, [])

  // Sync with Spoken Progress TTS
  useEffect(() => {
    return spokenProgress.subscribeSpeech(event => {
      speakingRef.current = event.speaking
      voiceLevelRef.current = event.level
      setSpeaking(prev => (prev === event.speaking ? prev : event.speaking))
    })
  }, [])

  // WebGL shader render loop (30fps cap, pauses when hidden)
  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas) return
    const gl = canvas.getContext('webgl', { alpha: true, premultipliedAlpha: false, antialias: true })
    if (!gl) return

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC)
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC)
    if (!vs || !fs) return
    const prog = gl.createProgram()
    if (!prog) return
    gl.attachShader(prog, vs)
    gl.attachShader(prog, fs)
    gl.linkProgram(prog)
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      gl.deleteProgram(prog)
      return
    }
    gl.useProgram(prog)

    const buf = gl.createBuffer()
    gl.bindBuffer(gl.ARRAY_BUFFER, buf)
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW)
    const aPos = gl.getAttribLocation(prog, 'aPos')
    gl.enableVertexAttribArray(aPos)
    gl.vertexAttribPointer(aPos, 2, gl.FLOAT, false, 0, 0)

    const loc = {
      res: gl.getUniformLocation(prog, 'uRes'),
      time: gl.getUniformLocation(prog, 'uTime'),
      bobPhase: gl.getUniformLocation(prog, 'uBobPhase'),
      capePhase: gl.getUniformLocation(prog, 'uCapePhase'),
      legPhase: gl.getUniformLocation(prog, 'uLegPhase'),
      auroraPhase: gl.getUniformLocation(prog, 'uAuroraPhase'),
      gaze: gl.getUniformLocation(prog, 'uGaze'),
      blink: gl.getUniformLocation(prog, 'uBlink'),
      happy: gl.getUniformLocation(prog, 'uHappy'),
      sad: gl.getUniformLocation(prog, 'uSad'),
      think: gl.getUniformLocation(prog, 'uThink'),
      work: gl.getUniformLocation(prog, 'uWork'),
      wave: gl.getUniformLocation(prog, 'uWave'),
      jump: gl.getUniformLocation(prog, 'uJump'),
      voice: gl.getUniformLocation(prog, 'uVoice'),
    }

    const smooth = { blink: 0, happy: 0, sad: 0, think: 0, work: 0, wave: 0, jump: 0, voice: 0 }
    const phase = { bob: 0, cape: 0, leg: 0, aurora: 0 }
    let rafId = 0
    let lastTick = 0
    const start = performance.now()

    const render = (now: number) => {
      rafId = window.requestAnimationFrame(render)
      if (document.hidden) return
      if (now - lastTick < 32) return
      const dt = lastTick === 0 ? 0.033 : Math.min(0.06, Math.max(0.001, (now - lastTick) / 1000))
      lastTick = now

      const dpr = Math.min(2, window.devicePixelRatio || 1)
      const pw = Math.max(1, Math.round(canvas.clientWidth * dpr))
      const ph = Math.max(1, Math.round(canvas.clientHeight * dpr))
      if (canvas.width !== pw || canvas.height !== ph) {
        canvas.width = pw
        canvas.height = ph
      }
      gl.viewport(0, 0, pw, ph)
      gl.clearColor(0, 0, 0, 0)
      gl.clear(gl.COLOR_BUFFER_BIT)

      const t = (now - start) / 1000
      const st = stateRef.current
      const isPet = pettedRef.current
      const isSpeak = speakingRef.current

      const targetGx = st === 'review' && !isPet ? 0.55 : pointerRef.current.x
      const targetGy = st === 'review' && !isPet ? 0.45 : pointerRef.current.y
      gazeRef.current.x += (targetGx - gazeRef.current.x) * 0.16
      gazeRef.current.y += (targetGy - gazeRef.current.y) * 0.16

      const tHappy = isPet || st === 'wave' || st === 'jump' ? 1 : 0
      const tSad = !isPet && st === 'failed' ? 1 : 0
      const tThink = !isPet && st === 'review' ? 1 : 0
      const tWork = !isPet && st === 'run' ? 1 : 0
      const tWave = isPet || st === 'wave' ? 1 : 0
      const tJump = !isPet && st === 'jump' ? 1 : 0
      const tVoice = isSpeak
        ? (voiceLevelRef.current != null
            ? voiceLevelRef.current
            : 0.25 + 0.55 * Math.abs(Math.sin(t * 11.2) * Math.cos(t * 4.5)))
        : 0

      smooth.blink += (blinkRef.current - smooth.blink) * 0.42
      smooth.happy += (tHappy - smooth.happy) * 0.14
      smooth.sad += (tSad - smooth.sad) * 0.14
      smooth.think += (tThink - smooth.think) * 0.14
      smooth.work += (tWork - smooth.work) * 0.14
      smooth.wave += (tWave - smooth.wave) * 0.16
      smooth.jump += (tJump - smooth.jump) * 0.16
      smooth.voice += (tVoice - smooth.voice) * 0.32

      // Integrate monotonic animation phases so speed changes never cause phase jumps
      phase.bob += dt * (2.0 + 1.8 * Math.max(smooth.work, smooth.jump))
      phase.cape += dt * (2.2 + 1.9 * smooth.work)
      phase.leg += dt * (2.4 + 2.4 * smooth.work + 2.2 * smooth.jump)
      phase.aurora += dt * (0.85 + 0.75 * smooth.work)

      gl.uniform2f(loc.res, pw, ph)
      gl.uniform1f(loc.time, t)
      gl.uniform1f(loc.bobPhase, phase.bob)
      gl.uniform1f(loc.capePhase, phase.cape)
      gl.uniform1f(loc.legPhase, phase.leg)
      gl.uniform1f(loc.auroraPhase, phase.aurora)
      gl.uniform2f(loc.gaze, gazeRef.current.x, gazeRef.current.y)
      gl.uniform1f(loc.blink, smooth.blink)
      gl.uniform1f(loc.happy, smooth.happy)
      gl.uniform1f(loc.sad, smooth.sad)
      gl.uniform1f(loc.think, smooth.think)
      gl.uniform1f(loc.work, smooth.work)
      gl.uniform1f(loc.wave, smooth.wave)
      gl.uniform1f(loc.jump, smooth.jump)
      gl.uniform1f(loc.voice, smooth.voice)

      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4)
    }

    rafId = window.requestAnimationFrame(render)
    return () => {
      window.cancelAnimationFrame(rafId)
      gl.deleteBuffer(buf)
      gl.deleteProgram(prog)
      gl.deleteShader(vs)
      gl.deleteShader(fs)
    }
  }, [])

  useEffect(() => () => {
    if (petTimerRef.current != null) window.clearTimeout(petTimerRef.current)
  }, [])

  useEffect(() => {
    setCoords(x != null && y != null ? { x, y } : null)
  }, [x, y])

  useEffect(() => {
    const onResize = () => {
      setCoords(prev => {
        if (!prev) return prev
        const el = wrapRef.current
        const w = el?.offsetWidth ?? width
        const h = el?.offsetHeight ?? height
        const nx = Math.min(Math.max(0, prev.x), Math.max(0, window.innerWidth - w))
        const ny = Math.min(Math.max(0, prev.y), Math.max(0, window.innerHeight - h))
        return nx === prev.x && ny === prev.y ? prev : { x: nx, y: ny }
      })
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [width, height])

  const triggerPetTap = () => {
    if (petTimerRef.current != null) window.clearTimeout(petTimerRef.current)
    setPetted(true)
    petTimerRef.current = window.setTimeout(() => {
      petTimerRef.current = null
      setPetted(false)
    }, 2200)
  }

  const onPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return
    const el = wrapRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    dragRef.current = {
      pointerId: event.pointerId,
      offsetX: event.clientX - rect.left,
      offsetY: event.clientY - rect.top,
      startX: event.clientX,
      startY: event.clientY,
      moved: false,
    }
    setDragging(true)
    try { el.setPointerCapture(event.pointerId) } catch { /* ignore */ }
  }

  const onPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current
    const el = wrapRef.current
    if (!drag || !el || drag.pointerId !== event.pointerId) return
    if (!drag.moved) {
      const dx = event.clientX - drag.startX
      const dy = event.clientY - drag.startY
      if (dx * dx + dy * dy < 25) return
      drag.moved = true
    }
    const w = el.offsetWidth || width
    const h = el.offsetHeight || height
    const nx = Math.min(Math.max(0, event.clientX - drag.offsetX), Math.max(0, window.innerWidth - w))
    const ny = Math.min(Math.max(0, event.clientY - drag.offsetY), Math.max(0, window.innerHeight - h))
    setCoords({ x: Math.round(nx), y: Math.round(ny) })
  }

  const onPointerUp = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current
    const el = wrapRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    const wasMoved = drag.moved
    dragRef.current = null
    setDragging(false)
    if (el) {
      try { el.releasePointerCapture(event.pointerId) } catch { /* ignore */ }
      if (wasMoved) {
        const rect = el.getBoundingClientRect()
        setPetSettings({ x: Math.round(rect.left), y: Math.round(rect.top) })
      } else {
        triggerPetTap()
      }
    }
  }

  const onDoubleClick = () => {
    setCoords(null)
    setPetSettings({ x: null, y: null })
  }

  const style = coords
    ? { left: `${coords.x}px`, top: `${coords.y}px`, right: 'auto', bottom: 'auto' }
    : undefined

  return (
    <div
      ref={wrapRef}
      className={`vrm-pet-overlay fairy-pet-overlay pos-${position}${coords ? ' is-free' : ''}${dragging ? ' is-dragging' : ''}`}
      style={style}
      title="Click to pet · Drag to move · Double-click to reset corner"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={onDoubleClick}
    >
      <canvas
        ref={canvasRef}
        className="fairy-pet-svg"
        style={{ width, height }}
        role="img"
        aria-label="Starlight Fairy glowing aurora companion"
      />
      {(speaking || petted || state !== 'idle') && (
        <span className={`vrm-pet-badge state-${speaking || petted ? 'wave' : state}`}>
          {speaking ? 'Speaking' : petted ? 'Hehe ♡' : STATE_LABELS[state]}
        </span>
      )}
    </div>
  )
}
