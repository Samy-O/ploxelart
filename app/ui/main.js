const { invoke } = window.__TAURI__.core;
const { getCurrentWebview } = window.__TAURI__.webview;

const $ = (id) => document.getElementById(id);
const inputs = {
  pixelMm: $("pixel-mm"),
  hatch: $("hatch"),
  scale: $("scale"),
  strokeMm: $("stroke-mm"),
  keepDither: $("keep-dither"),
};
const COLOURS = { shade: "#3f9aa5", ink: "#000000" };

let sourcePath = null;
let result = null;
let pending = null;
let running = false;

function setStatus(text, isError = false) {
  $("status").textContent = text;
  $("status").classList.toggle("error", isError);
}

function readOptions() {
  return {
    pixelMm: Number(inputs.pixelMm.value) || 0.6,
    strokeMm: Number(inputs.strokeMm.value) || 0.4,
    hatch: inputs.hatch.value,
    scale: Math.max(0, Math.round(Number(inputs.scale.value) || 0)),
    keepDither: inputs.keepDither.checked,
  };
}

const metres = (mm) => `${(mm / 1000).toFixed(1)} m`;

function showResult(r) {
  result = r;
  // Fit the SVG to its frame: drop the fixed mm size, keep the viewBox.
  $("preview").innerHTML = r.svg.replace(/<\?xml[^>]*>\s*/, "");
  const svg = $("preview").querySelector("svg");
  svg.removeAttribute("width");
  svg.removeAttribute("height");

  $("stat-size").textContent = `${r.widthMm.toFixed(0)} × ${r.heightMm.toFixed(0)} mm`;
  $("stat-art").textContent = `${r.width} × ${r.height} px, ${r.tones} tones`;
  $("stat-hatch").textContent = r.hatch.length ? r.hatch.join(", ") : "none (no mid-tones)";
  const body = $("stat-layers").querySelector("tbody");
  body.replaceChildren(
    ...r.layers.map((l) => {
      const tr = document.createElement("tr");
      const name = document.createElement("td");
      const sw = document.createElement("span");
      sw.className = "swatch";
      sw.style.background = COLOURS[l.name] || "#000";
      name.append(sw, l.name);
      tr.append(name);
      for (const v of [l.strokes.toLocaleString(), metres(l.drawnMm), metres(l.penUpMm)]) {
        const td = document.createElement("td");
        td.textContent = v;
        tr.append(td);
      }
      return tr;
    }),
  );
  $("stats").hidden = false;
  $("save").disabled = false;
}

// Run one conversion at a time; if options change meanwhile, run again with the latest.
async function refresh() {
  if (!sourcePath) return;
  pending = readOptions();
  if (running) return;
  running = true;
  while (pending) {
    const options = pending;
    pending = null;
    setStatus("Converting…");
    try {
      showResult(await invoke("convert_image", { path: sourcePath, options }));
      inputs.hatch.classList.remove("invalid");
      setStatus("");
    } catch (err) {
      inputs.hatch.classList.toggle("invalid", String(err).includes("hatch"));
      setStatus(String(err), true);
    }
  }
  running = false;
}

async function openPath(path) {
  try {
    const src = await invoke("load_source", { path });
    sourcePath = src.path;
    $("source").src = src.dataUrl;
    $("source-name").textContent = src.name;
    $("options").disabled = false;
    inputs.hatch.value = "";
    await refresh();
  } catch (err) {
    setStatus(String(err), true);
  }
}

$("open").addEventListener("click", async () => {
  const path = await invoke("pick_image");
  if (path) openPath(path);
});

$("save").addEventListener("click", async () => {
  if (!result) return;
  const base = ($("source-name").textContent || "drawing").replace(/\.[^.]+$/, "");
  try {
    const saved = await invoke("save_svg", { svg: result.svg, suggestedName: `${base}.svg` });
    if (saved) setStatus(`Saved ${saved}`);
  } catch (err) {
    setStatus(String(err), true);
  }
});

let timer = null;
for (const el of Object.values(inputs)) {
  el.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(refresh, 150);
  });
}

getCurrentWebview().onDragDropEvent((event) => {
  const { type } = event.payload;
  if (type === "enter" || type === "over") document.body.classList.add("dragging");
  else document.body.classList.remove("dragging");
  if (type === "drop" && event.payload.paths.length) openPath(event.payload.paths[0]);
});
