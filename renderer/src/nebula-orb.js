// DOM wrapper for the Nebula orb. The layered CSS gradients are the fallback
// and stay visible until the WebGL scene has drawn its first frame (or when
// WebGL/reduced-motion makes the scene unnecessary).

import { NebulaScene } from "./nebula-scene.js";

const LABELS = {
  idle: "Idle",
  connecting: "Connecting",
  listening: "Listening",
  thinking: "Thinking",
  speaking: "Speaking",
  error: "Error",
  disabled: "Unavailable",
};

const reducedMotion = () =>
  typeof window !== "undefined" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * Creates a ready-to-insert orb. Call `attachScene()` for at most one orb at a
 * time: each attached orb owns a WebGL context, while detached orbs show the
 * static CSS sphere.
 */
export const createOrb = (
  {
    size = 48,
    speed = 1,
    colorFrom = "#818cf8",
    colorTo = "#22d3ee",
    state = "idle",
    label = "Assistant orb",
  } = {},
) => {
  const el = document.createElement("div");
  el.className = "orb";
  el.dataset.state = state;
  el.dataset.render = "css";
  el.setAttribute("role", "img");
  el.setAttribute("aria-label", `${label}: ${LABELS[state] || state}`);
  el.style.setProperty("--orb-size", `${size}px`);
  // Base palette only; `data-state="error"` overrides the effective colours.
  el.style.setProperty("--orb-base-from", colorFrom);
  el.style.setProperty("--orb-base-to", colorTo);

  el.innerHTML =
    '<div class="orb-glow" aria-hidden="true"></div>' +
    '<div class="orb-core" aria-hidden="true"></div>' +
    '<div class="orb-sheen" aria-hidden="true"></div>';

  let scene = null;
  let current = state;

  const setState = (next) => {
    if (!next || next === current) return;
    current = next;
    el.dataset.state = next;
    el.setAttribute("aria-label", `${label}: ${LABELS[next] || next}`);
    scene?.setState(next);
  };

  const attachScene = () => {
    if (scene || reducedMotion()) return;
    const canvas = document.createElement("canvas");
    canvas.className = "orb-canvas";
    canvas.setAttribute("aria-hidden", "true");
    el.appendChild(canvas);
    try {
      scene = new NebulaScene(canvas, {
        state: current,
        size,
        speed,
        colorFrom,
        colorTo,
        onReady: () => {
          el.dataset.render = "webgl";
        },
      });
    } catch (error) {
      console.warn("nebula orb: falling back to CSS", error);
      scene = null;
      canvas.remove();
      el.dataset.render = "css";
    }
  };

  const detachScene = () => {
    scene?.destroy();
    scene = null;
    el.querySelector(".orb-canvas")?.remove();
    el.dataset.render = "css";
  };

  return { el, setState, attachScene, detachScene };
};
