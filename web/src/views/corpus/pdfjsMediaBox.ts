/**
 * The page's media box, from PDF.js's own parse.
 *
 * The ingested boxes are in pdftotext's space: points from the top-left of
 * the page's MEDIA box, the page's /Rotate applied. PDF.js lays a page out on
 * its `view`, the crop box clipped to the media box, and its API exposes only
 * that `view`; where the two boxes differ a box drawn on PDF.js's page lands
 * off its text by the crop box's offset. The
 * worker does read the media box (`Page.mediaBox`): this file holds the two
 * halves of making it say so.
 *
 * - `patchWorkerToReportMediaBox` (build side, `web/vite.config.ts`): adds
 *   `mediaBox` to the worker's `GetPage` reply, next to `view`. The reply is
 *   found by its shape in the minified worker; anything but exactly one match
 *   fails the build with the pdfjs-dist version named, so an upgrade that moves
 *   it is caught at build time, never shipped as a silent crop-box view.
 * - `reportedMediaBox` (runtime side, `pdfViewer.ts`): reads it off the page
 *   proxy and refuses a page without it.
 *
 * No other PDF parser: the media box comes from the same parse that renders the
 * page (encrypted object streams, xref reconstruction and the rest included).
 */

export type PdfRect = [number, number, number, number];

/**
 * The worker's `GetPage` reply as pdfjs-dist 6.x minifies it:
 * `[rotate,ref,userUnit,view]=await Promise.all([<manager>.ensure(<page>,"rotate"),…,<manager>.ensure(<page>,"view")]);return{…,view:view}`.
 * (5.x wrote the same reply as a `.then(function([rotate,ref,userUnit,view]){…})` chain.)
 */
const GET_PAGE_REPLY =
  /\[([\w$]+),([\w$]+),([\w$]+),([\w$]+)\]=await Promise\.all\(\[([\w$]+)\.ensure\(([\w$]+),"rotate"\),\5\.ensure\(\6,"ref"\),\5\.ensure\(\6,"userUnit"\),\5\.ensure\(\6,"view"\)\]\);return\{rotate:\1,ref:\2,refStr:\2\?\.toString\(\)\?\?null,userUnit:\3,view:\4\}/g;

/** The property the patched worker adds to a page's `_pageInfo`. */
export const MEDIA_BOX_FIELD = "mediaBox";

/**
 * Patch the minified PDF.js worker so that `GetPage` also returns the page's
 * media box (`Page.mediaBox`: the inheritable /MediaBox, normalised, Letter when
 * absent or invalid — the box pdftotext and pdftoppm use).
 */
export function patchWorkerToReportMediaBox(workerSource: string, pdfjsVersion: string): string {
  const found = workerSource.match(GET_PAGE_REPLY)?.length ?? 0;
  if (found !== 1) {
    throw new Error(
      `pdfjs-dist ${pdfjsVersion}: the worker's GetPage reply was found ${found} times, not once, so the worker cannot be made ` +
        `to report the media box. Update GET_PAGE_REPLY in web/src/views/corpus/pdfjsMediaBox.ts for this version.`,
    );
  }
  return workerSource.replace(
    GET_PAGE_REPLY,
    (_match, rotate: string, ref: string, userUnit: string, view: string, manager: string, page: string) =>
      `[${rotate},${ref},${userUnit},${view},archonMediaBox]=await Promise.all([${manager}.ensure(${page},"rotate"),` +
      `${manager}.ensure(${page},"ref"),${manager}.ensure(${page},"userUnit"),${manager}.ensure(${page},"view"),` +
      `${manager}.ensure(${page},"${MEDIA_BOX_FIELD}")]);` +
      `return{rotate:${rotate},ref:${ref},refStr:${ref}?.toString()??null,userUnit:${userUnit},view:${view},${MEDIA_BOX_FIELD}:archonMediaBox}`,
  );
}

/** The part of `PDFPageProxy` this reads: the worker's reply is kept as `_pageInfo`. */
export interface PageWithInfo {
  pageNumber: number;
  _pageInfo?: Record<string, unknown>;
}

/**
 * The media box the patched worker reported for `page`, as `[x0, y0, x1, y1]`
 * in PDF user space. A page without one is an error that names the cause: the
 * viewer must not fall back to the crop box, which is the bug this exists for.
 */
export function reportedMediaBox(page: PageWithInfo): PdfRect {
  const box = page._pageInfo?.[MEDIA_BOX_FIELD];
  if (
    !Array.isArray(box) ||
    box.length !== 4 ||
    !box.every((v) => typeof v === "number" && Number.isFinite(v)) ||
    (box[2] as number) <= (box[0] as number) ||
    (box[3] as number) <= (box[1] as number)
  ) {
    throw new Error(
      `page ${page.pageNumber}: the PDF.js worker did not report the page's media box (got ${JSON.stringify(box)}); ` +
        `the worker must be the one web/vite.config.ts patches, or the boxes would be drawn on the crop box`,
    );
  }
  return [box[0], box[1], box[2], box[3]] as PdfRect;
}
