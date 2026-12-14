import { setIconPath } from "./vendor/webawesome/webawesome.loader.js";

// Icons come from the bundled Font Awesome Free subset, never from the network.
setIconPath("vendor/fontawesome/svgs");

const { invoke } = window.__TAURI__.core;
const { getCurrentWebview } = window.__TAURI__.webview;

const $ = (id) => document.getElementById(id);

const LAYER_LABELS = { shade: "Shading", accent: "Accent", ink: "Ink" };
const ANGLES = [
  { value: "0", glyph: "―", label: "Horizontal" },
  { value: "45", glyph: "╱", label: "Rising diagonal" },
  { value: "90", glyph: "│", label: "Vertical" },
  { value: "135", glyph: "╲", label: "Falling diagonal" },
];
// Values the controls start with (and return to on Reset).
const DEFAULTS = {
  "layer-shade": true,
  "layer-accent": false,
  "layer-ink": true,
  "pixel-mm": "0.6",
  "dither-merge": 2,
  "accent-spacing": "2",
  "accent-angle": "across",
  "lone-pixels": "dash",
  "min-speck": "0",
  "min-stroke-mm": "0",
  join: 1,
  scale: "0",
  "stroke-mm": "0.4",
};

let sourcePath = null;
let result = null;
let pending = null;
let running = false;
// Per-tone shading the user has set, or null to let the converter pick.
let toneOverrides = null;
// Which tone controls are on screen: "<path>|<count>".
let toneKey = "";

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

// ---------------------------------------------------------------- controls

function num(id, fallback, { min = 0, allowZero = true } = {}) {
  const v = Number($(id).value);
  if (!Number.isFinite(v) || v < min || (!allowZero && v === 0)) return fallback;
  return v;
}

function resetControls() {
  for (const [id, value] of Object.entries(DEFAULTS)) {
    const el = $(id);
    if (typeof value === "boolean") el.checked = value;
    else el.value = value;
  }
  toneOverrides = null;
  toneKey = "";
  $("accent").hidden = true;
}

function setEnabled(on) {
  for (const el of document.querySelectorAll("#sidebar .opt, #reset")) el.disabled = !on;
}

function readTones() {
  return [...document.querySelectorAll(".tone-card")].map((card) => ({
    spacing: Math.max(0, Math.round(Number(card.querySelector(".tone-spacing").value) || 0)),
    angle: Number(card.querySelector(".tone-angle").value || 135),
    cross: card.querySelector(".tone-cross").checked,
  }));
}

function readAccentTones() {
  return [...document.querySelectorAll(".accent-tone")].filter((c) => c.checked).map((c) => Number(c.value));
}

function readOptions() {
  const accentOn = $("layer-accent").checked;
  const accentAngle = $("accent-angle").value;
  return {
    pixelMm: num("pixel-mm", 0.6, { allowZero: false }),
    strokeMm: num("stroke-mm", 0.4, { allowZero: false }),
    scale: Math.round(num("scale", 0)),
    tones: toneOverrides,
    ditherMerge: Math.round(num("dither-merge", 2)),
    minSpeck: Math.round(num("min-speck", 0)),
    lonePixels: $("lone-pixels").value || "dash",
    minStrokeMm: num("min-stroke-mm", 0),
    join: num("join", 1),
    ink: $("layer-ink").checked,
    shade: $("layer-shade").checked,
    accent: accentOn
      ? {
          tones: readAccentTones(),
          spacing: Math.max(1, Math.round(num("accent-spacing", 2, { allowZero: false }))),
          angle: accentAngle === "across" ? null : Number(accentAngle),
        }
      : null,
  };
}

// Build one card per mid-tone, and the accent tone checkboxes.
function buildToneControls(midTones) {
  const list = $("tone-list");
  list.replaceChildren();
  const accentGroup = $("accent-tones");
  const keepAccent = new Set(readAccentTones());
  accentGroup.replaceChildren();

  if (!midTones.length) {
    const note = document.createElement("p");
    note.className = "wa-body-s wa-color-text-quiet tone-note";
    note.textContent = "This image has no mid-tones to shade.";
    list.append(note);
  }

  midTones.forEach((tone, i) => {
    const card = document.createElement("div");
    card.className = "tone-card wa-stack wa-gap-xs";

    const head = document.createElement("div");
    head.className = "wa-cluster wa-gap-xs wa-align-items-center";
    const swatch = document.createElement("span");
    swatch.className = "swatch";
    swatch.style.setProperty("--swatch", tone.colour);
    const name = document.createElement("strong");
    name.textContent = `Tone ${tone.level}`;
    const role = document.createElement("span");
    role.className = "wa-body-xs wa-color-text-quiet";
    role.textContent = i === 0 ? "darkest" : i === midTones.length - 1 ? "lightest" : "";
    head.append(swatch, name, role);

    const row = document.createElement("div");
    row.className = "tone-row wa-cluster wa-gap-s wa-align-items-end";
    const spacing = document.createElement("wa-number-input");
    spacing.className = "tone-spacing";
    spacing.setAttribute("label", "Spacing");
    spacing.setAttribute("size", "s");
    spacing.setAttribute("min", "0");
    spacing.setAttribute("max", "12");
    spacing.setAttribute("step", "1");
    spacing.setAttribute("value", String(tone.spacing));
    spacing.setAttribute("without-steppers", "");

    const angle = document.createElement("wa-radio-group");
    angle.className = "tone-angle";
    angle.setAttribute("label", "Angle");
    angle.setAttribute("orientation", "horizontal");
    angle.setAttribute("size", "s");
    angle.setAttribute("value", String(tone.angle));
    for (const a of ANGLES) {
      const radio = document.createElement("wa-radio");
      radio.setAttribute("appearance", "button");
      radio.setAttribute("value", a.value);
      radio.title = a.label;
      radio.setAttribute("aria-label", a.label);
      radio.textContent = a.glyph;
      angle.append(radio);
    }
    row.append(spacing, angle);
    spacing.value = String(tone.spacing);

    const cross = document.createElement("wa-switch");
    cross.className = "tone-cross";
    cross.setAttribute("size", "s");
    if (tone.cross) cross.setAttribute("checked", "");
    cross.textContent = "Crosshatch";

    card.append(head, row, cross);
    list.append(card);

    const box = document.createElement("wa-checkbox");
    box.className = "accent-tone";
    box.value = String(tone.level);
    if (keepAccent.size ? keepAccent.has(tone.level) : i === 0) box.setAttribute("checked", "");
    box.textContent = `Tone ${tone.level}`;
    accentGroup.append(box);
  });
}

// ---------------------------------------------------------------- conversion

function showError(text) {
  $("error-text").textContent = text || "";
  $("error").hidden = !text;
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
  const row = document.createElement("div");
  row.className = "wa-stack wa-gap-3xs";

  const head = document.createElement("div");
  head.className = "wa-split";
  const name = document.createElement("span");
  name.className = "layer-name wa-cluster wa-gap-2xs";
  const swatch = document.createElement("span");
  swatch.className = "swatch";
  swatch.style.setProperty("--swatch", layer.colour);
  name.append(swatch, LAYER_LABELS[layer.name] || layer.name);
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
  const key = `${sourcePath}|${r.midTones.length}`;
  if (key !== toneKey) {
    toneKey = key;
    buildToneControls(r.midTones);
  }
  renderPlot(r.svg);
  $("stage").style.setProperty("--art-ratio", `${r.width} / ${r.height}`);
  $("stat-size").textContent = `${r.widthMm.toFixed(0)} × ${r.heightMm.toFixed(0)} mm`;
  $("stat-art").textContent = `${r.width} × ${r.height} px · ${r.tones} tones`;
  const total = r.layers.reduce((n, l) => n + l.strokes, 0);
  const layers = r.layers.map(layerRow);
  if (!layers.length) {
    const none = document.createElement("span");
    none.className = "layer-detail";
    none.textContent = "All layers are off.";
    layers.push(none);
  }
  $("stat-layers").replaceChildren(...layers);
  $("stat-total").textContent = `${total.toLocaleString()} strokes`;
  $("stats").hidden = false;
  $("save").disabled = total === 0;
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

let timer = null;
function scheduleRefresh() {
  clearTimeout(timer);
  timer = setTimeout(refresh, 150);
}

async function openPath(path) {
  try {
    const src = await invoke("load_source", { path });
    if (src.path !== sourcePath) {
      toneOverrides = null; // a new image may have a different number of tones
      toneKey = "";
    }
    sourcePath = src.path;
    for (const img of document.querySelectorAll(".bitmap")) img.src = src.dataUrl;
    $("file-name").textContent = src.name;
    $("file-name").hidden = false;
    $("empty").hidden = true;
    $("viewer").hidden = false;
    setEnabled(true);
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

$("reset").addEventListener("click", () => {
  resetControls();
  refresh();
});

// Any control in the sidebar: tone cards count as an explicit per-tone choice.
for (const type of ["input", "change"]) {
  $("sidebar").addEventListener(type, (event) => {
    if (!sourcePath) return;
    const t = event.target;
    if (t.closest?.(".tone-card")) toneOverrides = readTones();
    if (t.id === "layer-accent") $("accent").hidden = !t.checked;
    scheduleRefresh();
  });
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
