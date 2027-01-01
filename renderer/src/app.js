import { initEmptyOrb, setComposerState } from "./orbs.js";
import { addError, addUser } from "./messages.js";
import {
  appendDelta,
  appendThinking,
  beginAssistant,
  finishAssistant,
  reset,
  setAssistant,
} from "./streaming.js";
import { finishThinking } from "./thinking.js";
import { setResponseDisplay, setResponseMetrics } from "./footer.js";
import { scrollToMessage } from "./scroll.js";
import { setEditing, setFont, setTheme } from "./theme.js";
import "./clipboard.js";
import "./selection-guard.js";

initEmptyOrb();

window.maimakterion = {
  reset,
  addUser,
  addError,
  beginAssistant,
  appendDelta,
  appendThinking,
  finishThinking,
  setAssistant,
  finishAssistant,
  setResponseMetrics,
  setResponseDisplay,
  setComposerState,
  setEditing,
  scrollToMessage,
  setTheme,
  setFont,
};

window.maimakterion.ready = true;
