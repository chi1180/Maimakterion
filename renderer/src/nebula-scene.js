// WebGL "Nebula Orb" scene.
//
// The shaders and the per-state parameters are the reference implementation
// from `About_Nebula_Orb.md`, adapted from React Three Fiber to a plain
// `WebGLRenderer` that owns a single small canvas.

import * as THREE from "three";
import {
  approach,
  clamp01,
  createStateMix,
  stateEnergy,
} from "./orb-state.js";

const noiseGLSL = /* glsl */ `
vec4 permute(vec4 x){ return mod(((x*34.0)+1.0)*x, 289.0); }
vec4 taylorInvSqrt(vec4 r){ return 1.79284291400159 - 0.85373472095314 * r; }

float snoise(vec3 v){
  const vec2 C = vec2(1.0/6.0, 1.0/3.0);
  const vec4 D = vec4(0.0, 0.5, 1.0, 2.0);
  vec3 i = floor(v + dot(v, C.yyy));
  vec3 x0 = v - i + dot(i, C.xxx);
  vec3 g = step(x0.yzx, x0.xyz);
  vec3 l = 1.0 - g;
  vec3 i1 = min(g.xyz, l.zxy);
  vec3 i2 = max(g.xyz, l.zxy);
  vec3 x1 = x0 - i1 + 1.0 * C.xxx;
  vec3 x2 = x0 - i2 + 2.0 * C.xxx;
  vec3 x3 = x0 - 1.0 + 3.0 * C.xxx;
  i = mod(i, 289.0);
  vec4 p = permute(permute(permute(
            i.z + vec4(0.0, i1.z, i2.z, 1.0))
          + i.y + vec4(0.0, i1.y, i2.y, 1.0))
          + i.x + vec4(0.0, i1.x, i2.x, 1.0));
  float n_ = 1.0/7.0;
  vec3 ns = n_ * D.wyz - D.xzx;
  vec4 j = p - 49.0 * floor(p * ns.z * ns.z);
  vec4 x_ = floor(j * ns.z);
  vec4 y_ = floor(j - 7.0 * x_);
  vec4 x = x_ * ns.x + ns.yyyy;
  vec4 y = y_ * ns.x + ns.yyyy;
  vec4 h = 1.0 - abs(x) - abs(y);
  vec4 b0 = vec4(x.xy, y.xy);
  vec4 b1 = vec4(x.zw, y.zw);
  vec4 s0 = floor(b0)*2.0 + 1.0;
  vec4 s1 = floor(b1)*2.0 + 1.0;
  vec4 sh = -step(h, vec4(0.0));
  vec4 a0 = b0.xzyw + s0.xzyw*sh.xxyy;
  vec4 a1 = b1.xzyw + s1.xzyw*sh.zzww;
  vec3 p0 = vec3(a0.xy, h.x);
  vec3 p1 = vec3(a0.zw, h.y);
  vec3 p2 = vec3(a1.xy, h.z);
  vec3 p3 = vec3(a1.zw, h.w);
  vec4 norm = taylorInvSqrt(vec4(dot(p0,p0), dot(p1,p1), dot(p2,p2), dot(p3,p3)));
  p0 *= norm.x; p1 *= norm.y; p2 *= norm.z; p3 *= norm.w;
  vec4 m = max(0.6 - vec4(dot(x0,x0), dot(x1,x1), dot(x2,x2), dot(x3,x3)), 0.0);
  m = m * m;
  return 42.0 * dot(m*m, vec4(dot(p0,x0), dot(p1,x1), dot(p2,x2), dot(p3,x3)));
}
`;

const vertexShader = /* glsl */ `
uniform float uTime;
uniform float uAudio;
uniform float uDistort;
uniform float uFreq;
uniform float uFreqBoost;
uniform float uSpin;
uniform float uBreath;
varying float vNoise;
varying vec3 vPos;
varying vec3 vNormal;
varying vec3 vViewDir;

${noiseGLSL}

float fbm(vec3 p){
  float n = snoise(p * 1.1);
  n += snoise(p * 2.4) * 0.4;
  n += snoise(p * 5.0) * 0.15;
  return n * 0.35;
}

vec3 rotateY(vec3 p, float a){
  float c = cos(a);
  float s = sin(a);
  return vec3(c * p.x + s * p.z, p.y, c * p.z - s * p.x);
}

vec3 warpDomain(vec3 p, float freq){
  return rotateY(p, uSpin) * freq + uTime * vec3(0.12, 0.27, 0.08);
}

float fieldNoise(vec3 p){
  if (uFreqBoost >= 0.999) return fbm(warpDomain(p, 1.45));
  float n = fbm(warpDomain(p, uFreq));
  if (uFreqBoost > 0.001) n = mix(n, fbm(warpDomain(p, 1.45)), uFreqBoost);
  return n;
}

vec3 surfacePoint(vec3 p, float amp){
  return p + normalize(p) * fieldNoise(p) * amp;
}

void main(){
  float amp = uDistort * 0.55 + uAudio * 0.3;
  float radius = length(position);
  vec3 dir = normalize(position);
  float noise = fieldNoise(position);
  vec3 displaced = position + dir * noise * amp;

  vec3 axis = abs(dir.y) < 0.99 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
  vec3 tangent = normalize(cross(dir, axis));
  vec3 bitangent = cross(dir, tangent);
  float eps = 0.01;
  vec3 pT = surfacePoint(normalize(position + tangent * eps) * radius, amp);
  vec3 pB = surfacePoint(normalize(position + bitangent * eps) * radius, amp);
  vec3 bent = normalize(cross(pT - displaced, pB - displaced));

  vNoise = noise;
  vPos = rotateY(position, uSpin);
  vec4 mv = modelViewMatrix * vec4(displaced * uBreath, 1.0);
  vNormal = normalize(normalMatrix * bent);
  vViewDir = normalize(-mv.xyz);
  gl_Position = projectionMatrix * mv;
}
`;

const fragmentShader = /* glsl */ `
uniform vec3 uColorFrom;
uniform vec3 uColorTo;
uniform float uTime;
uniform float uAudio;
uniform float uRim;
uniform float uShimmerPhase;
varying float vNoise;
varying vec3 vPos;
varying vec3 vNormal;
varying vec3 vViewDir;

${noiseGLSL}

float hash(vec2 p){
  return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

void main(){
  vec3 N = normalize(vNormal);
  vec3 V = normalize(vViewDir);

  float warp = snoise(vPos * 0.9 + uTime * vec3(0.1, 0.22, 0.0));
  float blend = clamp(
    0.55 + vNoise * 0.85 + warp * 0.18 - vPos.x * 0.22 + vPos.y * 0.3,
    0.0,
    1.0
  );
  vec3 base = mix(uColorFrom * 0.5, uColorFrom, smoothstep(0.0, 0.5, blend));
  base = mix(base, uColorTo, smoothstep(0.55, 1.0, blend));

  vec3 key = normalize(vec3(0.6, 0.8, 0.5));
  float lambert = dot(N, key) * 0.5 + 0.5;
  float diffuse = lambert * lambert;
  vec3 fillDir = normalize(vec3(-0.55, -0.35, 0.4));
  float fill = max(dot(N, fillDir), 0.0);
  vec3 halfway = normalize(key + V);
  float specular = pow(max(dot(N, halfway), 0.0), 48.0) * 0.35;

  float fres = pow(1.0 - max(dot(N, V), 0.0), 2.6);
  float pulse = 0.5 + 0.5 * sin(uTime * 3.0);
  vec3 rimColor = mix(uColorTo, vec3(1.0), 0.3);

  vec3 col = base * (0.32 + diffuse * 1.15);
  col += vec3(0.42, 0.48, 0.7) * fill * 0.22;
  col += vec3(specular);
  col += rimColor * fres * (0.42 + uAudio * 0.38 + uRim * pulse * 0.55);
  col = col / (1.0 + col * 0.45);

  // ShaderMaterial output is written straight to the sRGB framebuffer, so
  // convert the linear lighting result back to display space.
  col = pow(max(col, vec3(0.0)), vec3(1.0 / 2.2));

  float grain = hash(gl_FragCoord.xy + uShimmerPhase * 43.7);
  col *= 1.0 + (grain - 0.5) * 0.035;

  gl_FragColor = vec4(col, 1.0);
}
`;

const STATE_KEYS = [
  "idle",
  "connecting",
  "listening",
  "thinking",
  "speaking",
  "error",
  "disabled",
];

const DISTORT = {
  idle: 0.1,
  connecting: 0.12,
  listening: 0.16,
  thinking: 0.26,
  speaking: 0.2,
  error: 0.14,
  disabled: 0.08,
};

const FREQ = {
  idle: 1,
  connecting: 1,
  listening: 1,
  thinking: 0.85,
  speaking: 1.1,
  error: 1.25,
  disabled: 0.9,
};

const RESPONSE = {
  idle: 8,
  connecting: 8,
  listening: 14,
  thinking: 8,
  speaking: 10,
  error: 8,
  disabled: 8,
};

const ENERGY_RANGE = {
  connecting: [0.12, 0.1],
  listening: [0.4, 0.5],
  thinking: [0.24, 0.2],
  speaking: [0.3, 0.4],
};

const smoothEnergy = (state, t) => {
  const energy = stateEnergy(state, t);
  const range = ENERGY_RANGE[state];
  if (!range) return energy;
  const u = Math.min(Math.max((energy - range[0]) / range[1], 0), 1);
  return range[0] + range[1] * u * u;
};

const ERROR_COLOR_FROM = "#fb7185";
const ERROR_COLOR_TO = "#f43f5e";

const prefersReducedMotion = () =>
  typeof window !== "undefined" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

const hasWebGL = (canvas) => {
  try {
    return Boolean(
      canvas.getContext("webgl2") || canvas.getContext("webgl"),
    );
  } catch {
    return false;
  }
};

export class NebulaScene {
  constructor(
    canvas,
    {
      state = "idle",
      size = 48,
      speed = 1,
      colorFrom = "#818cf8",
      colorTo = "#22d3ee",
      onReady,
    } = {},
  ) {
    if (!hasWebGL(canvas)) {
      throw new Error("WebGL is not available");
    }

    this.canvas = canvas;
    this.state = state;
    this.size = size;
    this.speed = speed;
    this.reduced = prefersReducedMotion();
    this.onReady = onReady;
    this.ready = false;
    this.disposed = false;
    this.active = true;
    this.raf = 0;
    this.last = null;
    this.clock = 0;
    this.smoothed = 0;
    this.spin = 0;
    this.shimmer = 0;
    this.mix = createStateMix(state);

    this.renderer = new THREE.WebGLRenderer({
      canvas,
      antialias: true,
      alpha: true,
      powerPreference: "high-performance",
    });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setSize(size, size, false);
    this.renderer.setClearColor(0x000000, 0);

    this.scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(45, 1, 0.1, 100);
    this.camera.position.set(0, 0, 3.6);

    this.palette = {
      from: new THREE.Color(colorFrom),
      to: new THREE.Color(colorTo),
      errorFrom: new THREE.Color(ERROR_COLOR_FROM),
      errorTo: new THREE.Color(ERROR_COLOR_TO),
    };

    this.uniforms = {
      uTime: { value: 0 },
      uAudio: { value: 0 },
      uDistort: { value: 0.3 },
      uFreq: { value: 1 },
      uFreqBoost: { value: 0 },
      uSpin: { value: 0 },
      uBreath: { value: 1 },
      uRim: { value: 0 },
      uShimmerPhase: { value: 0 },
      uColorFrom: { value: this.palette.from.clone() },
      uColorTo: { value: this.palette.to.clone() },
    };

    this.material = new THREE.ShaderMaterial({
      vertexShader,
      fragmentShader,
      uniforms: this.uniforms,
    });
    // A dense UV sphere gives a smooth silhouette at orb sizes while staying
    // far cheaper than the reference's detail-16 icosphere.
    this.geometry = new THREE.SphereGeometry(1.2, 96, 64);
    this.mesh = new THREE.Mesh(this.geometry, this.material);
    this.scene.add(this.mesh);

    this.tick = this.tick.bind(this);
    this.onVisibility = () => {
      if (document.visibilityState === "visible") {
        this.last = null;
        this.wake();
      } else {
        this.halt();
      }
    };

    document.addEventListener("visibilitychange", this.onVisibility);
    this.observer =
      typeof IntersectionObserver === "undefined"
        ? null
        : new IntersectionObserver(
            (entries) => {
              this.active = entries[entries.length - 1]?.isIntersecting ?? true;
              this.last = null;
              if (this.active && document.visibilityState === "visible") {
                this.wake();
              } else {
                this.halt();
              }
            },
            { rootMargin: "80px" },
          );
    this.observer?.observe(canvas);

    this.wake();
  }

  setState(state) {
    this.state = state;
    this.wake();
    if (this.reduced) this.renderFrame(0);
  }

  wake() {
    if (this.disposed || !this.active) return;
    if (document.visibilityState !== "visible") return;
    if (this.raf === 0) this.raf = requestAnimationFrame(this.tick);
  }

  halt() {
    if (this.raf !== 0) {
      cancelAnimationFrame(this.raf);
      this.raf = 0;
    }
    this.last = null;
  }

  tick(now) {
    this.raf = 0;
    if (this.disposed) return;
    const dt =
      this.last === null ? 0 : Math.min((now - this.last) / 1000, 0.1);
    this.last = now;
    this.renderFrame(dt);
    if (!this.reduced && this.active) {
      this.raf = requestAnimationFrame(this.tick);
    }
  }

  renderFrame(dt) {
    if (this.disposed) return;
    const speed = Math.max(0, this.speed);
    if (!this.reduced) this.clock += dt * speed;
    const t = this.clock;

    const weights = this.reduced
      ? this.mix.update(this.state, 1, 1000)
      : this.mix.update(this.state, dt);

    let distort = 0;
    let freq = 0;
    let response = 0;
    let energy = 0;
    for (const key of STATE_KEYS) {
      const w = weights[key];
      if (w === 0) continue;
      distort += w * DISTORT[key];
      freq += w * FREQ[key];
      response += w * RESPONSE[key];
      energy += w * smoothEnergy(key, t);
    }

    const floor = 0.04 * weights.idle;
    const target = clamp01(Math.max(energy, floor));
    const breathAmp = 0.028 * weights.thinking + 0.01 * weights.idle;

    if (this.reduced) {
      this.smoothed = target;
    } else {
      this.smoothed = approach(this.smoothed, target, response, dt);
      this.spin =
        (this.spin +
          dt * speed * (0.12 + 0.43 * weights.thinking)) %
        (Math.PI * 2);
      this.shimmer =
        (this.shimmer + dt * speed * (9 + 24 * weights.listening)) % 1;
    }

    const u = this.uniforms;
    u.uTime.value = t;
    u.uAudio.value = this.smoothed;
    u.uDistort.value = distort;
    u.uFreq.value = freq;
    u.uFreqBoost.value = weights.listening;
    u.uSpin.value = this.spin;
    u.uBreath.value = 1 + breathAmp * Math.sin(t * 1.3);
    u.uRim.value = weights.connecting;
    u.uShimmerPhase.value = this.shimmer;
    u.uColorFrom.value
      .copy(this.palette.from)
      .lerp(this.palette.errorFrom, weights.error);
    u.uColorTo.value
      .copy(this.palette.to)
      .lerp(this.palette.errorTo, weights.error);

    this.renderer.render(this.scene, this.camera);

    if (!this.ready) {
      this.ready = true;
      this.onReady?.();
    }
  }

  destroy() {
    this.disposed = true;
    this.halt();
    this.observer?.disconnect();
    document.removeEventListener("visibilitychange", this.onVisibility);
    this.scene.remove(this.mesh);
    this.geometry.dispose();
    this.material.dispose();
    this.renderer.dispose();
    // Free the GPU context immediately so several orbs can come and go
    // without exhausting WebKit's context limit.
    this.renderer.forceContextLoss?.();
  }
}
