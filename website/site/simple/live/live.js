// The live Simple: a small chat that grows into the window the agent writes.
// The agent is agent.js; scenes.json has a few chats written in full.
import { difference, ideas, reply } from "./agent.js";
import { stylesheet, surface } from "./draw.js";

const live = document.getElementById("live"), app = live.querySelector(".app");
const $ = name => live.querySelector(`[data-part="${name}"]`);
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const wait = ms => new Promise(done => setTimeout(done, calm ? 0 : ms));

function make(tag, name, text) {
  const el = document.createElement(tag);
  if (name) el.className = name;
  if (text) el.textContent = text;
  if (tag === "button") el.type = "button";
  return el;
}

// An answer's paragraphs, with **strong** and *emphasis*, word after word.
function prose(text) {
  const el = make("div", "answer");
  let words = 0;
  for (const part of text.split("\n\n")) {
    const p = make("p");
    for (const run of part.split(/(\*\*.+?\*\*|\*.+?\*)/)) {
      const strong = run.startsWith("**"), plain = !run.startsWith("*"), into = plain ? p : make(strong ? "strong" : "em");
      for (const word of (plain ? run : run.slice(strong ? 2 : 1, strong ? -2 : -1)).split(/(?<=\s)/)) {
        const span = make("span", "", word);
        span.style.animationDelay = words++ * 22 + "ms";
        into.append(span);
      }
      if (!plain) p.append(into);
    }
    el.append(p);
  }
  return el;
}

async function main() {
  const { scenes, windows, icons } = await (await fetch(new URL("scenes.json", import.meta.url))).json();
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

  const pane = $("window"), log = $("log"), next = $("next"), code = $("code"), form = $("form"), field = form.querySelector("input"), toggle = $("toggle");
  // The open chat: its window's file and state, what it was before each
  // request, and the scene's requests still to come.
  let chat, turn = 0, line = Promise.resolve();
  let look = { dark: true };

  // One message at a time; of a drag's moves, only the latest waits.
  let busy = false, queue = [];
  async function send(message) {
    if (!chat.id) return;
    const last = queue.at(-1);
    if (last && last.phase === "move" && message.phase === "move") queue.pop();
    queue.push(message);
    if (busy) return;
    busy = true;
    while (queue.length) {
      const now = chat;
      const drawn = await ask({ send: queue.shift() }).catch(console.error);
      if (drawn && now === chat) show(drawn);
    }
    busy = false;
  }
  const draw = surface(pane, icons, send);
  function show(drawn) {
    chat.state = drawn.state;
    draw(drawn.tree);
    if (drawn.link) open(drawn.link, "_blank", "noopener");
  }

  function dress(wanted) {
    look = wanted;
    live.dataset.look = look.dark ? "dark" : "light";
    look.accent ? live.style.setProperty("--accent", look.accent) : live.style.removeProperty("--accent");
    pane.style.zoom = look.zoom ?? 1;
  }

  const say = el => { log.append(el); log.scrollTop = log.scrollHeight; return el; };

  // The file as it is now, with the lines the last request wrote marked.
  function list(before = "") {
    const old = new Set(before.split("\n"));
    code.replaceChildren(...chat.source.split("\n").map(text => make("span", before && text.trim() && !old.has(text) ? "new" : "", text + "\n")));
  }
  function flip(open) {
    code.hidden = !open;
    toggle.setAttribute("aria-expanded", open);
    toggle.textContent = open ? "Back to the window" : "See its code";
    if (open) (code.querySelector(".new") ?? code).scrollIntoView({ block: "nearest" });
  }
  toggle.onclick = () => flip(code.hidden);

  // Simple's card for a file it wrote. The window's opens the code.
  function card(name, before, now) {
    const { added, removed } = difference(before, now), el = make(name === "main.luau" ? "button" : "p", "card");
    el.append(make("span", "ok", "✓"), make("span", "file", "Write " + name));
    if (added) el.append(make("span", "added", "+" + added));
    if (removed) el.append(make("span", "removed", "−" + removed));
    if (name === "main.luau") { el.title = "See the window's code"; el.onclick = () => flip(code.hidden); }
    return el;
  }

  // What the agent ran, as the app lists it.
  function ran(command) {
    const el = make("p", "card");
    el.append(make("span", "ok", "✓"), make("span", "file command", command));
    return el;
  }

  // Puts a window's file on screen; the window grows for the first one. A chat
  // left meanwhile puts nothing in the next one.
  async function put(id, source, state, messages = []) {
    const now = chat;
    let drawn = await ask({ open: source, state });
    for (const message of messages) if (now === chat) drawn = await ask({ send: message });
    if (now !== chat) return;
    const first = !chat.id, other = chat.id !== id, before = other ? "" : chat.source;
    // After live.css, so a component's look wins over the defaults.
    styled ||= document.body.appendChild(make("style"));
    if (drawn.styles) styled.textContent = stylesheet(drawn.styles, "#live");
    live.dataset.chat = drawn.tab.props.chat;
    live.dataset.open = "";
    Object.assign(chat, { id, source });
    // Another window starts afresh: a map tells it the driving times again.
    if (other) pane.replaceChildren();
    show(drawn);
    list(before);
    if (other) flip(false);
    if (!calm) pane.animate([{ opacity: other ? 0 : .4, transform: other ? "translateY(14px)" : "none" }, { opacity: 1, transform: "none" }], { duration: first ? 520 : 320, easing: "cubic-bezier(.2,0,0,1)" });
  }

  // Whether a suggestion would still do something to this window.
  function changes(tip) {
    const { source, state, send, look: wanted } = reply(tip, { ...chat, windows, look });
    return source !== chat.source || state !== chat.state || send?.length || wanted;
  }

  function offer() {
    const step = chat.steps[0], tips = ideas(chat.id, look).filter(tip => !chat.used.has(tip) && changes(tip));
    const some = [...step ? [step.ask] : [], ...tips.slice(0, step ? 2 : chat.id ? 3 : 5)];
    next.replaceChildren(...some.map((words, index) => {
      const chip = make("button", step && !index ? "first" : "", words);
      chip.onclick = () => request(words);
      return chip;
    }));
    field.placeholder = chat.talked ? "Ask anything, or change this window" : "What’s the idea?";
  }

  /** Sends `words`; a request waits for the answers before it. */
  function request(words) {
    const now = turn;
    line = line.then(() => now === turn && answer(words, now)).catch(error => { console.error(error); if (now === turn) say(prose("Something broke on this page. Start again with **New chat**.")); });
  }

  async function answer(words, now) {
    const step = chat.steps[0]?.ask === words ? chat.steps.shift() : undefined;
    chat.used.add(words);
    chat.talked = true;
    live.dataset.talk = "";
    next.replaceChildren();
    say(make("p", "asked", words));
    const work = say(make("p", "work", "Working…")), from = performance.now();
    await Promise.all([ready, wait(650)]);
    if (now !== turn) return;

    const was = { id: chat.id, source: chat.source, state: chat.state, look };
    let back;
    let done = step?.window ? { id: step.window, source: windows[step.window], state: {}, say: step.answer } : reply(words, { ...chat, windows, look });
    if (step) done.say = step.answer;
    if (done.undo) {
      back = chat.past.pop();
      done = back ? { ...back, say: "It's back the way it was." } : { say: "There's nothing to undo yet." };
      // Only the look changed: what they did in the window since stays.
      if (back?.dressed) done.source = undefined;
      else if (back && !back.id) { flip(false); delete live.dataset.open; chat.id = chat.source = chat.state = undefined; }
    }
    // A look from before is whole; one asked for changes a part.
    const wanted = done.look && (back ? done.look : { ...look, ...done.look });
    const restyled = wanted && Object.keys({ ...look, ...wanted }).some(key => wanted[key] !== look[key]);
    const edited = done.source && (done.source !== chat.source || done.state !== chat.state || done.send?.length);
    if (!back && (edited || restyled)) chat.past.push({ ...was, dressed: !edited });

    if (wanted) {
      if (restyled) {
        const lines = kept => Object.entries(kept).map(pair => pair.join()).join("\n");
        work.before(card("style.luau", lines(look), lines(wanted)));
      }
      dress(wanted);
    }
    for (const command of done.ran ?? []) { work.before(ran(command)); log.scrollTop = log.scrollHeight; await wait(260); }
    if (now !== turn) return;
    if (edited) {
      const before = chat.id === done.id ? chat.source : "";
      try {
        // What they did in the window while this one worked stays.
        await put(done.id, done.source, done.state === was.state ? chat.state : done.state, done.send);
        if (now !== turn) return;
        if (before !== done.source) work.before(card("main.luau", before, done.source));
      } catch (error) {
        console.error(error);
        if (now !== turn) return;
        if (!back) restyled ? chat.past.at(-1).dressed = true : chat.past.pop();
        done.say = "That edit didn't run, so I left the window as it was.";
      }
      await wait(250);
      if (now !== turn) return;
    }
    work.before(prose(done.say));
    work.classList.add("done");
    work.textContent = `Worked ${Math.max(1, Math.round((performance.now() - from) / 1000))}s`;
    // A window changed in the visitor's own way leaves the written chat.
    if (!step && edited) chat.steps = [];
    offer();
    log.scrollTop = log.scrollHeight;
    if (done.later) wait(3500).then(() => { line = line.then(() => now === turn && report(done.id, done.later)).catch(console.error); });
  }

  // What the agent comes back with by itself, such as checks that finished.
  // It holds for the versions an undo goes back to as well.
  async function report(id, later) {
    for (const kept of chat.past) if (kept.id === id) kept.source = later(kept.source)?.source ?? kept.source;
    const now = chat, before = chat.source, news = chat.id === id && later(before);
    if (!news) return;
    await put(id, news.source, chat.state);
    if (now !== chat) return;
    say(card("main.luau", before, news.source));
    say(prose(news.say));
  }

  // A new chat: empty, or one of the scenes.
  function begin(scene) {
    turn++;
    queue = [];
    line = Promise.resolve();
    chat = { steps: scene ? scene.steps.map((step, index) => index ? step : { ...step, window: scene.id }) : [], used: new Set(), past: [] };
    log.replaceChildren();
    delete live.dataset.open;
    delete live.dataset.talk;
    live.dataset.chat = "right";
    flip(false);
    $("title").textContent = scene?.steps[0].ask ?? "";
    tabs.forEach((tab, index) => tab.setAttribute("aria-pressed", scenes[index] === scene));
    offer();
    if (scene) request(scene.steps[0].ask);
  }

  const tabs = scenes.map(scene => {
    const button = make("button", "", scene.label);
    button.onclick = () => begin(scene);
    $("scenes").append(button);
    return button;
  });
  const fresh = $("new");
  fresh.innerHTML = icons["square-pen"];
  fresh.onclick = () => { begin(); field.focus({ preventScroll: true }); };
  form.querySelector("button").innerHTML = icons["arrow-up"];
  form.onsubmit = event => {
    event.preventDefault();
    const words = field.value.trim();
    if (!words) return;
    field.value = "";
    $("title").textContent ||= words;
    request(words);
  };

  dress(look);
  live.classList.add("running");
  begin(scenes.find(scene => "#" + scene.id === location.hash) ?? scenes[0]);
}

// The film's own play button, over its poster; without it, the video's.
{
  const video = document.querySelector("#film video"), play = document.querySelector("#film .play"), start = () => { play.hidden = true; video.play().catch(() => video.focus()); };
  if (play) {
    play.hidden = false;
    play.onclick = start;
    video.onplay = () => { play.hidden = true; };
    document.querySelector('.actions [href="#film"]').addEventListener("click", start);
  }
}

// Without a worker or WebAssembly, the picture that is there stays.
main().catch(error => { console.error(error); live.classList.remove("running"); });
