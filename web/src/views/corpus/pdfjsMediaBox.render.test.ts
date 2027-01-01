// @vitest-environment node
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { afterAll, describe, expect, it } from "vitest";
import { patchWorkerToReportMediaBox } from "./pdfjsMediaBox";

/**
 * The media box patch on a real document: the installed pdfjs-dist, its worker patched exactly as
 * web/vite.config.ts patches it, opening tests/fixtures/rotated-cropped.pdf (three pages at
 * /Rotate 90, 180 and 270, a media box offset from the origin and a crop box inside it).
 * Each page must report its media box next to PDF.js's own view (the crop box), and the two
 * must differ, which is the case the patch exists for.
 */
const require = createRequire(import.meta.url);
const packageRoot = dirname(require.resolve("pdfjs-dist/package.json"));
const version = (JSON.parse(readFileSync(join(packageRoot, "package.json"), "utf8")) as { version: string }).version;
const fixture = resolve(__dirname, "../../../tests/fixtures/rotated-cropped.pdf");
const dir = mkdtempSync(join(tmpdir(), "pdfjs-media-box-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

async function pagesWith(workerFile: string) {
  const pdfjs = await import(/* @vite-ignore */ pathToFileURL(join(packageRoot, "legacy/build/pdf.mjs")).href);
  pdfjs.GlobalWorkerOptions.workerSrc = pathToFileURL(workerFile).href;
  const task = pdfjs.getDocument({ data: new Uint8Array(readFileSync(fixture)), isEvalSupported: false });
  const doc = await task.promise;
  const out: Array<{ rotate: number; view: number[]; mediaBox: unknown }> = [];
  for (let n = 1; n <= doc.numPages; n++) {
    const page = await doc.getPage(n);
    out.push({ rotate: page.rotate, view: page.view, mediaBox: page._pageInfo.mediaBox });
  }
  await task.destroy();
  return out;
}

describe(`the patched pdfjs-dist ${version} worker on a rotated, cropped page`, () => {
  it("reports each page's media box beside its crop-box view", async () => {
    const worker = join(dir, "pdf.worker.patched.mjs");
    writeFileSync(worker, patchWorkerToReportMediaBox(readFileSync(join(packageRoot, "build/pdf.worker.min.mjs"), "utf8"), version));
    const pages = await pagesWith(worker);
    expect(pages.map((p) => p.rotate)).toEqual([90, 180, 270]);
    for (const p of pages) {
      expect(p.mediaBox).toEqual([-30, -20, 642, 812]);
      expect(p.view).toEqual([10, 25, 600, 770]);
    }
  }, 30_000);
});
