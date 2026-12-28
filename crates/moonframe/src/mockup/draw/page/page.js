const mode = { now: "auto" };
const bodies = [];
function picture(variant) {
  const img = document.createElement("img");
  img.alt = variant.title;
  // The style sizes the picture by its shape, to fit the window's height.
  img.onload = () => img.style.setProperty("--ratio", img.naturalWidth / img.naturalHeight);
  const light = variant.light || variant.dark;
  const dark = variant.dark || variant.light;
  if (mode.now === "auto" && variant.light && variant.dark) {
    const pic = document.createElement("picture");
    const source = document.createElement("source");
    source.media = "(prefers-color-scheme: dark)";
    source.srcset = dark;
    img.src = light;
    pic.append(source, img);
    return pic;
  }
  img.src = mode.now === "dark" ? dark : light;
  return img;
}
function draw() {
  bodies.forEach(([node, variant]) => node.replaceChildren(picture(variant)));
}
const question = `Apply this mockup${MOCKUP.ask ? ` of "${MOCKUP.ask}"` : ""} (${MOCKUP.file})`;
const root = document.getElementById("variants");
const list = MOCKUP.variants.map((variant) => {
  const body = document.createElement("div");
  body.className = "mf-shot";
  body.style.setProperty("--w", `${variant.width}px`);
  bodies.push([body, variant]);
  return { id: variant.id, title: `${variant.id} · ${variant.title}`, note: variant.note, body };
});
if (window.HerdrKit) {
  window.HerdrKit.variants(root, list, { question });
} else {
  root.className = "mf-cards";
  list.forEach((variant) => {
    const card = document.createElement("section");
    card.className = "mf-card";
    const head = document.createElement("div");
    head.className = "mf-head";
    const name = document.createElement("strong");
    name.textContent = variant.title;
    const pick = document.createElement("button");
    pick.textContent = "Pick";
    pick.onclick = () => {
      const choice = `${question}: ${variant.title}`;
      const failed = () => {
        pick.textContent = "Copy failed";
        window.prompt("Copy this choice to the agent:", choice);
      };
      if (!navigator.clipboard) return failed();
      navigator.clipboard.writeText(choice).then(() => { pick.textContent = "Copied"; }, failed);
    };
    head.append(name, pick);
    card.append(head, variant.body);
    if (variant.note) {
      const note = document.createElement("p");
      note.textContent = variant.note;
      card.append(note);
    }
    root.append(card);
  });
}
document.getElementById("title").textContent = MOCKUP.ask || "Mockups";
document.querySelectorAll("[data-mode]").forEach((button) => {
  button.onclick = () => {
    mode.now = button.dataset.mode;
    document.querySelectorAll("[data-mode]").forEach((other) =>
      other.setAttribute("aria-pressed", String(other === button)));
    draw();
  };
});

// One mockup large, the others as thumbnails that swap it in place.
const cards = [...root.children];
const strip = document.getElementById("strip");
let shown = 0;
// Scrolls the strip alone: `scrollIntoView` would move the page too, and
// lose the place being compared in a tall mockup.
function reveal(thumb) {
  const box = strip.getBoundingClientRect();
  const at = thumb.getBoundingClientRect();
  const past = (start, end, from, to) => Math.min(0, start - from) || Math.max(0, end - to);
  strip.scrollBy(
    past(at.left, at.right, box.left, box.right),
    past(at.top, at.bottom, box.top, box.bottom),
  );
}
function show(index) {
  shown = (index + cards.length) % cards.length;
  cards.forEach((card, at) => card.toggleAttribute("data-shown", at === shown));
  [...strip.children].forEach((thumb, at) =>
    thumb.setAttribute("aria-pressed", String(at === shown)));
  reveal(strip.children[shown]);
}
MOCKUP.variants.forEach((variant, index) => {
  const thumb = document.createElement("button");
  const body = document.createElement("div");
  bodies.push([body, variant]);
  const name = document.createElement("span");
  name.textContent = `${variant.id} · ${variant.title}`;
  thumb.title = name.textContent;
  thumb.append(body, name);
  thumb.onclick = () => show(index);
  strip.append(thumb);
});
strip.hidden = cards.length < 2;
draw();
if (cards.length) show(0);
// The kit marks the picked card: its thumbnail says so too.
root.addEventListener("click", () => {
  cards.forEach((card, at) =>
    strip.children[at].toggleAttribute("data-picked", card.hasAttribute("data-picked")));
});
addEventListener("keydown", (event) => {
  if (event.metaKey || event.ctrlKey || event.altKey || !cards.length) return;
  if (event.target instanceof Element
    && event.target.closest("input, textarea, select, [contenteditable]")) return;
  // Up and down still scroll a mockup taller than the window.
  const scrolls = document.documentElement.scrollHeight > innerHeight;
  const steps = { ArrowLeft: -1, ArrowRight: 1, ...(scrolls ? {} : { ArrowUp: -1, ArrowDown: 1 }) };
  const step = steps[event.key];
  const letter = MOCKUP.variants.findIndex((variant) => variant.id === event.key.toUpperCase());
  if (!step && letter < 0) return;
  event.preventDefault();
  show(step ? shown + step : letter);
});
