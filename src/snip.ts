import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface SnipStartPayload {
  origin_x: number;
  origin_y: number;
}

const overlay = document.getElementById("overlay") as HTMLDivElement;
const selection = document.getElementById("selection") as HTMLDivElement;
const dimensions = document.getElementById("dimensions") as HTMLSpanElement;

let originX = 0;
let originY = 0;
let dragging = false;
let startX = 0;
let startY = 0;

function resetSelection() {
  dragging = false;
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
  selection.classList.remove("hidden");
}

async function cancel() {
  resetSelection();
  await invoke("cancel_region_snip");
}

overlay.addEventListener("mousedown", (e) => {
  if (e.button === 2) {
    e.preventDefault();
    void cancel();
    return;
  }
  if (e.button !== 0) return;

  dragging = true;
  startX = e.clientX;
  startY = e.clientY;
  updateBox(startX, startY);
});

window.addEventListener("mousemove", (e) => {
  if (!dragging) return;
  updateBox(e.clientX, e.clientY);
});

window.addEventListener("mouseup", async (e) => {
  if (!dragging || e.button !== 0) return;

  const left = Math.min(startX, e.clientX);
  const top = Math.min(startY, e.clientY);
  const width = Math.abs(e.clientX - startX);
  const height = Math.abs(e.clientY - startY);
  resetSelection();

  if (width < 12 || height < 12) {
    await invoke("cancel_region_snip");
    return;
  }

  const dpr = window.devicePixelRatio || 1;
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

window.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  void cancel();
});

window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    void cancel();
  }
});

async function init() {
  await listen<SnipStartPayload>("snip-start", ({ payload }) => {
    originX = payload.origin_x;
    originY = payload.origin_y;
    resetSelection();
  });
}

void init();
