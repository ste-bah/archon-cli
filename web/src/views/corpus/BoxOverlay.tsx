import { useLayoutEffect, useState } from "react";
import type { RefObject } from "react";

/**
 * Coordinate spaces the overlay knows how to draw. Both are PDF points with a
 * top-left origin in the page's DISPLAYED space (the page's /Rotate applied)
 * of the page's MEDIA box, which is the space `pdftotext -tsv`,
 * the locator and the block layer's `bbox_json` all use, and the
 * space `renderPdfPage` draws in (it lays the page out on its media box, not on
 * PDF.js's crop box). Anything else is not drawn.
 */
export const KNOWN_COORD_SPACES = ["pdf-points-top-left-displayed", "pdf-native"] as const;

export interface OverlayBox {
  /** [x0, y0, x1, y1] in PDF points, top-left origin, displayed space. */
  bbox: [number, number, number, number];
  coordSpace: string;
  label?: string;
}

interface BoxOverlayProps {
  /** The rendered page: the PDF canvas. */
  canvasRef: RefObject<HTMLElement | null>;
  /** Bumps whenever the canvas was (re)rendered, so the overlay re-measures. */
  renderTick: number;
  boxes: OverlayBox[];
}

interface Placed {
  index: number;
  left: number;
  top: number;
  width: number;
  height: number;
  /** The box as drawn, in PDF points, after clipping to the page. */
  drawn: [number, number, number, number];
  clipped: boolean;
  label?: string;
}

/**
 * Draw boxes over the rendered page.
 *
 * The canvas carries the displayed page size in points
 * (`data-page-width/height`, set by `renderPdfPage`) and is shown at some CSS
 * size; the scale between them is the only transform. A box that leaves the
 * page is clipped to it and flagged; a box in an unknown coordinate space is
 * not drawn and a warning names the space — nothing is guessed.
 */
export function BoxOverlay({ canvasRef, renderTick, boxes }: BoxOverlayProps) {
  const [placed, setPlaced] = useState<Placed[]>([]);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [scale, setScale] = useState<number>(0);

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !canvas.dataset.rendered) {
      setPlaced([]);
      setScale(0);
      return;
    }
    const pageWidth = Number(canvas.dataset.pageWidth);
    const pageHeight = Number(canvas.dataset.pageHeight);
    const cssWidth = canvas.clientWidth;
    if (!pageWidth || !pageHeight || !cssWidth) {
      setPlaced([]);
      setScale(0);
      return;
    }
    const s = cssWidth / pageWidth;
    const out: Placed[] = [];
    const warn: string[] = [];
    boxes.forEach((box, index) => {
      if (!(KNOWN_COORD_SPACES as readonly string[]).includes(box.coordSpace)) {
        warn.push(`box ${index + 1}: coord_space "${box.coordSpace}" is not drawable (known: ${KNOWN_COORD_SPACES.join(", ")})`);
        return;
      }
      const [x0, y0, x1, y1] = box.bbox;
      if (![x0, y0, x1, y1].every(Number.isFinite) || x1 <= x0 || y1 <= y0) {
        warn.push(`box ${index + 1}: degenerate bbox [${box.bbox.join(", ")}] not drawn`);
        return;
      }
      const cx0 = Math.max(0, Math.min(pageWidth, x0));
      const cy0 = Math.max(0, Math.min(pageHeight, y0));
      const cx1 = Math.max(0, Math.min(pageWidth, x1));
      const cy1 = Math.max(0, Math.min(pageHeight, y1));
      const clipped = cx0 !== x0 || cy0 !== y0 || cx1 !== x1 || cy1 !== y1;
      if (clipped) {
        warn.push(`box ${index + 1}: [${box.bbox.join(", ")}] leaves the ${pageWidth} × ${pageHeight} pt page — clipped`);
      }
      if (cx1 <= cx0 || cy1 <= cy0) {
        warn.push(`box ${index + 1}: entirely off the page — not drawn`);
        return;
      }
      out.push({
        index,
        left: cx0 * s,
        top: cy0 * s,
        width: (cx1 - cx0) * s,
        height: (cy1 - cy0) * s,
        drawn: [cx0, cy0, cx1, cy1],
        clipped,
        label: box.label,
      });
    });
    setPlaced(out);
    setWarnings(warn);
    setScale(s);
  }, [canvasRef, renderTick, boxes]);

  return (
    <>
      {warnings.length > 0 && (
        <ul className="corpus-pdf-overlay-warnings" role="status" data-testid="overlay-warnings">
          {warnings.map((w) => (
            <li key={w}>{w}</li>
          ))}
        </ul>
      )}
      <div
        className="corpus-pdf-overlay"
        data-testid="overlay"
        data-scale={scale}
        data-drawn={placed.length}
        aria-hidden="true"
      >
        {placed.map((p) => (
          <div
            key={p.index}
            className={p.clipped ? "corpus-pdf-box corpus-pdf-box--clipped" : "corpus-pdf-box"}
            data-testid="overlay-box"
            data-index={p.index}
            data-clipped={p.clipped ? "true" : "false"}
            data-x0={p.drawn[0]}
            data-y0={p.drawn[1]}
            data-x1={p.drawn[2]}
            data-y1={p.drawn[3]}
            style={{ left: `${p.left}px`, top: `${p.top}px`, width: `${p.width}px`, height: `${p.height}px` }}
            title={p.label}
          />
        ))}
      </div>
    </>
  );
}

/** Parse repeated `box=x0,y0,x1,y1` query values; malformed ones are reported, not dropped silently. */
export function parseBoxParams(values: string[], coordSpace: string): { boxes: OverlayBox[]; errors: string[] } {
  const boxes: OverlayBox[] = [];
  const errors: string[] = [];
  values.forEach((value, i) => {
    const parts = value.split(",").map((v) => Number(v.trim()));
    if (parts.length !== 4 || !parts.every(Number.isFinite)) {
      errors.push(`box ${i + 1}: "${value}" is not x0,y0,x1,y1`);
      return;
    }
    boxes.push({ bbox: [parts[0] as number, parts[1] as number, parts[2] as number, parts[3] as number], coordSpace });
  });
  return { boxes, errors };
}
