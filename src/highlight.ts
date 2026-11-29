import { listen } from "@tauri-apps/api/event";
import type { CaptureSource } from "./types";

const frame = document.getElementById("frame") as HTMLDivElement;

async function init() {
  await listen<{ source: CaptureSource }>("highlight-flash", ({ payload }) => {
    frame.classList.remove("flash", "is-ocr", "is-selection");
    if (payload.source === "ocr") {
      frame.classList.add("is-ocr");
    } else if (payload.source === "selection") {
      frame.classList.add("is-selection");
    }
    // Force reflow so rapid consecutive flashes restart cleanly
    void frame.offsetWidth;
    frame.classList.add("flash");
  });
}

void init();
