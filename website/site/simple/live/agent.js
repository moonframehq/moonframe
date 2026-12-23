// The stand-in for an agent on this page. No model runs here: it knows some
// phrasings, and answers the rest by saying so. What it does is real, though:
// like Simple's agent it edits the window's Luau file, and the page runs it.
//
//   reply(words, chat) -> { say, source?, state?, send?, look?, offers? }
//
// `chat` is { id, source, state, windows, look }: the open window, if any.

const quote = text => '"' + text.replace(/[\\"]/g, "\\$&").replace(/\s+/g, " ") + '"';
const capital = text => text.charAt(0).toUpperCase() + text.slice(1);
const plain = text => text.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
const tidy = text => text.trim().replace(/^(?:and|the|an?|some|my|our|to)\s+/i, "").replace(/(?:[\s.!?,;:]|\b(?:too|as well|also|please|instead|again))+$/i, "").trim();
const count = (number, one) => `${number} ${one}${number === 1 ? "" : "s"}`;
const NUMBERS = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
const digits = text => text.replace(new RegExp(`\\b(${NUMBERS.join("|")})\\b`, "gi"), word => NUMBERS.indexOf(word.toLowerCase()));
const amount = text => {
  const found = /\$?\s?(\d[\d,]*(?:\.\d+)?)\s?(k\b)?/i.exec(text);
  return found && Number(found[1].replace(/,/g, "")) * (found[2] ? 1000 : 1);
};
const pieces = text => [...new Set(text.split(/\s*(?:,|;|\n|&|\band\b)\s*/i).map(tidy).filter(Boolean).map(item => capital(item.slice(0, 60))))].slice(0, 12);
const joined = items => items.length < 2 ? items.join("") : items.slice(0, -1).join(", ") + " and " + items.at(-1);
const strong = items => joined(items.map(item => `**${item.replace(/\*/g, "")}**`));

// The tables at the top of a window's file: one row a line.
const block = name => new RegExp(`(local ${name} = \\{\\n)([\\s\\S]*?)(^\\})`, "m");
const lines = (source, name) => block(name).exec(source)[2].split("\n").filter(line => line.trim());
const write = (source, name, rows) => source.replace(block(name), (_, open, __, close) => open + rows.map(row => row + "\n").join("") + close);
const field = (line, key) => { const found = new RegExp(`\\b${key} = "((?:[^"\\\\]|\\\\.)*)"`).exec(line); return found && found[1].replace(/\\(.)/g, "$1"); };
const constant = (source, name, value) => source.replace(new RegExp(`(local ${name} = ).*`), (_, open) => open + value);
const valueOf = (source, name) => new RegExp(`local ${name} = "?([^"\\n]*)`).exec(source)[1];

// The row someone means by some of its words, or nothing.
const DULL = new Set("the a an to of for and my our in on at with is it that this one from as be done".split(" "));
const stem = word => word.replace(/(?<=\w{3})(?:ing|ed|es|s)$/, "");
function find(rows, name, words) {
  const said = new Set((plain(words).match(/[a-z0-9]+/g) ?? []).map(stem));
  let best, most = 0;
  for (const row of rows) {
    const own = (plain(name(row)).match(/[a-z0-9]+/g) ?? []).filter(word => !DULL.has(word));
    const share = own.filter(word => said.has(stem(word))).length / own.length;
    if (share > most) [best, most] = [row, share];
  }
  return most >= 0.3 ? best : undefined;
}

// "It is not done", "I haven't started".
const NOT = /\b(?:not|never|undo|(?:has|have|had|is|are|was|were|did|do|does)nt)\b|n't\b/i;

// Names for new rows that neither the file nor what the window kept uses.
function unused(at) {
  const given = new Set(), known = at.source + JSON.stringify(at.state);
  return base => {
    let name = base;
    for (let next = 2; given.has(name) || new RegExp(`\\b${name}\\b`).test(known); next++) name = base + next;
    given.add(name);
    return name;
  };
}

const ADD = /\b(?:add|include|put in|also need|we need|i need|don'?t forget|remember|throw in)\b:?\s*(?:an?other\s+)?(.+)/i;
const REMOVE = /\b(?:remove|delete|drop|take (?:out|off)|get rid of|forget about|lose|without|scrap)\b\s*(.+)/i;
const RENAME = /\b(?:rename|change|replace|swap|call|turn)\s+(.+?)\s+(?:to|with|into|for|as)\s+(.+)/i;
// Things a window is made of, not things on it: those take a real agent.
const PART = /^(?:an?|the|some|more)?\s*(?:column|chart|button|map|timer|clock|graph|photo|picture|image|search|sidebar|tab|filter|game)s?\b/i;
const after = (words, pattern) => { const found = pattern.exec(words); return found && !PART.test(found[1]) && found[1].replace(/\b(?:to|from|on|in) (?:the|my|this) (?:list|board|window|budget|plan|page|comparison)\b/i, "").trim(); };

const DAYS = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DATE = /\b(?:by|on|before|to)?\s*((?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*)\.? (\d{1,2})\b(?:st|nd|rd|th)?/i;
function date(words) {
  const found = DATE.exec(words), month = found && MONTHS.indexOf(found[1].slice(0, 3).toLowerCase());
  return found && { said: found[0], due: (month + 1) * 100 + Number(found[2]), text: capital(MONTHS[month]) + " " + Number(found[2]) };
}

const VERBS = {
  dar: ["él", "dio", ["dió", "daba", "dio", "dado"], "He gave. It takes -er endings, with no accent."],
  estar: ["yo", "estuve", ["estuve", "esté", "estaba", "estuvo"], "I was. The stem changes to estuv-."],
  poner: ["ella", "puso", ["ponió", "puse", "ponía", "puso"], "She put. The stem changes to pus-."],
  querer: ["yo", "quise", ["querí", "quise", "quería", "quiso"], "I wanted, or tried to. The stem changes to quis-."],
  saber: ["nosotros", "supimos", ["sabimos", "sabíamos", "supimos", "supieron"], "We found out. The stem changes to sup-."],
  traer: ["ellos", "trajeron", ["trajeron", "trayeron", "trajieron", "traían"], "They brought. After j the i drops out."],
  venir: ["tú", "viniste", ["veniste", "venías", "vino", "viniste"], "You came. The stem changes to vin-."],
  ver: ["yo", "vi", ["ví", "vi", "veía", "vio"], "I saw. It is short, so it needs no accent."],
};

// Along Highway 1, north to south: what the map of the trip covers.
const COAST = [
  ["San Francisco", 37.7749, -122.4194, "Where it starts"],
  ["Half Moon Bay", 37.4636, -122.4286, "Cliffs, and a first coffee"],
  ["Santa Cruz", 36.9741, -122.0308, "Lunch, and a walk by the sea"],
  ["Monterey", 36.6002, -121.8947, "The harbor and the aquarium"],
  ["Carmel", 36.5552, -121.9233, "White sand, and somewhere to eat"],
  ["Bixby Bridge", 36.3714, -121.9019, "Stop for the view"],
  ["Big Sur", 36.2704, -121.8081, "Redwoods and cliffs"],
  ["McWay Falls", 36.1577, -121.672, "A short walk to the waterfall"],
  ["San Simeon", 35.6852, -121.168, "Elephant seals on the beach"],
];

const slug = text => plain(text).replace(/^(?:fix|add|make|build|try)?\s*(?:the |a |an )?/, match => match.trim().split(" ")[0] === "fix" ? "fix " : "").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").split("-").slice(0, 4).join("-");
const put = (line, key, value) => new RegExp(`\\b${key} = `).test(line) ? line.replace(new RegExp(`\\b${key} = (?:"[^"]*"|\\d+)`), () => `${key} = ${value}`) : line.replace(/ \},$/, () => `, ${key} = ${value} },`);

// Each window's own requests. They change `at.source`, `at.state` or
// `at.send`, and say what they did.
const EDITS = {
  offers(words, at) {
    const offers = lines(at.source, "OFFERS"), name = row => field(row, "name");
    if (/^(?:so |ok |and )?(?:which|what should|who wins|should i)\b/i.test(words)) {
      const total = offer => lines(at.source, "MATTERS").reduce((all, row) => { const key = field(row, "key"); return all + (at.state.weight?.[key] ?? 5) * Number(new RegExp(`\\b${key} = (\\d+)`).exec(offer)?.[1] ?? 5); }, 0);
      const [first, second] = [...offers].sort((a, b) => total(b) - total(a));
      return at.say(!second ? `There's only ${name(first)} left.` : total(first) === total(second) ? "It's a tie, with what you told me. Which one would you miss?" : `**${name(first)}**, with the sliders where you put them. If that's a disappointment, that tells you something too.`);
    }
    if (/^(?:add|include|there'?s) (?:an?other|a|one more|a third|a new)(?: job)?(?: offer| one| job)?[.!]?$/i.test(words)) return at.say('Which one? Tell me who, how much, and how many days at home, like "Acme, $120k, two days at home".');
    const pay = amount(words.replace(/\b\d+[- ]?(?:days?|%)/gi, "")), about = find(offers, name, words);
    const rate = salary => Math.max(1, Math.min(10, Math.round((salary - 63000) / 7000)));
    const gone = after(words, REMOVE);
    if (gone) {
      const row = find(offers, name, gone);
      if (row && offers.length > 1) {
        at.source = write(at.source, "OFFERS", offers.filter(other => other !== row));
        return at.say(`**${name(row)}** is out. The others didn't change.`);
      }
      const matters = lines(at.source, "MATTERS"), matter = find(matters, row => field(row, "label"), gone);
      if (matter && matters.length > 1) {
        at.source = write(at.source, "MATTERS", matters.filter(other => other !== matter));
        return at.say(`I don't count **${field(matter, "label").toLowerCase()}** any more.`);
      }
    }
    if (about && pay >= 1000) {
      at.source = at.source.replace(about, () => about.replace(/\$[\d,]+/, () => "$" + pay.toLocaleString("en-US")).replace(/pay = \d+/, `pay = ${rate(pay)}`));
      return at.say(`**${name(about)}** is at $${pay.toLocaleString("en-US")} now, and its score moved with it.`);
    }
    if (pay >= 20000) {
      if (offers.length > 3) return at.say("Four fit side by side here. Tell me which one to drop first.");
      const called = /\b(?:from|at|by|in|called|named|with)[: ]+([A-Z][\w&'-]*)/.exec(words)?.[1] ?? words.match(/\b[A-Z][a-z][\w&'-]*/g)?.find(word => !/^(?:Add|Another|There|Also|And|What|They|Compare|Include|My|New|One|The|Then|This|Third|Fourth)$/.test(word)) ?? "New offer";
      const remote = /\b(?:fully |all |100% )?remote\b/i.test(words), home = Number(/(\d) days? (?:at home|from home|remote|wfh)/i.exec(digits(words))?.[1] ?? 0), short = /\b(?:4|four)[- ]day\b/i.test(words);
      const where = home ? count(home, "day") + " at home" : remote ? "fully remote" : "in the office";
      const scores = `pay = ${rate(pay)}, time = ${Math.min(10, (short ? 7 : 4) + (home ? 1 : remote ? 2 : 0))}, remote = ${home ? Math.min(10, home * 2) : remote ? 10 : 1}, growth = 6, people = 6`;
      at.source = write(at.source, "OFFERS", [...offers, `\t{ key = "${unused(at)("offer")}", name = ${quote(called)}, about = "$${pay.toLocaleString("en-US")} · ${where} · ${short ? 4 : 5}-day week", ${scores} },`]);
      return at.say(`**${called}** is in, next to the others.\n\nI gave it 6 for growth and for the team, because you haven't said. What are they like?`);
    }
    const matters = lines(at.source, "MATTERS"), label = row => field(row, "label");
    const extra = /\b(?:add|also (?:score|count|compare|consider)|include|consider|factor in|what about)\b\s+(.+)/i.exec(words)?.[1];
    const known = row => ({ pay: /\b(?:pay|money|salary|salaries)\b/i, time: /\b(?:time|hours|life|family|kids)\b/i, remote: /\b(?:home|remote|office|commut\w+)\b/i, growth: /\b(?:grow\w*|career|learn\w*)\b/i, people: /\b(?:team|people|colleagues|boss|manager)\b/i })[field(row, "key")]?.test(words);
    const row = find(matters, label, words) ?? matters.find(known);
    const score = /\b(?:to|is|gets?|deserves|=|a)\s*(\d+)(?:\s*(?:\/|out of)\s*10)?\b/i.exec(digits(words));
    if (row && about && score) {
      const key = field(row, "key"), value = Math.min(10, Number(score[1]));
      const changed = new RegExp(`\\b${key} = \\d+`).test(about) ? about.replace(new RegExp(`\\b${key} = \\d+`), `${key} = ${value}`) : about.replace(/ \},$/, `, ${key} = ${value} },`);
      at.source = at.source.replace(about, () => changed);
      return at.say(`**${name(about)}** has ${value} out of 10 for ${label(row).toLowerCase()} now.`);
    }
    if (row) {
      const low = /\b(?:don'?t|doesn'?t|didn'?t|do not|not|less|least|ignore|no|never|nothing|stop)\b/i.test(words), high = /\b(?:hate|matters?|care|important|most|more|everything|key|love|need|all|want|only)\b/i.test(words);
      if (low || high) {
        const value = low ? (/\bless\b/i.test(words) ? 2 : 0) : 10;
        at.send.push({ weigh: field(row, "key"), value });
        return at.say(low ? `Fine, **${label(row).toLowerCase()}** counts for ${value ? "little" : "nothing"} now. Watch the scores.` : `I put **${label(row).toLowerCase()}** all the way up. Watch the scores.`);
      }
    }
    if (extra) {
      const item = capital(tidy(extra).replace(/^(?:for|a score for|a row for)\s+/i, "").slice(0, 28)), key = unused(at)("m" + (plain(item).match(/[a-z]+/g) ?? ["x"]).join(""));
      if (matters.length > 7) return at.say("Eight things is plenty to weigh at once. Take one out first.");
      at.source = write(at.source, "MATTERS", [...matters, `\t{ key = "${key}", label = ${quote(item)}, weight = 5 },`]);
      return at.say(`**${item}** counts too now. Every offer starts at 5 out of 10, so tell me how each one does, like "${name(offers[0])} gets 8 for ${item.toLowerCase()}".`);
    }
  },

  run(words, at) {
    if (/\b(?:[1-7]|one|two|four|five|six|seven) (?:runs|times|days) (?:a|per|each) week\b/i.test(words)) return at.say("Three runs a week is all I can lay out on this page. Your own agent would rebuild the plan.");
    const text = digits(words), set = (name, value) => { at.source = constant(at.source, name, value); };
    let did = false;
    const say = line => { did = true; at.say(line); };
    if (/\bcalendar|month\b|grid/i.test(text)) { set("VIEW", '"calendar"'); say("It's a calendar now. Click a run to tick it."); }
    else if (/\b(?:by week|weekly|week by week|chart|bars?|graph)\b/i.test(text)) { set("VIEW", '"weeks"'); say("Back to one week at a time, with the chart on top."); }
    const goal = /\bhalf\b/i.test(text) ? 21 : /\bmarathon\b/i.test(text) ? 42 : Number(/\b(\d+)\s?(?:k|km|kilometers?)\b/i.exec(text)?.[1] ?? 0);
    if (goal === 42) say("A full marathon from 5k takes months more than this. I'd do a half first, so ask me for that.");
    else if (goal > 5 && goal < 31 && goal !== Number(valueOf(at.source, "GOAL"))) { set("GOAL", goal); say(`The race is ${goal} km now, and the long runs grow to meet it.${goal > 15 && !/weeks?\b/i.test(text) ? " That needs time, so I'd give it twelve weeks." : ""}`); }
    const weeks = /\b(\d+)[- ]weeks?\b/i.exec(text) ?? /\bin (\d+)\b/i.exec(text);
    if (weeks && !/\b(?:did|done|finished|tick)\b/i.test(text)) {
      const number = Math.max(4, Math.min(12, Number(weeks[1])));
      set("WEEKS", number);
      say(`It's ${number} weeks now.${number !== Number(weeks[1]) ? " Between 4 and 12 is what I can lay out here." : number < 6 ? " That's quick, so go easy." : ""}`);
    }
    if (/\bmiles?\b|\bmi\b/i.test(text)) { set("UNIT", '"mi"'); say("In miles now, rounded to the half."); }
    else if (/\bkilomet|\bin km\b/i.test(text)) { set("UNIT", '"km"'); say("In kilometers now."); }
    const list = /\b(?:race[- ]day|list|checklist)\b/i.test(text);
    if (list) { const out = REMOVE.test(text); set("RACE_LIST", !out); say(out ? "The race-day list is gone." : "Your race-day list is beside the plan."); }
    const day = DAYS.findIndex(name => new RegExp(`\\b${name.slice(0, 3)}(?:${name.slice(3)})?s?\\b`, "i").test(text.split(/\b(?:to|on)\b/i).at(-1)));
    if (day >= 0) {
      const kind = /\bquick\w*|fast\w*|tempo|speed/i.test(text) ? "quick" : /\beasy|short|slow/i.test(text) ? "easy" : "long";
      const days = Object.fromEntries([...valueOf(at.source, "DAY").matchAll(/(\w+) = (\d)/g)].map(([, key, value]) => [key, Number(value)]));
      for (const other in days) if (days[other] === day + 1) days[other] = days[kind];
      days[kind] = day + 1;
      set("DAY", `{ easy = ${days.easy}, quick = ${days.quick}, long = ${days.long} }`);
      say(`The ${{ long: "long", quick: "quicker", easy: "easy" }[kind]} runs are on ${capital(DAYS[day])} now.`);
    }
    const ran = /\b(?:did|done|finished|tick|ran|completed)\b.*\bweeks? (\d+)/i.exec(text) ?? /\bweeks? (\d+)\b.*\b(?:done|did|finished)/i.exec(text);
    if (ran) {
      const not = NOT.test(text), week = Math.min(Number(ran[1]), Number(valueOf(at.source, "WEEKS"))), done = { ...at.state.done };
      for (const kind of ["easy", "quick", week === Number(valueOf(at.source, "WEEKS")) ? "race" : "long"]) done[`${week}-${kind}`] = !not;
      at.state = { ...at.state, done, week };
      say(not ? `Week ${week} isn't ticked any more.` : `Week ${week} is ticked. Nice work.`);
    }
    return did;
  },

  move(words, at) {
    const tasks = lines(at.source, "TASKS"), title = row => field(row, "title");
    if (/\b(?:by date|as a list|list by|soonest|timeline|in order|sort|make it a list|list view)\b/i.test(words)) { at.source = constant(at.source, "VIEW", '"dates"'); return at.say("Same tasks, soonest first."); }
    if (/\b(?:board|columns?|kanban|cards)\b/i.test(words) && !ADD.test(words)) { at.source = constant(at.source, "VIEW", '"board"'); return at.say("Back on the board. Everything is where you left it."); }
    const when = date(words);
    if (when && /\b(?:move|moving|moved)\b/i.test(words) && !ADD.test(words)) {
      at.source = constant(at.source, "TITLE", quote("Moving on " + when.text));
      return at.say(`It says **${when.text}** now. I left each task's own date alone, so check those.`);
    }
    const gone = after(words, REMOVE);
    if (gone && /^(?:everything|all(?: of (?:them|it))?|all the (?:tasks|cards))$/i.test(gone)) { at.source = write(at.source, "TASKS", []); return at.say("The board is empty. What goes on it first?"); }
    if (gone) {
      const row = find(tasks, title, gone);
      if (!row) return;
      at.source = write(at.source, "TASKS", tasks.filter(other => other !== row));
      return at.say(`**${title(row)}** is off the board.`);
    }
    const more = after(words, ADD);
    if (more) {
      const names = /local NAMES = (.*)/.exec(at.source)[1], who = [...names.matchAll(/(\w\w) = "([^"]+)"/g)].find(([, , name]) => new RegExp(`\\bfor ${name}\\b`, "i").test(more))?.[1] ?? "ME";
      const text = more.replace(when?.said ?? /$^/, "").replace(/\bfor (?:Alex|Sofia|me)\b/i, "").replace(/^(?:a |an |the )?(?:task|card|item|todo|reminder)s?(?: called)?(?: to)?[: ]\s*/i, "");
      const id = unused(at), rows = pieces(text).map(item => `\t{ id = "${id("task")}", at = "todo", title = ${quote(item)}, ${when ? `date = "By ${when.text}", due = ${when.due}, ` : ""}owner = "${who}" },`);
      if (!rows.length) return at.say('What should the card say? Try "add: call the landlord by March 1".');
      at.source = write(at.source, "TASKS", [...tasks, ...rows]);
      return at.say(`Added ${strong(pieces(text))} to do${when ? ", by " + when.text : ""}. Drag it when it's under way.`);
    }
    const row = find(tasks, title, words);
    const to = NOT.test(words) || /\bto ?do\b/i.test(words) ? ["todo", "to do"] : /\b(?:done|did|finished|booked|sold|signed|sorted|completed?|told|packed|bought|switched)\b/i.test(words) ? ["done", "done"] : /\b(?:started|under way|underway|doing|working on|in progress)\b/i.test(words) ? ["doing", "under way"] : undefined;
    if (row && to) {
      at.send.push({ drop: to[0], phase: "drop", carry: { task: field(row, "id") }, y: 0 });
      return at.say(`**${title(row)}** is ${to[1]}.`);
    }
  },

  verbs(words, at) {
    if (/\b(?:french|german|italian|portuguese|japanese|english|future|present|subjunctive)\b/i.test(words)) return at.say("I only have the Spanish past tense here. Your own agent can quiz you on anything.");
    const text = plain(words), cards = lines(at.source, "CARDS");
    if (/\b(?:page|all of them|show them all|table|sheet|overview|revise)\b/.test(text)) { at.source = constant(at.source, "VIEW", '"page"'); return at.say("Here they are together, to revise from."); }
    if (/\b(?:quiz|cards?|one at a time|test me|one by one)\b/.test(text) && !ADD.test(text)) { at.source = constant(at.source, "VIEW", '"cards"'); return at.say("Back to one at a time."); }
    if (/\b(?:next|skip)\b/.test(text)) { at.send.push({ next: true }); return at.say("Next one."); }
    if (/\b(?:restart|start (?:over|again)|from the (?:start|top)|reset)\b/.test(text)) { at.state = {}; return at.say("From the top, with a clean score."); }
    const gone = after(words, REMOVE), row = gone && cards.find(card => plain(gone).includes(plain(field(card, "verb"))));
    if (row && cards.length > 1) { at.source = write(at.source, "CARDS", cards.filter(other => other !== row)); return at.say(`**${field(row, "verb")}** is out.`); }
    const have = cards.map(card => field(card, "verb")), left = Object.keys(VERBS).filter(verb => !have.includes(verb));
    const named = left.filter(verb => new RegExp(`\\b${verb}\\b`).test(text)), more = named.length ? named : /\b(?:more|harder|add|another|extra)\b/.test(text) ? left.slice(0, 3) : [];
    if (more.length) {
      at.source = write(at.source, "CARDS", [...cards, ...more.map(verb => {
        const [person, answer, options, why] = VERBS[verb];
        return `\t{ verb = "${verb}", person = "${person}", answer = "${answer}", options = { ${options.map(quote).join(", ")} }, why = ${quote(why)} },`;
      })]);
      return at.say(`I added ${strong(more)}. That makes ${have.length + more.length}.`);
    }
    if (/\b(?:more|another|add)\b/.test(text)) return at.say("Those are all the verbs this page has. Your own agent knows the rest.");
  },

  toast(words, at) {
    const text = at.state.text ?? "", paragraphs = text.split(/\n\n+/);
    const put = next => { at.source = at.source.replace(/local DRAFT = \[\[[\s\S]*?\]\]/, () => `local DRAFT = [[${next.replace(/\](?=\]|$)/g, "] ")}]]`); };
    const swap = /\b(\w+)(?:'s name)? is (?:called |named |actually |really )?([A-Z][\w-]*),? not (?:\w+)/.exec(words);
    const names = /\b([A-Z][\w-]*),? not ([A-Z][\w-]*)/.exec(words) ?? undefined, change = RENAME.exec(words);
    const [from, to] = names ? [names[2], names[1]] : change ? [tidy(change[1]), tidy(change[2])] : swap ? [swap[1], swap[2]] : [];
    if (from && to && text.toLowerCase().includes(from.toLowerCase())) {
      put(text.replace(new RegExp(from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi"), () => to));
      return at.say(`It says **${to}** everywhere now. The rest is as you left it.`);
    }
    if (/\b(?:short\w*|cut|trim|brief\w*|tight\w*|funn\w+|joke)\b/i.test(words)) {
      if (paragraphs.length > 4 && text.includes("That is Maya")) {
        put("Maya and Tom,\n\nWhen I had the flu, my sister drove six hours to bring me soup. It arrived cold. So did she.\n\nTom, the first time we met, you had kept her dinner warm. I knew right then.\n\nTo the soup, and to the two of you.");
        return at.say("Cut to four lines. It ends on the soup, so pause before the last one.");
      }
      const cut = paragraphs.map(part => { const sentences = part.match(/[^.!?]+[.!?]+["”]?\s*|[^.!?]+$/g) ?? [part]; return sentences.length > 2 ? sentences.slice(0, -1).join("").trim() : part; });
      if (cut.join() === paragraphs.join()) return at.say("There's nothing left I'd cut. Read it out loud, and see what trips you up.");
      put(cut.join("\n\n"));
      return at.say("I took the last line off the longer paragraphs. Is it still you?");
    }
    const story = /^(?:(?:please|and|now|also|can you|could you|you could)[ ,]+)*(?:add|mention|say|include|work in|put in|use)\b(?: (?:a (?:line|bit|part|story|paragraph)|something))?(?: (?:about|that|how|saying|where|when))?[: ]+(.+)/i.exec(words)?.[1] ?? (words.split(/\s+/).length > 6 && !/\?$/.test(words) && !/^(?:make|can|could|please|write|turn|help|what|who|why|when|where|how|is|are|do|does|should|give|show)\b/i.test(words) ? words : undefined);
    if (story) {
      const line = capital(story.trim()).replace(/([^.!?])$/, "$1.").replace(/\bi\b/g, "I");
      put([...paragraphs.slice(0, -1), line, paragraphs.at(-1)].join("\n\n"));
      return at.say("That's worth telling, so it's in, just before the last line. I kept your words. Your own agent would work it into the story.");
    }
  },

  list(words, at) {
    const items = lines(at.source, "ITEMS"), name = row => JSON.parse(row.trim().replace(/,$/, ""));
    const all = /\b(?:everything|all(?: of (?:it|them))?|the rest)\b/i.test(words), done = { ...at.state.done };
    const save = rows => { at.source = write(at.source, "ITEMS", rows); };
    if (/\b(?:sort|alphabetical\w*|a to z)\b/i.test(words)) { save([...items].sort((a, b) => name(a).localeCompare(name(b)))); return at.say("Sorted from A to Z."); }
    const gone = after(words, REMOVE) || after(words, /\bclear\b\s*(.*)/i) || (/^clear/i.test(words) && "all");
    if (gone) {
      const ticked = /\b(?:done|ticked|checked|finished)\b/i.test(words), row = !ticked && !all && find(items, name, gone);
      if (!ticked && !all && !row) return at.say("I can't see that one on the list.");
      save(ticked ? items.filter(item => !done[name(item)]) : all ? [] : items.filter(item => item !== row));
      return at.say(row ? `**${name(row)}** is off the list.` : ticked ? "The ticked ones are gone." : "The list is empty. What goes on it?");
    }
    const tick = /\b(?:done|got|have|bought|packed|tick|check(?:ed)?(?: off)?|finished|did)\b/i.test(words) && !ADD.test(words);
    const found = tick && !all && find(items, name, words);
    if (tick && (all || found)) {
      const not = NOT.test(words);
      for (const item of all ? items : [found]) done[name(item)] = !not;
      at.state = { ...at.state, done };
      if (not) return at.say(all ? "Nothing is ticked now." : `**${name(found)}** isn't ticked any more.`);
      return at.say(all ? "All ticked. That's everything." : `**${name(found)}** is ticked.`);
    }
    const more = after(words, ADD) || (/\?|^(?:no|yes|hm+|wh\w+|huh|stop|test|make|show|in)\b/i.test(words) || !/,/.test(words) && words.split(/\s+/).length > 3 ? undefined : words);
    if (more) {
      const have = items.map(name), fresh = pieces(more).filter(item => !have.includes(item));
      if (!fresh.length) return at.say("That's on it already.");
      if (fresh.some(item => done[item])) at.state = { ...at.state, done: Object.fromEntries(Object.entries(done).filter(([item]) => !fresh.includes(item))) };
      save([...items, ...fresh.map(item => `\t${quote(item)},`)]);
      return at.say(`Added ${strong(fresh)}.`);
    }
  },

  budget(words, at) {
    const items = lines(at.source, "ITEMS"), name = row => field(row, "name"), text = digits(words);
    const people = /\b(\d+) (?:people|of us|friends|ways|persons?|adults)\b/i.exec(text) ?? /\b(?:for|between|among) (\d+)\b/i.exec(text);
    if (people && !/\$/.test(text)) { at.source = constant(at.source, "PEOPLE", Math.max(1, Math.min(50, Number(people[1])))); return at.say(`Split between ${Math.max(1, Math.min(50, Number(people[1])))} now.`); }
    const gone = after(words, REMOVE), out = gone && find(items, name, gone);
    if (out) { at.source = write(at.source, "ITEMS", items.filter(item => item !== out)); return at.say(`**${name(out)}** is out, and the total went down.`); }
    const tip = /\b(\d+)\s?%|\btip\b/i.exec(text);
    if (tip) {
      const rest = items.filter(item => name(item) !== "Tip"), sum = rest.reduce((all, item) => all + (at.state.amount?.[name(item)] ?? Number(/cost = ([\d.]+)/.exec(item)[1])), 0), share = Number(tip[1] ?? 18);
      const { Tip: _, ...kept } = at.state.amount ?? {};
      at.state = { ...at.state, amount: kept };
      at.source = write(at.source, "ITEMS", [...rest, `\t{ name = "Tip", cost = ${Math.round(sum * share) / 100} },`]);
      return at.say(`Added a tip of ${share}%.`);
    }
    const costs = priced(text);
    if (costs.length) {
      let rows = items;
      const amounts = { ...at.state.amount };
      for (const [item, cost] of costs) {
        const old = find(rows, name, item), called = old ? name(old) : item;
        delete amounts[called];
        const line = `\t{ name = ${quote(called)}, cost = ${cost} },`;
        rows = old ? rows.map(row => row === old ? line : row) : [...rows, line];
      }
      at.state = { ...at.state, amount: amounts };
      at.source = write(at.source, "ITEMS", rows);
      const money = value => "$" + value.toLocaleString("en-US", { minimumFractionDigits: value % 1 ? 2 : 0 });
      return at.say(`${joined(costs.map(([item, cost]) => `**${item}** at ${money(cost)}`))}. It's added up again.`);
    }
    if (after(words, ADD)) return at.say('How much is it? Try "add parking $25".');
  },

  trip(words, at) {
    const stops = lines(at.source, "STOPS"), name = row => field(row, "name"), text = digits(words);
    const known = COAST.filter(([place]) => new RegExp(place === "Bixby Bridge" ? "bixby" : place === "McWay Falls" ? "mcway|waterfall" : place === "San Simeon" ? "san simeon|hearst|seals?\\b" : place, "i").test(words));
    const out = /\b(?:skip|remove|without|drop|delete|no|not|cut|instead of|leave out|avoid)\b[^,.]*/i.exec(words)?.[0] ?? "";
    const drop = known.filter(([place]) => out.toLowerCase().includes(place.split(" ")[0].toLowerCase()) && stops.some(row => name(row) === place));
    const more = known.filter(one => !drop.includes(one) && !stops.some(row => name(row) === one[0]) && !out.toLowerCase().includes(one[0].toLowerCase()));
    if (drop.length || more.length) {
      let rows = stops.filter(row => !drop.some(([place]) => name(row) === place));
      const south = place => COAST.findIndex(one => one[0] === place), back = rows.length > 1 && south(name(rows[0])) > south(name(rows.at(-1)));
      for (const [place, lat, lon, note] of more) {
        const after = rows.findIndex(row => back ? south(name(row)) < south(place) : south(name(row)) > south(place));
        rows.splice(after < 0 ? rows.length : after, 0, `\t{ name = "${place}", lat = ${lat}, lon = ${lon}, place = "${place}", note = "${note}" },`);
      }
      if (rows.length < 2) return at.say("That leaves one stop, which isn't much of a trip. Add another first.");
      at.source = write(at.source, "STOPS", rows);
      return at.say([drop.length && `${strong(drop.map(([place]) => place))} ${drop.length > 1 ? "are" : "is"} out.`, more.length && `${strong(more.map(([place]) => place))} ${more.length > 1 ? "are" : "is"} on the way now.`, "The driving times follow."].filter(Boolean).join(" "));
    }
    if (/\b(?:reverse|other way|backwards?|drive back|way back|north)\b/i.test(words)) { at.source = write(at.source, "STOPS", [...stops].reverse()); return at.say("Turned around. Going north, the sea is on the far side of the road."); }
    const number = /\b(\d+)\b/.exec(text)?.[1], nights = /\b(\d+) nights?\b/i.exec(text), people = /\b(?:for|with|we are|are) (\d+)\b|\b(\d+) (?:people|of us|friends|adults)\b/i.exec(text);
    if (/\bbudget|cost|money|spend|expensive\b/i.test(words) || nights || people) {
      const off = REMOVE.test(words) || /\bhide\b/i.test(words);
      at.source = constant(at.source, "BUDGET", String(!off));
      if (off) return at.say("The budget is gone. The map has the room back.");
      if (nights) at.source = constant(at.source, "NIGHTS", Math.max(1, Math.min(5, Number(nights[1]))));
      if (people) at.source = constant(at.source, "PEOPLE", Math.max(1, Math.min(6, Number(people[1] ?? people[2]))));
      return at.say(`The budget is beside the map${nights || people ? `, for ${count(Number(valueOf(at.source, "PEOPLE")), "person").replace("persons", "people")} and ${count(Number(valueOf(at.source, "NIGHTS")), "night")}` : ""}. **The prices are examples**, so drag the sliders, or tell me yours.`);
    }
    if (/\b(?:add|stop (?:at|in)|via|through|go to|drive to|include)\b/i.test(words) && !number && !PART.test(ADD.exec(words)?.[1] ?? "")) return at.say(`The map on this page only has the coast from San Francisco to San Simeon: try ${joined(COAST.map(([place]) => place).filter(place => !stops.some(row => name(row) === place)).slice(0, 3)) || "taking one out"}. In the app it's the whole world.`);
  },

  code(words, at) {
    const trees = lines(at.source, "TREES"), name = row => field(row, "branch"), work = row => field(row, "work"), pr = row => Number(/\bpr = (\d+)/.exec(row)?.[1] ?? 0);
    const named = trees.find(row => plain(words).includes(name(row)) && name(row) !== "main") ?? trees.find(row => pr(row) && new RegExp(`\\b${pr(row)}\\b`).test(words));
    let tree = named ?? trees.find(row => name(row) === at.state.tree) ?? trees[0];
    const pick = branch => { at.state = { ...at.state, tree: branch, file: undefined }; };
    const save = (old, now) => { at.source = write(at.source, "TREES", lines(at.source, "TREES").map(row => row === old ? now : row)); tree = now; };
    const commit = () => {
      if (work(tree) !== "changed") return false;
      at.ran.push("git add -A", `git commit -m ${quote(field(tree, "about"))}`);
      save(tree, put(tree, "work", '"committed"'));
      return true;
    };
    const fresh = /\b(?:new|another|start|create|make|add|open)\b.*?\b(?:worktree|branch)\b(?:.*?\b(?:to|for|called|named|where)\b\s*(.+))?/i.exec(words);
    if (fresh && !/\bpull request|\bPR\b/i.test(words)) {
      const about = tidy(fresh[1] ?? "").slice(0, 60), branch = slug(about);
      if (!branch) return at.say('What is it for? Try "start a worktree to fix the scrollbar".');
      if (trees.some(row => name(row) === branch)) { pick(branch); return at.say(`There is one already: **${branch}**.`); }
      if (trees.length > 6) return at.say("That's a lot at once. Merge or remove one first.");
      at.source = write(at.source, "TREES", [...trees, `\t{ branch = "${branch}", about = ${quote(capital(about))}, work = "clean" },`]);
      at.ran.push(`git worktree add -b ${branch} ../${branch} main`);
      pick(branch);
      return at.say(`**${branch}** has a worktree of its own, from main. Nothing else you have open changes.\n\nYour own agent would start on the code now. I can't write code, so this one stays empty.`);
    }
    const main = name(tree) === "main", clean = /\b(?:remove|delete|clean ?up|get rid of|discard)\b/i.test(words);
    const gone = () => {
      at.ran.push(`git worktree remove ../${name(tree)}`);
      at.source = write(at.source, "TREES", lines(at.source, "TREES").filter(row => row !== tree));
      pick("main");
    };
    if (/\bmerge\b/i.test(words)) {
      if (main) return at.say("Which one? Pick a worktree at the left, or name it.");
      if (work(tree) === "merged") return at.say("That one is merged already.");
      if (!pr(tree)) return at.say(`**${name(tree)}** has no pull request yet. Tell me to open one first.`);
      const number = pr(tree), branch = name(tree);
      at.ran.push(`gh pr merge ${number} --merge`);
      save(tree, put(put(tree, "work", '"merged"'), "checks", '"passed"'));
      if (clean) gone();
      return at.say(`The checks passed, so **#${number}** is merged into main.${clean ? ` The worktree for ${branch} is gone too.` : " Its worktree is still there, if you want to look back."}`);
    }
    if (/\bpull request|\bPR\b|\bpush\b/i.test(words) && !/\b(?:show|which|list|what)\b/i.test(words)) {
      if (main) return at.say("main has nothing to propose. Pick a worktree at the left first.");
      if (pr(tree)) return at.say(`It has one: **#${pr(tree)}**.`);
      if (work(tree) === "clean") return at.say("Nothing changed there yet, so there's nothing to open a pull request for.");
      const committed = commit(), branch = name(tree), number = branch === "simple-ideas" ? 601 : Math.max(639, ...trees.map(pr)) + 1;
      at.ran.push(`git push -u origin ${branch}`, "gh pr create --fill");
      save(tree, put(put(put(tree, "work", '"open"'), "pr", number), "checks", '"pending"'));
      at.later = source => {
        const row = lines(source, "TREES").find(row => name(row) === branch);
        if (row && field(row, "checks") === "pending") return { source: write(source, "TREES", lines(source, "TREES").map(other => other === row ? put(row, "checks", '"passed"') : other)), say: `All four checks passed on **#${number}**. It's ready to merge.` };
      };
      return at.say(`${committed ? "Committed and pushed. " : "Pushed. "}**#${number}** is open. The checks are running, and I'll tell you when they're done.`);
    }
    if (/\bcommit\b/i.test(words)) return at.say(commit() ? "Committed, with a message that says what it's for. It isn't pushed yet." : "There's nothing to commit here.");
    if (/\b(?:side by side|split|unified|inline)\b/i.test(words)) { const split = !/\b(?:unified|inline|not)\b/i.test(words); at.source = constant(at.source, "SPLIT", String(split)); return at.say(split ? "Old on the left, new on the right." : "One column again."); }
    if (clean) {
      if (main) return at.say("I'd rather keep main. Which other one?");
      if (work(tree) === "changed" && !/\b(?:anyway|discard|really|yes)\b/i.test(words)) return at.say(`**${name(tree)}** has changes that aren't committed, and removing it loses them. Say "discard ${name(tree)}" if you mean it.`);
      const branch = name(tree);
      gone();
      return at.say(`The worktree for **${branch}** is gone.`);
    }
    const file = [...at.source.matchAll(/"[AMD]\\t\d+\\t\d+\\t([^"]+)"/g)].map(([, path]) => path).find(path => { const base = path.split("/").at(-1).toLowerCase(), said = plain(words); return said.includes(base) || base.includes("-") && said.includes(base.replace(/\.\w+$/, "")); });
    if (file && !named) { at.state = { ...at.state, file }; return at.say(`That's **${file.split("/").at(-1)}**.`); }
    if (named || /\bmain\b/i.test(words) && /\b(?:show|open|go|switch|look|back)\b/i.test(words)) { const to = named ? name(named) : "main"; pick(to); return at.say(`Here's **${to}**.`); }
    if (/\b(?:status|summary|merged|pending|committed|pushed|left to do|worktrees|pull requests)\b/i.test(words)) {
      const by = kind => trees.filter(row => work(row) === kind).map(name);
      return at.say([by("changed").length && `Not committed: ${strong(by("changed"))}.`, by("committed").length && `Not pushed: ${strong(by("committed"))}.`, by("open").length && `With an open pull request: ${strong(by("open"))}.`].filter(Boolean).join(" ") || "Everything is merged.");
    }
  },

  game(words, at) {
    if (/\b(?:again|restart|reset|new game|rematch|replay|clear)\b/i.test(words)) { at.send.push({ again: true }); return at.say("Go on, you start."); }
    if (/\b(?:easier|let me win|cheat|too hard)\b/i.test(words)) {
      at.source = at.source.replace(/local ORDER = .*/, "local ORDER = { 2, 4, 6, 8, 1, 3, 7, 9, 5 }");
      return at.say("I'll take the sides first and the middle last. Don't tell anyone.");
    }
    if (/\b(?:harder|too easy|try harder)\b/i.test(words)) { at.source = at.source.replace(/local ORDER = .*/, "local ORDER = { 5, 1, 3, 7, 9, 2, 4, 6, 8 }"); return at.say("Middle first, then the corners. Good luck."); }
  },

  compare(words, at) {
    const options = lines(at.source, "OPTIONS"), matters = lines(at.source, "MATTERS"), name = row => field(row, "name"), label = row => field(row, "label");
    const gone = after(words, REMOVE);
    if (gone) {
      const option = find(options, name, gone), matter = find(matters, label, gone);
      if (option && options.length > 2) { at.source = write(at.source, "OPTIONS", options.filter(row => row !== option)); return at.say(`**${name(option)}** is out.`); }
      if (option) return at.say("Then there's only one left, and you have your answer.");
      if (matter && matters.length > 1) { at.source = write(at.source, "MATTERS", matters.filter(row => row !== matter)); return at.say(`I don't count **${label(matter).toLowerCase()}** any more.`); }
      return;
    }
    const score = /\b(\d+)(?:\s*(?:\/|out of)\s*10)?\b/.exec(digits(words)), option = find(options, name, words), matter = find(matters, label, words);
    if (score && option && matter) {
      const value = Math.min(10, Number(score[1]));
      at.send.push({ score: `${field(option, "key")}-${field(matter, "key")}`, value });
      return at.say(`**${name(option)}** gets ${value} for ${label(matter).toLowerCase()}.`);
    }
    const factor = /\b(?:score|count|consider|judge|weigh|rate)\b(?: them)?(?: (?:by|on|for))?\s+(.+)/i.exec(words)?.[1], more = after(words, ADD);
    if (factor) {
      if (matters.length > 5) return at.say("Six things is plenty to score. Take one out first.");
      const item = pieces(factor)[0];
      at.source = write(at.source, "MATTERS", [...matters, `\t{ key = "${unused(at)("matter")}", label = ${quote(item)} },`]);
      return at.say(`You can score **${item.toLowerCase()}** too now.`);
    }
    if (more) {
      const extra = pieces(more.replace(/^(?:a |the )?(?:third|fourth|new|other|another)(?: (?:option|one))?:?\s+/i, "")).slice(0, 4 - options.length);
      if (!extra.length) return at.say("Four fit side by side here. Tell me which one to drop first.");
      const key = unused(at);
      at.source = write(at.source, "OPTIONS", [...options, ...extra.map(item => `\t{ key = "${key("option")}", name = ${quote(item)} },`)]);
      return at.say(`${strong(extra)} ${extra.length > 1 ? "are" : "is"} in. Everything starts at 5.`);
    }
  },
};

// "hotel $300, food 200" as [["Hotel", 300], ["Food", 200]].
function priced(text) {
  return text.split(/\s*(?:,(?!\d{3})|;|&|\band\b)\s*/i).map(part => {
    const cost = /\$\s?(\d[\d,]*(?:\.\d+)?)(k\b)?|\b(\d[\d,]*(?:\.\d+)?)(k\b)?\s*(?:dollars|bucks|usd)?/i.exec(part);
    const name = cost && tidy(part.replace(cost[0], " ").replace(/\b(?:add|include|change|set|make|put|is|are|was|now|costs?|to|for|of|the|at|about|split|a|an)\b/gi, " ").replace(/[:$]/g, " ").replace(/\s+/g, " "));
    return name && [capital(name.slice(0, 40)), Math.min(1e6, Number((cost[1] ?? cost[3]).replace(/,/g, "")) * (cost[2] ?? cost[4] ? 1000 : 1))];
  }).filter(Boolean).slice(0, 8);
}

const LISTS = [
  [/\bcamp/i, "Camping", ["Tent and pegs", "Sleeping bags", "Headlamp", "Stove and gas", "Water", "Warm layer", "Trash bags"]],
  [/\bpack|\btrip\b|travel|holiday|vacation/i, "Packing", ["Passport or ID", "Phone charger", "Toothbrush", "Medicines", "Underwear and socks", "A warm layer", "Something to read"]],
  [/\bgrocer|shopping|food\b|supermarket/i, "Groceries", ["Bread", "Milk", "Eggs", "Fruit", "Something green", "Coffee"]],
  [/\bparty|birthday|dinner/i, "The party", ["Pick a date", "Invite people", "Ask about allergies", "Plan the food", "Make a playlist", "Buy ice"]],
  [/\bclean/i, "Cleaning", ["Kitchen", "Bathroom", "Floors", "Change the sheets", "Take the trash out"]],
];
const BOARDS = [
  [/\bparty|birthday/i, ["Pick a date", "Invite people", "Plan the food", "Book the place", "Make a playlist"]],
  [/\bwedding/i, ["Set the budget", "Write the guest list", "Visit places", "Pick a photographer", "Taste cakes"]],
  [/\bwebsite|app\b|launch|project|product|startup|business/i, ["Say who it's for", "Sketch the first version", "Build the smallest useful part", "Show it to three people", "Launch it"]],
  [/\btrip|holiday|vacation|travel/i, ["Pick the dates", "Book the way there", "Find a place to stay", "List what to see", "Pack"]],
  [/\blearn/i, ["Pick one small thing to learn first", "Find 20 minutes most days", "Find someone to ask", "Show somebody after a month"]],
  [/./, ["Write down what done looks like", "Split it into small steps", "Do the first one"]],
];

const subject = words => /\b(?:for|about|of|to)\s+(?:my |our |the |a |an )?([^,.:;!?]+)/i.exec(words)?.[1]?.trim().slice(0, 40);
const START = /^(?:(?:please|ok(?:ay)?|now|hey|hi|so|then|and|can you|could you|can we|let'?s|i(?:'d| would) like(?: you)?(?: to)?|i(?: also)? (?:want|need)(?: you)?(?: to)?|help me(?: to)?|we need(?: to)?)[ ,]+)*(?:(?:make|create|build|start|write|give|get|plan|open|do|set up|have|track|keep track|organi[sz]e)\b|(?:an?|my|our|the|new)\b.*\b(?:list|budget|board|checklist))/i;

// A new window for a request that names one.
function opening(words, chat) {
  const { windows } = chat, starts = START.test(words) || !chat.id && /^.{0,40}\b(?:list|checklist|board|plan)[.!]?$/i.test(words), versus = /\b(.{1,40}?)\s+(?:vs\.?|versus)\s+(.{1,40})/i.exec(words);
  const compared = /\b(?:compare|choose between|decide between|torn between|pick between)\s+(.+)/i.exec(words)?.[1];
  const either = /\bshould (?:i|we) (.{2,40}?),? or (.{2,40}?)\?*$/i.exec(words);
  if (/\b(?:job )?offers?\b/i.test(words) && (compared || /\bjob\b/i.test(words)) && chat.id !== "offers") return { id: "offers", source: windows.offers, say: "Here are two example offers, side by side. Drag what matters to you, then give me yours: \"Acme, $120k, fully remote\"." };
  if (/\b(?:game|tic[- ]?tac[- ]?toe|noughts and crosses|bored)\b/i.test(words) && chat.id !== "game") return { id: "game", source: windows.game, say: "Tic-tac-toe. You're X, and you start." };
  if (/^(?:help me (?:decide|choose)(?: if| whether)?|should) (?:i|we)\b/i.test(words) && !either) {
    const what = capital(tidy(words.replace(/^.*?\b(?:i|we)(?: should)?\s+/i, "")).slice(0, 40));
    if (what) return { id: "compare", source: write(windows.compare, "OPTIONS", [`\t{ key = "a", name = ${quote(what)} },`, `\t{ key = "b", name = "Don't" },`]), say: `I can't tell you that, but you can. **${what}**, or don't: drag the sliders, and see if you like the answer.` };
  }
  if (compared || versus || either) {
    const names = (versus ? [versus[1], versus[2]] : either ? [either[1], either[2]] : pieces(compared.replace(/\b(?:with|or|to|against)\b/gi, ","))).map(tidy).filter(Boolean).map(capital).slice(0, 4);
    if (names.length < 2 || /^(?:two|2) (?:options|things)$/i.test(names[0])) return { id: "compare", source: windows.compare, say: "Which two? Tell me, like \"compare Lisbon and Porto\". Here's the window for now." };
    const rows = names.map((name, index) => `\t{ key = "${"abcd"[index]}", name = ${quote(name)} },`);
    return { id: "compare", source: write(windows.compare, "OPTIONS", rows), say: `${strong(names)}, side by side. They start level, because only you know.\n\nDrag the sliders until one is ahead, and see if you're happy or disappointed.` };
  }
  if (chat.id !== "trip" && !REMOVE.test(words) && (/\b(?:split|share)\b.*\d/i.test(words) || starts && /\bbudget|costs?\b|expenses|spending|calculator|\btip\b/i.test(words) || chat.id !== "budget" && /\bbudget\b.*(?:\d|$)/i.test(words) && !ADD.test(words))) {
    const text = digits(words), people = Number((/\b(\d+) (?:ways|people|of us|friends|adults)\b/i.exec(text) ?? /\b(?:between|among|by) (\d+)\b/i.exec(text))?.[1] ?? 2);
    const said = text.replace(/\b(?:between|among|by)? ?\d+ (?:ways|people|of us|friends|adults)\b|\b(?:between|among|by) \d+\b/gi, " ");
    const costs = priced(said.replace(/^[^:]*:/, "")), sum = amount(/\$?\s?\d[\d,.]*k?/i.exec(said)?.[0] ?? "");
    const split = /\b(?:split|share)\b/i.test(words), rows = split && costs.length < 2 ? [["Bill", sum || 100]] : costs.length ? costs : [["Travel", 200], ["Place to stay", 300], ["Food", 150], ["Everything else", 80]];
    const source = write(constant(constant(windows.budget, "PEOPLE", Math.max(1, Math.min(50, people))), "TITLE", quote(split ? "To split" : /\bexpenses|spending/i.test(words) ? "What I spend" : capital(subject(words) ?? "Budget"))), "ITEMS", rows.map(([item, cost]) => `\t{ name = ${quote(item)}, cost = ${cost} },`));
    return { id: "budget", source, say: split && !sum ? "How much is it? I put **$100** for now. Drag it, or tell me: \"the bill is $86\"." : split || costs.length ? "It's all added up. Drag any amount, or the number of people, and it follows." : "Here's a budget to start from. **The amounts are examples**, so drag them, or tell me yours: \"hotel $420\"." };
  }
  if (/\b(?:10k|5k|half[- ]marathon|marathon|run(?:ning)?|race|training)\b/i.test(words) && chat.id !== "run" && !/\blist\b/i.test(words)) return { id: "run", source: windows.run, then: true, say: "Three runs a week, from 5 km up to the race. Tick each run as you do it." };
  if (/\b(?:spanish|verbs?)\b/i.test(words) && chat.id !== "verbs") return { id: "verbs", source: windows.verbs, say: "Five Spanish verbs that trip everyone up, one card at a time." };
  if (/\b(?:toast|speech)\b/i.test(words) && chat.id !== "toast") return { id: "toast", source: windows.toast, say: "Here's a wedding toast to start from. The story is an example, so type over it, or tell me yours." };
  if (/\b(?:list|checklist|groceries|packing|to-?do)\b/i.test(words) && (starts || !chat.id || /^[\w' ]{0,30}\b(?:list|checklist|groceries):/i.test(words))) {
    const given = /:\s*(.+)/s.exec(words)?.[1] ?? /\bwith\s+(.+)/i.exec(words)?.[1], known = LISTS.find(([pattern]) => pattern.test(words)), items = given ? pieces(given) : known?.[2] ?? [];
    const title = known?.[1] ?? capital(subject(words.replace(/:.*/s, "")) ?? "My list");
    return { id: "list", source: write(constant(windows.list, "TITLE", quote(title)), "ITEMS", items.map(item => `\t${quote(item)},`)), say: given ? "There you go. Tick them off, or tell me what's missing." : items.length ? "I started it with the usual things. Tell me what to add or take off." : "Here's your list. What goes on it? Put commas between things." };
  }
  if (chat.id !== "trip" && !/\b(?:japan|europe|flights?)\b/i.test(words) && /\b(?:road ?trip|big sur|highway 1|monterey|santa cruz|coast|map)\b/i.test(words)) return { id: "trip", source: windows.trip, say: "Down Highway 1, from San Francisco to Big Sur. Click a stop for photos, or tell me where else to go. The map on this page only has that coast." };
  if (chat.id !== "code" && /\b(?:worktrees?|pull requests?|PRs?|git|code|coding|repo(?:sitory)?|branch(?:es)?|commits?|diff|bugs?)\b/i.test(words)) return { id: "code", source: windows.code, say: "Here's Simple's own code, as we worked on it: a worktree for each change. The diff in **simple-ideas** is real. Pick a file, then tell me to commit it and open a pull request." };
  if (/\b(?:moving|move)\b.*\b(?:house|home|flat|apartment|on|in)\b/i.test(words) && chat.id !== "move") {
    const when = date(words);
    return { id: "move", source: when ? constant(windows.move, "TITLE", quote("Moving on " + when.text)) : windows.move, say: `Here's a board for the move${when ? " on **" + when.text + "**" : ""}. The tasks and dates are examples, so drag, add and remove.` };
  }
  if (starts && /\b(?:plan|board|project|organi[sz]e|tasks?|track(?:er)?|trip|party)\b/i.test(words) || !chat.id && /\b(?:trip|holiday|vacation|weekend|birthday|wedding|learn|launch|project)\b/i.test(words)) {
    const about = /\bplan(?:ning)?\s+(?:for\s+)?(?:my |our |the |a |an )?([^,.:;!?]+)/i.exec(words)?.[1] ?? /\b((?:learn|launch|start|weekend|birthday|wedding)\b[^,.:;!?]*)/i.exec(words)?.[1] ?? subject(words) ?? "The plan";
    const tasks = BOARDS.find(([pattern]) => pattern.test(words))[1].map((task, index) => `\t{ id = "p${index}", at = "todo", title = ${quote(task)} },`);
    return { id: "move", title: "The plan", source: write(constant(windows.move, "TITLE", quote(capital(about.trim().slice(0, 40)))), "TASKS", tasks).replace('title = "The move", icon = "truck"', 'title = "The plan", icon = "list-checks"'), say: "Here's a board with the first steps. Drag a card when you start it, or tell me what to add." };
  }
}

const COLORS = { red: "#e5484d", orange: "#e3814f", yellow: "#d3a21b", gold: "#d3a21b", green: "#30a46c", teal: "#22a99a", blue: "#4c8df6", purple: "#9166f0", violet: "#9166f0", pink: "#e2559f" };
// Simple's own look, which is its style.luau: dark or light, colour, size.
function restyle(words, at) {
  const look = {}, few = words.split(/\s+/).length < 7;
  const asked = value => new RegExp(`\\b(?:make|turn|paint|colou?r|switch|change|go|set)\\s+(?:(?:it|this|that|everything|all|the [a-z]+|to)\\s+)*(?:${value})\\b|^(?:in |use |try |how about |what about )?(?:${value})(?: mode| theme| please)*[.!?]*$`, "i").test(words);
  if (asked("dark(?:er)?")) { look.dark = true; at.say("Lights off."); }
  else if (asked("light(?:er)?|bright(?:er)?|white")) { look.dark = false; at.say("Lights on."); }
  const color = Object.keys(COLORS).find(asked);
  if (color) { look.accent = COLORS[color]; at.say(`It's ${color} now.`); }
  if (few && /\b(?:bigger|larger|zoom in|too small)\b/i.test(words)) { look.zoom = 1.15; at.say("Everything is a little bigger."); }
  else if (few && /\b(?:smaller|zoom out|too big|normal size)\b/i.test(words)) { look.zoom = 1; at.say("Back to the normal size."); }
  if (Object.keys(look).length) at.look = look;
}

function rearrange(words, at) {
  const side = /\b(?:chat|conversation|you|yourself|messages)\b.*\b(left|right|bottom|below|under(?:neath)?|down)\b/i.exec(words)?.[1]?.toLowerCase();
  if (!side) return;
  const to = side === "left" || side === "right" ? side : "bottom";
  at.source = at.source.replace(/chat = "\w+"/, `chat = "${to}"`);
  at.say(to === "bottom" ? "The chat is underneath now, so the window gets the width." : `The chat is on the ${to} now.`);
}

/** Tips for the open window: requests it understands. */
export function ideas(id, look) {
  const own = {
    offers: ["Harbor went up to $125k", "Pay matters most", "Add Acme, $120k, fully remote"],
    run: ["Make it a half marathon in 12 weeks", "Show it in miles", "Show it as a calendar", "Long runs on Friday"],
    move: ["Add: call the landlord by March 1", "The van is booked", "Show it as a list by date", "Remove the sofa"],
    verbs: ["Add three harder ones", "Show them all on one page", "Start again"],
    toast: ["Change Maya to Anna", "Shorter", "Add that they met at a bus stop"],
    trip: ["Add Carmel", "Add a budget for 4 people", "Skip Monterey", "Drive it the other way"],
    code: ["Start a worktree to fix the scrollbar", "Show the diff side by side", "What's not merged yet?", "Merge simple-mcp-servers"],
    list: ["Add sunscreen and a hat", "Sort it", "All done"],
    game: ["Play again", "Make it easier"],
    budget: ["Add parking $25", "Add a 20% tip", "There are 5 people"],
    compare: ["Score them on the weather too", "Add another: stay home"],
  }[id];
  return own ? [...own, "Put the chat on the left", look?.dark ? "Make it light" : "Make it dark", "Make it green"]
    : ["Make a packing list", "Split $180 between 4 people", "Plan a road trip to Big Sur", "Compare Lisbon and Porto", "Work on Simple's code", "I'm bored"];
}

const CAN = "I can make **lists**, **budgets**, **comparisons** and **boards**, a road trip, a coding window, a running plan, a Spanish quiz, a toast or a game. Then ask me to change it: add things, move the chat, turn it green, undo.";
const TALK = [
  [/^(?:(?:hey|hi|hello|yo|hiya|howdy|hola|bonjour|salut|sup|good (?:morning|evening|afternoon))[\s,!.]*(?:there|simple|you|claude|all)?[\s,!.]*)+$/i, () => "Hey! What are you working on? If words are enough, I'll just answer. If not, I'll make you a window for it."],
  [/\b(?:are you|is this|you'?re) (?:a |an )?(?:real|human|fake|ai|a bot|claude|gpt|scripted|llm|model|robot)|who are you|what are you\b|which model/i, () => "I'm a stand-in, written for this page. There's no model behind me, so I know a few dozen kinds of request. The windows are real, and I really edit their code: click **See its code** after a change.\n\nIn the app, your own agent sits here."],
  [/\bwhat (?:can|else can|do) (?:you|i|it)\b|^help(?: me)?[.!?]*$|\bwhat now\b|how does (?:this|it) work|what is (?:this|simple)|what should i/i, () => "Simple starts as a chat, and turns into the app you ask for.\n\n" + CAN],
  [/^(?:thanks?|thank you|thx|ty|merci|gracias|great|cool|nice|wow|awesome|perfect|love it|amazing|good job|well done|ok(?:ay)?|lol|haha+)\b[\s,!.]*(?:you|so much|a lot|one|job|work|stuff|thanks|cool|great|it works|this is \w+)?[\s!.]*$/i, () => "Glad you like it. Want to change anything?"],
  [/^(?:bye|goodbye|see you|ciao)\b/i, () => "Bye! In the app, this chat would be waiting for you with its window."],
  [/\bhow are you\b/i, () => "Good, thanks. What are we making?"],
  [/^(?:tell|know|got|do you know)\b.{0,16}\bjokes?\b|^make me laugh\b/i, () => "I asked for a window, and it opened up to me.\n\nI'm better at lists."],
  [/\bwhy is the sky blue\b/i, () => "Sunlight is a mix of every color. As it crosses the air, tiny molecules scatter **blue light** far more than red, so blue reaches your eyes from every direction.\n\nNo window needed for that one."],
  [/\bwhat(?:'s| is) the (?:time|date)|what (?:time|day) is it\b/i, () => `It's ${new Date().toLocaleString("en-US", { weekday: "long", month: "long", day: "numeric", hour: "numeric", minute: "2-digit" })}.`],
  [/^(?:how much (?:is|does) (?:it|this|simple)|how (?:do|can) i (?:get|install|download|try)|is (?:it|this|simple) (?:free|open)|where (?:do|can) i (?:get|download)|pricing|price|download|install)\b/i, () => "Simple is free and open source. You bring your own coding agent. There's more under **Get Simple**, further down this page."],
];

// "15% of 80", "12 * 7".
function sum(words) {
  const share = /([\d.]+)\s?% of \$?([\d.,]+)/i.exec(words), number = value => Number(value.toFixed(4)).toLocaleString("en-US", { maximumFractionDigits: 4 });
  if (share) return number(Number(share[1]) * Number(share[2].replace(/,/g, "")) / 100);
  const found = /^(?:what(?:'s| is)\s+)?([\d.]+)\s*([-+*x×/÷]|plus|minus|times|divided by)\s*([\d.]+)\s*[=?]*$/i.exec(words.trim());
  if (!found) return;
  const [, a, sign, b] = found, value = { "+": +a + +b, plus: +a + +b, "-": a - b, minus: a - b, "*": a * b, x: a * b, "×": a * b, times: a * b, "/": a / b, "÷": a / b, "divided by": a / b }[sign.toLowerCase()];
  return Number.isFinite(value) ? number(value) : undefined;
}

export function reply(words, chat) {
  words = words.trim().replace(/[‘’]/g, "'").replace(/[“”]/g, '"');
  if (/^(?:please )?(?:undo|go back|put it back|revert|change it back)\b/i.test(words)) return { undo: true, say: "" };
  for (const [pattern, answer] of TALK) if (pattern.test(words)) return { say: answer() };
  const total = sum(words);
  if (total !== undefined) return { say: `**${total}**` };

  if (chat.id && /^(?:(?:please|no|wait|actually)[ ,]+)*(?:don'?t|do not|never) (?:add|change|commit|delete|drop|merge|move|open|push|remove|rename)\b/i.test(words)) return { say: "Fine, I left it as it is." };

  const said = [], at = { source: chat.source, state: chat.state ?? {}, send: [], ran: [], say: line => (said.push(line), true) };
  const opened = opening(words, chat);
  if (opened) {
    at.source = opened.source;
    at.state = {};
    said.push(opened.say);
    if (opened.then) { EDITS.run(words.replace(/\b10k\b/i, ""), at); }
    return { say: said.join("\n\n"), id: opened.id, source: at.source, state: at.state, send: at.send };
  }
  restyle(words, at);
  if (chat.id) {
    rearrange(words, at);
    const title = /\b(?:call (?:it|this)|name (?:it|this)|rename (?:it|this) to|title it)\s+["']?([^"']+)/i.exec(words)?.[1];
    if (title && /local TITLE = /.test(at.source)) { at.source = constant(at.source, "TITLE", quote(capital(tidy(title).slice(0, 60)))); at.say("It has its new name."); }
    else if (!at.look || /\band\b|,/.test(words)) EDITS[chat.id](words, at);
    if (!said.length) swapped(words, at);
  }
  if (said.length) return { say: said.join(" "), id: chat.id, source: at.source, state: at.state, send: at.send, look: at.look, ran: at.ran, later: at.later };
  return { lost: true, say: `That one is beyond me. I'm a stand-in with no model behind me, and in the app your own agent would take it from here.\n\n${chat.id ? "On this window, try one of these:" : CAN}` };
}

// "Change X to Y" for any words the window's tables show.
function swapped(words, at) {
  const found = RENAME.exec(words);
  if (!found) return;
  const from = tidy(found[1]), to = capital(tidy(found[2]).slice(0, 60));
  if (from.length < 2 || !to) return;
  const top = at.source.indexOf("return mod"), pattern = new RegExp(`((?:name|title|label|subtitle|SO|AL) = |^\\t)"([^"\\n]*)"`, "gim");
  let hit = 0;
  const changed = at.source.slice(0, top).replace(pattern, (whole, key, text) => {
    const place = text.toLowerCase().indexOf(from.toLowerCase());
    if (place < 0) return whole;
    hit++;
    return key + quote(place ? text.slice(0, place) + to + text.slice(place + from.length) : to + text.slice(from.length));
  });
  if (!hit) return;
  at.source = changed + at.source.slice(top);
  at.say(`It says **${to}** now.`);
}

/** Lines added and taken out between two versions of a file. */
export function difference(before, now) {
  const left = new Map();
  for (const line of before.split("\n")) left.set(line, (left.get(line) ?? 0) + 1);
  let added = 0;
  for (const line of now.split("\n")) left.get(line) ? left.set(line, left.get(line) - 1) : added++;
  return { added, removed: [...left.values()].reduce((all, value) => all + value, 0) };
}
