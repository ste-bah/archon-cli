import { useMemo } from "react";
import { useSearchParams } from "react-router";
import { parseBoxParams } from "./BoxOverlay";
import { PdfSourceView } from "./PdfSourceView";

const ZOOMS = [0.75, 1, 1.5, 2];

/**
 * `#/corpus/pdf?path=<source path>&page=<n>[&box=x0,y0,x1,y1…][&space=…][&zoom=…]`
 * — open one corpus PDF at a page, optionally with boxes drawn over it.
 *
 * The path is the store's `source_path`; the page is 1-based; each `box` is in PDF points,
 * top-left origin of the page's media box, in the page's displayed space
 * (`space` defaults to `pdf-points-top-left-displayed`, the locator's space;
 * the page is shown from its media box). This is the target of
 * "show in source".
 */
export function PdfPage() {
  const [params] = useSearchParams();
  const path = params.get("path") ?? "";
  const pageParam = params.get("page");
  const page = pageParam === null ? undefined : Number(pageParam);
  const zoomParam = params.get("zoom");
  const zoom = zoomParam === null ? undefined : Number(zoomParam);
  const space = params.get("space") ?? "pdf-points-top-left-displayed";
  const boxValues = params.getAll("box");
  const { boxes, errors } = useMemo(() => parseBoxParams(boxValues, space), [boxValues.join("|"), space]);
  const zoomError = zoom !== undefined && !ZOOMS.includes(zoom) ? `zoom ${zoomParam} is not one of ${ZOOMS.join(", ")}` : undefined;

  return (
    <section className="page corpus-pdf-route">
      <header className="page-header">
        <span className="eyebrow">Corpus</span>
        <h1>PDF source</h1>
        <p className="summary corpus-pdf-path" data-testid="pdf-path">
          {path || "No source path given. Open this view as #/corpus/pdf?path=<source path>&page=<n>."}
        </p>
        {(errors.length > 0 || zoomError) && (
          <ul className="corpus-pdf-overlay-warnings" role="status" data-testid="param-warnings">
            {zoomError && <li>{zoomError}</li>}
            {errors.map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        )}
      </header>
      {path ? (
        <PdfSourceView
          path={path}
          initialPage={pageParam === null ? undefined : page}
          initialScale={zoomError ? undefined : zoom}
          boxes={boxes}
        />
      ) : (
        <div className="corpus-preview corpus-pdf-message" role="alert" data-testid="pdf-error">
          no path
        </div>
      )}
    </section>
  );
}
