import { defineConfig } from "vite";

// Three builds of one set of screens: dist-site, dist-local and dist-hosted.
// Vite refuses "local" as a mode name, so that build's mode is "up".
export default defineConfig(({ mode }) => ({
  // Relative addresses: a build works under any path, such as /s/<id>/.
  base: "./",
  build: {
    outDir: `dist-${mode === "up" ? "local" : mode}`,
    emptyOutDir: true,
    target: "es2022",
    // No data: addresses and no inline script, for the content security policy.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
  },
}));
