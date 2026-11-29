import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { applyTheme, type AppSettings } from "./types";

const bubble = document.getElementById("bubble") as HTMLButtonElement;

const DRAG_THRESHOLD_PX = 8;

let activePointerId: number | null = null;
let startScreenX = 0;
let startScreenY = 0;
let lastScreenX = 0;
let lastScreenY = 0;
let moved = false;

bubble.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 && e.pointerType === "mouse") return;
  e.preventDefault();

  activePointerId = e.pointerId;
  startScreenX = e.screenX;
  startScreenY = e.screenY;
  lastScreenX = e.screenX;
  lastScreenY = e.screenY;
  moved = false;

  try {
    bubble.setPointerCapture(e.pointerId);
  } catch {
    // Ignore if pointer capture is unavailable
  }
});

bubble.addEventListener("pointermove", (e) => {
  if (activePointerId !== e.pointerId) return;

  const totalDx = e.screenX - startScreenX;
  const totalDy = e.screenY - startScreenY;
  if (!moved && Math.hypot(totalDx, totalDy) >= DRAG_THRESHOLD_PX) {
    moved = true;
    bubble.classList.add("dragging");
  }

  if (moved) {
    const dpr = window.devicePixelRatio || 1;
    const dx = Math.round((e.screenX - lastScreenX) * dpr);
    const dy = Math.round((e.screenY - lastScreenY) * dpr);
    lastScreenX = e.screenX;
    lastScreenY = e.screenY;
    if (dx !== 0 || dy !== 0) {
      void invoke("move_touch_bubble", { dx, dy });
    }
  }
});

bubble.addEventListener("pointerup", (e) => {
  if (activePointerId !== e.pointerId) return;
  activePointerId = null;
  bubble.classList.remove("dragging");

  if (!moved) {
    void invoke("trigger_touch_action");
  }
});

bubble.addEventListener("pointercancel", (e) => {
  if (activePointerId === e.pointerId) {
    activePointerId = null;
    bubble.classList.remove("dragging");
  }
});

function applyBubbleAppearance(settings: AppSettings) {
  applyTheme(settings.theme);
  document.documentElement.style.setProperty("--bubble-size", `${settings.touch_bubble_size}px`);
  document.documentElement.style.setProperty(
    "--bubble-opacity",
    String(settings.touch_bubble_opacity / 100),
  );
}

async function init() {
  try {
    const initial = await invoke<AppSettings>("get_settings");
    applyBubbleAppearance(initial);
  } catch {
    // Keep defaults
  }

  await listen<AppSettings>("settings-changed", ({ payload }) => {
    applyBubbleAppearance(payload);
  });
}

void init();
