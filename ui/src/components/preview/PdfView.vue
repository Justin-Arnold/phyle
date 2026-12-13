<script setup vapor lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from 'vue';
import {
  GlobalWorkerOptions,
  PixelsPerInch,
  TextLayer,
  getDocument,
  type PDFDocumentLoadingTask,
  type PDFDocumentProxy,
  type PDFPageProxy,
  type PageViewport,
  type RenderTask,
} from 'pdfjs-dist';
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';
import { BundledCMaps, BundledFonts } from './pdfData';
import {
  findMatches,
  firstMatchFrom,
  matchLabel,
  pageHighlights,
  splitForHighlights,
  stepMatch,
  type PdfMatch,
  type TextSegment,
} from '@/model/pdfSearch';

const props = defineProps<{
  /** The PDF's bytes. They're copied before pdf.js reads them, so the caller's buffer stays usable. */
  source: ArrayBuffer;
  /** `full` shows every page with a toolbar; `first-page` shows page 1 fitted to the width. */
  mode: 'full' | 'first-page';
}>();

// The worker comes from the bundle: the content security policy allows no other source.
GlobalWorkerOptions.workerSrc = workerUrl;

type TextContent = Awaited<ReturnType<PDFPageProxy['getTextContent']>>;
type TextItem = Extract<TextContent['items'][number], { str: string }>;

/** A page's size at 100%, in PDF units. */
interface PageSize {
  readonly width: number;
  readonly height: number;
}

type Status =
  | { readonly kind: 'loading' }
  | { readonly kind: 'ready' }
  | { readonly kind: 'error'; readonly message: string };

const ZOOM_START = 0.68;
const ZOOM_STEP = 0.12;
const ZOOM_MIN = 0.2;
const ZOOM_MAX = 4;
/** The padding around the pages, p-4, which fitting the width leaves room for. */
const PAGE_PADDING = 16;
/** The most pixels a page's canvas gets; WebKit leaves larger canvases blank. */
const MAX_CANVAS_PIXELS = 4096 * 4096;
/** How many pages are asked for their size at once after the first. */
const SIZE_BATCH = 32;
/** How long zooming or resizing waits before the pages are drawn again, in ms. */
const REDRAW_DELAY = 60;

const CANVAS_CLASS = 'absolute inset-0 size-full';
const PAGE_ERROR_CLASS = 'absolute inset-0 grid place-items-center p-2 text-center text-sm text-fg-muted';
/** The text layer's class, styled below with pdf.js's positioning rules. */
const TEXT_LAYER = 'pdf-text';

const status = shallowRef<Status>({ kind: 'loading' });
const pageCount = ref(0);
const sizes = shallowRef<readonly PageSize[]>([]);
const zoom = ref(ZOOM_START);
/** The component's width, which page 1 fits to in `first-page` mode. */
const frameWidth = ref(0);
const query = ref('');
const matches = shallowRef<readonly PdfMatch[]>([]);
const current = ref<number | null>(null);
const searching = ref(false);

const root = useTemplateRef<HTMLElement>('root');
const scroller = useTemplateRef<HTMLElement>('scroller');
const pageList = useTemplateRef<HTMLElement>('pageList');
const field = useTemplateRef<HTMLInputElement>('field');

/** CSS pixels per PDF unit. */
const scale = computed((): number => {
  if (props.mode === 'first-page') {
    const first = sizes.value[0];
    return first && frameWidth.value > 0 ? frameWidth.value / first.width : 0;
  }
  return zoom.value * PixelsPerInch.PDF_TO_CSS_UNITS;
});

const pagesLabel = computed(() => {
  if (pageCount.value === 0) {
    return '';
  }
  return pageCount.value === 1 ? '1 page' : `${pageCount.value} pages`;
});
const zoomLabel = computed(() => `${Math.round(zoom.value * 100)}%`);
const searchLabel = computed(() => {
  if (query.value.trim() === '') {
    return '';
  }
  return searching.value ? 'Searching…' : matchLabel(current.value, matches.value.length);
});

const button =
  'grid size-7 place-items-center rounded-sm text-fg-muted outline-none hover:bg-elevated hover:text-fg focus-visible:outline-1 focus-visible:outline-accent disabled:text-fg-faint disabled:hover:bg-transparent';
const textButton =
  'h-7 rounded-sm px-2 text-fg-muted outline-none hover:bg-elevated hover:text-fg focus-visible:outline-1 focus-visible:outline-accent';

function pageStyle(size: PageSize): Record<string, string> {
  return {
    width: `${Math.floor(size.width * scale.value)}px`,
    height: `${Math.floor(size.height * scale.value)}px`,
    // The text layer sizes and places its spans from this.
    '--scale-factor': String(scale.value),
  };
}

// ---- The document and its pages --------------------------------------------

/** What is kept for each page while the document is open. */
interface PageRun {
  proxy: PDFPageProxy | null;
  element: HTMLElement | null;
  /** True while the page is in view or close to it. */
  near: boolean;
  canvas: HTMLCanvasElement | null;
  /** The scale the shown canvas was drawn at, or 0 for none. */
  shownScale: number;
  task: RenderTask | null;
  taskScale: number;
  /** Changes with each drawing, so a drawing that was replaced knows to stop. */
  token: object | null;
  textDiv: HTMLElement | null;
  textLayer: TextLayer | null;
  textViewport: PageViewport | null;
  textReady: boolean;
  /** The text items that hold highlights. */
  marked: number[];
}

interface Session {
  readonly task: PDFDocumentLoadingTask;
  doc: PDFDocumentProxy | null;
  pages: PageRun[];
  texts: Map<number, Promise<TextContent>>;
  closed: boolean;
}

let session: Session | null = null;
let observer: IntersectionObserver | null = null;
let resizer: ResizeObserver | null = null;
let redrawTimer: ReturnType<typeof setTimeout> | undefined;
/** The page whose current match is to be scrolled to once its text is shown. */
let revealPage: number | null = null;
let searchToken = 0;

function newRun(): PageRun {
  return {
    proxy: null,
    element: null,
    near: false,
    canvas: null,
    shownScale: 0,
    task: null,
    taskScale: 0,
    token: null,
    textDiv: null,
    textLayer: null,
    textViewport: null,
    textReady: false,
    marked: [],
  };
}

function failure(error: unknown): Status {
  if (error instanceof Error && error.name === 'PasswordException') {
    return { kind: 'error', message: 'This PDF is password-protected.' };
  }
  const reason = error instanceof Error && error.message ? error.message : String(error);
  return { kind: 'error', message: `This PDF can't be shown: ${reason}` };
}

/** True for the errors pdf.js gives when drawing or a text layer is stopped on purpose. */
function isCancel(error: unknown): boolean {
  return error instanceof Error && (error.name === 'RenderingCancelledException' || error.name === 'AbortException');
}

function sizeOf(page: PDFPageProxy): PageSize {
  const viewport = page.getViewport({ scale: 1 });
  return { width: viewport.width, height: viewport.height };
}

async function pageProxy(s: Session, index: number): Promise<PDFPageProxy> {
  const run = s.pages[index];
  if (!s.doc || !run) {
    throw new Error(`There is no page ${index + 1}`);
  }
  if (!run.proxy) {
    const page = await s.doc.getPage(index + 1);
    run.proxy ??= page;
  }
  return run.proxy;
}

/** A page's text items, asked for once and kept for both search and the text layer. */
function textOf(s: Session, index: number): Promise<TextContent> {
  let text = s.texts.get(index);
  if (!text) {
    text = pageProxy(s, index).then((page) => page.getTextContent());
    s.texts.set(index, text);
    text.catch(() => s.texts.delete(index));
  }
  return text;
}

function textItems(content: TextContent): TextItem[] {
  return content.items.filter((item): item is TextItem => 'str' in item);
}

async function open(source: ArrayBuffer): Promise<void> {
  close();
  status.value = { kind: 'loading' };
  pageCount.value = 0;
  sizes.value = [];
  query.value = '';
  matches.value = [];
  current.value = null;
  let task: PDFDocumentLoadingTask;
  try {
    task = getDocument({
      data: new Uint8Array(source.slice(0)),
      isEvalSupported: false,
      CMapReaderFactory: BundledCMaps,
      StandardFontDataFactory: BundledFonts,
    });
  } catch (error) {
    status.value = failure(error);
    return;
  }
  const s: Session = { task, doc: null, pages: [], texts: new Map(), closed: false };
  session = s;
  try {
    const doc = await task.promise;
    if (s.closed) {
      return;
    }
    s.doc = doc;
    const count = props.mode === 'first-page' ? 1 : doc.numPages;
    s.pages = Array.from({ length: count }, newRun);
    // Every placeholder starts at page 1's size, then takes its own page's.
    const first = sizeOf(await pageProxy(s, 0));
    if (s.closed) {
      return;
    }
    pageCount.value = doc.numPages;
    sizes.value = Array.from({ length: count }, () => first);
    status.value = { kind: 'ready' };
    await nextTick();
    if (s.closed) {
      return;
    }
    attachPages(s);
    await measurePages(s);
  } catch (error) {
    if (!s.closed) {
      status.value = failure(error);
      close();
    }
  }
}

/**
 * Asks for the size of every page after the first, a batch at a time. A page
 * that can't be read keeps page 1's size, and shows its error when drawn.
 */
async function measurePages(s: Session): Promise<void> {
  const list = [...sizes.value];
  for (let start = 1; start < s.pages.length; start += SIZE_BATCH) {
    const end = Math.min(start + SIZE_BATCH, s.pages.length);
    const batch = await Promise.all(
      Array.from({ length: end - start }, (_, offset) => pageProxy(s, start + offset).catch(() => null)),
    );
    if (s.closed) {
      return;
    }
    let changed = false;
    batch.forEach((page, offset) => {
      if (!page) {
        return;
      }
      const size = sizeOf(page);
      const before = list[start + offset];
      if (!before || before.width !== size.width || before.height !== size.height) {
        list[start + offset] = size;
        changed = true;
      }
    });
    if (changed) {
      sizes.value = [...list];
    }
  }
}

function attachPages(s: Session): void {
  for (const element of pageList.value?.querySelectorAll<HTMLElement>('[data-page]') ?? []) {
    const run = s.pages[Number(element.dataset.page)];
    if (run) {
      run.element = element;
    }
  }
  if (props.mode === 'first-page') {
    const run = s.pages[0];
    if (run) {
      run.near = true;
      void draw(s, 0);
    }
    return;
  }
  // Pages are drawn as they come within a screen's height of the view, and
  // let go when they move further away, so a long PDF never draws them all.
  observer = new IntersectionObserver(onIntersect, { root: scroller.value, rootMargin: '100% 0px' });
  for (const run of s.pages) {
    if (run.element) {
      observer.observe(run.element);
    }
  }
}

function onIntersect(entries: IntersectionObserverEntry[]): void {
  const s = session;
  if (!s) {
    return;
  }
  for (const entry of entries) {
    const index = Number((entry.target as HTMLElement).dataset.page);
    const run = s.pages[index];
    if (!run) {
      continue;
    }
    run.near = entry.isIntersecting;
    if (run.near) {
      void draw(s, index);
    } else {
      release(run);
      run.proxy?.cleanup();
    }
  }
}

/** The canvas's pixels per CSS pixel: the screen's, unless that would make the canvas too large. */
function pixelRatio(viewport: PageViewport): number {
  const screen = window.devicePixelRatio || 1;
  const area = viewport.width * viewport.height;
  return area * screen * screen > MAX_CANVAS_PIXELS ? Math.sqrt(MAX_CANVAS_PIXELS / area) : screen;
}

function freeCanvas(canvas: HTMLCanvasElement): void {
  // Emptying the canvas lets WebKit free its memory straight away.
  canvas.width = 0;
  canvas.height = 0;
  canvas.remove();
}

/**
 * Draws a page at the current scale into a new canvas, which replaces the old
 * one when it's done, so zooming shows the old drawing stretched meanwhile.
 */
async function draw(s: Session, index: number): Promise<void> {
  const run = s.pages[index];
  const target = scale.value;
  if (!run?.element || !run.near || target <= 0 || s.closed) {
    return;
  }
  if (run.task ? run.taskScale === target : run.shownScale === target) {
    return;
  }
  run.task?.cancel();
  run.task = null;
  const token = {};
  run.token = token;
  let canvas: HTMLCanvasElement | null = null;
  try {
    const page = await pageProxy(s, index);
    if (run.token !== token) {
      return;
    }
    const viewport = page.getViewport({ scale: target });
    const ratio = pixelRatio(viewport);
    canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.floor(viewport.width * ratio));
    canvas.height = Math.max(1, Math.floor(viewport.height * ratio));
    canvas.className = CANVAS_CLASS;
    canvas.setAttribute('aria-hidden', 'true');
    const context = canvas.getContext('2d', { alpha: false });
    if (!context) {
      throw new Error('The page has no canvas to draw in.');
    }
    const task = page.render({
      canvasContext: context,
      viewport,
      transform: ratio === 1 ? undefined : [ratio, 0, 0, ratio, 0, 0],
    });
    run.task = task;
    run.taskScale = target;
    await task.promise;
    if (run.token !== token || !run.element) {
      freeCanvas(canvas);
      return;
    }
    run.task = null;
    run.taskScale = 0;
    if (run.canvas) {
      freeCanvas(run.canvas);
    }
    run.canvas = canvas;
    run.shownScale = target;
    run.element.querySelector('[data-page-error]')?.remove();
    run.element.prepend(canvas);
    if (props.mode === 'full') {
      void showText(s, index, viewport);
    }
  } catch (error) {
    if (canvas && canvas !== run.canvas) {
      freeCanvas(canvas);
    }
    if (run.token === token) {
      run.task = null;
      run.taskScale = 0;
      if (!isCancel(error) && !s.closed) {
        showPageError(run);
      }
    }
  }
}

function showPageError(run: PageRun): void {
  if (!run.element || run.element.querySelector('[data-page-error]')) {
    return;
  }
  const note = document.createElement('p');
  note.dataset.pageError = '';
  note.className = PAGE_ERROR_CLASS;
  note.textContent = "This page can't be shown.";
  run.element.append(note);
}

/** Lays the page's text over its canvas, once per time the page comes near. */
async function showText(s: Session, index: number, viewport: PageViewport): Promise<void> {
  const run = s.pages[index];
  if (!run?.element) {
    return;
  }
  run.textViewport = viewport;
  if (run.textDiv) {
    run.textLayer?.update({ viewport });
    return;
  }
  const div = document.createElement('div');
  div.className = TEXT_LAYER;
  run.textDiv = div;
  run.element.append(div);
  try {
    const content = await textOf(s, index);
    if (run.textDiv !== div) {
      return;
    }
    const layer = new TextLayer({ textContentSource: content, container: div, viewport: run.textViewport });
    run.textLayer = layer;
    await layer.render();
    if (run.textLayer !== layer) {
      return;
    }
    // Covers the gaps between spans while selecting, so the selection
    // doesn't jump to the start or end of the page.
    const end = document.createElement('div');
    end.className = 'end-of-content';
    div.append(end);
    run.textReady = true;
    highlight(run, index);
    if (revealPage === index) {
      reveal();
    }
  } catch (error) {
    if (!isCancel(error) && run.textDiv === div) {
      // The page stays readable without its text layer.
      div.remove();
    }
  }
}

/** Lets a page go: stops its drawing and removes its canvas and text. */
function release(run: PageRun): void {
  run.token = null;
  run.task?.cancel();
  run.task = null;
  run.taskScale = 0;
  if (run.canvas) {
    freeCanvas(run.canvas);
    run.canvas = null;
  }
  run.shownScale = 0;
  run.textLayer?.cancel();
  run.textLayer = null;
  run.textDiv?.remove();
  run.textDiv = null;
  run.textViewport = null;
  run.textReady = false;
  run.marked = [];
  run.element?.querySelector('[data-page-error]')?.remove();
}

function close(): void {
  observer?.disconnect();
  observer = null;
  clearTimeout(redrawTimer);
  revealPage = null;
  searchToken += 1;
  searching.value = false;
  const s = session;
  session = null;
  if (!s) {
    return;
  }
  s.closed = true;
  for (const run of s.pages) {
    release(run);
  }
  s.task.destroy().catch(() => {});
  TextLayer.cleanup();
}

/** Draws the pages near the view again, after the scale settles. */
function redrawSoon(): void {
  clearTimeout(redrawTimer);
  redrawTimer = setTimeout(() => {
    const s = session;
    s?.pages.forEach((run, index) => {
      if (run.near) {
        void draw(s, index);
      }
    });
  }, REDRAW_DELAY);
}

watch(scale, (value) => {
  const s = session;
  if (!s || value <= 0) {
    return;
  }
  // Text layers follow the new scale at once; canvases are drawn again shortly.
  for (const run of s.pages) {
    if (run.textLayer && run.proxy) {
      run.textViewport = run.proxy.getViewport({ scale: value });
      run.textLayer.update({ viewport: run.textViewport });
    }
  }
  redrawSoon();
});

watch(
  [() => props.source, () => props.mode],
  ([source]) => void open(source),
  { immediate: true },
);

// ---- Zoom ---------------------------------------------------------------

/** The page at the top of the view, and how far down it the view starts. */
function placeInView(): { page: number; fraction: number } | null {
  const view = scroller.value;
  const s = session;
  if (!view || !s) {
    return null;
  }
  const top = view.scrollTop;
  for (const [index, run] of s.pages.entries()) {
    const element = run.element;
    if (element && element.offsetTop + element.offsetHeight > top) {
      return { page: index, fraction: Math.max(0, (top - element.offsetTop) / Math.max(element.offsetHeight, 1)) };
    }
  }
  return null;
}

async function setZoom(value: number): Promise<void> {
  const next = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Math.round(value * 100) / 100));
  if (next === zoom.value) {
    return;
  }
  const place = placeInView();
  zoom.value = next;
  await nextTick();
  // The same spot of the same page stays at the top of the view.
  const element = place ? session?.pages[place.page]?.element : null;
  if (place && element && scroller.value) {
    scroller.value.scrollTop = element.offsetTop + place.fraction * element.offsetHeight;
  }
}

function zoomBy(steps: number): void {
  void setZoom(zoom.value + steps * ZOOM_STEP);
}

function fitWidth(): void {
  const view = scroller.value;
  const widest = sizes.value.reduce((most, size) => Math.max(most, size.width), 0);
  if (!view || widest <= 0) {
    return;
  }
  const available = view.clientWidth - 2 * PAGE_PADDING;
  void setZoom(Math.floor((available / (widest * PixelsPerInch.PDF_TO_CSS_UNITS)) * 100) / 100);
}

// ---- Search -------------------------------------------------------------

watch(query, (text) => void search(text));

async function search(text: string): Promise<void> {
  const token = ++searchToken;
  const s = session;
  if (!s?.doc || text.trim() === '') {
    searching.value = false;
    setMatches([], null);
    return;
  }
  searching.value = true;
  try {
    const texts = await Promise.all(s.pages.map((_, index) => textOf(s, index)));
    if (token !== searchToken || s.closed) {
      return;
    }
    const found = findMatches(texts.map(textItems), text);
    searching.value = false;
    setMatches(found, firstMatchFrom(found, placeInView()?.page ?? 0));
    reveal();
  } catch {
    if (token === searchToken) {
      searching.value = false;
      setMatches([], null);
    }
  }
}

function setMatches(found: readonly PdfMatch[], index: number | null): void {
  matches.value = found;
  current.value = index;
  revealPage = null;
  session?.pages.forEach((run, page) => highlight(run, page));
}

function step(direction: 1 | -1): void {
  if (searching.value || matches.value.length === 0) {
    return;
  }
  const before = current.value === null ? undefined : matches.value[current.value];
  current.value = stepMatch(current.value, matches.value.length, direction);
  const after = current.value === null ? undefined : matches.value[current.value];
  // Only the pages the current match left and moved to change their highlights.
  for (const match of new Set([before, after])) {
    const run = match ? session?.pages[match.page] : undefined;
    if (match && run) {
      highlight(run, match.page);
    }
  }
  reveal();
}

function segmentNode(segment: TextSegment): Node {
  if (segment.mark === 'none') {
    return document.createTextNode(segment.text);
  }
  const mark = document.createElement('mark');
  mark.textContent = segment.text;
  if (segment.mark === 'current') {
    mark.dataset.current = '';
  }
  return mark;
}

/** Marks the matches in a page's text layer, putting back the spans marked before. */
function highlight(run: PageRun, page: number): void {
  const layer = run.textLayer;
  if (!layer || !run.textReady) {
    return;
  }
  const spans = layer.textDivs;
  const texts = layer.textContentItemsStr;
  for (const item of run.marked) {
    const span = spans[item];
    if (span) {
      span.textContent = texts[item] ?? '';
    }
  }
  run.marked = [];
  for (const [item, list] of pageHighlights(matches.value, page, current.value)) {
    const span = spans[item];
    const text = texts[item];
    if (span && text !== undefined) {
      span.replaceChildren(...splitForHighlights(text, list).map(segmentNode));
      run.marked.push(item);
    }
  }
}

/** Scrolls `element` into the middle third of the view, unless it's already well in view. */
function bringIntoView(view: HTMLElement, element: HTMLElement): void {
  const box = view.getBoundingClientRect();
  const rect = element.getBoundingClientRect();
  const margin = PAGE_PADDING;
  if (rect.top < box.top + margin || rect.bottom > box.bottom - margin) {
    view.scrollTop += rect.top - box.top - Math.max(margin, (view.clientHeight - rect.height) / 3);
  }
  if (rect.left < box.left + margin || rect.right > box.right - margin) {
    view.scrollLeft += rect.left - box.left - margin;
  }
}

/**
 * Scrolls to the current match. A page that isn't drawn yet is scrolled to
 * first, and the match is scrolled to once the page's text is shown.
 */
function reveal(): void {
  const view = scroller.value;
  const match = current.value === null ? undefined : matches.value[current.value];
  const run = match ? session?.pages[match.page] : undefined;
  if (!view || !match || !run?.element) {
    revealPage = null;
    return;
  }
  const mark = run.textReady ? run.element.querySelector<HTMLElement>('mark[data-current]') : null;
  if (mark) {
    revealPage = null;
    bringIntoView(view, mark);
    return;
  }
  revealPage = match.page;
  const box = view.getBoundingClientRect();
  const rect = run.element.getBoundingClientRect();
  if (rect.bottom <= box.top || rect.top >= box.bottom) {
    view.scrollTop += rect.top - box.top - PAGE_PADDING;
  }
}

// ---- Keys and pointer ---------------------------------------------------

function onKeydown(event: KeyboardEvent): void {
  if (props.mode !== 'full' || event.isComposing || event.altKey) {
    return;
  }
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'f') {
    event.preventDefault();
    event.stopPropagation();
    field.value?.focus();
    field.value?.select();
    return;
  }
  if (event.target instanceof HTMLInputElement) {
    return;
  }
  if (event.key === '+' || event.key === '=') {
    zoomBy(1);
  } else if (event.key === '-') {
    zoomBy(-1);
  } else {
    return;
  }
  event.preventDefault();
  event.stopPropagation();
}

function onFieldKeydown(event: KeyboardEvent): void {
  if (event.isComposing) {
    return;
  }
  if (event.key === 'Enter') {
    event.preventDefault();
    step(event.shiftKey ? -1 : 1);
  } else if (event.key === 'Escape' && query.value !== '') {
    // The first Escape clears the search; the next one is left to the caller.
    event.preventDefault();
    event.stopPropagation();
    query.value = '';
  }
}

/** The text layer being selected in, which shows its gap cover while the button is down. */
let selecting: Element | null = null;

function onPointerDown(event: PointerEvent): void {
  const layer = event.target instanceof Element ? event.target.closest(`.${TEXT_LAYER}`) : null;
  if (layer) {
    layer.classList.add('selecting');
    selecting = layer;
  }
}

function stopSelecting(): void {
  selecting?.classList.remove('selecting');
  selecting = null;
}

onMounted(() => {
  document.addEventListener('pointerup', stopSelecting);
  if (props.mode === 'first-page' && root.value) {
    frameWidth.value = Math.floor(root.value.clientWidth);
  }
  resizer = new ResizeObserver(() => {
    if (props.mode === 'first-page' && root.value) {
      frameWidth.value = Math.floor(root.value.clientWidth);
    }
  });
  if (root.value) {
    resizer.observe(root.value);
  }
});

onBeforeUnmount(() => {
  document.removeEventListener('pointerup', stopSelecting);
  resizer?.disconnect();
  resizer = null;
  close();
});
</script>

<template>
  <div
    ref="root"
    :class="mode === 'full' ? 'flex h-full min-h-0 flex-col bg-bg-subtle text-fg' : 'w-full overflow-hidden text-fg'"
    @keydown="onKeydown"
  >
    <div
      v-if="mode === 'full'"
      class="flex h-9 shrink-0 items-center gap-2 border-b border-line bg-bg px-2 text-sm"
    >
      <span class="min-w-0 flex-1 truncate text-fg-muted">{{ pagesLabel }}</span>
      <div class="flex items-center gap-1">
        <button
          type="button"
          :class="button"
          aria-label="Zoom out"
          :disabled="status.kind !== 'ready' || zoom <= ZOOM_MIN"
          @click="zoomBy(-1)"
        >
          −
        </button>
        <span class="w-10 text-center text-fg-muted tabular-nums">{{ zoomLabel }}</span>
        <button
          type="button"
          :class="button"
          aria-label="Zoom in"
          :disabled="status.kind !== 'ready' || zoom >= ZOOM_MAX"
          @click="zoomBy(1)"
        >
          +
        </button>
        <button
          type="button"
          :class="textButton"
          aria-label="Fit width"
          :disabled="status.kind !== 'ready'"
          @click="fitWidth"
        >
          Fit width
        </button>
      </div>
      <div class="flex flex-1 items-center justify-end gap-1">
        <input
          ref="field"
          v-model="query"
          type="text"
          role="searchbox"
          aria-label="Find in PDF"
          placeholder="Find"
          spellcheck="false"
          autocomplete="off"
          :disabled="status.kind !== 'ready'"
          class="h-7 w-40 min-w-0 rounded-sm border border-line bg-bg px-2 text-fg outline-none placeholder:text-fg-faint focus:border-accent"
          @keydown="onFieldKeydown"
        >
        <span
          aria-live="polite"
          class="min-w-16 text-center text-fg-muted tabular-nums"
        >{{ searchLabel }}</span>
        <button
          type="button"
          :class="button"
          aria-label="Previous match"
          :disabled="matches.length === 0"
          @click="step(-1)"
        >
          ↑
        </button>
        <button
          type="button"
          :class="button"
          aria-label="Next match"
          :disabled="matches.length === 0"
          @click="step(1)"
        >
          ↓
        </button>
      </div>
    </div>
    <p
      v-if="status.kind === 'error'"
      role="alert"
      class="p-4 text-base text-fg-muted"
    >
      {{ status.message }}
    </p>
    <div
      v-else-if="mode === 'full'"
      ref="scroller"
      tabindex="0"
      aria-label="Pages"
      class="relative min-h-0 flex-1 overflow-auto outline-none focus-visible:outline-1 focus-visible:-outline-offset-1 focus-visible:outline-accent"
    >
      <div
        ref="pageList"
        class="flex w-max min-w-full flex-col gap-2 p-4"
        @pointerdown="onPointerDown"
      >
        <div
          v-for="(size, index) in sizes"
          :key="index"
          :data-page="index"
          role="group"
          :aria-label="`Page ${index + 1}`"
          class="relative mx-auto shrink-0 bg-elevated"
          :style="pageStyle(size)"
        />
      </div>
    </div>
    <div
      v-else
      ref="pageList"
    >
      <div
        v-for="(size, index) in sizes"
        :key="index"
        :data-page="index"
        role="group"
        :aria-label="`Page ${index + 1}`"
        class="relative shrink-0 bg-elevated"
        :style="pageStyle(size)"
      />
    </div>
  </div>
</template>

<style scoped>
/*
 * pdf.js's text layer: transparent text laid over the canvas, each span
 * placed and sized by pdf.js from --scale-factor, so it can be selected and
 * searched where the drawn text is.
 */
:deep(.pdf-text) {
  position: absolute;
  inset: 0;
  overflow: clip;
  line-height: 1;
  text-align: initial;
  -webkit-text-size-adjust: none;
  text-size-adjust: none;
  forced-color-adjust: none;
  transform-origin: 0 0;
  z-index: 0;
  -webkit-user-select: text;
  user-select: text;
}

:deep(.pdf-text :is(span, br)) {
  position: absolute;
  color: transparent;
  white-space: pre;
  cursor: text;
  transform-origin: 0% 0%;
  z-index: 1;
}

:deep(.pdf-text ::selection) {
  background: color-mix(in srgb, var(--palette-accent) 35%, transparent);
}

:deep(.pdf-text br::selection) {
  background: transparent;
}

:deep(.pdf-text .end-of-content) {
  display: block;
  position: absolute;
  inset: 100% 0 0;
  z-index: 0;
  cursor: default;
  -webkit-user-select: none;
  user-select: none;
}

:deep(.pdf-text.selecting .end-of-content) {
  top: 0;
}

/* Search matches, drawn over the page's own text. */
:deep(.pdf-text mark) {
  margin: -1px;
  padding: 1px;
  border-radius: var(--radius-sm);
  color: transparent;
  background: color-mix(in srgb, var(--palette-warning) 40%, transparent);
}

:deep(.pdf-text mark[data-current]) {
  background: color-mix(in srgb, var(--palette-accent) 55%, transparent);
}
</style>
