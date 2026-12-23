// The live Simple: a chat whose requests and answers are written here
// (scenes.json), and beside it the window each one gets, really running.
import { stylesheet, surface } from "./draw.js";

const app = document.getElementById("live");
const $ = name => app.querySelector(`[data-part="${name}"]`);
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const wait = ms => new Promise(done => setTimeout(done, calm ? 0 : ms));

function make(tag, name, text) {
  const el = document.createElement(tag);
  if (name) el.className = name;
  if (text) el.textContent = text;
  return el;
}

// An answer's paragraphs, with **strong** and *emphasis*.
function prose(text) {
  const el = make("div", "answer");
  for (const part of text.split("\n\n")) {
    const p = make("p");
    part.split(/(\*\*.+?\*\*|\*.+?\*)/).forEach(run => {
      const strong = run.startsWith("**");
      p.append(run.startsWith("*") ? make(strong ? "strong" : "em", "", run.slice(strong ? 2 : 1, strong ? -2 : -1)) : run);
    });
    el.append(p);
  }
  return el;
}

async function main() {
  const { scenes, icons } = await (await fetch(new URL("scenes.json", import.meta.url))).json();
  const worker = new Worker(new URL("worker.js", import.meta.url), { type: "module" });
  const asked = new Map();
  let count = 0, styled;
  const ready = new Promise((done, fail) => {
    worker.onerror = () => fail(new Error("The demo could not start"));
    worker.onmessage = ({ data }) => {
      if (data.ready) return done();
      if (!data.id) return fail(new Error(data.error));
      const { resolve, reject } = asked.get(data.id);
      asked.delete(data.id);
      data.error ? reject(new Error(data.error)) : resolve(data.drawn);
    };
  });
  const ask = message => new Promise((resolve, reject) => { asked.set(++count, { resolve, reject }); worker.postMessage({ id: count, message }); });

  const pane = $("window"), log = $("log"), next = $("next"), code = $("code"), form = $("form"), field = form.querySelector("input");
  let scene, step = 0, turn = 0;

  // One message at a time; of a drag's moves, only the latest waits.
  let busy = false, queue = [];
  async function send(message) {
    const last = queue.at(-1);
    if (last && last.phase === "move" && message.phase === "move") queue.pop();
    queue.push(message);
    if (busy) return;
    busy = true;
    while (queue.length) {
      const now = turn;
      const drawn = await ask({ send: queue.shift() }).catch(broke);
      if (drawn && now === turn) draw(drawn.tree);
    }
    busy = false;
  }
  const draw = surface(pane, icons, send);

  function broke(error) {
    console.error(error);
    pane.replaceChildren(make("p", "broken", "This window stopped. Pick a request above to start again."));
  }
  const say = el => { log.append(el); log.scrollTop = log.scrollHeight; return el; };

  function offer() {
    next.replaceChildren();
    const more = scene.steps[step];
    if (more) {
      const button = make("button", "", more.ask);
      button.type = "button";
      button.onclick = () => request(more);
      next.append(button);
    }
    field.placeholder = more ? "Ask anything, or change this window" : "Pick another request above";
  }

  async function request() {
    const now = ++turn, { ask: words, answer, code: source } = scene.steps[step++];
    queue = [];
    next.replaceChildren();
    say(make("p", "asked", words));
    const work = say(make("p", "work", step === 1 ? "Building the window…" : "Changing the window…"));
    await ready;
    await wait(900);
    if (now !== turn) return;
    const drawn = await ask({ open: scene.id, step, fresh: step === 1 });
    if (now !== turn) return;
    // After live.css, so a component's look wins over the defaults.
    styled ||= document.body.appendChild(make("style"));
    styled.textContent = stylesheet(drawn.styles, "#live");
    const { chat = "right" } = drawn.tab.props;
    app.dataset.chat = chat;
    app.dataset.open = "";
    draw(drawn.tree);
    if (!calm) pane.animate([{ opacity: 0, transform: "translateY(10px)" }, { opacity: 1, transform: "none" }], { duration: 320, easing: "cubic-bezier(.2,0,0,1)" });
    code.querySelector("code").textContent = source;
    work.classList.add("done");
    work.textContent = step === 1 ? "Built the window" : "Changed the window";
    await wait(350);
    if (now !== turn) return;
    say(prose(answer));
    offer();
  }

  const tabs = scenes.map(item => {
    const button = make("button", "", item.label);
    button.type = "button";
    button.onclick = () => open(item);
    $("scenes").append(button);
    return button;
  });

  function open(item) {
    scene = item;
    step = 0;
    log.replaceChildren();
    $("title").textContent = item.label;
    tabs.forEach((tab, index) => tab.setAttribute("aria-pressed", scenes[index] === item));
    request().catch(broke);
  }

  const toggle = $("toggle");
  toggle.onclick = () => {
    code.hidden = !code.hidden;
    toggle.setAttribute("aria-expanded", !code.hidden);
    toggle.textContent = code.hidden ? "See its code" : "Back to the window";
  };
  form.onsubmit = event => {
    event.preventDefault();
    const words = field.value.trim();
    if (!words) return;
    field.value = "";
    say(make("p", "asked", words));
    say(prose("This page only knows the requests it suggests. In the app, your own agent reads what you type and builds the window for it."));
  };

  app.classList.add("running");
  open(scenes.find(item => "#" + item.id === location.hash) ?? scenes[0]);
}

// Without a worker or WebAssembly, the picture that is there stays.
main().catch(error => { console.error(error); app.classList.remove("running"); });
