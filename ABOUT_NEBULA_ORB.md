https://voiceorbs.vercel.app/orbs/nebula-orb

Integrate the "Nebula Orb" animated AI-assistant orb into my React / Next.js
(App Router) project.

First install: `three @react-three/fiber`.

Create these shared utilities once (path: src/registry/lib):

lib/orb-state.ts

```ts
import type { CSSProperties, Ref, RefObject } from "react";

export type OrbState =
    | "idle"
    | "connecting"
    | "listening"
    | "thinking"
    | "speaking"
    | "error"
    | "disabled";

export const ORB_STATES = [
    "idle",
    "connecting",
    "listening",
    "thinking",
    "speaking",
] as const satisfies readonly OrbState[];

export interface OrbProps {
    state?: OrbState;
    size?: number;
    speed?: number;
    colorFrom?: string;
    colorTo?: string;
    levelRef?: RefObject<number>;
    label?: string;
    className?: string;
    ref?: Ref<HTMLDivElement>;
}

export const ERROR_COLOR_FROM = "#fb7185";
export const ERROR_COLOR_TO = "#f43f5e";

export const hexToRgb = (hex: string): [number, number, number] => {
    const clean = hex.replace("#", "");
    const full = clean.length === 3
        ? clean
            .split("")
            .map((c) => c + c)
            .join("")
        : clean;
    const n = Number.parseInt(full, 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};

export type OrbMotion = "ripple" | "pulse" | "flow" | "none";

export const stateMotion = (state: OrbState): OrbMotion => {
    switch (state) {
        case "listening":
            return "ripple";
        case "thinking":
            return "pulse";
        case "speaking":
            return "flow";
        default:
            return "none";
    }
};

const wave = (x: number): number => 0.5 - 0.5 * Math.cos(x);

export const stateEnergy = (state: OrbState, t: number): number => {
    switch (state) {
        case "listening":
            return 0.4 + 0.32 * wave(t * 17) + 0.18 * wave(t * 8.2 + 3);
        case "speaking":
            return 0.3 + 0.24 * wave(t * 12.4) + 0.16 * wave(t * 6 + 1.2);
        case "thinking":
            return 0.24 + 0.2 * wave(t * 4.8);
        case "connecting":
            return 0.12 + 0.1 * wave(t * 3.2);
        case "error":
            return 0.2;
        default:
            return 0;
    }
};

export const approach = (
    current: number,
    target: number,
    rate: number,
    dt: number,
): number => current + (target - current) * (1 - Math.exp(-rate * dt));

export type StateWeights = Record<OrbState, number>;

export interface StateMix {
    weights: StateWeights;
    update: (state: OrbState, dt: number, rate?: number) => StateWeights;
}

export const ENTER_RATE = 14;
export const SETTLE_RATE = 5;
export const ERROR_RATE = 10;

export const stateRate = (state: OrbState): number => {
    if (state === "idle" || state === "disabled") return SETTLE_RATE;
    if (state === "error") return ERROR_RATE;
    return ENTER_RATE;
};

export const createStateMix = (initial: OrbState = "idle"): StateMix => {
    const weights: StateWeights = {
        idle: 0,
        connecting: 0,
        listening: 0,
        thinking: 0,
        speaking: 0,
        error: 0,
        disabled: 0,
    };
    weights[initial] = 1;
    const keys = Object.keys(weights) as OrbState[];
    const update = (
        state: OrbState,
        dt: number,
        rate = stateRate(state),
    ): StateWeights => {
        let total = 0;
        for (const key of keys) {
            const target = key === state ? 1 : 0;
            const next = approach(weights[key], target, rate, dt);
            weights[key] = target === 0 && next < 0.001 ? 0 : next;
            total += weights[key];
        }
        if (total > 0) {
            for (const key of keys) weights[key] /= total;
        }
        return weights;
    };
    return { weights, update };
};

export const blendStates = <T extends { [K in keyof T]: number }>(
    weights: StateWeights,
    table: Record<OrbState, T>,
): T => {
    const out = {} as Record<string, number>;
    for (const key of Object.keys(weights) as OrbState[]) {
        const w = weights[key];
        if (w === 0) continue;
        const row = table[key];
        for (const param of Object.keys(row) as (keyof T & string)[]) {
            out[param] = (out[param] ?? 0) + row[param] * w;
        }
    }
    return out as T;
};

export const blendEnergy = (weights: StateWeights, t: number): number => {
    let energy = 0;
    for (const key of Object.keys(weights) as OrbState[]) {
        if (weights[key] > 0) energy += weights[key] * stateEnergy(key, t);
    }
    return energy;
};

export const clamp01 = (value: number): number =>
    Math.min(1, Math.max(0, value));

export const orbVars = ({
    size,
    speed,
    colorFrom,
    colorTo,
}: Pick<
    OrbProps,
    "size" | "speed" | "colorFrom" | "colorTo"
>): CSSProperties => {
    const vars: Record<string, string> = {};
    if (size != null) vars["--orb-size"] = `${size}px`;
    if (speed != null) vars["--orb-speed"] = `${speed}`;
    if (colorFrom) vars["--orb-color-from"] = colorFrom;
    if (colorTo) vars["--orb-color-to"] = colorTo;
    return vars as CSSProperties;
};
```

lib/use-orb-level.ts

```ts
"use client";

import { useEffect, useRef } from "react";
import type { RefObject } from "react";
import {
    blendEnergy,
    clamp01,
    createStateMix,
    type OrbState,
} from "./orb-state";
import { smoothLevel } from "./use-orb-animator";
import { useReducedMotion } from "./use-reduced-motion";
import { observeActivity } from "./use-in-view";

export interface OrbBandRefs {
    bassRef: RefObject<number>;
    midRef: RefObject<number>;
    trebleRef: RefObject<number>;
}

export const useOrbLevel = (
    ref: RefObject<HTMLElement | null>,
    state: OrbState,
    levelRef?: RefObject<number>,
    bands?: OrbBandRefs,
    speed = 1,
) => {
    const smoothedRef = useRef(0);
    const clockRef = useRef(0);
    const inputsRef = useRef({ state, levelRef, bands, speed });
    const reduced = useReducedMotion();

    useEffect(() => {
        inputsRef.current = { state, levelRef, bands, speed };
    }, [state, levelRef, bands, speed]);

    useEffect(() => {
        const el = ref.current;
        if (!el) return;

        if (reduced) {
            el.style.setProperty("--orb-level", "0");
            el.style.setProperty("--orb-bass", "0");
            el.style.setProperty("--orb-mid", "0");
            el.style.setProperty("--orb-treble", "0");
            return;
        }

        let raf = 0;
        let last: number | null = null;
        let active = true;
        const mix = createStateMix(inputsRef.current.state);

        const frame = (now: number) => {
            raf = 0;
            const dt = last === null ? 0 : Math.min((now - last) / 1000, 0.1);
            last = now;
            const {
                state: current,
                levelRef: liveRef,
                bands: bandRefs,
                speed: rate,
            } = inputsRef.current;
            clockRef.current += dt * Math.max(0, rate);
            mix.update(current, dt);
            const live = liveRef?.current;
            const hasLive = typeof live === "number" && live >= 0;
            const target = hasLive
                ? live
                : blendEnergy(mix.weights, clockRef.current);
            smoothedRef.current = smoothLevel(smoothedRef.current, target, dt);
            const level = smoothedRef.current;
            const t = clockRef.current;
            const liveBass = bandRefs?.bassRef.current ?? -1;
            const liveMid = bandRefs?.midRef.current ?? -1;
            const liveTreble = bandRefs?.trebleRef.current ?? -1;
            const bass = liveBass >= 0
                ? liveBass
                : clamp01(level * (0.78 + 0.22 * Math.sin(t * 2.3)));
            const mid = liveMid >= 0
                ? liveMid
                : clamp01(level * (0.78 + 0.22 * Math.sin(t * 3.4 + 2.1)));
            const treble = liveTreble >= 0
                ? liveTreble
                : clamp01(level * (0.78 + 0.22 * Math.sin(t * 4.6 + 4.2)));
            el.style.setProperty("--orb-level", level.toFixed(3));
            el.style.setProperty("--orb-bass", bass.toFixed(3));
            el.style.setProperty("--orb-mid", mid.toFixed(3));
            el.style.setProperty("--orb-treble", treble.toFixed(3));
            if (active) raf = requestAnimationFrame(frame);
            else last = null;
        };

        const wake = () => {
            if (raf === 0) raf = requestAnimationFrame(frame);
        };

        const halt = () => {
            if (raf !== 0) {
                cancelAnimationFrame(raf);
                raf = 0;
            }
            last = null;
        };

        const unobserve = observeActivity(el, (next) => {
            active = next;
            if (next) wake();
            else halt();
        });

        wake();

        return () => {
            halt();
            unobserve();
        };
    }, [ref, reduced]);
};
```

lib/use-audio-level.ts

```ts
"use client";

import { useEffect, useRef, useState } from "react";
import type { RefObject } from "react";

export type AudioLevelError = "permission-denied" | "unavailable";

interface SharedAudio {
    ctx: AudioContext;
    stream: MediaStream;
    analyser: AnalyserNode;
}

let engine: Promise<SharedAudio> | null = null;
let consumers = 0;

const createShared = async (): Promise<SharedAudio> => {
    if (!hasAudioInputSupport()) {
        throw new DOMException(
            "getUserMedia is unavailable. This usually means an insecure context (use localhost or https).",
            "NotSupportedError",
        );
    }
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    const ctx = new AudioContext();
    if (ctx.state === "suspended") void ctx.resume();
    const source = ctx.createMediaStreamSource(stream);
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 512;
    analyser.smoothingTimeConstant = 0.7;
    source.connect(analyser);
    return { ctx, stream, analyser };
};

const teardown = () => {
    const current = engine;
    engine = null;
    if (!current) return;
    void current.then(
        (shared) => {
            shared.stream.getTracks().forEach((track) => track.stop());
            void shared.ctx.close();
        },
        () => {},
    );
};

export const acquireSharedAnalyser = (): Promise<AnalyserNode> => {
    consumers += 1;
    if (!engine) engine = createShared();
    const current = engine;
    return current.then(
        (shared) => shared.analyser,
        (error: unknown) => {
            if (engine === current) engine = null;
            throw error;
        },
    );
};

export const releaseSharedAnalyser = () => {
    consumers = Math.max(0, consumers - 1);
    if (consumers === 0) teardown();
};

export const classifyAudioError = (error: unknown): AudioLevelError =>
    error instanceof DOMException &&
        (error.name === "NotAllowedError" || error.name === "SecurityError")
        ? "permission-denied"
        : "unavailable";

export const hasAudioInputSupport = (): boolean =>
    typeof navigator !== "undefined" &&
    Boolean(navigator.mediaDevices?.getUserMedia);

const VOICE_MIN_HZ = 85;
const VOICE_MAX_HZ = 3800;
const LEVEL_FLOOR = 0.14;
const LEVEL_RANGE = 0.62;
const PEAK_WEIGHT = 0.35;

export interface AudioLevel {
    levelRef: RefObject<number>;
    error: AudioLevelError | null;
}

export const useAudioLevel = (
    active: boolean,
    smoothing = 0.15,
): AudioLevel => {
    const levelRef = useRef<number>(-1);
    const [error, setError] = useState<AudioLevelError | null>(null);

    useEffect(() => {
        if (!active) {
            levelRef.current = -1;
            return;
        }

        let cancelled = false;
        let raf = 0;

        void acquireSharedAnalyser().then(
            (analyser) => {
                if (cancelled) return;
                setError(null);
                const bins = analyser.frequencyBinCount;
                const nyquist = analyser.context.sampleRate / 2;
                const binFor = (hz: number) =>
                    Math.min(
                        bins,
                        Math.max(1, Math.round((hz / nyquist) * bins)),
                    );
                const voiceLo = binFor(VOICE_MIN_HZ);
                const voiceHi = Math.max(voiceLo + 1, binFor(VOICE_MAX_HZ));
                const data = new Uint8Array(bins);
                let smoothed = 0;

                const tick = () => {
                    analyser.getByteFrequencyData(data);
                    let sum = 0;
                    let peak = 0;
                    for (let i = voiceLo; i < voiceHi; i += 1) {
                        const value = data[i];
                        sum += value;
                        if (value > peak) peak = value;
                    }
                    const bandAvg = sum / (voiceHi - voiceLo) / 255;
                    const bandPeak = peak / 255;
                    const energy = (1 - PEAK_WEIGHT) * bandAvg +
                        PEAK_WEIGHT * bandPeak;
                    const norm = Math.min(
                        1,
                        Math.max(0, (energy - LEVEL_FLOOR) / LEVEL_RANGE),
                    );
                    smoothed += (norm - smoothed) * smoothing;
                    levelRef.current = smoothed;
                    raf = requestAnimationFrame(tick);
                };

                raf = requestAnimationFrame(tick);
            },
            (err: unknown) => {
                if (cancelled) return;
                setError(classifyAudioError(err));
                levelRef.current = -1;
            },
        );

        return () => {
            cancelled = true;
            cancelAnimationFrame(raf);
            releaseSharedAnalyser();
            levelRef.current = -1;
        };
    }, [active, smoothing]);

    return { levelRef, error };
};
```

lib/use-in-view.ts

```ts
"use client";

import { useEffect, useRef } from "react";
import type { RefObject } from "react";

export const observeActivity = (
    el: Element,
    onChange: (active: boolean) => void,
): () => void => {
    let inView = true;
    let pageVisible = document.visibilityState === "visible";
    let active = inView && pageVisible;

    const sync = () => {
        const next = inView && pageVisible;
        if (next === active) return;
        active = next;
        onChange(next);
    };

    const observer = typeof IntersectionObserver === "undefined"
        ? null
        : new IntersectionObserver((entries) => {
            inView = entries[entries.length - 1]?.isIntersecting ?? true;
            sync();
        });
    observer?.observe(el);

    const onVisibility = () => {
        pageVisible = document.visibilityState === "visible";
        sync();
    };
    document.addEventListener("visibilitychange", onVisibility);

    return () => {
        observer?.disconnect();
        document.removeEventListener("visibilitychange", onVisibility);
    };
};

export const useInView = (
    ref: RefObject<Element | null>,
    onChange?: (active: boolean) => void,
): RefObject<boolean> => {
    const activeRef = useRef(true);
    const onChangeRef = useRef(onChange);

    useEffect(() => {
        onChangeRef.current = onChange;
    }, [onChange]);

    useEffect(() => {
        const el = ref.current;
        if (!el) return;
        const unobserve = observeActivity(el, (active) => {
            activeRef.current = active;
            onChangeRef.current?.(active);
        });
        return () => {
            unobserve();
            activeRef.current = true;
        };
    }, [ref]);

    return activeRef;
};
```

lib/use-webgl-support.ts

```ts
"use client";

import { useSyncExternalStore } from "react";

let cached: boolean | null = null;

const detect = (): boolean => {
    if (cached !== null) return cached;
    try {
        const canvas = document.createElement("canvas");
        const attributes: WebGLContextAttributes = {
            failIfMajorPerformanceCaveat: true,
        };
        cached = canvas.getContext("webgl2", attributes) !== null ||
            canvas.getContext("webgl", attributes) !== null;
    } catch {
        cached = false;
    }
    return cached;
};

const subscribe = (): () => void => () => {};
const getSnapshot = (): boolean | null => detect();
const getServerSnapshot = (): boolean | null => null;

export const useWebGLSupport = (): boolean | null =>
    useSyncExternalStore(subscribe, getSnapshot, getServerSnapshot);
```

lib/use-audio-bands.ts

```ts
"use client";

import { useEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import {
    acquireSharedAnalyser,
    type AudioLevelError,
    classifyAudioError,
    releaseSharedAnalyser,
} from "./use-audio-level";

export interface AudioBands {
    bassRef: RefObject<number>;
    midRef: RefObject<number>;
    trebleRef: RefObject<number>;
    error: AudioLevelError | null;
}

const BASS_MAX_HZ = 300;
const MID_MAX_HZ = 2000;

const normalize = (value: number): number =>
    Math.min(1, Math.max(0, (value / 255 - 0.06) / 0.4));

export const useAudioBands = (active: boolean, smoothing = 0.2): AudioBands => {
    const bassRef = useRef<number>(-1);
    const midRef = useRef<number>(-1);
    const trebleRef = useRef<number>(-1);
    const [error, setError] = useState<AudioLevelError | null>(null);

    useEffect(() => {
        const reset = () => {
            bassRef.current = -1;
            midRef.current = -1;
            trebleRef.current = -1;
        };

        if (!active) {
            reset();
            return;
        }

        let cancelled = false;
        let raf = 0;

        void acquireSharedAnalyser().then(
            (analyser) => {
                if (cancelled) return;
                setError(null);
                const bins = analyser.frequencyBinCount;
                const nyquist = analyser.context.sampleRate / 2;
                const binFor = (hz: number) =>
                    Math.min(
                        bins,
                        Math.max(1, Math.round((hz / nyquist) * bins)),
                    );
                const bassEnd = binFor(BASS_MAX_HZ);
                const midEnd = Math.max(bassEnd + 1, binFor(MID_MAX_HZ));
                const data = new Uint8Array(bins);
                let bass = 0;
                let mid = 0;
                let treble = 0;

                const average = (start: number, end: number): number => {
                    let sum = 0;
                    for (let i = start; i < end; i += 1) sum += data[i];
                    return end > start ? sum / (end - start) : 0;
                };

                const tick = () => {
                    analyser.getByteFrequencyData(data);
                    bass += (normalize(average(0, bassEnd)) - bass) * smoothing;
                    mid += (normalize(average(bassEnd, midEnd)) - mid) *
                        smoothing;
                    treble += (normalize(average(midEnd, bins)) - treble) *
                        smoothing;
                    bassRef.current = bass;
                    midRef.current = mid;
                    trebleRef.current = treble;
                    raf = requestAnimationFrame(tick);
                };

                raf = requestAnimationFrame(tick);
            },
            (err: unknown) => {
                if (cancelled) return;
                setError(classifyAudioError(err));
                reset();
            },
        );

        return () => {
            cancelled = true;
            cancelAnimationFrame(raf);
            releaseSharedAnalyser();
            reset();
        };
    }, [active, smoothing]);

    return { bassRef, midRef, trebleRef, error };
};
```

lib/use-waveform.ts

```ts
"use client";

import { useEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import {
    acquireSharedAnalyser,
    type AudioLevelError,
    classifyAudioError,
    releaseSharedAnalyser,
} from "./use-audio-level";

export interface Waveform {
    samplesRef: RefObject<Uint8Array>;
    error: AudioLevelError | null;
}

const EMPTY = new Uint8Array(0);

export const useWaveform = (active: boolean): Waveform => {
    const samplesRef = useRef<Uint8Array>(EMPTY);
    const [error, setError] = useState<AudioLevelError | null>(null);

    useEffect(() => {
        if (!active) {
            samplesRef.current = EMPTY;
            return;
        }

        let cancelled = false;
        let raf = 0;

        void acquireSharedAnalyser().then(
            (analyser) => {
                if (cancelled) return;
                setError(null);
                const data = new Uint8Array(analyser.fftSize);

                const tick = () => {
                    analyser.getByteTimeDomainData(data);
                    samplesRef.current = data;
                    raf = requestAnimationFrame(tick);
                };

                raf = requestAnimationFrame(tick);
            },
            (err: unknown) => {
                if (cancelled) return;
                setError(classifyAudioError(err));
                samplesRef.current = EMPTY;
            },
        );

        return () => {
            cancelled = true;
            cancelAnimationFrame(raf);
            releaseSharedAnalyser();
            samplesRef.current = EMPTY;
        };
    }, [active]);

    return { samplesRef, error };
};
```

lib/use-orb-cues.ts

```ts
"use client";

import { useEffect, useRef } from "react";
import type { OrbState } from "./orb-state";

export interface OrbCuesOptions {
    enabled?: boolean;
    haptics?: boolean;
    volume?: number;
}

interface CueTone {
    freq: number;
    type: OscillatorType;
    delay: number;
    duration: number;
    gain: number;
}

interface Cue {
    tones: CueTone[];
    vibration: number | number[];
}

const CUES: Partial<Record<OrbState, Cue>> = {
    listening: {
        tones: [{ freq: 880, type: "sine", delay: 0, duration: 0.14, gain: 1 }],
        vibration: 12,
    },
    thinking: {
        tones: [{
            freq: 320,
            type: "triangle",
            delay: 0,
            duration: 0.05,
            gain: 0.7,
        }],
        vibration: 8,
    },
    speaking: {
        tones: [
            { freq: 523.25, type: "sine", delay: 0, duration: 0.12, gain: 0.8 },
            {
                freq: 783.99,
                type: "sine",
                delay: 0.09,
                duration: 0.16,
                gain: 1,
            },
        ],
        vibration: [10, 40, 10],
    },
    error: {
        tones: [
            {
                freq: 164.81,
                type: "square",
                delay: 0,
                duration: 0.24,
                gain: 0.6,
            },
            { freq: 175, type: "square", delay: 0, duration: 0.24, gain: 0.6 },
        ],
        vibration: [60, 40, 60],
    },
};

const playCue = (ctx: AudioContext, cue: Cue, volume: number) => {
    for (const tone of cue.tones) {
        const t0 = ctx.currentTime + tone.delay;
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = tone.type;
        osc.frequency.setValueAtTime(tone.freq, t0);
        gain.gain.setValueAtTime(0, t0);
        gain.gain.linearRampToValueAtTime(volume * tone.gain, t0 + 0.012);
        gain.gain.exponentialRampToValueAtTime(0.0001, t0 + tone.duration);
        osc.connect(gain).connect(ctx.destination);
        osc.start(t0);
        osc.stop(t0 + tone.duration + 0.02);
    }
};

export const useOrbCues = (
    state: OrbState,
    { enabled = true, haptics = true, volume = 0.2 }: OrbCuesOptions = {},
) => {
    const prevRef = useRef(state);
    const ctxRef = useRef<AudioContext | null>(null);

    useEffect(() => {
        const prev = prevRef.current;
        prevRef.current = state;
        if (!enabled || prev === state) return;

        const cue = CUES[state];
        if (!cue) return;

        if (
            !ctxRef.current && typeof window !== "undefined" &&
            "AudioContext" in window
        ) {
            ctxRef.current = new AudioContext();
        }
        const ctx = ctxRef.current;
        if (ctx && ctx.state !== "closed") {
            if (ctx.state === "suspended") void ctx.resume();
            playCue(ctx, cue, Math.min(1, Math.max(0, volume)));
        }

        if (
            haptics && typeof navigator !== "undefined" &&
            "vibrate" in navigator
        ) {
            navigator.vibrate(cue.vibration);
        }
    }, [state, enabled, haptics, volume]);

    useEffect(
        () => () => {
            void ctxRef.current?.close();
            ctxRef.current = null;
        },
        [],
    );
};
```

lib/orb-status.tsx

```tsx
import type { OrbState } from "./orb-state";

const STATUS_TEXT: Record<OrbState, string> = {
    idle: "Idle",
    connecting: "Connecting",
    listening: "Listening",
    thinking: "Thinking",
    speaking: "Speaking",
    error: "Error",
    disabled: "Muted",
};

export interface OrbStatusProps {
    state: OrbState;
    className?: string;
}

export const OrbStatus = ({ state, className }: OrbStatusProps) => (
    <span
        role="status"
        aria-live="polite"
        aria-atomic="true"
        className={className}
    >
        {STATUS_TEXT[state]}
    </span>
);
```

lib/orb-color.ts

```ts
import { hexToRgb } from "./orb-state";

export type Rgb = [number, number, number];

const toLinear = (c: number): number => {
    const v = c / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
};

const toSrgb = (v: number): number => {
    const c = v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055;
    return Math.min(255, Math.max(0, c * 255));
};

export const mixRgb = (a: Rgb, b: Rgb, t: number): Rgb => [
    toSrgb(toLinear(a[0]) + (toLinear(b[0]) - toLinear(a[0])) * t),
    toSrgb(toLinear(a[1]) + (toLinear(b[1]) - toLinear(a[1])) * t),
    toSrgb(toLinear(a[2]) + (toLinear(b[2]) - toLinear(a[2])) * t),
];

const hexChannel = (c: number): string =>
    Math.round(c).toString(16).padStart(2, "0");

export const rgbToHex = ([r, g, b]: Rgb): string =>
    `#${hexChannel(r)}${hexChannel(g)}${hexChannel(b)}`;

export const mixHex = (a: string, b: string, t: number): string =>
    rgbToHex(mixRgb(hexToRgb(a), hexToRgb(b), t));

export const shadeHex = (hex: string, t: number): string =>
    mixHex(hex, "#000000", t);

export const tintHex = (hex: string, t: number): string =>
    mixHex(hex, "#ffffff", t);

export const rgba = ([r, g, b]: Rgb, alpha: number): string =>
    `rgba(${Math.round(r)},${Math.round(g)},${Math.round(b)},${
        Math.min(1, Math.max(0, alpha)).toFixed(3)
    })`;
```

lib/use-reduced-motion.ts

```ts
"use client";

import { useSyncExternalStore } from "react";

export const REDUCED_MOTION_QUERY = "(prefers-reduced-motion: reduce)";

export const prefersReducedMotion = (): boolean =>
    typeof window !== "undefined" &&
    window.matchMedia(REDUCED_MOTION_QUERY).matches;

export const subscribeReducedMotion = (onChange: () => void): () => void => {
    const mq = window.matchMedia(REDUCED_MOTION_QUERY);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
};

export const useReducedMotion = (): boolean =>
    useSyncExternalStore(
        subscribeReducedMotion,
        prefersReducedMotion,
        () => false,
    );
```

lib/use-orb-animator.ts

```ts
"use client";

import { useEffect, useRef } from "react";
import type { RefObject } from "react";
import {
    approach,
    blendEnergy,
    createStateMix,
    type OrbState,
    type StateWeights,
} from "./orb-state";
import { observeActivity } from "./use-in-view";
import {
    prefersReducedMotion,
    subscribeReducedMotion,
} from "./use-reduced-motion";

export const LEVEL_ATTACK_RATE = 14;
export const LEVEL_RELEASE_RATE = 4;
export const MAX_FRAME_DT = 0.1;

export interface OrbFrame {
    dt: number;
    dPhase: number;
    phase: number;
    time: number;
    weights: StateWeights;
    level: number;
    live: boolean;
    reduced: boolean;
    state: OrbState;
}

export interface OrbAnimatorOptions {
    state: OrbState;
    levelRef?: RefObject<number>;
    speed?: number;
    onFrame?: (frame: OrbFrame) => void;
}

export interface OrbAnimator {
    frameRef: RefObject<OrbFrame>;
}

export const smoothLevel = (
    current: number,
    target: number,
    dt: number,
): number =>
    approach(
        current,
        target,
        target > current ? LEVEL_ATTACK_RATE : LEVEL_RELEASE_RATE,
        dt,
    );

const isSettled = (weights: StateWeights, state: OrbState): boolean =>
    weights[state] > 0.999;

export const useOrbAnimator = (
    hostRef: RefObject<HTMLElement | null>,
    { state, levelRef, speed = 1, onFrame }: OrbAnimatorOptions,
): OrbAnimator => {
    const optionsRef = useRef({ state, levelRef, speed, onFrame });
    const wakeRef = useRef<() => void>(() => {});
    const frameRef = useRef<OrbFrame>({
        dt: 0,
        dPhase: 0,
        phase: 0,
        time: 0,
        weights: createStateMix(state).weights,
        level: 0,
        live: false,
        reduced: false,
        state,
    });

    useEffect(() => {
        optionsRef.current = { state, levelRef, speed, onFrame };
        wakeRef.current();
    }, [state, levelRef, speed, onFrame]);

    useEffect(() => {
        const el = hostRef.current;
        if (!el) return;

        const mix = createStateMix(optionsRef.current.state);
        const frame = frameRef.current;
        frame.weights = mix.weights;
        let reduced = prefersReducedMotion();
        let raf = 0;
        let last: number | null = null;
        let active = true;

        const tick = (now: number) => {
            raf = 0;
            const dt = last === null
                ? 0
                : Math.min((now - last) / 1000, MAX_FRAME_DT);
            last = now;
            const opts = optionsRef.current;
            const live = opts.levelRef?.current;
            const hasLive = typeof live === "number" && live >= 0;
            mix.update(opts.state, dt);
            frame.dPhase = reduced ? 0 : dt * Math.max(0, opts.speed);
            if (!reduced) {
                frame.time += dt;
                frame.phase += frame.dPhase;
            }
            const target = reduced
                ? 0
                : hasLive
                ? live
                : blendEnergy(mix.weights, frame.phase);
            frame.level = smoothLevel(frame.level, target, dt);
            frame.dt = dt;
            frame.live = hasLive;
            frame.reduced = reduced;
            frame.state = opts.state;
            opts.onFrame?.(frame);
            const idle = reduced && isSettled(mix.weights, opts.state) &&
                frame.level < 0.001;
            if (active && !idle) raf = requestAnimationFrame(tick);
            else last = null;
        };

        const wake = () => {
            if (active && raf === 0) raf = requestAnimationFrame(tick);
        };

        const halt = () => {
            if (raf !== 0) {
                cancelAnimationFrame(raf);
                raf = 0;
            }
            last = null;
        };

        wakeRef.current = wake;

        const unobserve = observeActivity(el, (next) => {
            active = next;
            if (next) wake();
            else halt();
        });

        const unsubscribe = subscribeReducedMotion(() => {
            reduced = prefersReducedMotion();
            wake();
        });

        wake();

        return () => {
            halt();
            unobserve();
            unsubscribe();
            wakeRef.current = () => {};
        };
    }, [hostRef]);

    return { frameRef };
};
```

lib/orb-pill.tsx

```tsx
"use client";

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ComponentType, CSSProperties, Ref } from "react";
import type { OrbProps, OrbState } from "./orb-state";
import styles from "./orb-pill.module.css";

export type OrbMessages = Partial<Record<OrbState, string | readonly string[]>>;

export type OrbPillSize = "sm" | "md" | "lg";

export const DEFAULT_ORB_MESSAGES: Record<OrbState, string> = {
    idle: "Ready",
    connecting: "Connecting",
    listening: "Listening",
    thinking: "Thinking",
    speaking: "Speaking",
    error: "Something went wrong",
    disabled: "Unavailable",
};

const ORB_PX: Record<OrbPillSize, number> = { sm: 28, md: 40, lg: 56 };

const SHIMMER_STATES: readonly OrbState[] = ["connecting", "thinking"];

export interface OrbPillProps extends Omit<OrbProps, "size" | "label" | "ref"> {
    orb: ComponentType<OrbProps>;
    text?: string;
    messages?: OrbMessages;
    interval?: number;
    size?: OrbPillSize;
    shimmer?: "auto" | "always" | "never";
    orbScale?: number;
    ref?: Ref<HTMLDivElement>;
}

const messageList = (
    state: OrbState,
    messages?: OrbMessages,
): readonly string[] => {
    const custom = messages?.[state];
    if (typeof custom === "string") return [custom];
    if (custom && custom.length > 0) return custom;
    return [DEFAULT_ORB_MESSAGES[state]];
};

const useRotatingMessage = (
    list: readonly string[],
    interval: number,
): string => {
    const key = list.join("\u0000");
    const [tick, setTick] = useState({ key, index: 0 });
    const index = tick.key === key ? tick.index : 0;

    useEffect(() => {
        if (list.length < 2) return;
        const id = window.setInterval(
            () =>
                setTick((prev) => ({
                    key,
                    index: prev.key === key
                        ? (prev.index + 1) % list.length
                        : 1,
                })),
            interval,
        );
        return () => window.clearInterval(id);
    }, [key, list.length, interval]);

    return list[index % list.length];
};

interface Line {
    id: number;
    text: string;
}

const Letters = ({ text }: { text: string }) => (
    <>
        {Array.from(text).map((char, i) => (
            <span
                key={i}
                className={styles.char}
                style={{ "--i": i } as CSSProperties}
            >
                {char === " " ? " " : char}
            </span>
        ))}
    </>
);

export interface OrbPillTextProps {
    text: string;
    shimmer?: boolean;
    onWidth?: (width: number) => void;
    className?: string;
}

export const OrbPillText = (
    { text, shimmer = false, onWidth, className }: OrbPillTextProps,
) => {
    const [lines, setLines] = useState<{ current: Line; leaving: Line | null }>(
        {
            current: { id: 0, text },
            leaving: null,
        },
    );
    const measureRef = useRef<HTMLSpanElement>(null);
    const [width, setWidth] = useState<number | null>(null);
    const onWidthRef = useRef(onWidth);

    useEffect(() => {
        onWidthRef.current = onWidth;
    }, [onWidth]);

    if (lines.current.text !== text) {
        setLines({
            current: { id: lines.current.id + 1, text },
            leaving: lines.current,
        });
    }

    useLayoutEffect(() => {
        const el = measureRef.current;
        if (!el) return;
        const measure = () => {
            const next = Math.ceil(el.getBoundingClientRect().width) + 1;
            setWidth(next);
            onWidthRef.current?.(next);
        };
        measure();
        if (typeof ResizeObserver === "undefined") return;
        const observer = new ResizeObserver(measure);
        observer.observe(el);
        return () => observer.disconnect();
    }, [lines.current.text]);

    return (
        <span
            className={[styles.copy, className].filter(Boolean).join(" ")}
            style={width === null ? undefined : { width }}
            data-shimmer={shimmer ? "" : undefined}
        >
            {lines.leaving && (
                <span
                    key={lines.leaving.id}
                    className={`${styles.line} ${styles.leaving}`}
                    aria-hidden="true"
                    onAnimationEnd={(event) => {
                        if (event.target === event.currentTarget) {
                            setLines((prev) => ({ ...prev, leaving: null }));
                        }
                    }}
                >
                    {lines.leaving.text}
                </span>
            )}
            <span
                key={lines.current.id}
                className={styles.line}
                aria-hidden="true"
            >
                <span ref={measureRef} className={styles.base}>
                    <Letters text={lines.current.text} />
                </span>
                <span className={styles.sheen}>{lines.current.text}</span>
            </span>
        </span>
    );
};

export const useOrbMessage = (
    state: OrbState,
    { text, messages, interval = 2600 }: {
        text?: string;
        messages?: OrbMessages;
        interval?: number;
    } = {},
): string => {
    const rotating = useRotatingMessage(messageList(state, messages), interval);
    return text ?? rotating;
};

export const isShimmerState = (state: OrbState): boolean =>
    SHIMMER_STATES.includes(state);

export const OrbPill = ({
    orb: Orb,
    state = "idle",
    text,
    messages,
    interval = 2600,
    size = "md",
    shimmer = "auto",
    orbScale = 1,
    speed,
    colorFrom,
    colorTo,
    levelRef,
    className,
    ref,
}: OrbPillProps) => {
    const message = useOrbMessage(state, { text, messages, interval });
    const shimmering = shimmer === "always" ||
        (shimmer === "auto" && isShimmerState(state));
    const orbPx = ORB_PX[size];

    return (
        <div
            ref={ref}
            className={[styles.pill, className].filter(Boolean).join(" ")}
            data-size={size}
            data-state={state}
        >
            <span
                className={styles.orb}
                style={{ width: orbPx, height: orbPx }}
                aria-hidden="true"
            >
                <Orb
                    state={state}
                    size={Math.round(orbPx * orbScale)}
                    speed={speed}
                    colorFrom={colorFrom}
                    colorTo={colorTo}
                    levelRef={levelRef}
                    label=""
                />
            </span>
            <OrbPillText text={message} shimmer={shimmering} />
            <span className={styles.srOnly} role="status" aria-live="polite">
                {message}
            </span>
        </div>
    );
};
```

lib/orb-pill.module.css

```css
.pill {
    --pill-gap: 10px;
    --pill-pad: 6px;
    --pill-font: 14px;
    display: inline-flex;
    align-items: center;
    gap: var(--pill-gap);
    padding: var(--pill-pad) calc(var(--pill-pad) * 2.6) var(--pill-pad)
        var(--pill-pad);
    border-radius: 999px;
    border: 1px solid var(--orb-pill-border, color-mix(in oklab, currentColor
        14%, transparent));
    background: var(--orb-pill-bg, color-mix(in oklab, currentColor 5%,
        transparent));
    box-shadow: 0 10px 30px -18px color-mix(in oklab, currentColor 45%,
        transparent);
    color: var(--orb-pill-fg, inherit);
    font-size: var(--pill-font);
    font-weight: 560;
    line-height: 1.2;
    max-width: 100%;
    transition: opacity 0.6s ease;
}

.pill[data-size='sm'] {
    --pill-gap: 8px;
    --pill-pad: 4px;
    --pill-font: 12.5px;
}

.pill[data-size='lg'] {
    --pill-gap: 14px;
    --pill-pad: 8px;
    --pill-font: 18px;
}

.pill[data-state='disabled'] {
    opacity: 0.6;
}

.orb {
    position: relative;
    flex: none;
    display: grid;
    place-items: center;
    grid-template: 100% / 100%;
    border-radius: 50%;
    overflow: hidden;
}

.orb > * {
    flex: none;
}

.copy {
    position: relative;
    display: block;
    flex: none;
    height: 1.4em;
    line-height: 1.4;
    overflow: hidden;
    white-space: nowrap;
    transition: width 0.32s cubic-bezier(0.2, 0.8, 0.2, 1);
}

.line {
    position: absolute;
    inset: 0 auto 0 0;
    display: flex;
    align-items: center;
    line-height: inherit;
    white-space: nowrap;
}

.base {
    display: inline-flex;
    color: color-mix(in oklab, currentColor 72%, transparent);
    transition: color 0.4s ease;
}

.copy[data-shimmer] .base {
    color: color-mix(in oklab, currentColor 48%, transparent);
}

.char {
    display: inline-block;
    animation: char-in 0.46s cubic-bezier(0.2, 0.8, 0.2, 1) backwards;
    animation-delay: calc(var(--pill-char-delay, 120ms) + var(--i) *
        var(--pill-char-step, 16ms));
}

.leaving {
    animation: line-out 0.2s ease-in forwards;
    color: color-mix(in oklab, currentColor 55%, transparent);
}

.sheen {
    position: absolute;
    inset: 0;
    color: transparent;
    background-image: linear-gradient(
        105deg,
        transparent 0% 38%,
        currentColor 49%,
        color-mix(in oklab, currentColor 60%, transparent) 56%,
        transparent 68% 100%
    );
    background-size: 260% 100%;
    background-position: 135% 0;
    -webkit-background-clip: text;
    background-clip: text;
    opacity: 0;
    transition: opacity 0.4s ease;
    pointer-events: none;
}

.copy[data-shimmer] .sheen {
    opacity: 1;
    animation: sweep 2.35s ease-in-out infinite;
}

.srOnly {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
}

@keyframes char-in {
    from {
        opacity: 0;
        transform: translateY(0.45em);
        filter: blur(4px);
    }
    to {
        opacity: 1;
        transform: none;
        filter: none;
    }
}

@keyframes line-out {
    to {
        opacity: 0;
        transform: translateY(-0.5em);
        filter: blur(4px);
    }
}

@keyframes sweep {
    0%,
    12% {
        background-position: 135% 0;
    }
    70%,
    100% {
        background-position: -55% 0;
    }
}

@media (prefers-reduced-motion: reduce) {
    .char,
    .leaving {
        animation-duration: 0.01ms;
        animation-delay: 0ms;
    }

    .copy {
        transition: none;
    }

    .sheen {
        animation: none;
        background-position: 50% 0;
    }
}
```

Create the component files:

nebula-orb.tsx

```tsx
"use client";

import dynamic from "next/dynamic";
import { useCallback, useState } from "react";
import type { CSSProperties } from "react";
import {
    ERROR_COLOR_FROM,
    ERROR_COLOR_TO,
    type OrbProps,
    type OrbState,
} from "../../lib/orb-state";
import { useReducedMotion } from "../../lib/use-reduced-motion";
import { useWebGLSupport } from "../../lib/use-webgl-support";

const NebulaScene = dynamic(
    () => import("./nebula-scene").then((m) => m.NebulaScene),
    {
        ssr: false,
    },
);

const GLOW: Record<OrbState, number> = {
    idle: 0.45,
    connecting: 0.6,
    listening: 0.85,
    thinking: 0.65,
    speaking: 0.95,
    error: 0.7,
    disabled: 0.2,
};

const CORE_SCALE: Record<OrbState, number> = {
    idle: 0.94,
    connecting: 0.97,
    listening: 1.04,
    thinking: 0.99,
    speaking: 1.07,
    error: 1,
    disabled: 0.9,
};

const glowLayer = (
    from: string,
    to: string,
    opacity: number,
    fade: string | undefined,
): CSSProperties => ({
    position: "absolute",
    inset: "-16%",
    borderRadius: "50%",
    background:
        `radial-gradient(circle at 50% 44%, color-mix(in srgb, ${to} 32%, transparent) 0%, color-mix(in srgb, ${from} 20%, transparent) 44%, transparent 70%)`,
    opacity,
    transition: fade,
});

export const NebulaOrb = ({
    state = "idle",
    size = 180,
    speed = 1,
    colorFrom = "#8b5cf6",
    colorTo = "#22d3ee",
    levelRef,
    label = "Assistant orb",
    className,
    ref,
}: OrbProps) => {
    const reduced = useReducedMotion();
    const webgl = useWebGLSupport();
    const [ready, setReady] = useState(false);
    const handleReady = useCallback(() => setReady(true), []);
    const sceneShown = webgl === true && ready;
    const fade = reduced ? undefined : "opacity 600ms ease";
    const glow = GLOW[state];
    const isError = state === "error";
    const vars = {
        "--nebula-from": colorFrom,
        "--nebula-to": colorTo,
        "--nebula-error-from": ERROR_COLOR_FROM,
        "--nebula-error-to": ERROR_COLOR_TO,
        "--nebula-live-from": isError ? ERROR_COLOR_FROM : colorFrom,
        "--nebula-live-to": isError ? ERROR_COLOR_TO : colorTo,
    } as CSSProperties;
    return (
        <div
            ref={ref}
            role="img"
            aria-label={label}
            className={className}
            style={{
                ...vars,
                position: "relative",
                width: size,
                height: size,
                opacity: state === "disabled" ? 0.5 : 1,
                filter: state === "disabled" ? "grayscale(0.85)" : undefined,
                transition: reduced
                    ? undefined
                    : "opacity 400ms ease, filter 400ms ease",
            }}
        >
            <div
                aria-hidden
                style={glowLayer(
                    "var(--nebula-from)",
                    "var(--nebula-to)",
                    isError ? 0 : glow,
                    fade,
                )}
            />
            <div
                aria-hidden
                style={glowLayer(
                    "var(--nebula-error-from)",
                    "var(--nebula-error-to)",
                    isError ? glow : 0,
                    fade,
                )}
            />
            <div
                aria-hidden
                style={{
                    position: "absolute",
                    left: "17%",
                    right: "17%",
                    bottom: "-6%",
                    height: "13%",
                    borderRadius: "50%",
                    background:
                        "radial-gradient(ellipse at center, rgba(15, 23, 42, 0.3) 0%, rgba(15, 23, 42, 0.12) 45%, transparent 72%)",
                    opacity: 0.4 + glow * 0.5,
                    transition: fade,
                }}
            />
            <div
                aria-hidden
                style={{
                    position: "absolute",
                    inset: "10%",
                    borderRadius: "50%",
                    background:
                        "radial-gradient(circle at 36% 30%, color-mix(in srgb, var(--nebula-live-to) 62%, white) 0%, color-mix(in srgb, var(--nebula-live-to) 55%, var(--nebula-live-from)) 24%, var(--nebula-live-from) 60%, color-mix(in srgb, var(--nebula-live-from) 50%, black) 100%)",
                    opacity: sceneShown ? 0 : 0.55 + glow * 0.45,
                    transform: `scale(${CORE_SCALE[state]})`,
                    transition: reduced
                        ? undefined
                        : "opacity 600ms ease, transform 600ms ease",
                }}
            />
            {webgl === true && (
                <div
                    style={{
                        position: "absolute",
                        inset: 0,
                        opacity: ready ? 1 : 0,
                        transition: reduced ? undefined : "opacity 500ms ease",
                    }}
                >
                    <NebulaScene
                        state={state}
                        speed={speed}
                        colorFrom={colorFrom}
                        colorTo={colorTo}
                        levelRef={levelRef}
                        onReady={handleReady}
                    />
                </div>
            )}
        </div>
    );
};
```

nebula-scene.tsx

```tsx
"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import type { RefObject } from "react";
import { Canvas, useFrame, useThree } from "@react-three/fiber";
import * as THREE from "three";
import {
    approach,
    createStateMix,
    ERROR_COLOR_FROM,
    ERROR_COLOR_TO,
    type OrbState,
    stateEnergy,
    type StateMix,
} from "../../lib/orb-state";
import { observeActivity } from "../../lib/use-in-view";
import { useReducedMotion } from "../../lib/use-reduced-motion";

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
  vec4 j = p - 49.0 * floor(p * ns.z *ns.z);
  vec4 x_ = floor(j * ns.z);
  vec4 y_ = floor(j - 7.0 * x_);
  vec4 x = x_ *ns.x + ns.yyyy;
  vec4 y = y_ *ns.x + ns.yyyy;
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

  float warp = snoise(vPos * 1.6 + uTime * vec3(0.1, 0.22, 0.0));
  float blend = clamp(0.5 + vNoise * 1.4 + warp * 0.3 + vPos.y * 0.1, 0.0, 1.0);
  vec3 base = mix(uColorFrom * 0.45, uColorFrom, smoothstep(0.0, 0.55, blend));
  base = mix(base, uColorTo, smoothstep(0.5, 1.0, blend));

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
  col = col / (1.0 + col * 0.6);

  float grain = hash(gl_FragCoord.xy + uShimmerPhase * 43.7);
  col *= 1.0 + (grain - 0.5) * 0.08;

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
] as const satisfies readonly OrbState[];

const DISTORT: Record<OrbState, number> = {
    idle: 0.3,
    connecting: 0.3,
    listening: 0.34,
    thinking: 0.46,
    speaking: 0.38,
    error: 0.34,
    disabled: 0.24,
};

const FREQ: Record<OrbState, number> = {
    idle: 1,
    connecting: 1,
    listening: 1,
    thinking: 0.85,
    speaking: 1.1,
    error: 1.25,
    disabled: 0.9,
};

const RESPONSE: Record<OrbState, number> = {
    idle: 8,
    connecting: 8,
    listening: 14,
    thinking: 8,
    speaking: 10,
    error: 8,
    disabled: 8,
};

const ENERGY_RANGE: Partial<Record<OrbState, readonly [number, number]>> = {
    connecting: [0.12, 0.1],
    listening: [0.4, 0.5],
    thinking: [0.24, 0.2],
    speaking: [0.3, 0.4],
};

const smoothEnergy = (state: OrbState, t: number): number => {
    const energy = stateEnergy(state, t);
    const range = ENERGY_RANGE[state];
    if (!range) return energy;
    const u = Math.min(Math.max((energy - range[0]) / range[1], 0), 1);
    return range[0] + range[1] * u * u;
};

interface SphereProps {
    state: OrbState;
    speed: number;
    colorFrom: string;
    colorTo: string;
    reduced: boolean;
    levelRef?: RefObject<number>;
    onReady?: () => void;
}

const Sphere = (
    { state, speed, colorFrom, colorTo, reduced, levelRef, onReady }:
        SphereProps,
) => {
    const matRef = useRef<THREE.ShaderMaterial>(null);
    const invalidate = useThree((three) => three.invalidate);
    const clock = useRef(0);
    const smoothed = useRef(0);
    const spin = useRef(0);
    const shimmer = useRef(0);
    const mixRef = useRef<StateMix | null>(null);
    const readyRef = useRef(false);
    const palette = useRef({
        from: new THREE.Color(colorFrom),
        to: new THREE.Color(colorTo),
        errorFrom: new THREE.Color(ERROR_COLOR_FROM),
        errorTo: new THREE.Color(ERROR_COLOR_TO),
    });

    const uniforms = useMemo(
        () => ({
            uTime: { value: 0 },
            uAudio: { value: 0 },
            uDistort: { value: 0.3 },
            uFreq: { value: 1 },
            uFreqBoost: { value: 0 },
            uSpin: { value: 0 },
            uBreath: { value: 1 },
            uRim: { value: 0 },
            uShimmerPhase: { value: 0 },
            uColorFrom: { value: new THREE.Color() },
            uColorTo: { value: new THREE.Color() },
        }),
        [],
    );

    useEffect(() => {
        palette.current.from.set(colorFrom);
        palette.current.to.set(colorTo);
        invalidate();
    }, [colorFrom, colorTo, invalidate]);

    useEffect(() => {
        invalidate();
    }, [state, invalidate]);

    useFrame((_, delta) => {
        const u = matRef.current?.uniforms;
        if (!u) return;
        if (!mixRef.current) mixRef.current = createStateMix(state);
        const dt = Math.min(delta, 0.1);
        if (!reduced) clock.current += dt * Math.max(0, speed);
        const t = clock.current;

        const weights = reduced
            ? mixRef.current.update(state, 1, 1000)
            : mixRef.current.update(state, dt);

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

        const live = levelRef?.current;
        const hasLive = typeof live === "number" && live >= 0;
        const floor = 0.04 * weights.idle;
        const target = Math.min(Math.max(hasLive ? live : energy, floor), 1.15);
        const breathAmp = 0.028 * weights.thinking + 0.01 * weights.idle;

        if (reduced) {
            smoothed.current = target;
        } else {
            smoothed.current = approach(smoothed.current, target, response, dt);
            spin.current = (spin.current +
                dt * Math.max(0, speed) *
                    (0.12 + 0.43 * weights.thinking)) % (Math.PI * 2);
            shimmer.current = (shimmer.current +
                dt * Math.max(0, speed) * (9 + 24 * weights.listening)) % 1;
        }

        u.uTime.value = t;
        u.uAudio.value = smoothed.current;
        u.uDistort.value = distort;
        u.uFreq.value = freq;
        u.uFreqBoost.value = weights.listening;
        u.uSpin.value = spin.current;
        u.uBreath.value = 1 + breathAmp * Math.sin(t * 1.3);
        u.uRim.value = weights.connecting;
        u.uShimmerPhase.value = shimmer.current;
        u.uColorFrom.value.copy(palette.current.from).lerp(
            palette.current.errorFrom,
            weights.error,
        );
        u.uColorTo.value.copy(palette.current.to).lerp(
            palette.current.errorTo,
            weights.error,
        );
        if (!readyRef.current) {
            readyRef.current = true;
            onReady?.();
        }
    });

    return (
        <mesh>
            <icosahedronGeometry args={[1.2, 16]} />
            <shaderMaterial
                ref={matRef}
                vertexShader={vertexShader}
                fragmentShader={fragmentShader}
                uniforms={uniforms}
            />
        </mesh>
    );
};

export interface NebulaSceneProps {
    state: OrbState;
    speed: number;
    colorFrom: string;
    colorTo: string;
    levelRef?: RefObject<number>;
    onReady?: () => void;
}

export const NebulaScene = ({
    state,
    speed,
    colorFrom,
    colorTo,
    levelRef,
    onReady,
}: NebulaSceneProps) => {
    const canvasRef = useRef<HTMLCanvasElement>(null);
    const reduced = useReducedMotion();
    const [active, setActive] = useState(true);

    useEffect(() => {
        const canvas = canvasRef.current;
        if (!canvas) return;
        return observeActivity(canvas, setActive);
    }, []);

    return (
        <Canvas
            ref={canvasRef}
            frameloop={reduced || !active ? "demand" : "always"}
            camera={{ position: [0, 0, 3.6], fov: 45 }}
            gl={{ antialias: true, alpha: true }}
            dpr={[1, 2]}
            resize={{ offsetSize: true }}
        >
            <Sphere
                state={state}
                speed={speed}
                colorFrom={colorFrom}
                colorTo={colorTo}
                reduced={reduced}
                levelRef={levelRef}
                onReady={onReady}
            />
        </Canvas>
    );
};
```

Notes:

- It is a client component ("use client"). Keep the file paths shown above; if
  the project has no src/ directory, place them under registry/ at the project
  root and adjust the import paths accordingly.
- Props: state ('idle' | 'connecting' | 'listening' | 'thinking' | 'speaking';
  plus the optional extensions 'error' | 'disabled'), size (px), speed
  (multiplier), colorFrom, colorTo, levelRef (RefObject<number>; 0..1 live audio
  amplitude, a negative value means "no live audio" and the orb falls back to a
  procedural animation), label, className.
- Theming: the orb reads the CSS variables --orb-size, --orb-speed,
  --orb-color-from, --orb-color-to and --orb-level, so it can also be themed or
  animated from CSS.
- Minimal wiring: drive state from the assistant lifecycle and pass a levelRef
  from the bundled use-audio-level hook (mic while listening; use TTS output
  while speaking):

```tsx
"use client";
import { useState } from "react";
import type { OrbState } from "@/registry/lib/orb-state";
import { useAudioLevel } from "@/registry/lib/use-audio-level";
import { NebulaOrb } from "@/registry/orbe/nebula-orb/nebula-orb";

export const AssistantOrb = () => {
    const [state, setState] = useState<OrbState>("idle");
    const { levelRef } = useAudioLevel(state === "listening");
    return <NebulaOrb state={state} levelRef={levelRef} />;
};
```

- For smooth per-frame transitions between states, orb-state.ts exports
  approach() (exponential easing toward a target), createStateMix() (blends
  state weights; active states arrive in about 0.2 s, idle settles in about 0.6
  s) and blendStates() (mixes per-state parameter tables), and
  use-orb-animator.ts runs a single animation loop that pauses offscreen and
  follows prefers-reduced-motion.
- For compact spaces, wrap the orb in OrbPill (lib/orb-pill.tsx) to show a small
  status indicator with an animated label; pass messages={{ thinking: ['Fetching
  prices', 'Running the numbers'] }} for custom steps.
- Accessibility: render the shared <OrbStatus state={state} />
  (lib/orb-status.tsx) near the orb so state changes are announced to screen
  readers via a polite live region, and never signal the error state by color
  alone (keep a visible text cue such as OrbStatus).
- Respect `prefers-reduced-motion`.

Requested configuration (current playground values, render the orb with exactly
these props):

```tsx
import { NebulaOrb } from "@/registry/orbe/nebula-orb/nebula-orb";

export const Assistant = () => (
    <NebulaOrb
        state="error"
        size={184}
        speed={1}
        colorFrom="#818cf8"
        colorTo="#22d3ee"
    />
);
```
