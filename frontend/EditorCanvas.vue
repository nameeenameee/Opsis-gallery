<script setup lang="ts">
import { ref, watch } from 'vue';
import { invoke } from '@tauri-apps/api/core';

const canvasRef = ref<HTMLCanvasElement | null>(null);
const stickerPreviewRef = ref<HTMLCanvasElement | null>(null);

type ToolMode = 'extract' | 'draw' | 'place';

interface FreehandStroke {
  points: [number, number][];
  color: [number, number, number, number];
  thickness: number;
}

interface EditState {
  crop: { x: number; y: number; width: number; height: number } | null;
  exposure: number;
  temperature: number;
  tint: number;
  brightness: number;
  contrast: number;
  saturation: number;
  vibrance: number;
  rotation_degrees: number;
  strokes: FreehandStroke[];
  stickers: Sticker[];
}

interface RenderedPreviewResponse {
  width: number;
  height: number;
  rgba: number[];
}

interface Sticker {
  x: number;
  y: number;
  width: number;
  height: number;
  color: [number, number, number, number];
  image: number[];
  image_width: number;
  image_height: number;
}

const toolMode = ref<ToolMode>('extract');
const selectedSticker = ref<Sticker | null>(null);

// Freehand brush settings
const brushHex = ref('#ff4040');
const brushThickness = ref(8);
let isDrawing = false;

// Sticker placement settings
const stickerScale = ref(1.0);
let draggingStickerIdx: number | null = null;

const currentState = ref<EditState>({
  crop: null,
  exposure: 0.0,
  temperature: 6500.0,
  tint: 0.0,
  brightness: 0.0,
  contrast: 1.0,
  saturation: 1.0,
  vibrance: 0.0,
  rotation_degrees: 0.0,
  strokes: [],
  stickers: []
});

let previewTimer: ReturnType<typeof setTimeout> | null = null;

async function openImage(path: string) {
  const [w, h] = await invoke<[number, number]>('init_editor', { path });
  if (canvasRef.value) {
    canvasRef.value.width = w;
    canvasRef.value.height = h;
  }
  await updatePreview();
}

function schedulePreviewUpdate() {
  if (previewTimer) clearTimeout(previewTimer);
  previewTimer = setTimeout(() => {
    void updatePreview();
  }, 25);
}

async function updatePreview() {
  if (!canvasRef.value) return;

  const { width, height, rgba } = await invoke<RenderedPreviewResponse>('render_live_preview', {
    editState: currentState.value
  });

  if (canvasRef.value.width !== width || canvasRef.value.height !== height) {
    canvasRef.value.width = width;
    canvasRef.value.height = height;
  }

  const ctx = canvasRef.value.getContext('2d');
  if (ctx) {
    const clamped = new Uint8ClampedArray(rgba);
    const imgData = new ImageData(clamped, width, height);
    ctx.putImageData(imgData, 0, 0);
  }
}

function hexToRgba(hex: string): [number, number, number, number] {
  const clean = hex.replace('#', '');
  const r = parseInt(clean.slice(0, 2), 16) || 0;
  const g = parseInt(clean.slice(2, 4), 16) || 0;
  const b = parseInt(clean.slice(4, 6), 16) || 0;
  return [r, g, b, 255];
}

function eventToCanvasCoords(event: PointerEvent | MouseEvent): [number, number] | null {
  const canvas = canvasRef.value;
  if (!canvas) return null;
  const bounds = canvas.getBoundingClientRect();
  if (bounds.width <= 0 || bounds.height <= 0) return null;
  const u = Math.min(1, Math.max(0, (event.clientX - bounds.left) / bounds.width));
  const v = Math.min(1, Math.max(0, (event.clientY - bounds.top) / bounds.height));
  return [
    Math.round(u * Math.max(0, canvas.width - 1)),
    Math.round(v * Math.max(0, canvas.height - 1))
  ];
}

async function extractSticker(event: PointerEvent) {
  const canvas = canvasRef.value;
  if (!canvas) return;
  const bounds = canvas.getBoundingClientRect();
  const seedU = (event.clientX - bounds.left) / bounds.width;
  const seedV = (event.clientY - bounds.top) / bounds.height;
  try {
    const extracted = await invoke<Sticker>('extract_sticker', { seedU, seedV });
    selectedSticker.value = {
      ...extracted,
      color: [0, 0, 0, 0]
    };
  } catch (error) {
    console.error('Unable to extract sticker:', error);
  }
}

function onPointerDown(event: PointerEvent) {
  if (event.button !== 0) return;
  const canvas = canvasRef.value;
  if (!canvas) return;

  if (toolMode.value === 'extract') {
    void extractSticker(event);
    return;
  }

  const pt = eventToCanvasCoords(event);
  if (!pt) return;

  canvas.setPointerCapture(event.pointerId);

  if (toolMode.value === 'draw') {
    isDrawing = true;
    currentState.value.strokes.push({
      points: [pt],
      color: hexToRgba(brushHex.value),
      thickness: brushThickness.value
    });
    schedulePreviewUpdate();
  } else if (toolMode.value === 'place' && selectedSticker.value) {
    const src = selectedSticker.value;
    const width = Math.max(4, Math.round(src.image_width * stickerScale.value));
    const height = Math.max(4, Math.round(src.image_height * stickerScale.value));
    const placed: Sticker = {
      x: pt[0] - Math.floor(width / 2),
      y: pt[1] - Math.floor(height / 2),
      width,
      height,
      color: [0, 0, 0, 0],
      image: [...src.image],
      image_width: src.image_width,
      image_height: src.image_height
    };
    currentState.value.stickers.push(placed);
    draggingStickerIdx = currentState.value.stickers.length - 1;
    schedulePreviewUpdate();
  }
}

function onPointerMove(event: PointerEvent) {
  const pt = eventToCanvasCoords(event);
  if (!pt) return;

  if (toolMode.value === 'draw' && isDrawing) {
    const stroke = currentState.value.strokes[currentState.value.strokes.length - 1];
    if (!stroke) return;
    const last = stroke.points[stroke.points.length - 1];
    if (!last || (pt[0] - last[0]) ** 2 + (pt[1] - last[1]) ** 2 >= 4) {
      stroke.points.push(pt);
      schedulePreviewUpdate();
    }
  } else if (toolMode.value === 'place' && draggingStickerIdx !== null) {
    const sticker = currentState.value.stickers[draggingStickerIdx];
    if (!sticker) return;
    sticker.x = pt[0] - Math.floor(sticker.width / 2);
    sticker.y = pt[1] - Math.floor(sticker.height / 2);
    schedulePreviewUpdate();
  }
}

function onPointerUp(event: PointerEvent) {
  if (canvasRef.value?.hasPointerCapture(event.pointerId)) {
    canvasRef.value.releasePointerCapture(event.pointerId);
  }
  isDrawing = false;
  draggingStickerIdx = null;
}

function undoStroke() {
  if (currentState.value.strokes.length === 0) return;
  currentState.value.strokes.pop();
  schedulePreviewUpdate();
}

function clearStrokes() {
  if (currentState.value.strokes.length === 0) return;
  currentState.value.strokes = [];
  schedulePreviewUpdate();
}

function undoSticker() {
  if (currentState.value.stickers.length === 0) return;
  currentState.value.stickers.pop();
  schedulePreviewUpdate();
}

function clearStickers() {
  if (currentState.value.stickers.length === 0) return;
  currentState.value.stickers = [];
  schedulePreviewUpdate();
}

function stickerBytes(sticker: Sticker): number[] {
  if (!sticker.image || !sticker.image_width || !sticker.image_height) {
    throw new Error('The selected sticker has no image data.');
  }
  return sticker.image;
}

function stickerDimensions(sticker: Sticker): { width: number; height: number } {
  if (!sticker.image_width || !sticker.image_height) {
    throw new Error('The selected sticker has invalid dimensions.');
  }
  return { width: sticker.image_width, height: sticker.image_height };
}

async function saveSticker() {
  const sticker = selectedSticker.value;
  if (!sticker) return;
  try {
    const { width, height } = stickerDimensions(sticker);
    await invoke('save_sticker', {
      image: stickerBytes(sticker),
      width,
      height
    });
  } catch (error) {
    console.error('Unable to save sticker:', error);
  }
}

async function copyStickerToClipboard() {
  const sticker = selectedSticker.value;
  if (!sticker) return;
  try {
    const { width, height } = stickerDimensions(sticker);
    await invoke('copy_sticker_to_clipboard', {
      image: stickerBytes(sticker),
      width,
      height
    });
  } catch (error) {
    console.error('Unable to copy sticker:', error);
  }
}

watch(selectedSticker, (sticker) => {
  const canvas = stickerPreviewRef.value;
  if (!canvas || !sticker) return;
  canvas.width = sticker.image_width;
  canvas.height = sticker.image_height;
  canvas.getContext('2d')?.putImageData(
    new ImageData(new Uint8ClampedArray(stickerBytes(sticker)), sticker.image_width, sticker.image_height),
    0,
    0
  );
}, { flush: 'post' });

defineExpose({ openImage });
</script>

<template>
  <div class="editor-container">
    <canvas
      ref="canvasRef"
      :class="`mode-${toolMode}`"
      @pointerdown="onPointerDown"
      @pointermove="onPointerMove"
      @pointerup="onPointerUp"
      @pointercancel="onPointerUp"
    ></canvas>

    <p class="hint" v-if="toolMode === 'extract'">Click an image region to extract it as a sticker.</p>
    <p class="hint" v-else-if="toolMode === 'draw'">Click and drag on the canvas to draw freehand strokes.</p>
    <p class="hint" v-else>Click and drag on the canvas to place the selected sticker.</p>

    <div class="controls">
      <div class="tool-selector">
        <button :class="{ active: toolMode === 'extract' }" @click="toolMode = 'extract'">Extract Sticker</button>
        <button :class="{ active: toolMode === 'draw' }" @click="toolMode = 'draw'">Draw</button>
        <button :class="{ active: toolMode === 'place' }" @click="toolMode = 'place'">Place Sticker</button>
      </div>

      <label>Exposure: {{ currentState.exposure }}</label>
      <input
        type="range"
        min="-3"
        max="3"
        step="0.1"
        v-model.number="currentState.exposure"
        @input="schedulePreviewUpdate"
      />

      <label>Rotation: {{ currentState.rotation_degrees }}°</label>
      <input
        type="range"
        min="-180"
        max="180"
        step="1"
        v-model.number="currentState.rotation_degrees"
        @input="schedulePreviewUpdate"
      />

      <div v-if="toolMode === 'draw'" class="tool-panel">
        <p>Freehand brush</p>
        <label>
          Color:
          <input type="color" v-model="brushHex" />
        </label>
        <label>Thickness: {{ brushThickness }}px</label>
        <input type="range" min="2" max="48" step="1" v-model.number="brushThickness" />
        <div class="sticker-actions">
          <button :disabled="currentState.strokes.length === 0" @click="undoStroke">Undo stroke</button>
          <button :disabled="currentState.strokes.length === 0" @click="clearStrokes">Clear strokes</button>
        </div>
      </div>

      <div v-if="toolMode === 'place'" class="tool-panel">
        <p>Sticker placement ({{ currentState.stickers.length }} placed)</p>
        <label>Scale: {{ stickerScale.toFixed(2) }}x</label>
        <input type="range" min="0.1" max="3" step="0.05" v-model.number="stickerScale" />
        <div class="sticker-actions">
          <button :disabled="currentState.stickers.length === 0" @click="undoSticker">Undo sticker</button>
          <button :disabled="currentState.stickers.length === 0" @click="clearStickers">Clear stickers</button>
        </div>
      </div>

      <div class="sticker-preview">
        <p>Sticker preview</p>
        <canvas v-if="selectedSticker" ref="stickerPreviewRef"></canvas>
        <span v-else>Click the image in Extract mode to grab a sticker.</span>
        <div class="sticker-actions">
          <button :disabled="!selectedSticker" @click="toolMode = 'place'">Place on canvas</button>
          <button :disabled="!selectedSticker" @click="saveSticker">Save to ./stickers</button>
          <button :disabled="!selectedSticker" @click="copyStickerToClipboard">Copy to clipboard</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
canvas.mode-draw {
  cursor: crosshair;
  touch-action: none;
}

canvas.mode-place {
  cursor: copy;
  touch-action: none;
}

.tool-selector {
  display: flex;
  gap: 0.5rem;
  margin-bottom: 0.75rem;
}

.tool-selector button.active {
  font-weight: 600;
  outline: 2px solid currentColor;
}

.tool-panel,
.sticker-preview {
  margin-top: 1rem;
  padding: 0.75rem;
  border: 1px solid #ccc;
  text-align: center;
}

.sticker-preview {
  min-height: 120px;
}

.sticker-preview canvas {
  max-width: 100%;
  max-height: 180px;
  background: repeating-conic-gradient(#eee 0% 25%, #fff 0% 50%) 50% / 16px 16px;
  image-rendering: pixelated;
}

.sticker-actions {
  display: flex;
  gap: 0.5rem;
  justify-content: center;
  flex-wrap: wrap;
  margin-top: 0.75rem;
}
</style>