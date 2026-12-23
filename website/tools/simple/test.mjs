// Runs every window of the live Simple, uses every control in it, and talks to
// its stand-in agent:
//   node website/tools/simple/test.mjs [-v]
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const live = new URL("../../site/simple/live/", import.meta.url);
const { default: createLuau } = await import(new URL("luau.js", live));
const { start } = await import(new URL("worker.js", live));
const { ideas, reply } = await import(new URL("agent.js", live));
const draw = start(await createLuau(), readFileSync(new URL("windows.txt", live), "utf8"));
const { scenes, windows, icons } = JSON.parse(readFileSync(new URL("scenes.json", live)));
const verbose = process.argv.includes("-v");

const nodes = (tree, found = []) => (found.push(tree), (tree.c || []).forEach(child => typeof child === "object" && nodes(child, found)), found);
const texts = drawn => nodes(drawn.tree).flatMap(node => [node.text, node.value]).filter(text => typeof text === "string");

let controls = 0, slowest = 0, turns = 0;
function use(source, state) {
  const drawn = draw({ open: source, state });
  assert(drawn.tab.title && drawn.styles);
  for (const node of nodes(drawn.tree)) {
    if (node.type === "icon") assert(icons[node.name], `no icon ${node.name}`);
    const message = node.msg ?? (node.pointer && { ...node.pointer, value: node.range.max, phase: "move" })
      ?? (node.accept && { ...node.accept, phase: "drop", carry: { task: "van" }, y: 0 }) ?? (node.change && { ...node.change, value: "Hi" });
    if (message === undefined) continue;
    const from = performance.now();
    assert(draw({ send: message }).tree);
    slowest = Math.max(slowest, performance.now() - from);
    controls++;
  }
}

// A chat as live.js holds it: `say` returns the reply and what is drawn.
function chat(id) {
  const now = { id, source: id && windows[id], windows, look: {} };
  let drawn = id && draw({ open: now.source });
  now.state = drawn?.state;
  return {
    get drawn() { return drawn; },
    send(message) { drawn = draw({ send: message }); now.state = drawn.state; },
    say(words) {
      const answer = reply(words, now);
      turns++;
      if (verbose) console.log(`${now.id ?? "-"} > ${words}\n    ${answer.say.replaceAll("\n", " ")}`);
      if (answer.source) {
        use(answer.source, structuredClone(answer.state));
        drawn = draw({ open: answer.source, state: answer.state });
        Object.assign(now, { id: answer.id, source: answer.source, state: drawn.state });
        for (const message of answer.send ?? []) this.send(message);
      }
      const news = answer.later?.(now.source);
      if (news) { use(news.source); drawn = draw({ open: news.source, state: now.state }); Object.assign(now, { source: news.source, state: drawn.state }); }
      return answer;
    },
  };
}
const shows = (talk, text) => assert(texts(talk.drawn).some(found => found.includes(text)), `no "${text}" in ${texts(talk.drawn)}`);
const hides = (talk, text) => assert(!texts(talk.drawn).some(found => found.includes(text)), `"${text}" is still there`);

for (const [name, source] of Object.entries(windows)) try { use(source); } catch (e) { throw new Error(name + ": " + e.message); }

// Every suggested request is understood, one after the other. "-" in front of
// a text means it must be gone.
for (const { id, steps } of scenes) {
  const talk = chat(id);
  for (const { ask } of steps.slice(1)) assert(!talk.say(ask).lost, ask);
}
for (const id of Object.keys(windows)) for (const idea of ideas(id, {})) assert(!chat(id).say(idea).lost, `${id}: ${idea}`);
for (const idea of ideas()) assert(chat().say(idea).source, idea);

const CHATS = {
  offers: [["Add a third offer from Acme, $130k, two days at home", "Acme", "$130,000 · 2 days at home"], ["Harbor went up to $125k", "$125,000"], ["Also score the commute", "The commute|Commute"], ["Fennel gets 9 for commute", "9"], ["Remove Harbor", "-Harbor"], ["I don't care about pay"], ["the team matters most"], ["which one should I take?"], ["rename Fennel to Basil", "Basil", "-Fennel"], ["put the chat on the left and make it green"]],
  run: [["show it as a calendar", "Kilometers a day"], ["make it a half marathon in 12 weeks", "21"], ["in miles please", "Miles a day", "13"], ["long runs on Friday"], ["quick runs on Sunday"], ["add a race-day list", "Bib and pins"], ["remove the race-day list", "-Bib and pins"], ["I did week 2"], ["back to the weekly view", "Week 2"], ["six weeks", "-W7"]],
  move: [["Add: call the landlord and measure the windows by March 1", "Call the landlord", "Measure the windows", "By Mar 1"], ["the van is booked", "3 of 11 done"], ["the van is not done", "2 of 11 done"], ["we haven't booked the van", "2 of 11 done"], ["don't remove the sofa", "Sell the old sofa"], ["the van is booked", "3 of 11 done"], ["I finished packing the books", "4 of 11 done"], ["remove the sofa", "-Sell the old sofa"], ["We move on April 3 instead", "Moving on Apr 3"], ["as a list by date", "Soonest first"], ["change Sofia to Ben", "Ben", "-Sofia"], ["add buy tape for Alex", "Buy tape"]],
  verbs: [["add querer", "tener"], ["show them all on one page", "quise", "6 verbs"], ["remove tener", "-tuve"], ["add three more", "8 verbs"], ["quiz me", "Pick one"], ["next"], ["start again", "0 right"]],
  toast: [["Change Maya to Anna", "Anna", "-Maya"], ["Add that they met at a bus stop in the rain", "They met at a bus stop"], ["shorter"], ["He once fixed my bike in the dark with a spoon", "with a spoon"], ["it's Tim, not Tom", "Tim", "-Tom"], ['add ]] "quotes" \\ and { braces }', "braces"], ["add [a [note]]", "note"]],
  list: [["milk, eggs and bread", "Milk", "Eggs", "Bread"], ["add coffee", "Coffee"], ["I got the milk", "1 of 4"], ["I haven't got the milk", "0 of 4"], ["got the milk", "1 of 4"], ["great, add tea", "Tea"], ["sort it"], ["remove eggs", "-Eggs"], ["clear the done ones", "-Milk"], ["call it Saturday shop", "Saturday shop"], ['add "x\\" and {y}', "{y}"], ["add red onions", "Red onions"], ["everything is done", "All done"]],
  budget: [["hotel $420 and parking $30.50", "Hotel", "$450.50"], ["5 people", "for 5"], ["add a 20% tip", "Tip", "$540.60"], ["hotel is $1,200 now", "$1,200"], ["remove parking", "-Parking"]],
  compare: [["add staying home", "Staying home"], ["score them on weather too", "Weather"], ["the first gets 9 for weather", "First one is ahead"], ["rename second one to Porto", "Porto"], ["remove staying home", "-Staying home"]],
  trip: [["Skip Santa Cruz, and add McWay Falls at the end.", "McWay Falls", "-Santa Cruz"], ["add Carmel and half moon bay", "Carmel", "Half Moon Bay"], ["add a budget for four", "About $"], ["3 nights"], ["remove the budget", "-Example prices"], ["add Paris"], ["drive it the other way"], ["remove Monterey", "-Monterey"], ["the coast is too long, skip san francisco", "-San Francisco"]],
  code: [["merge it"], ["what's not merged yet?"], ["commit it", "Committed, not pushed"], ["open a PR", "Pull request #601", "4 of 4 passed"], ["show the diff side by side"], ["merge it and remove the worktree", "-Suggest what to try in a new chat"], ["start a worktree to fix the scrollbar", "fix-scrollbar", "Nothing changed here yet."], ["open a pull request"], ["remove fix-scrollbar", "-fix-scrollbar"], ["show me simple-mcp-servers", "Pull request #615"], ["merge #609"], ["show main", "Pick a worktree to see what it changes."]],
  game: [["play again", "Your turn"], ["make it easier"], ["harder"]],
  "": [["make a game", "Your turn"], ["should I quit my job?", "Quit my job", "Don't"], ["Compare Lisbon and Porto", "Lisbon", "Porto"], ["Make a packing list", "Passport or ID"], ["Split a $180 bill between 4 people", "$45 each, for 4"], ["Plan a birthday party", "Birthday party", "Invite people"], ["add order a cake", "Order a cake"], ["I need a grocery list: rice, beans", "Rice", "Beans"], ["groceries list: milk, eggs", "Milk"], ["should I rent or buy?", "Rent", "Buy"], ["budget for Rome: flights 300, hotel 400, food $150", "$850", "Hotel"], ["create a list of books to read", "Books to read"], ["help me train for a 10k", "10 km"], ["pizza vs sushi", "Pizza", "Sushi"], ["plan a road trip to Big Sur", "Bixby Bridge"], ["show me your git worktrees", "simple-ideas"]],
};
for (const [id, talks] of Object.entries(CHATS)) {
  const talk = chat(id || undefined);
  for (const [words, ...expected] of talks) {
    assert(!talk.say(words).lost, `${id}: lost at "${words}"`);
    for (const text of expected) text[0] === "-" ? hides(talk, text.slice(1)) : text.includes("|") ? assert(text.split("|").some(one => texts(talk.drawn).includes(one)), text) : shows(talk, text);
  }
}

// Words that need no window leave it alone, and the rest is owned up to.
for (const words of ["hey hey", "hello", "thanks!", "cool", "help", "tell me a joke", "is it free?", "are you a real AI?", "what can you do", "why is the sky blue?", "what's 15% of 80"]) {
  const answer = chat("offers").say(words);
  assert(!answer.lost && !answer.source, words);
}
assert.equal(reply("what's 15% of 80", { windows }).say, "**12**");
for (const words of ["write me a novel about whales", "asdf", "book me a flight", "translate this to French", "", "((([[["]) assert(reply(words, { windows }).lost, words);
for (const id of Object.keys(windows)) assert(chat(id).say("what does the tax office say about whales").lost, id);
assert(reply("undo", { windows }).undo);
assert.equal(chat().say("make it dark").look.dark, true);

// What a visitor changed by hand stays when a request changes the window.
let talk = chat("run");
talk.send({ week: 4 });
talk.send({ tick: "4-easy" });
talk.say("Show it as a calendar, with the long runs on Saturday.");
assert(nodes(talk.drawn.tree).some(node => node.msg?.tick === "4-easy" && node.c.some(child => child.name === "check")));
talk = chat("move");
talk.send({ drop: "done", phase: "drop", carry: { task: "van" } });
talk.say("Show it as a list by date instead.");
shows(talk, "3 of 9 done");
talk = chat("toast");
talk.send({ write: true, value: "Dear Maya,\n\nMine." });
talk.say("Change Maya to Anna");
shows(talk, "Dear Anna,\n\nMine.");
talk = chat("offers");
const before = texts(talk.drawn).filter(text => /^\d+%$/.test(text));
talk.send({ weigh: "time", value: 0 });
assert.notDeepEqual(before, texts(talk.drawn).filter(text => /^\d+%$/.test(text)));

// Rows added after others went keep ids of their own.
for (const [id, first, gone, then] of [["move", "add buy tape and buy string", "remove the sofa", "add buy labels"], ["offers", "Add Acme, $120k", "remove Harbor", "Add Umbra, $120k"], ["compare", "add Porto", "remove Porto", "add Faro"]]) {
  talk = chat(id);
  const file = [first, gone, then].map(words => talk.say(words).source).at(-1);
  const names = [...file.slice(0, file.indexOf("return mod")).matchAll(/^\t\{ (?:id|key) = "([^"]+)"/gm)].map(([, name]) => name);
  assert.equal(new Set(names).size, names.length, `${id}: ${names}`);
}

// The last week keeps all of its runs, whatever days they are on.
talk = chat("run");
for (const words of ["easy runs on Monday", "quick runs on Sunday", "show it as a calendar"]) talk.say(words);
assert.equal(nodes(talk.drawn.tree).filter(node => node.msg?.tick?.startsWith("8-")).length, 3);

// A file that doesn't run leaves the last window up.
assert.throws(() => draw({ open: "return mod {" }));
assert(draw({ send: { weigh: "pay", value: 1 } }).tree);
console.log(`${Object.keys(windows).length} windows, ${controls} controls, ${turns} requests; slowest control ${slowest.toFixed(1)} ms`);
