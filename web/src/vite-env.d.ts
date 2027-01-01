/// <reference types="vite/client" />

/** The PDF.js worker's URL: the worker patched to report each page's media box (`web/vite.config.ts`). */
declare module "virtual:pdfjs-worker" {
  const url: string;
  export default url;
}
