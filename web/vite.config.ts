import { createHash } from "node:crypto";
import { cpSync, createReadStream, existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import react from "@vitejs/plugin-react";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";
import { patchWorkerToReportMediaBox } from "./src/views/corpus/pdfjsMediaBox";

const PDFJS_RUNTIME_DIRS = ["cmaps", "standard_fonts", "wasm", "iccs"] as const;

/**
 * Serve and copy the PDF.js runtime data.
 *
 * PDF.js fetches CMaps, the standard font programs, its WASM image decoders
 * and ICC profiles at render time. Left unconfigured it reaches for Mozilla's
 * CDN; these come from our own origin instead, which is what makes the
 * `default-src 'self'` shell CSP survivable: in dev the middleware serves
 * them out of `node_modules/pdfjs-dist` under `<base>pdfjs/`, and the build
 * copies them into `dist/pdfjs/`. The viewer works with no network at all.
 */
function pdfjsRuntimeAssets(): Plugin {
  const require = createRequire(import.meta.url);
  const packageRoot = dirname(require.resolve("pdfjs-dist/package.json"));
  return {
    name: "archon-pdfjs-runtime-assets",
    configureServer(server) {
      const prefix = `${server.config.base}pdfjs/`;
      server.middlewares.use((req, res, next) => {
        const url = (req.url ?? "").split("?")[0] ?? "";
        if (!url.startsWith(prefix)) {
          next();
          return;
        }
        const rel = decodeURIComponent(url.slice(prefix.length));
        const dir = rel.split("/")[0] ?? "";
        const file = join(packageRoot, rel);
        if (!(PDFJS_RUNTIME_DIRS as readonly string[]).includes(dir) || rel.includes("..") || !existsSync(file)) {
          res.statusCode = 404;
          res.end();
          return;
        }
        res.setHeader("Cache-Control", "no-cache");
        createReadStream(file).pipe(res);
      });
    },
    writeBundle(options) {
      const outDir = options.dir ?? "dist";
      for (const directory of PDFJS_RUNTIME_DIRS) {
        cpSync(join(packageRoot, directory), join(outDir, "pdfjs", directory), {
          recursive: true,
        });
      }
    },
  };
}

/** The module `pdfViewer.ts` imports the worker's URL from. */
const PDFJS_WORKER_MODULE = "virtual:pdfjs-worker";

/**
 * Serve and emit the PDF.js worker patched to report each page's media box
 * (the patch and why: `src/views/corpus/pdfjsMediaBox.ts`).
 *
 * `virtual:pdfjs-worker` exports the worker's URL, on our own origin as before
 * (no CDN): in dev a middleware serves the patched worker under
 * `<base>pdfjs-worker/`; the build emits it as `assets/pdf.worker.min-<sha>.mjs`.
 * The patch runs once, when the config loads, so a pdfjs-dist whose worker it
 * does not fit stops the dev server and the build alike.
 */
function pdfjsWorkerReportingMediaBox(): Plugin {
  const require = createRequire(import.meta.url);
  const packageRoot = dirname(require.resolve("pdfjs-dist/package.json"));
  const { version } = JSON.parse(readFileSync(join(packageRoot, "package.json"), "utf8")) as { version: string };
  const source = patchWorkerToReportMediaBox(readFileSync(join(packageRoot, "build", "pdf.worker.min.mjs"), "utf8"), version);
  const builtName = `assets/pdf.worker.min-${createHash("sha256").update(source).digest("hex").slice(0, 8)}.mjs`;
  const resolvedId = `\0${PDFJS_WORKER_MODULE}`;
  let base = "/";
  let building = false;
  return {
    name: "archon-pdfjs-worker-media-box",
    configResolved(config) {
      base = config.base;
      building = config.command === "build";
    },
    resolveId(id) {
      return id === PDFJS_WORKER_MODULE ? resolvedId : undefined;
    },
    load(id) {
      if (id !== resolvedId) {
        return undefined;
      }
      if (building) {
        this.emitFile({ type: "asset", fileName: builtName, source });
        return `export default ${JSON.stringify(`${base}${builtName}`)};`;
      }
      return `export default ${JSON.stringify(`${base}pdfjs-worker/pdf.worker.min.mjs`)};`;
    },
    configureServer(server) {
      const path = `${server.config.base}pdfjs-worker/pdf.worker.min.mjs`;
      server.middlewares.use((req, res, next) => {
        if ((req.url ?? "").split("?")[0] !== path) {
          next();
          return;
        }
        res.setHeader("Content-Type", "text/javascript");
        res.setHeader("Cache-Control", "no-cache");
        res.end(source);
      });
    },
  };
}

export default defineConfig({
  base: "/static/",
  plugins: [react(), pdfjsRuntimeAssets(), pdfjsWorkerReportingMediaBox()],
  server: {
    host: "127.0.0.1",
    port: 5173,
    proxy: {
      "/api": "http://127.0.0.1:8421",
      "/health": "http://127.0.0.1:8421",
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks(id) {
          const normalizedId = id.replaceAll("\\", "/");
          if (
            normalizedId.includes("/node_modules/react/")
            || normalizedId.includes("/node_modules/react-dom/")
            || normalizedId.includes("/node_modules/react-router/")
          ) {
            return "react";
          }
          if (normalizedId.includes("/node_modules/@tanstack/react-query/")) {
            return "query";
          }
          return undefined;
        },
      },
    },
  },
  test: {
    environment: "jsdom",
    globals: true,
    include: ["src/**/*.test.{ts,tsx}"],
    passWithNoTests: true,
  },
});
