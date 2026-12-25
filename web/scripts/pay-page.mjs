// The pay page is served one folder down, at /pay/<reference>, so its copy of
// the page reaches the files of the build one folder up. GitHub Pages shows
// 404.html for an address it has no file for, which gives the site that page.
import { copyFileSync, readFileSync, writeFileSync } from "node:fs";

for (const build of ["site", "local", "hosted"]) {
  const dir = new URL(`../dist-${build}/`, import.meta.url);
  const page = readFileSync(new URL("index.html", dir), "utf8").replaceAll('="./', '="../');
  writeFileSync(new URL("pay.html", dir), page);
  if (build === "site") copyFileSync(new URL("pay.html", dir), new URL("404.html", dir));
}
