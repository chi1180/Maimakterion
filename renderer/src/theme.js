import { S } from "./state.js";
import { updateEditButtons, updateRedoButtons } from "./actions.js";

export function setEditing(value) {
  S.editing = Boolean(value);
  updateEditButtons();
  updateRedoButtons();
}

export function setTheme(theme) {
  if (theme === "dark" || theme === "light") {
    document.documentElement.dataset.theme = theme;
  } else {
    delete document.documentElement.dataset.theme;
  }
}

export function setFont(family, size) {
  if (family) document.documentElement.style.setProperty("--font-ui", family);
  if (size && Number.isFinite(size) && size > 0) {
    document.documentElement.style.setProperty("--font-size", `${size}px`);
  }
}
