import { setIconPath } from "./vendor/webawesome/webawesome.loader.js";

// Icons come from the bundled Font Awesome Free subset, never from the network.
setIconPath("vendor/fontawesome/svgs");

const { invoke } = window.__TAURI__.core;
const { getCurrentWebview } = window.__TAURI__.webview;

const $ = (id) => document.getElementById(id);

const LAYER_LABELS = { shade: "Shading", accent: "Accent passes", ink: "Contour" };
// Pen colours offered in the colour pickers (any colour can be typed in too).
const PEN_SWATCHES = "#000000; #3f9aa5; #c2410c; #2563eb; #dc2626; #16a34a; #7c3aed; #ca8a04; #db2777; #6b7280";
const SHADE_PEN = "#3f9aa5";
const ACCENT_PEN = "#c2410c";
const ANGLES = [
  { value: "0", glyph: "―", label: "Horizontal" },
  { value: "45", glyph: "╱", label: "Rising diagonal" },
  { value: "90", glyph: "│", label: "Vertical" },
  { value: "135", glyph: "╲", label: "Falling diagonal" },
];
// Values the controls start with (and return to on Reset).
const DEFAULTS = {
  "layer-ink": true,
  "ink-pen": "#000000",
  "ink-stroke-mm": "0.4",
  "pixel-mm": "0.6",
  "dither-merge": 2,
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
  syncCard($("contour"), $("layer-ink").checked);
}

function setEnabled(on) {
  for (const el of document.querySelectorAll("#sidebar .opt, #reset")) el.disabled = !on;
}

// Show a card's options only while its switch is on.
function syncCard(card, on) {
  card.classList.toggle("card-off", !on);
  card.querySelector(".card-body").hidden = !on;
  const accent = card.querySelector(".tone-accent");
  if (accent) card.querySelector(".accent-body").hidden = !accent.checked;
}

function readTones() {
  return [...document.querySelectorAll(".tone-card")].map((card) => ({
    spacing: card.querySelector(".tone-on").checked
      ? Math.max(0, Math.round(Number(card.querySelector(".tone-spacing").value) || 0))
      : 0,
    angle: Number(card.querySelector(".tone-angle").value || 135),
    cross: card.querySelector(".tone-cross").checked,
    pen: card.querySelector(".tone-pen").value || SHADE_PEN,
  }));
}

// Accent passes of the tones that are on and have one.
function readAccent() {
  return [...document.querySelectorAll(".tone-card")]
    .filter((card) => card.querySelector(".tone-on").checked && card.querySelector(".tone-accent").checked)
    .map((card) => {
      const angle = card.querySelector(".accent-angle").value;
      return {
        tone: Number(card.dataset.level),
        spacing: Math.max(1, Math.round(Number(card.querySelector(".accent-spacing").value) || 2)),
        angle: angle === "across" || !angle ? null : Number(angle),
        pen: card.querySelector(".accent-pen").value || ACCENT_PEN,
      };
    });
}

function readOptions() {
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
    inkPen: $("ink-pen").value || "#000000",
    inkStrokeMm: num("ink-stroke-mm", 0.4, { allowZero: false }),
    shade: toneOverrides ? toneOverrides.some((t) => t.spacing > 0) : true,
    accent: readAccent(),
  };
}

function el(tag, attrs = {}, text = "") {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === true) node.setAttribute(k, "");
    else if (v !== false && v != null) node.setAttribute(k, v);
  }
  if (text) node.textContent = text;
  return node;
}

function penPicker(cls, label, value) {
  const picker = el("wa-color-picker", {
    class: `pen ${cls}`, size: "s", label, swatches: PEN_SWATCHES, "without-format-toggle": true,
  });
  picker.setAttribute("value", value);
  return picker;
}

function angleButtons(cls, value, extra = []) {
  const group = el("wa-radio-group", { class: cls, label: "Angle", orientation: "horizontal", size: "s", value });
  for (const a of [...extra, ...ANGLES]) {
    group.append(el("wa-radio", { appearance: "button", value: a.value, title: a.label, "aria-label": a.label }, a.glyph));
  }
  return group;
}

function numberInput(cls, label, value, min) {
  const input = el("wa-number-input", {
    class: cls, label, size: "s", min, max: "12", step: "1", "without-steppers": true,
  });
  input.setAttribute("value", String(value));
  return input;
}

// One card per mid-tone: on/off, shading, crosshatch, and an optional accent pass.
function buildToneControls(midTones) {
  const list = $("tone-list");
  list.replaceChildren();

  if (!midTones.length) {
    list.append(el("p", { class: "wa-body-s wa-color-text-quiet" }, "This image has no mid-tones to shade."));
  }

  midTones.forEach((tone, i) => {
    const card = el("section", { class: "tone-card wa-stack wa-gap-s" });
    card.dataset.level = String(tone.level);

    const head = el("div", { class: "card-head wa-split" });
    const title = el("span", { class: "wa-cluster wa-gap-xs wa-align-items-center" });
    const swatch = el("span", { class: "swatch" });
    swatch.style.setProperty("--swatch", tone.colour);
    const role = i === 0 ? "darkest" : i === midTones.length - 1 ? "lightest" : "";
    title.append(swatch, el("strong", {}, `Tone ${tone.level}`), el("span", { class: "wa-body-xs wa-color-text-quiet" }, role));
    const on = el("wa-switch", { class: "tone-on", size: "s", checked: tone.spacing > 0, "aria-label": `Shade tone ${tone.level}` });
    const controls = el("span", { class: "wa-cluster wa-gap-s wa-align-items-center" });
    controls.append(penPicker("tone-pen", `Tone ${tone.level} pen colour`, tone.pen || SHADE_PEN), on);
    head.append(title, controls);

    const body = el("div", { class: "card-body wa-stack wa-gap-s" });
    const row = el("div", { class: "tone-row wa-cluster wa-gap-s wa-align-items-end" });
    const spacing = numberInput("tone-spacing", "Spacing", tone.spacing || 2, "1");
    const angle = angleButtons("tone-angle", String(tone.angle));
    row.append(spacing, angle);
    spacing.value = String(tone.spacing || 2);

    const cross = el("wa-switch", { class: "tone-cross", size: "s", checked: tone.cross }, "Crosshatch");
    const accentHead = el("div", { class: "wa-split wa-align-items-center" });
    const accent = el("wa-switch", { class: "tone-accent", size: "s" }, "Accent pass");
    const accentPen = penPicker("accent-pen", `Tone ${tone.level} accent pen colour`, ACCENT_PEN);
    accentHead.append(accent, accentPen);
    const accentHint = el("span", { class: "wa-body-xs wa-color-text-quiet" },
      "Extra hatching in its own layer, for a darker or second-colour pen.");

    const accentBody = el("div", { class: "accent-body tone-row wa-cluster wa-gap-s wa-align-items-end" });
    const accentSpacing = numberInput("accent-spacing", "Spacing", 2, "1");
    const accentAngle = angleButtons("accent-angle", "across", [
      { value: "across", glyph: "⊥", label: "Across the tone's hatching" },
    ]);
    accentBody.append(accentSpacing, accentAngle);
    accentSpacing.value = "2";

    body.append(row, cross, accentHead, accentHint, accentBody);
    card.append(head, body);
    list.append(card);
    syncCard(card, tone.spacing > 0);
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
  name.append(swatch, LAYER_LABELS[layer.name.split("-")[0]] || layer.name);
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
  $("ink-swatch").style.setProperty("--swatch", r.palette[0]);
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
    const card = t.closest?.(".tone-card");
    if (card) {
      syncCard(card, card.querySelector(".tone-on").checked);
      toneOverrides = readTones();
    }
    if (t.id === "layer-ink") syncCard($("contour"), t.checked);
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
