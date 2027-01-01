export const messages = document.getElementById("messages");
export const viewport = document.getElementById("viewport");
export const emptyState = document.getElementById("empty");

export const sourceByMessage = new WeakMap();
export const orbByArticle = new WeakMap();
export const metricsByArticle = new WeakMap();
export const responseDisplay = {
  generation: true,
  firstToken: true,
  speed: true,
};

export const S = {
  assistant: null,
  renderTimer: 0,
  lastRenderAt: 0,
  nextIndex: 0,
  activeOrb: null,
  orbAttachTimer: 0,
  composerState: "idle",
  editing: false,
  emptyOrb: null,
  selectionPointerDown: false,
  deferredRender: false,
  deferredTimer: 0,
};
