import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { describe, expect, it } from "vitest";
import { patchWorkerToReportMediaBox, reportedMediaBox } from "./pdfjsMediaBox";

/** The worker patch fits the installed pdfjs-dist exactly once, and the viewer refuses a page without a media box. */
const require = createRequire(import.meta.url);
const packageRoot = dirname(require.resolve("pdfjs-dist/package.json"));
const version = (JSON.parse(readFileSync(join(packageRoot, "package.json"), "utf8")) as { version: string }).version;
const worker = readFileSync(join(packageRoot, "build", "pdf.worker.min.mjs"), "utf8");

describe("patchWorkerToReportMediaBox", () => {
  it(`adds mediaBox to the GetPage reply of pdfjs-dist ${version}, once, and changes nothing else`, () => {
    const patched = patchWorkerToReportMediaBox(worker, version);
    expect(patched.match(/,mediaBox:archonMediaBox\}/g)).toHaveLength(1);
    expect(patched.match(/\.ensure\([\w$]+,"mediaBox"\)\]\)/g)).toHaveLength(1);
    // take the three insertions out again and the shipped worker is back, byte for byte
    const unpatched = patched
      .replace(/,[\w$]+\.ensure\([\w$]+,"mediaBox"\)/, "")
      .replace(",archonMediaBox]", "]")
      .replace(",mediaBox:archonMediaBox}", "}");
    expect(unpatched === worker).toBe(true);
  });

  it("fails, naming the version, when the reply is not found exactly once", () => {
    const moved = worker.replace(/userUnit:([\w$]+),view:/, "userUnit:$1,pageView:");
    expect(() => patchWorkerToReportMediaBox(moved, "9.9.9")).toThrow(/pdfjs-dist 9\.9\.9: the worker's GetPage reply was found 0 times, not once/);
    expect(() => patchWorkerToReportMediaBox(worker + worker, "9.9.9")).toThrow(/found 2 times/);
  });
});

describe("reportedMediaBox", () => {
  it("returns the media box the worker reported", () => {
    expect(reportedMediaBox({ pageNumber: 3, _pageInfo: { view: [41.9, 46.5, 637.18, 840.2], mediaBox: [33.4, 38, 645.68, 848.7] } })).toEqual([33.4, 38, 645.68, 848.7]);
  });

  it.each([
    ["absent (an unpatched worker)", { view: [0, 0, 612, 792] }],
    ["not four numbers", { mediaBox: [0, 0, 612] }],
    ["not finite", { mediaBox: [0, 0, Number.NaN, 792] }],
    ["empty", { mediaBox: [0, 0, 0, 792] }],
  ])("refuses a media box that is %s", (_what, info) => {
    expect(() => reportedMediaBox({ pageNumber: 7, _pageInfo: info })).toThrow(/page 7: the PDF\.js worker did not report the page's media box/);
  });
});
