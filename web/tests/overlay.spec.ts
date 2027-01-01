import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { mockApi } from "./mockApi";

/**
 * Box overlay: the browser half of an overlay harness whose other half is a Python script.
 *
 * Reads the cases file named by OVERLAY_CASES (one case = a PDF, a page, a zoom
 * and boxes in PDF points), opens each in the page view with the boxes as
 * `box=` params, waits for the render, measures every drawn box's DOM rectangle
 * against the canvas's rectangle and converts it back to PDF points through the
 * canvas's displayed page size. Writes OVERLAY_OUT with the measured boxes,
 * clipped flags and warnings; the Python side crops those boxes with pdftotext
 * (the separate read) and compares with the sentence. Without OVERLAY_CASES the
 * fixed edge-case tests still run (clipping, unknown coordinate space).
 */
const ROOT = fileURLToPath(new URL("../..", import.meta.url));

interface Case {
  id: string;
  path: string;
  page: number;
  zoom: number;
  space: string;
  boxes: Array<[number, number, number, number]>;
}

interface Measured {
  id: string;
  zoom: number;
  scale: number;
  pageWidth: number;
  pageHeight: number;
  rotation: number;
  boxes: Array<{ index: number; measured: [number, number, number, number]; drawn: [number, number, number, number]; clipped: boolean }>;
  warnings: string[];
  error?: string;
}

async function serveBytesFromDisk(page: Page) {
  await page.route("**/api/corpus/source/bytes**", async (route) => {
    const url = new URL(route.request().url());
    const path = url.searchParams.get("path") ?? "";
    const file = resolve(ROOT, path.replace(/^\.\//, ""));
    if (!path || !existsSync(file)) {
      await route.fulfill({ status: 404, contentType: "text/plain", body: `failed to read source: ${path}: No such file` });
      return;
    }
    await route.fulfill({ status: 200, contentType: "application/pdf", body: readFileSync(file) });
  });
}

function url(c: { path: string; page: number; zoom?: number; space?: string; boxes: Array<[number, number, number, number]> }) {
  const q = new URLSearchParams({ path: c.path, page: String(c.page) });
  if (c.zoom !== undefined) {
    q.set("zoom", String(c.zoom));
  }
  if (c.space) {
    q.set("space", c.space);
  }
  for (const b of c.boxes) {
    q.append("box", b.join(","));
  }
  return `./#/corpus/pdf?${q.toString()}`;
}

async function measure(page: Page, c: Case): Promise<Measured> {
  await page.goto(url(c));
  const canvas = page.getByTestId("pdf-canvas");
  await expect(canvas).toHaveAttribute("data-rendered", String(c.page), { timeout: 30_000 });
  // the overlay re-measures after the render tick; wait for it to have placed boxes or warned
  await page.waitForFunction(() => {
    const o = document.querySelector('[data-testid="overlay"]');
    return o !== null && Number(o.getAttribute("data-scale")) > 0;
  }, undefined, { timeout: 10_000 });
  return await page.evaluate((id) => {
    const canvas = document.querySelector('[data-testid="pdf-canvas"]') as HTMLCanvasElement;
    const overlay = document.querySelector('[data-testid="overlay"]') as HTMLElement;
    const cr = canvas.getBoundingClientRect();
    const pageWidth = Number(canvas.dataset.pageWidth);
    const pageHeight = Number(canvas.dataset.pageHeight);
    const scale = cr.width / pageWidth;
    const boxes = Array.from(document.querySelectorAll('[data-testid="overlay-box"]')).map((el) => {
      const r = (el as HTMLElement).getBoundingClientRect();
      const d = (el as HTMLElement).dataset;
      return {
        index: Number(d.index),
        measured: [
          (r.left - cr.left) / scale,
          (r.top - cr.top) / scale,
          (r.right - cr.left) / scale,
          (r.bottom - cr.top) / scale,
        ] as [number, number, number, number],
        drawn: [Number(d.x0), Number(d.y0), Number(d.x1), Number(d.y1)] as [number, number, number, number],
        clipped: d.clipped === "true",
      };
    });
    const warnings = Array.from(document.querySelectorAll('[data-testid="overlay-warnings"] li')).map((li) => li.textContent ?? "");
    return {
      id,
      zoom: 0,
      scale: Number(overlay.dataset.scale),
      pageWidth,
      pageHeight,
      rotation: Number(canvas.dataset.rotation),
      boxes,
      warnings,
    };
  }, c.id);
}

test.describe("box overlay", () => {
  test.beforeEach(async ({ page }) => {
    await mockApi(page);
    await serveBytesFromDisk(page);
  });

  const casesPath = process.env.OVERLAY_CASES;
  const outPath = process.env.OVERLAY_OUT;
  if (casesPath) {
    const cases = JSON.parse(readFileSync(casesPath, "utf8")) as Case[];
    test(`measures ${cases.length} case(s) from ${casesPath}`, async ({ page }) => {
      test.setTimeout(60_000 + cases.length * 15_000);
      expect(cases.length).toBeGreaterThan(0);
      const results: Measured[] = [];
      for (const c of cases) {
        try {
          const m = await measure(page, c);
          m.zoom = c.zoom;
          results.push(m);
        } catch (error) {
          results.push({ id: c.id, zoom: c.zoom, scale: 0, pageWidth: 0, pageHeight: 0, rotation: 0, boxes: [], warnings: [], error: String(error) });
        }
      }
      if (outPath) {
        writeFileSync(outPath, JSON.stringify(results, null, 1));
      }
      expect(results.filter((r) => r.error).map((r) => `${r.id}: ${r.error}`)).toEqual([]);
    });
  }

  test("a box off the page is clipped and flagged", async ({ page }) => {
    const c: Case = { id: "clip", path: "./web/tests/fixtures/rotated-90.pdf", page: 1, zoom: 1, space: "pdf-points-top-left-displayed", boxes: [[700, 500, 900, 700]] };
    const m = await measure(page, c);
    expect(m.pageWidth).toBe(792);
    expect(m.pageHeight).toBe(612);
    expect(m.boxes).toHaveLength(1);
    expect(m.boxes[0]?.clipped).toBe(true);
    expect(m.boxes[0]?.drawn).toEqual([700, 500, 792, 612]);
    expect(m.warnings.join("\n")).toMatch(/leaves the 792 × 612 pt page — clipped/);
    await expect(page.getByTestId("overlay-box")).toHaveClass(/corpus-pdf-box--clipped/);
  });

  test("a box entirely off the page is not drawn, and says so", async ({ page }) => {
    const c: Case = { id: "off", path: "./web/tests/fixtures/rotated-90.pdf", page: 1, zoom: 1, space: "pdf-points-top-left-displayed", boxes: [[900, 700, 950, 720]] };
    const m = await measure(page, c);
    expect(m.boxes).toHaveLength(0);
    expect(m.warnings.join("\n")).toMatch(/entirely off the page — not drawn/);
  });

  test("an unknown coordinate space draws nothing and shows a warning", async ({ page }) => {
    const c: Case = { id: "space", path: "./web/tests/fixtures/rotated-90.pdf", page: 1, zoom: 1, space: "bottom-left-mediabox", boxes: [[100, 100, 200, 120]] };
    const m = await measure(page, c);
    expect(m.boxes).toHaveLength(0);
    expect(m.warnings.join("\n")).toMatch(/coord_space "bottom-left-mediabox" is not drawable/);
  });

  test("a malformed box parameter is reported", async ({ page }) => {
    await page.goto("./#/corpus/pdf?path=./web/tests/fixtures/rotated-90.pdf&page=1&box=1,2,3");
    await expect(page.getByTestId("param-warnings")).toContainText('box 1: "1,2,3" is not x0,y0,x1,y1');
  });
});
