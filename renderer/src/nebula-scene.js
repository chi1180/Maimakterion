// WebGL "Nebula Orb" scene.
//
// The shaders and the per-state parameters are the reference implementation
// from `About_Nebula_Orb.md`, adapted from React Three Fiber to a plain
// `WebGLRenderer` that owns a single small canvas.

import * as THREE from "three";
import { approach, clamp01, createStateMix } from "./orb-state.js";
import {
  DISTORT,
  ERROR_COLOR_FROM,
  ERROR_COLOR_TO,
  FREQ,
  RESPONSE,
  STATE_KEYS,
  hasWebGL,
  prefersReducedMotion,
  smoothEnergy,
} from "./nebula-params.js";
import {
  fragmentShader,
  noiseGLSL,
  vertexShader,
} from "./nebula-shaders.js";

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
