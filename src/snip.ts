import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface SnipStartPayload {
  origin_x: number;
  origin_y: number;
  has_snapshot: boolean;
}

const backdrop = document.getElementById("backdrop") as HTMLImageElement;
const overlay = document.getElementById("overlay") as HTMLDivElement;
const cancelBtn = document.getElementById("cancel-btn") as HTMLButtonElement;
const selection = document.getElementById("selection") as HTMLDivElement;
const dimensions = document.getElementById("dimensions") as HTMLSpanElement;

let originX = 0;
let originY = 0;
let activePointerId: number | null = null;
let startX = 0;
let startY = 0;
let backdropUrl: string | null = null;

function clearBackdrop() {
  if (backdropUrl) {
    URL.revokeObjectURL(backdropUrl);
    backdropUrl = null;
  }
  backdrop.removeAttribute("src");
  backdrop.classList.add("hidden");
}

function resetSelection() {
  activePointerId = null;
  overlay.classList.remove("is-selecting");
  selection.classList.add("hidden");
}

function updateBox(curX: number, curY: number) {
  const left = Math.min(startX, curX);
  const top = Math.min(startY, curY);
  const width = Math.abs(curX - startX);
  const height = Math.abs(curY - startY);

  selection.style.left = `${left}px`;
  selection.style.top = `${top}px`;
  selection.style.width = `${width}px`;
  selection.style.height = `${height}px`;
  dimensions.textContent = `${Math.round(width)} × ${Math.round(height)}`;
  overlay.classList.add("is-selecting");
  selection.classList.remove("hidden");
}

async function cancel() {
  resetSelection();
  clearBackdrop();
  await invoke("cancel_region_snip");
}

cancelBtn.addEventListener("pointerdown", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void cancel();
});

cancelBtn.addEventListener("click", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void cancel();
});

overlay.addEventListener("pointerdown", (e) => {
  if ((e.target as HTMLElement).closest("#cancel-btn")) return;

  if (e.button === 2) {
    e.preventDefault();
    void cancel();
    return;
  }
  if (e.button !== 0 && e.pointerType === "mouse") return;
  if (activePointerId !== null) return;

  activePointerId = e.pointerId;
  try {
    overlay.setPointerCapture(e.pointerId);
  } catch {
    // Ignore if pointer capture is unavailable
  }

  startX = e.clientX;
  startY = e.clientY;
});

overlay.addEventListener("pointermove", (e) => {
  if (activePointerId !== e.pointerId) return;
  if (Math.abs(e.clientX - startX) >= 6 || Math.abs(e.clientY - startY) >= 6) {
    updateBox(e.clientX, e.clientY);
  }
});

overlay.addEventListener("pointerup", async (e) => {
  if (activePointerId !== e.pointerId) return;

  const left = Math.min(startX, e.clientX);
  const top = Math.min(startY, e.clientY);
  const width = Math.abs(e.clientX - startX);
  const height = Math.abs(e.clientY - startY);
  resetSelection();
  clearBackdrop();

  const dpr = window.devicePixelRatio || 1;

  // Tap on a specific spot: auto-detect text at that coordinate (UIA + OCR fallback)
  if (width < 12 && height < 12) {
    const tapX = originX + Math.round(e.clientX * dpr);
    const tapY = originY + Math.round(e.clientY * dpr);
    await invoke("complete_point_capture", { x: tapX, y: tapY });
    return;
  }

  const physX = originX + Math.round(left * dpr);
  const physY = originY + Math.round(top * dpr);
  const physW = Math.round(width * dpr);
  const physH = Math.round(height * dpr);

  await invoke("complete_region_snip", {
    x: physX,
    y: physY,
    width: physW,
    height: physH,
  });
});

overlay.addEventListener("pointercancel", (e) => {
  if (activePointerId === e.pointerId) {
    void cancel();
  }
});

window.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  void cancel();
});

window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    void cancel();
  }
});

async function loadBackdrop() {
  try {
    const bytes = await invoke<ArrayBuffer>("get_snip_backdrop");
    if (!bytes || bytes.byteLength === 0) {
      clearBackdrop();
      return;
    }
    const blob = new Blob([bytes], { type: "image/jpeg" });
    const nextUrl = URL.createObjectURL(blob);
    if (backdropUrl) {
      URL.revokeObjectURL(backdropUrl);
    }
    backdropUrl = nextUrl;
    backdrop.src = nextUrl;
    backdrop.classList.remove("hidden");
  } catch {
    clearBackdrop();
  }
}

async function init() {
  await listen<SnipStartPayload>("snip-start", ({ payload }) => {
    originX = payload.origin_x;
    originY = payload.origin_y;
    resetSelection();
    if (payload.has_snapshot) {
      void loadBackdrop();
    } else {
      clearBackdrop();
    }
  });
}

void init();
