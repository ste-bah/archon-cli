import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { CorpusSource, CorpusSourcePreview } from "../../api/generated/web";
import { SourcePreview } from "./SourcePreview";

// PDF.js does not run in jsdom; the viewer stands in as a marker of which branch rendered.
vi.mock("./PdfSourceView", () => ({
  PdfSourceView: ({ path }: { path: string }) => <div data-testid="pdf-view">{path}</div>,
}));

const PDF_PATH = "./corpus/papers/Alpha, A. - A paper (2020).pdf";

function source(path: string, kind: string): CorpusSource {
  return { label: path.split("/").pop() ?? path, path, kind, bytes: 4096, excerpt: null, score: 1, matchKind: "path" };
}

function preview(src: CorpusSource, previewMode: CorpusSourcePreview["previewMode"], content = ""): CorpusSourcePreview {
  return { source: src, content, lineCount: content ? content.split("\n").length : 0, truncated: false, previewAvailable: true, previewMode, policyReason: "readable" };
}

describe("corpus source preview", () => {
  it("renders a PDF source in the PDF viewer, with a link to its page view, not as text", async () => {
    const pdf = source(PDF_PATH, "pdf");
    render(<SourcePreview source={pdf} preview={preview(pdf, "pdf")} loading={false} resultCount={1} />);

    expect((await screen.findByTestId("pdf-view")).textContent).toBe(PDF_PATH);
    const link = screen.getByRole("link", { name: "Open in the page view" });
    expect(link.getAttribute("href")).toBe(`#/corpus/pdf?path=${encodeURIComponent(PDF_PATH)}&page=1`);
  });

  it("renders a text source as text, with no viewer and no page-view link", () => {
    const md = source("./docs/notes.md", "md");
    render(<SourcePreview source={md} preview={preview(md, "text", "# Notes\nbody")} loading={false} resultCount={1} />);

    expect(screen.getByText(/# Notes/)).toBeTruthy();
    expect(screen.queryByTestId("pdf-view")).toBeNull();
    expect(screen.queryByRole("link", { name: "Open in the page view" })).toBeNull();
  });
});
