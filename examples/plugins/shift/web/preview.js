// Standalone design surface with sample states. Never connects to Simple.
const storageKey = "shift-studio-v1";
const library = {
  kept: {},
  keep(values) {
    Object.assign(this.kept, values);
    try {
      localStorage.setItem(storageKey, JSON.stringify(this.kept));
    } catch {
      document.querySelector("footer small").textContent =
        "Temporary preview · Copy JSON to keep your design";
    }
  },
};
try {
  library.kept = JSON.parse(localStorage.getItem(storageKey)) || {};
} catch {
  /* Storage may be disabled for local files. */
}
const canvas = document.querySelector("canvas");
let sample = workshop(canvas);
let activeTheme;
function display() {
  const scale = Math.min(innerWidth / 14, innerHeight / 7.8);
  sample?.draw(0.32, 0.43, scale, innerWidth * 0.5, innerHeight * 0.5 + 0.86 * scale);
}
function show(theme) {
  activeTheme = theme;
  sample?.deck(
    [
      { x: -3.6, status: "Working" },
      { x: 0, status: "New reply" },
      { x: 3.6, status: "Idle" },
    ],
    theme,
  );
  display();
}
themeStudio(library, shiftPresets, show);
canvas.addEventListener("webglcontextlost", (event) => {
  event.preventDefault();
  sample = null;
});
canvas.addEventListener("webglcontextrestored", () => {
  sample = workshop(canvas);
  show(activeTheme);
});
addEventListener("resize", display);
