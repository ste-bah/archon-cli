import { ChevronLeft, ChevronRight } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import type { PDFDocumentLoadingTask, PDFDocumentProxy } from "pdfjs-dist";
import { StatusPill } from "../../components/StatusPill";
import { BoxOverlay } from "./BoxOverlay";
import type { OverlayBox } from "./BoxOverlay";
import { fetchPdfBytes, loadPdfDocument, renderPdfPage, resolvePage } from "./pdfViewer";
import "./PdfSourceView.css";

const SCALES = [0.75, 1, 1.5, 2] as const;
const NO_BOXES: OverlayBox[] = [];

type DocumentState =
  | { status: "loading" }
  | { status: "ready"; document: PDFDocumentProxy }
  | { status: "error"; message: string };

interface PdfSourceViewProps {
  /** Source path as the store records it (`./corpus/<folder>/<file>.pdf`). */
  path: string;
  /** Page to open (1-based). Out of range is an error, not a clamp. */
  initialPage?: number;
  /** Zoom to open at (one of the menu's values; default 1). */
  initialScale?: number;
  /** Boxes to draw over the page, in the page's displayed point space. */
  boxes?: OverlayBox[];
}

/**
 * Page-by-page PDF viewer for a corpus source (ported from upstream
 * ste-bah/archon-cli `PdfSourceView.tsx`).
 *
 * One page is rasterised at a time rather than the whole document: a corpus
 * PDF can be hundreds of pages, and a canvas per page would cost more memory
 * than the document itself.
 */
export function PdfSourceView({ path, initialPage, initialScale, boxes = NO_BOXES }: PdfSourceViewProps) {
  const state = usePdfDocument(path);
  const [page, setPage] = useState<number>(initialPage ?? 1);
  const [scale, setScale] = useState<number>(initialScale ?? 1);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const pageCount = state.status === "ready" ? state.document.numPages : 0;

  useEffect(() => {
    setPage(initialPage ?? 1);
  }, [path, initialPage]);

  const resolved = state.status === "ready" ? resolvePage(page, pageCount) : undefined;
  const pageError = resolved && "error" in resolved ? resolved.error : undefined;
  const { error: renderError, tick: renderTick } = usePageRender(
    state.status === "ready" && !pageError ? state.document : undefined,
    canvasRef,
    page,
    scale,
  );

  if (state.status === "error") {
    return (
      <div className="corpus-preview corpus-pdf-message" role="alert" data-testid="pdf-error">
        {state.message}
      </div>
    );
  }

  return (
    <div className="corpus-pdf" data-testid="pdf-view">
      <div className="corpus-pdf-controls">
        <button
          type="button"
          aria-label="Previous page"
          disabled={page <= 1}
          onClick={() => setPage((current) => Math.max(1, current - 1))}
        >
          <ChevronLeft size={16} aria-hidden="true" />
        </button>
        <StatusPill tone={state.status === "ready" ? "good" : "muted"}>
          <span data-testid="pdf-page-pill">
            {state.status === "loading" ? "loading" : `page ${page} of ${pageCount}`}
          </span>
        </StatusPill>
        <button
          type="button"
          aria-label="Next page"
          disabled={pageCount === 0 || page >= pageCount}
          onClick={() => setPage((current) => Math.min(pageCount, current + 1))}
        >
          <ChevronRight size={16} aria-hidden="true" />
        </button>
        <select
          aria-label="Zoom"
          value={String(scale)}
          onChange={(event) => setScale(Number(event.target.value))}
        >
          {SCALES.map((value) => (
            <option key={value} value={String(value)}>
              {Math.round(value * 100)}%
            </option>
          ))}
        </select>
      </div>
      <div className="corpus-preview corpus-pdf-page">
        {pageError || renderError ? (
          <span className="corpus-pdf-message" role="alert" data-testid="pdf-error">
            {pageError ?? renderError}
          </span>
        ) : (
          <div className="corpus-pdf-stage" key={path}>
            {/* keyed by path: a new document gets a fresh canvas, so no stale data-rendered
               or page size from the previous document can be read while it loads */}
            <canvas ref={canvasRef} aria-label={`PDF page ${page}`} data-testid="pdf-canvas" />
            {boxes.length > 0 && <BoxOverlay canvasRef={canvasRef} renderTick={renderTick} boxes={boxes} />}
          </div>
        )}
      </div>
    </div>
  );
}

/**
 * Fetch the bytes and open the document.
 *
 * The loading task, not the document proxy, owns the worker, so it is the
 * thing destroyed when `path` changes — otherwise every source click leaks a
 * worker.
 */
function usePdfDocument(path: string): DocumentState {
  const [state, setState] = useState<DocumentState>({ status: "loading" });

  useEffect(() => {
    let cancelled = false;
    let task: PDFDocumentLoadingTask | undefined;
    setState({ status: "loading" });

    fetchPdfBytes(path)
      .then((bytes) => {
        if (cancelled) {
          return undefined;
        }
        task = loadPdfDocument(bytes);
        return task.promise;
      })
      .then((document) => {
        if (document && !cancelled) {
          setState({ status: "ready", document });
        }
      })
      .catch((error: unknown) => {
        if (!cancelled) {
          setState({ status: "error", message: describe(error) });
        }
      });

    return () => {
      cancelled = true;
      void task?.destroy();
    };
  }, [path]);

  return state;
}

/**
 * Draw the current page, cancelling an in-flight render on every change.
 * `tick` increments after every completed render so overlays can re-measure.
 */
function usePageRender(
  document: PDFDocumentProxy | undefined,
  canvasRef: RefObject<HTMLCanvasElement | null>,
  page: number,
  scale: number,
): { error: string | undefined; tick: number } {
  const [error, setError] = useState<string>();
  const [tick, setTick] = useState(0);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!document || !canvas) {
      return;
    }
    let cancelled = false;
    setError(undefined);
    delete canvas.dataset.rendered;

    const task = document.getPage(page).then((loaded) => {
      if (cancelled) {
        return undefined;
      }
      const render = renderPdfPage(loaded, canvas, scale);
      return render.promise.then(
        () => {
          if (!cancelled) {
            canvas.dataset.rendered = String(page);
            setTick((t) => t + 1);
          }
          return render;
        },
        (reason: unknown) => {
          // A cancelled render is the expected outcome of paging quickly.
          if (!cancelled) {
            setError(describe(reason));
          }
          return render;
        },
      );
    }).catch((reason: unknown) => {
      // The page could not be fetched or laid out (a worker that does not report the
      // media box): say so instead of leaving a blank canvas.
      if (!cancelled) {
        setError(describe(reason));
      }
      return undefined;
    });

    return () => {
      cancelled = true;
      void task.then((render) => render?.cancel()).catch(() => undefined);
    };
  }, [document, canvasRef, page, scale]);

  return { error, tick };
}

function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
