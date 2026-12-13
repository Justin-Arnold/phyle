import { afterEach, describe, expect, it } from 'vitest';
import { userEvent } from 'vitest/browser';
import { createVaporApp, ref } from 'vue';
import '@/theme/app.css';
import PdfView from './PdfView.vue';

/**
 * A small PDF written out by hand: one page per text, each showing its text
 * in Helvetica, with a correct cross-reference table. `extra` adds objects
 * after the pages and entries to the trailer.
 */
function makePdf(
  texts: readonly string[],
  extra: { objects?: string[]; trailer?: string; font?: string; show?: (text: string) => string } = {},
): ArrayBuffer {
  const objects: string[] = [];
  const pageIds = texts.map((_, index) => 4 + index * 2);
  objects[1] = '<< /Type /Catalog /Pages 2 0 R >>';
  objects[2] = `<< /Type /Pages /Kids [${pageIds.map((id) => `${id} 0 R`).join(' ')}] /Count ${texts.length} >>`;
  objects[3] = extra.font ?? '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>';
  const show = extra.show ?? ((text: string) => `(${text}) Tj`);
  texts.forEach((text, index) => {
    const content = `BT /F1 24 Tf 20 60 Td ${show(text)} ET`;
    objects[4 + index * 2] =
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 150] ` +
      `/Resources << /Font << /F1 3 0 R >> >> /Contents ${5 + index * 2} 0 R >>`;
    objects[5 + index * 2] = `<< /Length ${content.length} >>\nstream\n${content}\nendstream`;
  });
  objects.push(...(extra.objects ?? []));

  let pdf = '%PDF-1.4\n';
  const offsets: number[] = [];
  for (let id = 1; id < objects.length; id++) {
    offsets[id] = pdf.length;
    pdf += `${id} 0 obj\n${objects[id]}\nendobj\n`;
  }
  const xref = pdf.length;
  pdf += `xref\n0 ${objects.length}\n0000000000 65535 f \n`;
  for (let id = 1; id < objects.length; id++) {
    pdf += `${String(offsets[id]).padStart(10, '0')} 00000 n \n`;
  }
  pdf += `trailer\n<< /Size ${objects.length} /Root 1 0 R ${extra.trailer ?? ''}>>\nstartxref\n${xref}\n%%EOF\n`;
  // Every character is ASCII, so string offsets are byte offsets.
  return new TextEncoder().encode(pdf).buffer as ArrayBuffer;
}

const threePages = () => makePdf(['Hello page 1', 'Hello page 2', 'Hello page 3']);

let host: HTMLElement | null = null;
let unmount: (() => void) | null = null;

function mount(source: ArrayBuffer, mode: 'full' | 'first-page' = 'full'): HTMLElement {
  const element = document.createElement('div');
  element.style.width = '800px';
  element.style.height = '600px';
  element.style.display = 'flex';
  element.style.flexDirection = 'column';
  document.body.append(element);
  const app = createVaporApp(PdfView, { source, mode });
  app.mount(element);
  host = element;
  unmount = () => app.unmount();
  return element;
}

afterEach(() => {
  unmount?.();
  host?.remove();
  host = null;
  unmount = null;
});

function button(within: HTMLElement, label: string): HTMLButtonElement {
  const found = within.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
  if (!found) {
    throw new Error(`No button labelled ${label}`);
  }
  return found;
}

function searchField(within: HTMLElement): HTMLInputElement {
  const found = within.querySelector<HTMLInputElement>('input[role=searchbox]');
  if (!found) {
    throw new Error('No search field');
  }
  return found;
}

const liveText = (within: HTMLElement) => within.querySelector('[aria-live=polite]')?.textContent?.trim();

describe('the PDF view', () => {
  it('shows the page count and draws the pages to canvases', async () => {
    const view = mount(threePages());
    await expect.poll(() => view.textContent).toContain('3 pages');
    expect(view.querySelectorAll('[aria-label^="Page "]')).toHaveLength(3);
    await expect.poll(() => view.querySelectorAll('[aria-label^="Page "] canvas').length, { timeout: 5000 }).toBe(3);
    const canvas = view.querySelector('canvas');
    expect(canvas?.width).toBeGreaterThan(0);
  });

  it('sizes each page from its viewport before it is drawn', async () => {
    const view = mount(threePages());
    await expect.poll(() => view.querySelectorAll('[aria-label^="Page "]').length).toBe(3);
    const page = view.querySelector<HTMLElement>('[aria-label="Page 2"]');
    // 300 by 150 PDF units at 68%, in CSS pixels.
    expect(page?.style.width).toBe(`${Math.floor(300 * (96 / 72) * 0.68)}px`);
    expect(page?.style.height).toBe(`${Math.floor(150 * (96 / 72) * 0.68)}px`);
  });

  it('zooms in and out by steps', async () => {
    const view = mount(threePages());
    await expect.poll(() => view.textContent).toContain('3 pages');
    expect(view.textContent).toContain('68%');
    button(view, 'Zoom in').click();
    await expect.poll(() => view.textContent).toContain('80%');
    button(view, 'Zoom out').click();
    button(view, 'Zoom out').click();
    await expect.poll(() => view.textContent).toContain('56%');
  });

  it('zooms with + and - from the pages', async () => {
    const view = mount(threePages());
    await expect.poll(() => view.textContent).toContain('3 pages');
    view.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
    await userEvent.keyboard('+');
    await expect.poll(() => view.textContent).toContain('80%');
    await userEvent.keyboard('-');
    await expect.poll(() => view.textContent).toContain('68%');
  });

  it('fits the widest page to the width', async () => {
    const view = mount(threePages());
    await expect.poll(() => view.textContent).toContain('3 pages');
    button(view, 'Fit width').click();
    // 800px less 32px of padding over 400px for a 300-unit page.
    await expect.poll(() => view.textContent).toContain('192%');
  });

  it('finds matches across pages and steps between them', async () => {
    const view = mount(threePages());
    await expect.poll(() => searchField(view).disabled).toBe(false);
    await userEvent.fill(searchField(view), 'hello');
    await expect.poll(() => liveText(view)).toBe('1 of 3');
    button(view, 'Next match').click();
    await expect.poll(() => liveText(view)).toBe('2 of 3');
    await userEvent.click(searchField(view));
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => liveText(view)).toBe('3 of 3');
    await userEvent.keyboard('{Enter}');
    await expect.poll(() => liveText(view)).toBe('1 of 3');
    await userEvent.keyboard('{Shift>}{Enter}{/Shift}');
    await expect.poll(() => liveText(view)).toBe('3 of 3');
    button(view, 'Previous match').click();
    await expect.poll(() => liveText(view)).toBe('2 of 3');
  });

  it('highlights the current match in its page text', async () => {
    const view = mount(threePages());
    await expect.poll(() => searchField(view).disabled).toBe(false);
    await userEvent.fill(searchField(view), 'page 2');
    await expect.poll(() => liveText(view)).toBe('1 of 1');
    await expect
      .poll(() => view.querySelector('[aria-label="Page 2"] mark[data-current]')?.textContent, { timeout: 5000 })
      .toBe('page 2');
  });

  it('reads text in a font that needs one of the bundled character maps', async () => {
    // 日本 in a Japanese font that isn't embedded, its codes given through the
    // UniJIS-UCS2-H character map, and its text through Adobe-Japan1-UCS2.
    const japanese = makePdf(['<65E5672C> Tj'], {
      font: '<< /Type /Font /Subtype /Type0 /BaseFont /MS-Mincho /Encoding /UniJIS-UCS2-H /DescendantFonts [6 0 R] >>',
      show: (text) => text,
      objects: [
        '<< /Type /Font /Subtype /CIDFontType0 /BaseFont /MS-Mincho ' +
          '/CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /FontDescriptor 7 0 R >>',
        '<< /Type /FontDescriptor /FontName /MS-Mincho /Flags 4 /FontBBox [0 -141 1000 859] ' +
          '/ItalicAngle 0 /Ascent 859 /Descent -141 /CapHeight 700 /StemV 80 >>',
      ],
    });
    const view = mount(japanese);
    await expect.poll(() => searchField(view).disabled).toBe(false);
    await userEvent.fill(searchField(view), '日本');
    await expect.poll(() => liveText(view)).toBe('1 of 1');
  });

  it('says when nothing matches', async () => {
    const view = mount(threePages());
    await expect.poll(() => searchField(view).disabled).toBe(false);
    await userEvent.fill(searchField(view), 'goodbye');
    await expect.poll(() => liveText(view)).toBe('No matches');
  });

  it('focuses the search field with Ctrl+F', async () => {
    const view = mount(threePages());
    await expect.poll(() => searchField(view).disabled).toBe(false);
    view.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
    await userEvent.keyboard('{Control>}f{/Control}');
    expect(document.activeElement).toBe(searchField(view));
  });

  it('lays selectable text over each page', async () => {
    const view = mount(threePages());
    await expect
      .poll(() => view.querySelector('[aria-label="Page 1"] .pdf-text span')?.textContent, { timeout: 5000 })
      .toBe('Hello page 1');
    const span = view.querySelector<HTMLElement>('[aria-label="Page 1"] .pdf-text span');
    if (!span) {
      throw new Error('No text span');
    }
    const style = getComputedStyle(span);
    expect(style.color).toBe('rgba(0, 0, 0, 0)');
    expect(style.position).toBe('absolute');
    expect(style.webkitUserSelect).not.toBe('none');
    await userEvent.tripleClick(span);
    expect(window.getSelection()?.toString()).toContain('Hello page 1');
  });

  it('shows page 1 alone, fitted to the width, in first-page mode', async () => {
    const view = mount(threePages(), 'first-page');
    await expect.poll(() => view.querySelectorAll('canvas').length, { timeout: 5000 }).toBe(1);
    expect(view.querySelectorAll('[aria-label^="Page "]')).toHaveLength(1);
    expect(view.querySelector('button')).toBeNull();
    expect(view.querySelector<HTMLElement>('[aria-label="Page 1"]')?.style.width).toBe('800px');
  });

  it('says why a file that is not a PDF cannot be shown', async () => {
    const view = mount(new TextEncoder().encode('these bytes are not a PDF at all').buffer as ArrayBuffer);
    await expect.poll(() => view.querySelector('[role=alert]')?.textContent, { timeout: 5000 }).toContain(
      "This PDF can't be shown: ",
    );
  });

  it('says when a PDF needs a password', async () => {
    // An encryption dictionary whose check value no empty password passes.
    const check = 'AB'.repeat(32);
    const source = makePdf(['Secret'], {
      objects: [`<< /Filter /Standard /V 1 /R 2 /O <${check}> /U <${check}> /P -4 >>`],
      trailer: `/Encrypt 6 0 R /ID [<${'01'.repeat(16)}> <${'01'.repeat(16)}>] `,
    });
    const view = mount(source);
    await expect.poll(() => view.querySelector('[role=alert]')?.textContent?.trim(), { timeout: 5000 }).toBe(
      'This PDF is password-protected.',
    );
  });

  it('opens a new source in place of the old one', async () => {
    const element = document.createElement('div');
    element.style.width = '800px';
    element.style.height = '600px';
    element.style.display = 'flex';
    element.style.flexDirection = 'column';
    document.body.append(element);
    // A getter as a root prop is read reactively, so the test can change it.
    const source = ref(makePdf(['One', 'Two']));
    const app = createVaporApp(PdfView, { source: () => source.value, mode: () => 'full' });
    app.mount(element);
    host = element;
    unmount = () => app.unmount();
    await expect.poll(() => element.textContent).toContain('2 pages');
    source.value = threePages();
    await expect.poll(() => element.textContent).toContain('3 pages');
    await expect.poll(() => element.querySelectorAll('canvas').length, { timeout: 5000 }).toBe(3);
  });

  it('draws only the pages near the view of a long PDF', async () => {
    const view = mount(makePdf(Array.from({ length: 120 }, (_, index) => `Hello page ${index + 1}`)));
    await expect.poll(() => view.textContent).toContain('120 pages');
    await expect.poll(() => view.querySelectorAll('canvas').length, { timeout: 5000 }).toBeGreaterThan(0);
    expect(view.querySelectorAll('canvas').length).toBeLessThan(30);
    const scroller = view.querySelector<HTMLElement>('[tabindex="0"]');
    if (!scroller) {
      throw new Error('No scroll container');
    }
    // The placeholders already give the whole height.
    expect(scroller.scrollHeight).toBeGreaterThan(120 * 136);
    scroller.scrollTop = scroller.scrollHeight;
    await expect
      .poll(() => view.querySelector('[aria-label="Page 120"] canvas'), { timeout: 5000 })
      .not.toBeNull();
    await expect.poll(() => view.querySelector('[aria-label="Page 1"] canvas')).toBeNull();
    expect(view.querySelectorAll('canvas').length).toBeLessThan(30);
  });

  it('scrolls to a match on a page far from the view', async () => {
    const view = mount(makePdf(Array.from({ length: 120 }, (_, index) => `Hello page ${index + 1}`)));
    await expect.poll(() => searchField(view).disabled).toBe(false);
    await userEvent.fill(searchField(view), 'page 117');
    await expect.poll(() => liveText(view)).toBe('1 of 1');
    await expect
      .poll(() => view.querySelector('[aria-label="Page 117"] mark[data-current]'), { timeout: 5000 })
      .not.toBeNull();
    const scroller = view.querySelector<HTMLElement>('[tabindex="0"]');
    const mark = view.querySelector<HTMLElement>('[aria-label="Page 117"] mark[data-current]');
    const box = scroller?.getBoundingClientRect();
    const rect = mark?.getBoundingClientRect();
    expect(rect && box && rect.top >= box.top && rect.bottom <= box.bottom).toBe(true);
  });

  it('leaves the caller its buffer', async () => {
    const source = threePages();
    const view = mount(source);
    await expect.poll(() => view.textContent).toContain('3 pages');
    expect(source.byteLength).toBeGreaterThan(0);
  });
});
