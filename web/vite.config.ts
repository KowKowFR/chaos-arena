import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  build: {
    // Font subsets load on demand (unicode-range). Inlining the small ones
    // would ship them to everyone inside the render-blocking stylesheet.
    assetsInlineLimit: (filePath) =>
      /\.woff2?$/.test(filePath) ? false : undefined,
  },
  test: {
    environment: "jsdom",
    // Process CSS in tests so stylesheets can be read (`?raw`) and checked
    // against the design tokens.
    css: true,
    setupFiles: ["./src/test/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
