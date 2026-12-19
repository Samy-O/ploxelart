import { setIconPath } from "./vendor/webawesome/webawesome.loader.js";

// Icons come from the bundled Font Awesome Free subset, never from the network.
setIconPath("vendor/fontawesome/svgs");

import init, { Picture } from "./pkg/ploxelart_web.js";

// The converter, compiled to WebAssembly. Everything runs in the browser:
// images are never uploaded anywhere.
const ready = init();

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
  simplify: "light",
  "speck-ink": false,
  "layer-ink": true,
  "ink-pen": "#000000",
  "ink-stroke-mm": "0.4",
  "pixel-mm": "0.6",
  "dither-merge": 2,
  scale: "0",
  "stroke-mm": "0.4",
};

// Simplify presets: the settings each one sets. They can be changed afterwards.
const SIMPLIFY = {
  off: {
    hint: "Keeps every pixel. The most strokes.",
    set: { bridge: 0, "under-ink": false, "dither-all": false, "min-speck": "0", "min-stroke-mm": "0", join: 1, "lone-pixels": "dash" },
  },
  light: {
    hint: "Hatch lines run across tiny gaps and under the contour. Looks almost the same.",
    set: { bridge: 2, "under-ink": true, "dither-all": false, "min-speck": "0", "min-stroke-mm": "0", join: 1, "lone-pixels": "dash" },
  },
  medium: {
    hint: "Also turns checkerboards into flat areas and drops short strokes. Good for large maps.",
    set: { bridge: 2, "under-ink": true, "dither-all": true, "min-speck": "0", "min-stroke-mm": "2", join: 2, "lone-pixels": "diagonal" },
  },
  strong: {
    hint: "The fewest strokes. Small patterns such as paving disappear.",
    set: { bridge: 3, "under-ink": true, "dither-all": true, "min-speck": "6", "min-stroke-mm": "3", join: 2, "lone-pixels": "diagonal" },
  },
};

// A Game Boy screen, in pixels, and the size of its tiles.
const SCREEN = { width: 160, height: 144 };
const TILE = 8;
// Below this many image pixels per art pixel, recovered art may have mistakes.
const GOOD_SCALE = 3;

// The open image: its name, the converter's picture of it, and the scale
// setting its art pixels were read with.
let source = null;
// Top-left corner of the Game Boy frame, in art pixels.
let frame = { x: 0, y: 0 };
let result = null;
let pending = null;
let running = false;
// Per-tone shading the user has set, or null to let the converter pick.
let toneOverrides = null;
// Which tone controls are on screen: "<path>|<count>".
let toneKey = "";

// ---------------------------------------------------------------- theme

const THEME_KEY = "ploxelart-theme";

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
  setControls(DEFAULTS);
  applySimplify();
  toneOverrides = null;
  toneKey = "";
  syncCard($("contour"), $("layer-ink").checked);
}

const simplifyLevel = () => ($("simplify").value in SIMPLIFY ? $("simplify").value : "light");

function setControls(values) {
  for (const [id, value] of Object.entries(values)) {
    const el = $(id);
    if (typeof value === "boolean") el.checked = value;
    else el.value = value;
  }
}

function applySimplify() {
  setControls(SIMPLIFY[simplifyLevel()].set);
  showSimplifyHint();
}

// Say so when a setting no longer matches the chosen preset.
function showSimplifyHint() {
  const { hint, set } = SIMPLIFY[simplifyLevel()];
  const same = Object.entries(set).every(([id, value]) =>
    typeof value === "boolean" ? $(id).checked === value
      : typeof value === "number" || $(id).localName === "wa-number-input" ? Number($(id).value) === Number(value)
        : $(id).value === value);
  $("simplify-hint").textContent = same ? hint : "Adjusted: some settings differ from this preset. Choose a preset to set them again.";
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

// A colour picker's value as #rrggbb, or `fallback` if it holds anything else
// (such as a value the browser restored into the wrong control on reload).
function penValue(picker, fallback) {
  const v = String(picker?.value || "").trim();
  if (/^#[0-9a-f]{6}$/i.test(v)) return v;
  if (/^#[0-9a-f]{3}$/i.test(v)) return "#" + [...v.slice(1)].map((c) => c + c).join("");
  return fallback;
}

function readTones() {
  return [...document.querySelectorAll(".tone-card")].map((card) => ({
    spacing: card.querySelector(".tone-on").checked
      ? Math.max(0, Math.round(Number(card.querySelector(".tone-spacing").value) || 0))
      : 0,
    angle: Number(card.querySelector(".tone-angle").value || 135),
    cross: card.querySelector(".tone-cross").checked,
    pen: penValue(card.querySelector(".tone-pen"), SHADE_PEN),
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
        pen: penValue(card.querySelector(".accent-pen"), ACCENT_PEN),
      };
    });
}

function readOptions() {
  return {
    pixelMm: num("pixel-mm", 0.6, { allowZero: false }),
    strokeMm: num("stroke-mm", 0.4, { allowZero: false }),
    tones: toneOverrides,
    bridge: Math.round(num("bridge", 2)),
    underInk: $("under-ink").checked,
    ditherAll: $("dither-all").checked,
    speckInk: $("speck-ink").checked,
    ditherMerge: Math.round(num("dither-merge", 2)),
    minSpeck: Math.round(num("min-speck", 0)),
    lonePixels: $("lone-pixels").value || "dash",
    minStrokeMm: num("min-stroke-mm", 0),
    join: num("join", 1),
    ink: $("layer-ink").checked,
    inkPen: penValue($("ink-pen"), "#000000"),
    inkStrokeMm: num("ink-stroke-mm", 0.4, { allowZero: false }),
    shade: toneOverrides ? toneOverrides.some((t) => t.spacing > 0) : true,
    accent: readAccent(),
    crop: frameOn() ? { ...frame, ...frameSize() } : null,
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
    head.append(title, on);

    const body = el("div", { class: "card-body wa-stack wa-gap-s" });
    const row = el("div", { class: "tone-row wa-cluster wa-gap-xs wa-align-items-end" });
    const spacing = numberInput("tone-spacing", "Spacing", tone.spacing || 2, "1");
    const angle = angleButtons("tone-angle", String(tone.angle));
    row.append(spacing, angle, penPicker("tone-pen", "Pen", tone.pen || SHADE_PEN));
    spacing.value = String(tone.spacing || 2);

    const cross = el("wa-switch", { class: "tone-cross", size: "s", checked: tone.cross }, "Crosshatch");
    const accent = el("wa-switch", { class: "tone-accent", size: "s" }, "Accent pass");
    const accentHint = el("span", { class: "wa-body-xs wa-color-text-quiet" },
      "Extra hatching in its own layer, for a darker or second-colour pen.");

    const accentBody = el("div", { class: "accent-body tone-row wa-cluster wa-gap-xs wa-align-items-end" });
    const accentSpacing = numberInput("accent-spacing", "Spacing", 2, "1");
    const accentAngle = angleButtons("accent-angle", "across", [
      { value: "across", glyph: "⊥", label: "Across the tone's hatching" },
    ]);
    accentBody.append(accentSpacing, accentAngle, penPicker("accent-pen", "Pen", ACCENT_PEN));
    accentSpacing.value = "2";

    body.append(row, cross, accent, accentHint, accentBody);
    card.append(head, body);
    list.append(card);
    syncCard(card, tone.spacing > 0);
  });
}

// ---------------------------------------------------------------- Game Boy frame

const frameOn = () => $("frame-on").checked;

// Size of the frame in art pixels: 1 to 4 Game Boy screens each way.
const frameSize = () => ({
  width: SCREEN.width * Number($("frame-across").value || 1),
  height: SCREEN.height * Number($("frame-down").value || 1),
});

// Offer only the sizes that fit in the image, and fall back to the largest.
function limitScreens(id, available) {
  const group = $(id);
  for (const radio of group.querySelectorAll("wa-radio")) radio.disabled = Number(radio.value) > available;
  if (Number(group.value) > available) group.value = String(Math.max(1, available));
}

function frameHint() {
  const { width, height } = source;
  if ($("frame-on").disabled) {
    return `Needs at least 160 × 144 pixels of art. This image has ${width} × ${height}.`;
  }
  if (!frameOn()) return "Draw only part of the image, in Game Boy screens of 160 × 144 pixels.";
  const size = frameSize();
  return `${size.width} × ${size.height} of the image's ${width} × ${height} pixels. Drag the frame to choose the part.`;
}
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

// Nearest allowed position: inside the art, and on the tile grid when snapping.
function snapTo(v, max, offset) {
  const pos = clamp(Math.round(v), 0, max);
  if (!$("frame-snap").checked || max < offset) return pos;
  const tiles = clamp(Math.round((pos - offset) / TILE), 0, Math.floor((max - offset) / TILE));
  return offset + tiles * TILE;
}

function moveFrame(x, y) {
  const { width, height, tiles } = source;
  const size = frameSize();
  frame = {
    x: snapTo(x, width - size.width, tiles[0]),
    y: snapTo(y, height - size.height, tiles[1]),
  };
  Object.assign($("frame").style, {
    left: `${(frame.x / width) * 100}%`,
    top: `${(frame.y / height) * 100}%`,
    width: `${(size.width / width) * 100}%`,
    height: `${(size.height / height) * 100}%`,
  });
}

// Fill the bitmap views with the part of the art that is drawn.
async function showBitmap() {
  const { canvas } = source;
  const { x, y } = frameOn() ? frame : { x: 0, y: 0 };
  const { width, height } = frameOn() ? frameSize() : canvas;
  const part = Object.assign(document.createElement("canvas"), { width, height });
  part.getContext("2d").drawImage(canvas, -x, -y);
  const blob = await new Promise((done) => part.toBlob(done, "image/png"));
  if (!source || source.canvas !== canvas) return;
  if (source.url) URL.revokeObjectURL(source.url);
  source.url = URL.createObjectURL(blob);
  for (const img of document.querySelectorAll(".bitmap")) img.src = source.url;
}

function showView(view) {
  $("view").value = view;
  $("compare").hidden = view !== "compare";
  $("bitmap-only").hidden = view !== "bitmap";
  $("plot-only").hidden = view !== "plot";
  $("framing").hidden = view !== "frame";
  if (!source) return;
  const { width, height } = frameOn() && view !== "frame" ? frameSize() : source;
  $("stage").style.setProperty("--art-ratio", `${width} / ${height}`);
}

// Match the page to the frame switch.
function syncFrame() {
  const on = frameOn();
  syncCard($("camera"), on);
  $("frame-hint").textContent = frameHint();
  $("view-frame").hidden = !on;
  if (on) moveFrame(frame.x, frame.y);
  if (on) showView("frame");
  else showView($("view").value === "frame" ? "compare" : $("view").value);
  showBitmap();
}

// Read the art pixels at the scale setting; tells the frame about a new size.
function readPicture(scale) {
  const { picture } = source;
  if (source.scale !== null) picture.setScale(scale);
  // The number of tones may change: start again from the defaults.
  toneOverrides = null;
  toneKey = "";
  $("tone-list").replaceChildren();
  const { width, height } = picture;
  const canvas = $("art");
  Object.assign(canvas, { width, height });
  canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(picture.rgba()), width, height), 0, 0);
  Object.assign(source, { scale, width, height, canvas, tiles: picture.tileOffset() });

  const fits = width >= SCREEN.width && height >= SCREEN.height;
  $("frame-on").disabled = !fits;
  if (!fits) $("frame-on").checked = false;
  limitScreens("frame-across", Math.floor(width / SCREEN.width));
  limitScreens("frame-down", Math.floor(height / SCREEN.height));
  const size = frameSize();
  frame = { x: (width - size.width) / 2, y: (height - size.height) / 2 };
  rememberMiddle();
  showNotice(captureAdvice(picture));
  syncFrame();
}

function captureAdvice({ recovered, scale, manyColours }) {
  const zoom = `zoom in until each pixel of the art covers at least ${GOOD_SCALE} pixels of your screen, then take it again.`;
  if (recovered && scale < GOOD_SCALE - 0.05) {
    return `Each pixel of the art covers only ${scale.toFixed(2)} pixels here, so some may be wrong. For a better screenshot, ${zoom}`;
  }
  if (!recovered && manyColours) {
    return `This image has many colours, so they are grouped by brightness. If it is a screenshot of pixel art, ${zoom}`;
  }
  return "";
}

function showNotice(text) {
  $("notice-text").textContent = text;
  $("notice").hidden = !text;
}

// Keep the middle of the frame in place when its size changes.
function resizeFrame() {
  if (!source) return;
  const { width, height } = frameSize();
  const middle = source.frameMiddle;
  moveFrame(middle.x - width / 2, middle.y - height / 2);
  $("frame-hint").textContent = frameHint();
  showView("frame");
  showBitmap();
}

function artPoint(event) {
  const box = $("framing").getBoundingClientRect();
  return {
    x: ((event.clientX - box.left) / box.width) * source.width,
    y: ((event.clientY - box.top) / box.height) * source.height,
  };
}

// Where the pointer holds the frame, in art pixels, while dragging.
let grip = null;

$("framing").addEventListener("pointerdown", (event) => {
  if (!source || event.button !== 0) return;
  const p = artPoint(event);
  const inside = event.target === $("frame");
  grip = inside
    ? { x: p.x - frame.x, y: p.y - frame.y }
    : { x: frameSize().width / 2, y: frameSize().height / 2 };
  $("framing").setPointerCapture(event.pointerId);
  if (!inside) moveFrame(p.x - grip.x, p.y - grip.y);
});
$("framing").addEventListener("pointermove", (event) => {
  if (!grip) return;
  const p = artPoint(event);
  moveFrame(p.x - grip.x, p.y - grip.y);
});
for (const type of ["pointerup", "pointercancel"]) {
  $("framing").addEventListener(type, () => {
    if (!grip) return;
    grip = null;
    frameMoved();
  });
}
$("frame").addEventListener("keydown", (event) => {
  const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
  if (!step) return;
  event.preventDefault();
  const by = $("frame-snap").checked ? TILE : 1;
  moveFrame(frame.x + step[0] * by, frame.y + step[1] * by);
  frameMoved();
});

function rememberMiddle() {
  const { width, height } = frameSize();
  source.frameMiddle = { x: frame.x + width / 2, y: frame.y + height / 2 };
}

function frameMoved() {
  rememberMiddle();
  showBitmap();
  scheduleRefresh();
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

function scaleNote({ scale, recovered }) {
  if (recovered) return ` · resized ${scale.toFixed(2)}×, recovered`;
  return scale > 1 ? ` · ${scale}× upscale` : "";
}

function showResult(r) {
  result = r;
  const key = `${source.id}|${r.midTones.length}`;
  if (key !== toneKey) {
    toneKey = key;
    buildToneControls(r.midTones);
  }
  $("ink-swatch").style.setProperty("--swatch", r.palette[0]);
  renderPlot(r.svg);
  $("stat-size").textContent = `${r.widthMm.toFixed(0)} × ${r.heightMm.toFixed(0)} mm`;
  $("stat-image").textContent = source.imageSize + scaleNote(source.picture);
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
  if (!source) return;
  pending = true;
  if (running) return;
  running = true;
  $("busy").hidden = false;
  while (pending) {
    pending = null;
    try {
      await ready;
      // Let the spinner show before the (synchronous) conversion runs.
      await new Promise((r) => setTimeout(r, 16));
      const scale = Math.round(num("scale", 0));
      if (scale !== source.scale) readPicture(scale);
      const options = readOptions();
      const converted = source.picture.convert(options);
      // Kept to name the accent layers when saving.
      converted.accent = options.accent;
      showResult(converted);
      showError("");
    } catch (err) {
      showError(err?.message || String(err));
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

const IMAGE_TYPES = /\.(png|gif|bmp|jpe?g|webp)$/i;
let opened = 0;

async function openFile(file) {
  if (!file) return;
  if (!IMAGE_TYPES.test(file.name) && !file.type.startsWith("image/")) {
    showError(`${file.name} is not a supported image (PNG, GIF, BMP, JPEG or WebP).`);
    return;
  }
  let picture;
  const scale = Math.round(num("scale", 0));
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    await ready;
    picture = new Picture(bytes, scale);
  } catch (err) {
    showError(err?.message || String(err));
    return;
  }
  if (source) {
    URL.revokeObjectURL(source.url);
    source.picture.free();
  }
  source = {
    id: ++opened, name: file.name, picture, scale: null, url: null,
    imageSize: `${picture.imageWidth} × ${picture.imageHeight} px`,
  };
  readPicture(scale);
  $("file-name").textContent = file.name;
  $("file-name").hidden = false;
  $("empty").hidden = true;
  $("viewer").hidden = false;
  setEnabled(true);
  await refresh();
}

function pickAndOpen() {
  $("file-input").value = "";
  $("file-input").click();
}

// ---------------------------------------------------------------- saving

const INKSCAPE_NS = "http://www.inkscape.org/namespaces/inkscape";
const SAVE_MODE_KEY = "ploxelart-save-mode";
const SAVE_STAMP_KEY = "ploxelart-save-stamp";

// The open file's name, without extension, and the frame's corner if framed.
function defaultBase() {
  return (source?.name || "drawing").replace(/\.[^.]+$/, "") + (frameOn() ? `-${frame.x}-${frame.y}` : "");
}

// Local time as 20261219-103412.
function timestamp(d = new Date()) {
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

// Safe in file names on every system.
function cleanName(name) {
  return name.replace(/[\\/:*?"<>|\x00-\x1f]+/g, "-").replace(/^[\s.-]+|[\s.-]+$/g, "") || "drawing";
}

const tones = (levels) => levels.map((l) => String(l).padStart(2, "0")).join("-");

// Names for the converter's layers, in order: outline, tone-01, accent-tone-02...
// Tones that share a pen are drawn in one layer, named after all of them (tone-01-03).
function layerLabels(r) {
  const labels = r.layers.map((layer) => {
    const [kind, pen] = layer.name.split("-");
    const samePen = (p) => !pen || p.toLowerCase() === layer.colour.toLowerCase();
    if (kind === "ink") return "outline";
    if (kind === "shade") {
      const levels = r.midTones.filter((t) => t.spacing > 0 && samePen(t.pen)).map((t) => t.level);
      return levels.length ? `tone-${tones(levels)}` : "tones";
    }
    if (kind === "accent") {
      const levels = (r.accent || []).filter((a) => samePen(a.pen)).map((a) => a.tone);
      return levels.length ? `accent-tone-${tones(levels)}` : "accent";
    }
    return layer.name;
  });
  // Never two files with the same name.
  return labels.map((l, i) => (labels.indexOf(l) === i ? l : `${l}-${i + 1}`));
}

// The SVG with every layer labelled for Inkscape and plotter software, and
// with only the layer at `keep` if given.
function exportSvg(svgText, labels, keep = null) {
  const doc = new DOMParser().parseFromString(svgText, "image/svg+xml");
  const groups = [...doc.documentElement.children].filter((g) => g.getAttributeNS(INKSCAPE_NS, "groupmode") === "layer");
  groups.forEach((g, i) => {
    if (keep !== null && i !== keep) {
      // Drop the line break after it too.
      if (g.nextSibling?.nodeType === Node.TEXT_NODE) g.nextSibling.remove();
      g.remove();
    } else {
      g.setAttributeNS(INKSCAPE_NS, "inkscape:label", labels[i]);
    }
  });
  return `<?xml version="1.0" encoding="utf-8"?>\n${new XMLSerializer().serializeToString(doc.documentElement)}\n`;
}

// What the dialog's settings save: [file name, contents].
function saveFiles(stamp) {
  const base = cleanName($("save-name").value) + ($("save-stamp").checked ? `_${stamp}` : "");
  const labels = layerLabels(result);
  if ($("save-mode").value !== "split") return { name: `${base}.svg`, files: [[`${base}.svg`, exportSvg(result.svg, labels)]] };
  const files = result.layers
    .map((layer, i) => [layer, i])
    .filter(([layer]) => layer.strokes > 0)
    .map(([, i]) => [`${base}_${labels[i]}.svg`, exportSvg(result.svg, labels, i)]);
  return { name: `${base}.zip`, files };
}

function showSavePreview() {
  if (!result) return;
  const { name, files } = saveFiles(timestamp());
  $("save-preview").textContent = files.length === 1 && name === files[0][0]
    ? name
    : `${name}\n${files.map(([f]) => `  ${f}`).join("\n")}`;
}

function openSaveDialog() {
  if (!result) return;
  // Keep a name typed for this file; otherwise start from the file's name.
  if (source.saveName == null) $("save-name").value = defaultBase();
  else $("save-name").value = source.saveName;
  $("save-mode").value = localStorage.getItem(SAVE_MODE_KEY) || "group";
  $("save-stamp").checked = localStorage.getItem(SAVE_STAMP_KEY) === "on";
  showSavePreview();
  $("save-dialog").open = true;
}

function confirmSave() {
  if (!result) return;
  source.saveName = $("save-name").value;
  localStorage.setItem(SAVE_MODE_KEY, $("save-mode").value);
  localStorage.setItem(SAVE_STAMP_KEY, $("save-stamp").checked ? "on" : "off");
  const { name, files } = saveFiles(timestamp());
  const blob = name.endsWith(".zip")
    ? zip(files)
    : new Blob([files[0][1]], { type: "image/svg+xml" });
  download(blob, name);
  $("save-dialog").open = false;
}

// ZIP archive, stored without compression (SVG files plot the same either way).
const CRC_TABLE = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(bytes) {
  let c = 0xffffffff;
  for (const b of bytes) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function zip(files, date = new Date()) {
  const enc = new TextEncoder();
  const time = (date.getHours() << 11) | (date.getMinutes() << 5) | (date.getSeconds() >> 1);
  const day = ((date.getFullYear() - 1980) << 9) | ((date.getMonth() + 1) << 5) | date.getDate();
  const parts = [];
  const central = [];
  let offset = 0;
  for (const [name, text] of files) {
    const nameBytes = enc.encode(name);
    const data = enc.encode(text);
    const crc = crc32(data);
    // Shared by the local header (from its version field) and the central one.
    const common = (v, at) => {
      v.setUint16(at, 20, true); // version needed
      v.setUint16(at + 2, 0x0800, true); // UTF-8 names
      v.setUint16(at + 4, 0, true); // stored
      v.setUint16(at + 6, time, true);
      v.setUint16(at + 8, day, true);
      v.setUint32(at + 10, crc, true);
      v.setUint32(at + 14, data.length, true);
      v.setUint32(at + 18, data.length, true);
      v.setUint16(at + 22, nameBytes.length, true);
    };
    const local = new DataView(new ArrayBuffer(30));
    local.setUint32(0, 0x04034b50, true);
    common(local, 4);
    parts.push(local, nameBytes, data);

    const entry = new DataView(new ArrayBuffer(46));
    entry.setUint32(0, 0x02014b50, true);
    entry.setUint16(4, 20, true); // made by
    common(entry, 6);
    entry.setUint32(42, offset, true);
    central.push(entry, nameBytes);
    offset += 30 + nameBytes.length + data.length;
  }
  const size = central.reduce((n, p) => n + p.byteLength, 0);
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0, 0x06054b50, true);
  end.setUint16(8, files.length, true);
  end.setUint16(10, files.length, true);
  end.setUint32(12, size, true);
  end.setUint32(16, offset, true);
  return new Blob([...parts, ...central, end], { type: "application/zip" });
}

// The framed part, one pixel per art pixel.
function savePhoto() {
  const part = Object.assign(document.createElement("canvas"), frameSize());
  part.getContext("2d").drawImage(source.canvas, -frame.x, -frame.y);
  part.toBlob((blob) => download(blob, `${defaultBase()}.png`), "image/png");
}

function download(blob, fileName) {
  const url = URL.createObjectURL(blob);
  const link = Object.assign(document.createElement("a"), { href: url, download: fileName });
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

// ---------------------------------------------------------------- wiring

$("open").addEventListener("click", pickAndOpen);
$("open-empty").addEventListener("click", pickAndOpen);
$("open-sample").addEventListener("click", async () => {
  try {
    const response = await fetch("sample_town.png");
    if (!response.ok) throw new Error(`the sample could not be loaded (${response.status})`);
    await openFile(new File([await response.blob()], "sample_town.png", { type: "image/png" }));
  } catch (err) {
    showError(err?.message || String(err));
  }
});

$("file-input").addEventListener("change", (event) => openFile(event.target.files[0]));
$("save").addEventListener("click", openSaveDialog);
$("save-confirm").addEventListener("click", confirmSave);
$("save-form").addEventListener("submit", (event) => {
  event.preventDefault();
  confirmSave();
});
$("save-name").addEventListener("input", showSavePreview);
$("save-mode").addEventListener("change", showSavePreview);
$("save-stamp").addEventListener("change", showSavePreview);
$("save-photo").addEventListener("click", savePhoto);

$("frame-on").addEventListener("change", () => source && syncFrame());
for (const id of ["frame-across", "frame-down"]) $(id).addEventListener("change", resizeFrame);
$("frame-snap").addEventListener("change", () => {
  if (!source) return;
  moveFrame(frame.x, frame.y);
  showBitmap();
});

$("simplify").addEventListener("change", applySimplify);
// The controls may not be ready yet, but they start on the light preset.
$("simplify-hint").textContent = SIMPLIFY.light.hint;

$("reset").addEventListener("click", () => {
  resetControls();
  refresh();
});

// Any control in the sidebar: tone cards count as an explicit per-tone choice.
for (const type of ["input", "change"]) {
  $("sidebar").addEventListener(type, (event) => {
    if (!source) return;
    const t = event.target;
    const card = t.closest?.(".tone-card");
    if (card) {
      syncCard(card, card.querySelector(".tone-on").checked);
      toneOverrides = readTones();
    }
    showSimplifyHint();
    if (t.id === "layer-ink") syncCard($("contour"), t.checked);
    scheduleRefresh();
  });
}

$("view").addEventListener("change", (event) => showView(event.target.value));

// Paste a screenshot.
addEventListener("paste", (event) => {
  const file = [...(event.clipboardData?.files || [])].find((f) => f.type.startsWith("image/"));
  if (!file) return;
  event.preventDefault();
  openFile(new File([file], "screenshot.png", { type: file.type }));
});

// Drop an image anywhere on the window.
let dragDepth = 0;
const hasFiles = (event) => [...(event.dataTransfer?.types || [])].includes("Files");
addEventListener("dragenter", (event) => {
  if (!hasFiles(event)) return;
  dragDepth++;
  document.body.classList.add("dragging");
});
addEventListener("dragleave", () => {
  dragDepth = Math.max(0, dragDepth - 1);
  if (!dragDepth) document.body.classList.remove("dragging");
});
addEventListener("dragover", (event) => {
  if (hasFiles(event)) event.preventDefault();
});
addEventListener("drop", (event) => {
  if (!hasFiles(event)) return;
  event.preventDefault();
  dragDepth = 0;
  document.body.classList.remove("dragging");
  openFile(event.dataTransfer.files[0]);
});

ready.catch((err) => showError(`The converter could not load: ${err?.message || err}`));
