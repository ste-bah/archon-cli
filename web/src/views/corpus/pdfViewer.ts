import { AnnotationMode, GlobalWorkerOptions, getDocument } from "pdfjs-dist";
import type { PageViewport, PDFDocumentLoadingTask, PDFPageProxy, RenderTask } from "pdfjs-dist";
// The worker, patched to report each page's media box, emitted by Vite
// as a hashed asset of this bundle, so it is served from our own origin by the
// same handler that serves the app (no CDN): `web/vite.config.ts`.
import pdfWorkerUrl from "virtual:pdfjs-worker";
import { reportedMediaBox } from "./pdfjsMediaBox";
import type { PdfRect } from "./pdfjsMediaBox";

/**
 * Root for the PDF.js runtime data (CMaps, standard fonts, WASM image
 * decoders, ICC profiles). `vite.config.ts` serves these out of `node_modules`
 * in dev and copies them into `dist/pdfjs/` at build time; nothing is fetched
 * from the network. (Ported from upstream ste-bah/archon-cli.)
 */
export const PDFJS_ASSET_BASE = `${import.meta.env.BASE_URL}pdfjs/`;

GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

/** The bytes endpoint the viewer reads a corpus PDF from (server side: `/api/corpus/source/bytes`). */
export const PDF_BYTES_ENDPOINT = "/api/corpus/source/bytes";

/**
 * Document options for a PDF the user ingested from an arbitrary URL.
 *
 * `enableScripting` is the flag PDF.js reads to decide whether a document's
 * embedded JavaScript may run (`AnnotationLayer` in `pdf.mjs` gates every JS
 * action on it). It is set here, at document construction, so it travels with
 * every consumer of these options rather than depending on a call site
 * remembering it. The version bump that closed CVE-2026-16633 is not a
 * substitute for it.
 *
 * `enableXfa` is the same decision for XFA, which is a second scripted form
 * engine inside the PDF spec.
 */
export const PDF_DOCUMENT_OPTIONS = Object.freeze({
  enableScripting: false,
  enableXfa: false,
  cMapUrl: `${PDFJS_ASSET_BASE}cmaps/`,
  cMapPacked: true,
  standardFontDataUrl: `${PDFJS_ASSET_BASE}standard_fonts/`,
  wasmUrl: `${PDFJS_ASSET_BASE}wasm/`,
  iccUrl: `${PDFJS_ASSET_BASE}iccs/`,
});

/**
 * Page render options.
 *
 * `AnnotationMode.DISABLE` is the other half of `enableScripting: false`: it
 * stops PDF.js drawing annotation appearance streams at all, so no widget,
 * link action or form field from an untrusted document reaches the DOM. The
 * viewer therefore never constructs an `AnnotationLayer`, which is the only
 * thing in PDF.js that can dispatch a document's JavaScript actions.
 */
export const PDF_RENDER_OPTIONS = Object.freeze({
  annotationMode: AnnotationMode.DISABLE,
});

/** Thrown when the bytes endpoint refuses or cannot find a source. */
export class PdfFetchError extends Error {
  constructor(
    readonly path: string,
    readonly status: number,
    detail: string,
  ) {
    super(`${path}: ${detail} (HTTP ${status})`);
    this.name = "PdfFetchError";
  }
}

/**
 * Fetch a corpus PDF's bytes. The error message always names the path, so a
 * missing file on disk is reported as such rather than as a bare status code.
 */
export async function fetchPdfBytes(path: string): Promise<ArrayBuffer> {
  const token = new URLSearchParams(window.location.search).get("token");
  const headers: Record<string, string> = { Accept: "application/pdf" };
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }
  const response = await fetch(`${PDF_BYTES_ENDPOINT}?path=${encodeURIComponent(path)}`, {
    headers,
    credentials: "same-origin",
  });
  if (!response.ok) {
    const detail = (await response.text().catch(() => "")).trim() || response.statusText || "request failed";
    throw new PdfFetchError(path, response.status, detail);
  }
  return await response.arrayBuffer();
}

export function loadPdfDocument(data: ArrayBuffer): PDFDocumentLoadingTask {
  return getDocument({ ...PDF_DOCUMENT_OPTIONS, data });
}

/**
 * Resolve a requested page against the document. A request outside 1..count
 * is an error the caller shows verbatim, never a silent clamp: a citation that
 * names page 40 of a 12-page paper is wrong and must say so.
 */
export function resolvePage(requested: number | undefined, count: number): { page: number } | { error: string } {
  if (count < 1) {
    return { error: "the document has no pages" };
  }
  const page = requested ?? 1;
  if (!Number.isInteger(page) || page < 1 || page > count) {
    return { error: `page ${String(requested)} is out of range: this document has ${count} page${count === 1 ? "" : "s"} (1–${count})` };
  }
  return { page };
}

/** A page laid out on its media box: the viewport to render with and the canvas size it fills, in canvas pixels. */
export interface MediaBoxLayout {
  viewport: PageViewport;
  width: number;
  height: number;
  mediaBox: PdfRect;
}

/**
 * Lay the page out on its MEDIA box, not on PDF.js's `view` (the crop box
 * clipped to the media box), so that the canvas is pdftotext's page, the
 * space of the ingested boxes.
 *
 * The viewport is PDF.js's own, with the page's /Rotate and the same scale, so
 * the two layouts differ by a translation only: it is moved by the offset that
 * puts the media box's displayed top-left corner at the canvas origin, and the
 * canvas is the media box's displayed size. For a page whose crop box is its
 * media box the offset is 0 and nothing changes.
 */
export function mediaBoxLayout(page: PDFPageProxy, scale: number): MediaBoxLayout {
  const mediaBox = reportedMediaBox(page);
  const onView = page.getViewport({ scale });
  const [x0, y0, x1, y1] = mediaBox;
  const corners = [
    onView.convertToViewportPoint(x0, y0),
    onView.convertToViewportPoint(x0, y1),
    onView.convertToViewportPoint(x1, y0),
    onView.convertToViewportPoint(x1, y1),
  ];
  const xs = corners.map((c) => c[0] as number);
  const ys = corners.map((c) => c[1] as number);
  const left = Math.min(...xs);
  const top = Math.min(...ys);
  return {
    viewport: page.getViewport({ scale, offsetX: -left, offsetY: -top }),
    width: Math.max(...xs) - left,
    height: Math.max(...ys) - top,
    mediaBox,
  };
}

/**
 * Draw one page onto `canvas` at `scale`, sized for the device pixel ratio.
 * The page is laid out on its media box (`mediaBoxLayout`) with its own
 * /Rotate applied, so a page stored rotated is drawn upright — the canvas
 * takes the displayed width and height of the media box. The canvas carries
 * that size in points (`data-page-width/height`, what `BoxOverlay` scales by),
 * the media box and PDF.js's view (`data-media-box`, `data-pdfjs-view`, PDF
 * user space) and which box it shows (`data-page-box="media"`).
 */
export function renderPdfPage(page: PDFPageProxy, canvas: HTMLCanvasElement, scale: number): RenderTask {
  const ratio = window.devicePixelRatio || 1;
  const { viewport, width, height, mediaBox } = mediaBoxLayout(page, scale * ratio);
  canvas.width = Math.floor(width);
  canvas.height = Math.floor(height);
  canvas.style.width = `${Math.floor(width / ratio)}px`;
  canvas.style.height = `${Math.floor(height / ratio)}px`;
  canvas.dataset.rotation = String(page.rotate);
  canvas.dataset.pageBox = "media";
  canvas.dataset.mediaBox = mediaBox.join(" ");
  canvas.dataset.pdfjsView = page.view.join(" ");
  canvas.dataset.pageWidth = String(Math.round(width / (scale * ratio)));
  canvas.dataset.pageHeight = String(Math.round(height / (scale * ratio)));
  return page.render({ ...PDF_RENDER_OPTIONS, canvas, viewport });
}
