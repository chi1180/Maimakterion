import { stateEnergy } from "./orb-state.js";

export const STATE_KEYS = [
  "idle",
  "connecting",
  "listening",
  "thinking",
  "speaking",
  "error",
  "disabled",
];

export const DISTORT = {
  idle: 0.1,
  connecting: 0.12,
  listening: 0.16,
  thinking: 0.26,
  speaking: 0.2,
  error: 0.14,
  disabled: 0.08,
};

export const FREQ = {
  idle: 1,
  connecting: 1,
  listening: 1,
  thinking: 0.85,
  speaking: 1.1,
  error: 1.25,
  disabled: 0.9,
};

export const RESPONSE = {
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

export const smoothEnergy = (state, t) => {
  const energy = stateEnergy(state, t);
  const range = ENERGY_RANGE[state];
  if (!range) return energy;
  const u = Math.min(Math.max((energy - range[0]) / range[1], 0), 1);
  return range[0] + range[1] * u * u;
};

export const ERROR_COLOR_FROM = "#fb7185";
export const ERROR_COLOR_TO = "#f43f5e";

export const prefersReducedMotion = () =>
  typeof window !== "undefined" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

export const hasWebGL = (canvas) => {
  try {
    return Boolean(
      canvas.getContext("webgl2") || canvas.getContext("webgl"),
    );
  } catch {
    return false;
  }
};
