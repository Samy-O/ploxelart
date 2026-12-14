import { setIconPath } from "./vendor/webawesome/webawesome.loader.js";

// Icons come from the bundled Font Awesome Free subset, never from the network.
setIconPath("vendor/fontawesome/svgs");

const { invoke } = window.__TAURI__.core;
const { getCurrentWebview } = window.__TAURI__.webview;

const $ = (id) => document.getElementById(id);
const controls = {
  pixelMm: $("pixel-mm"),
  hatch: $("hatch"),
  mergeDither: $("merge-dither"),
  scale: $("scale"),
  strokeMm: $("stroke-mm"),
};
const LAYER_INFO = {
  shade: { colour: "#3f9aa5", icon: "layer-group", label: "Shading" },
  ink: { colour: "#000000", icon: "pen-nib", label: "Ink" },
};

let sourcePath = null;
let result = null;
let pending = null;
let running = false;

// ---------------------------------------------------------------- theme

const THEME_KEY = "gb-cities-theme";

function applyTheme(dark) {
  document.documentElement.classList.toggle("wa-dark", dark);
  document.documentElement.classList.toggle("wa-light", !dark);
  const icon = $("theme").querySelector("wa-icon");
  icon.name = dark ? "sun" : "moon";
  icon.label = dark ? "Switch to light mode" : "Switch to dark mode";
}

const savedTheme = localStorage.getItem(THEME_KEY);
applyTheme(savedTheme ? savedTheme === "dark" : matchMedia("(prefers-color-scheme: dark)").matches);
$("theme").addEventListener("click", () => {
  const dark = !document.documentElement.classList.contains("wa-dark");
  localStorage.setItem(THEME_KEY, dark ? "dark" : "light");
  applyTheme(dark);
});

// ---------------------------------------------------------------- conversion

function showError(text) {
  $("error-text").textContent = text || "";
  $("error").hidden = !text;
}

function readOptions() {
  const num = (el, fallback) => {
    const v = Number(el.value);
    return Number.isFinite(v) && v > 0 ? v : fallback;
  };
  return {
    pixelMm: num(controls.pixelMm, 0.6),
    strokeMm: num(controls.strokeMm, 0.4),
    hatch: controls.hatch.value || "",
    scale: Math.max(0, Math.round(Number(controls.scale.value) || 0)),
    keepDither: !controls.mergeDither.checked,
  };
}

const metres = (mm) => `${(mm / 1000).toFixed(1)} m`;

function renderPlot(svgText) {
  // Fit the SVG to its box: keep the viewBox, drop the fixed millimetre size.
  const doc = new DOMParser().parseFromString(svgText, "image/svg+xml");
  const svg = doc.documentElement;
  svg.removeAttribute("width");
  svg.removeAttribute("height");
  for (const box of document.querySelectorAll(".plot")) {
    box.replaceChildren(document.importNode(svg, true));
  }
}

function layerRow(layer) {
  const info = LAYER_INFO[layer.name] || { colour: "#000000", icon: "pen-nib", label: layer.name };
  const row = document.createElement("div");
  row.className = "wa-stack wa-gap-3xs";

  const head = document.createElement("div");
  head.className = "wa-split";
  const name = document.createElement("span");
  name.className = "layer-name wa-cluster wa-gap-2xs";
  const swatch = document.createElement("span");
  swatch.className = "swatch";
  swatch.style.setProperty("--swatch", info.colour);
  name.append(swatch, info.label);
  const strokes = document.createElement("strong");
  strokes.textContent = `${layer.strokes.toLocaleString()} strokes`;
  head.append(name, strokes);

  const detail = document.createElement("span");
  detail.className = "layer-detail";
  detail.textContent = `${metres(layer.drawnMm)} drawn · ${metres(layer.penUpMm)} pen-up travel`;
  row.append(head, detail);
  return row;
}

function showResult(r) {
  result = r;
  renderPlot(r.svg);
  $("stage").style.setProperty("--art-ratio", `${r.width} / ${r.height}`);
  $("stat-size").textContent = `${r.widthMm.toFixed(0)} × ${r.heightMm.toFixed(0)} mm`;
  $("stat-art").textContent = `${r.width} × ${r.height} px · ${r.tones} tones`;
  $("stat-layers").replaceChildren(...r.layers.map(layerRow));
  if (!controls.hatch.value) controls.hatch.placeholder = r.hatch.length ? `auto (${r.hatch.join(",")})` : "no mid-tones";
  $("stats").hidden = false;
  $("save").disabled = false;
}

// One conversion at a time; if options change meanwhile, run again with the latest.
async function refresh() {
  if (!sourcePath) return;
  pending = readOptions();
  if (running) return;
  running = true;
  $("busy").hidden = false;
  while (pending) {
    const options = pending;
    pending = null;
    try {
      showResult(await invoke("convert_image", { path: sourcePath, options }));
      showError("");
    } catch (err) {
      showError(String(err));
    }
  }
  $("busy").hidden = true;
  running = false;
}

async function openPath(path) {
  try {
    const src = await invoke("load_source", { path });
    sourcePath = src.path;
    for (const img of document.querySelectorAll(".bitmap")) img.src = src.dataUrl;
    $("file-name").textContent = src.name;
    $("file-name").hidden = false;
    $("empty").hidden = true;
    $("viewer").hidden = false;
    for (const el of Object.values(controls)) el.disabled = false;
    controls.hatch.value = "";
    await refresh();
  } catch (err) {
    showError(String(err));
  }
}

async function pickAndOpen() {
  const path = await invoke("pick_image");
  if (path) openPath(path);
}

// ---------------------------------------------------------------- wiring

$("open").addEventListener("click", pickAndOpen);
$("open-empty").addEventListener("click", pickAndOpen);

$("save").addEventListener("click", async () => {
  if (!result) return;
  const base = ($("file-name").textContent || "drawing").replace(/\.[^.]+$/, "");
  try {
    const saved = await invoke("save_svg", { svg: result.svg, suggestedName: `${base}.svg` });
    if (saved) showError("");
  } catch (err) {
    showError(String(err));
  }
});

let timer = null;
for (const el of Object.values(controls)) {
  for (const type of ["input", "change"]) {
    el.addEventListener(type, () => {
      clearTimeout(timer);
      timer = setTimeout(refresh, 150);
    });
  }
}

$("view").addEventListener("change", (event) => {
  const view = event.target.value;
  $("compare").hidden = view !== "compare";
  $("bitmap-only").hidden = view !== "bitmap";
  $("plot-only").hidden = view !== "plot";
});

getCurrentWebview().onDragDropEvent((event) => {
  const { type } = event.payload;
  document.body.classList.toggle("dragging", type === "enter" || type === "over");
  if (type === "drop" && event.payload.paths.length) openPath(event.payload.paths[0]);
});
