// Shared animation helpers for the Nebula orb.
//
// Ported from the "Nebula Orb" reference (`About_Nebula_Orb.md`) to plain
// JavaScript so the GTK renderer can use it without React.

export const ORB_STATES = [
  "idle",
  "connecting",
  "listening",
  "thinking",
  "speaking",
  "error",
  "disabled",
];

export const clamp01 = (value) => Math.min(1, Math.max(0, value));

/** Exponential easing toward a target; `rate` is in "per second". */
export const approach = (current, target, rate, dt) =>
  current + (target - current) * (1 - Math.exp(-rate * dt));

const wave = (x) => 0.5 - 0.5 * Math.cos(x);

/** Procedural energy for each state, sampled at time `t` in seconds. */
export const stateEnergy = (state, t) => {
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

const ENTER_RATE = 14;
const SETTLE_RATE = 5;
const ERROR_RATE = 10;

const stateRate = (state) => {
  if (state === "idle" || state === "disabled") return SETTLE_RATE;
  if (state === "error") return ERROR_RATE;
  return ENTER_RATE;
};

/**
 * Blends the weight of every state, so switching from one state to another is
 * a smooth cross-fade instead of a jump.
 */
export const createStateMix = (initial = "idle") => {
  const weights = Object.fromEntries(ORB_STATES.map((state) => [state, 0]));
  weights[initial] = 1;

  const update = (state, dt, rate = stateRate(state)) => {
    let total = 0;
    for (const key of ORB_STATES) {
      const target = key === state ? 1 : 0;
      const next = approach(weights[key], target, rate, dt);
      weights[key] = target === 0 && next < 0.001 ? 0 : next;
      total += weights[key];
    }
    if (total > 0) {
      for (const key of ORB_STATES) weights[key] /= total;
    }
    return weights;
  };

  return { weights, update };
};

/** Mixes the procedural energy of all active states by their weights. */
export const blendEnergy = (weights, t) => {
  let energy = 0;
  for (const key of ORB_STATES) {
    if (weights[key] > 0) energy += weights[key] * stateEnergy(key, t);
  }
  return energy;
};
