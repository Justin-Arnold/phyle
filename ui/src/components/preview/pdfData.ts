/**
 * pdf.js's character maps and standard fonts, from the bundle. The content
 * security policy lets the page fetch nothing but the app's own calls, so
 * each file is a module of its own, loaded the first time a PDF needs it,
 * that holds its bytes as a data URL.
 */

type Load = () => Promise<string>;

const cMapFiles = byName(
  import.meta.glob<string>('../../../../node_modules/pdfjs-dist/cmaps/*.bcmap', {
    query: '?url&inline',
    import: 'default',
    exhaustive: true,
  }),
);

const fontFiles = byName(
  import.meta.glob<string>('../../../../node_modules/pdfjs-dist/standard_fonts/*.{pfb,ttf}', {
    query: '?url&inline',
    import: 'default',
    exhaustive: true,
  }),
);

/** The loaders by file name. */
function byName(files: Record<string, Load>): Map<string, Load> {
  return new Map(Object.entries(files).map(([path, load]) => [path.slice(path.lastIndexOf('/') + 1), load]));
}

/** The bytes of the bundled file `name` from `files`. */
async function bytesOf(files: Map<string, Load>, name: string): Promise<Uint8Array> {
  const load = files.get(name);
  if (!load) {
    throw new Error(`${name} isn't in the bundle.`);
  }
  const url = await load();
  const binary = atob(url.slice(url.indexOf(',') + 1));
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index++) {
    bytes[index] = binary.charCodeAt(index);
  }
  return bytes;
}

/** Hands pdf.js a character map it names, such as `UniJIS-UCS2-H`. */
export class BundledCMaps {
  async fetch({ name }: { name: string }): Promise<{ cMapData: Uint8Array; isCompressed: boolean }> {
    return { cMapData: await bytesOf(cMapFiles, `${name}.bcmap`), isCompressed: true };
  }
}

/** Hands pdf.js a standard font's file, such as `FoxitSymbol.pfb`. */
export class BundledFonts {
  async fetch({ filename }: { filename: string }): Promise<Uint8Array> {
    return bytesOf(fontFiles, filename);
  }
}
