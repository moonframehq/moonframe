// Builds dist/ from the packages package-lock.json pins; see UPSTREAM.md.
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { gzipSync } from "node:zlib";
import { build } from "esbuild";

const here = import.meta.dirname;
const upstream = path.join(here, "node_modules/@excalidraw/excalidraw/dist/prod");
const LEFT_OUT = new Set([
  "Assistant", // the toolbars', which take the system's
  "Liberation", // a stand-in for Helvetica, which macOS has
  "Xiaolai", // 12 MB of Chinese handwriting: the system's font draws it
]);

// Excalidraw 0.18 asks for a frame forever, for the laser pointers of people
// it is shared with. Alone, there are none: let the loop end.
const LASER = "onFrame(){this.updateCollabTrails()}";
const LASER_ENDS =
  "onFrame(){return this.app.state.collaborators.size===0||(this.updateCollabTrails(),!1)}";

const moonframe = {
  name: "moonframe",
  setup(build) {
    // Mermaid (`ui.diagram` draws it) and every language but English.
    build.onResolve({ filter: /\/mermaid-to-excalidraw|locales\// }, (args) =>
      /locales\/en/.test(args.path) ? undefined : { path: args.path, namespace: "left-out" });
    build.onLoad({ filter: /.*/, namespace: "left-out" }, () => ({
      contents: "export default {}; export const parseMermaidToExcalidraw = () => { throw new Error('not in this build'); };",
    }));
    build.onLoad({ filter: /excalidraw\/dist\/prod\/index\.js$/ }, (args) => {
      const text = fs.readFileSync(args.path, "utf8");
      if (text.split(LASER).length !== 2) throw new Error("the laser patch no longer fits");
      return { contents: text.replace(LASER, LASER_ENDS), loader: "js" };
    });
  },
};

const result = await build({
  absWorkingDir: here,
  entryPoints: { excalidraw: "src/entry.jsx" },
  outdir: "out",
  write: false,
  bundle: true,
  minify: true,
  legalComments: "none",
  format: "iife",
  target: "safari16",
  conditions: ["production"],
  metafile: true,
  define: {
    "process.env.NODE_ENV": '"production"',
    "import.meta.url": '"moonframe-excalidraw://app/"',
  },
  loader: { ".woff2": "empty" },
  plugins: [moonframe],
});

const fonts = {};
for (const family of fs.readdirSync(path.join(upstream, "fonts")).sort()) {
  if (LEFT_OUT.has(family)) continue;
  for (const file of fs.readdirSync(path.join(upstream, "fonts", family)).sort()) {
    if (file.endsWith(".woff2")) {
      fonts[file] = fs.readFileSync(path.join(upstream, "fonts", family, file)).toString("base64");
    }
  }
}

const read = (file) => fs.readFileSync(path.join(here, "src", file));
const files = {
  "boot.js": read("boot.js"),
  "excalidraw.css": result.outputFiles.find((f) => f.path.endsWith(".css")).contents,
  "excalidraw.js": result.outputFiles.find((f) => f.path.endsWith(".js")).contents,
  "fonts.js": Buffer.from(`window.__moonframeFonts=${JSON.stringify(fonts)};`),
  "index.html": read("index.html"),
};
const dist = path.join(here, "dist");
fs.rmSync(dist, { recursive: true, force: true });
fs.mkdirSync(dist);
const sums = [];
for (const [name, bytes] of Object.entries(files)) {
  // The sum is of the file, not of its gzip, which differs by zlib.
  sums.push(`${createHash("sha256").update(bytes).digest("hex")}  ${name}`);
  fs.writeFileSync(path.join(dist, `${name}.gz`), gzipSync(bytes, { level: 9 }));
}
fs.writeFileSync(path.join(dist, "SHA256SUMS"), `${sums.join("\n")}\n`);

// The licenses of the fonts and of every package with a line in the bundle.
// Some publish theirs in their repository only: licenses/ has those.
const own = (file) => fs.readFileSync(path.join(here, "licenses", `${file}.txt`), "utf8").trim();
const elsewhere = (title) =>
  title.startsWith("@excalidraw/") ? "excalidraw"
  : title.startsWith("@radix-ui/") ? "radix-ui"
  : title === "fuzzy" ? "fuzzy"
  : null;
const packages = new Map();
for (const output of Object.values(result.metafile.outputs)) {
  for (const [input, { bytesInOutput }] of Object.entries(output.inputs)) {
    const at = input.lastIndexOf("node_modules/");
    if (at < 0 || !bytesInOutput) continue;
    const [scope, name] = input.slice(at + 13).split("/");
    const folder = path.join(here, input.slice(0, at + 13), scope.startsWith("@") ? `${scope}/${name}` : scope);
    const { name: title, version, license } = JSON.parse(fs.readFileSync(path.join(folder, "package.json"), "utf8"));
    const file = fs.readdirSync(folder).find((f) => /^licen[cs]e/i.test(f));
    const text = file ? fs.readFileSync(path.join(folder, file), "utf8").trim() : elsewhere(title) && own(elsewhere(title));
    if (!text) throw new Error(`${title} has no license: add it to licenses/`);
    packages.set(`${title} ${version}`, { license: license ?? "MIT", text });
  }
}
const list = [
  ["Fonts: Cascadia Code, Excalifont, Lilita One, Nunito, Virgil", { license: "OFL-1.1", text: own("fonts-OFL") }],
  ["Font: Comic Shanns", { license: "MIT", text: own("comic-shanns") }],
  ...[...packages].sort(([a], [b]) => (a < b ? -1 : 1)),
];
fs.writeFileSync(path.join(here, "LICENSES.txt"), `${list
  .map(([title, { license, text }]) => `${title} (${license})\n${"-".repeat(60)}\n${text}`)
  .join("\n\n\n")}\n`);
for (const [name, bytes] of Object.entries(files)) {
  console.log(name, bytes.length, fs.statSync(path.join(dist, `${name}.gz`)).size);
}
